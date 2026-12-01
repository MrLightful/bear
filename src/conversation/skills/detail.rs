use super::*;

#[derive(Deserialize)]
struct SkillMetadata {
    #[serde(rename = "@type")]
    kind: String,
    description: Option<String>,
}

fn description(html: &str) -> Option<String> {
    // Read the public page's structured metadata without rendering remote HTML.
    html.split("<script type=\"application/ld+json\">")
        .skip(1)
        .filter_map(|script| script.split_once("</script>").map(|(json, _)| json))
        .filter_map(|json| serde_json::from_str::<SkillMetadata>(json).ok())
        .find(|metadata| metadata.kind == "SoftwareApplication")
        .and_then(|metadata| metadata.description)
        .filter(|description| !description.trim().is_empty())
        .or_else(|| preview_overview(html))
}

fn preview_overview(html: &str) -> Option<String> {
    // Domain-hosted skills have a SKILL.md preview in place of a JSON-LD overview.
    let (_, preview) = html.split_once("SKILL.md</span>")?;
    let (preview, _) = preview.split_once("</div></div>")?;
    let (_, paragraph) = preview.split_once("<p>")?;
    let (paragraph, _) = paragraph.split_once("</p>")?;
    let fragment = format!("<p>{paragraph}</p>");
    let document = roxmltree::Document::parse(&fragment).ok()?;
    let text = document
        .descendants()
        .filter(|node| node.is_text())
        .filter_map(|node| node.text())
        .collect::<String>();
    let text = text.trim();
    (!text.is_empty()).then(|| text.to_owned())
}

async fn fetch_description(url: Url) -> anyhow::Result<Option<String>> {
    let bytes = fetch_catalog_response(url).await?;
    Ok(description(std::str::from_utf8(&bytes)?))
}

enum Overview {
    Loading,
    Available(String),
    Missing,
    Failed,
}

pub(super) struct SkillDetail {
    skill: Skill,
    overview: Overview,
    pending: Option<Task<()>>,
    focus: FocusHandle,
    scroll: ScrollHandle,
}

impl Skills {
    pub fn focus(&self, window: &mut Window, cx: &App) {
        match &self.detail {
            Some(detail) => detail.focus.focus(window),
            None => self.input.focus_handle(cx).focus(window),
        }
    }

    pub(super) fn open_detail(
        &mut self,
        skill: Skill,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.detail = Some(SkillDetail {
            skill,
            overview: Overview::Missing,
            pending: None,
            focus: cx.focus_handle(),
            scroll: ScrollHandle::new(),
        });
        self.focus(window, cx);
        self.load_overview(cx);
    }

    fn close_detail(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.detail = None;
        self.focus(window, cx);
        cx.notify();
    }

    fn load_overview(&mut self, cx: &mut Context<Self>) {
        let Some(detail) = &mut self.detail else {
            return;
        };
        if let Some(url) = detail.skill.url() {
            detail.overview = Overview::Loading;
            let job = self.executor.spawn(fetch_description(url));
            detail.pending = Some(cx.spawn(async move |view, cx| {
                let result = job.await;
                let _ = view.update(cx, |view, cx| {
                    if let Some(detail) = &mut view.detail {
                        detail.overview = match result {
                            Ok(Ok(Some(text))) => Overview::Available(text),
                            Ok(Ok(None)) => Overview::Missing,
                            _ => Overview::Failed,
                        };
                        detail.pending = None;
                        cx.notify();
                    }
                });
            }));
        }
        cx.notify();
    }
}

impl SkillDetail {
    pub(super) fn render(&self, window: &mut Window, cx: &mut Context<Skills>) -> Div {
        let skill = &self.skill;
        let border = cx.theme().border;
        v_flex()
            .track_focus(&self.focus)
            .on_key_down(cx.listener(|view, event: &KeyDownEvent, window, cx| {
                if event.keystroke.key == "escape" {
                    cx.stop_propagation();
                    view.close_detail(window, cx);
                }
            }))
            .flex_1()
            .min_h_0()
            .items_center()
            .child(
                h_flex()
                    .w_full()
                    .max_w(px(720.))
                    .px_4()
                    .pt_3()
                    .pb_2()
                    .child(control!(
                        "Back to skills",
                        Button::new("back-to-skills")
                            .ghost()
                            .small()
                            .compact()
                            .icon(IconName::ArrowLeft)
                            .label("Back to skills")
                            .on_click(
                                cx.listener(|view, _, window, cx| view.close_detail(window, cx))
                            )
                    )),
            )
            .child(
                crate::ui::keyboard_scroll_area("skill-detail", &self.scroll, window, cx)
                    .w_full()
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .child(
                        v_flex().items_center().w_full().child(
                            v_flex()
                                .w_full()
                                .min_w_0()
                                .max_w(px(720.))
                                .px_4()
                                .pt_3()
                                .pb_6()
                                .gap_5()
                                .child(
                                    v_flex()
                                        .gap_1()
                                        .child(heading(skill.name.clone()))
                                        .child(hint(skill.source.clone(), cx)),
                                )
                                .child(
                                    h_flex()
                                        .flex_wrap()
                                        .gap_3()
                                        .child(hint(
                                            format!("{} installs", skill.install_count()),
                                            cx,
                                        ))
                                        .when_some(skill.url(), |row, url| {
                                            row.child(
                                                Button::new("skill-website")
                                                    .small()
                                                    .outline()
                                                    .icon(IconName::ExternalLink)
                                                    .label("View on skills.sh")
                                                    .on_click(move |_, _, cx| {
                                                        cx.open_url(url.as_str())
                                                    }),
                                            )
                                        }),
                                )
                                .child(
                                    v_flex()
                                        .border_t_1()
                                        .border_color(border)
                                        .pt_4()
                                        .gap_2()
                                        .child(label("Overview"))
                                        .child(match &self.overview {
                                            Overview::Loading => hint("Loading overview…", cx),
                                            Overview::Available(description) => control!(
                                                "Skill overview",
                                                div()
                                                    .text_sm()
                                                    .line_height(relative(1.55))
                                                    .child(description.clone())
                                            ),
                                            Overview::Missing => {
                                                hint("No overview is available on skills.sh.", cx)
                                            }
                                            Overview::Failed => {
                                                hint("Couldn’t load the skill overview.", cx)
                                            }
                                        })
                                        .when(
                                            matches!(self.overview, Overview::Failed),
                                            |section| {
                                                section.child(
                                                    Button::new("retry-skill")
                                                        .small()
                                                        .label("Retry")
                                                        .on_click(cx.listener(|view, _, _, cx| {
                                                            view.load_overview(cx)
                                                        })),
                                                )
                                            },
                                        ),
                                ),
                        ),
                    ),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::description;

    #[test]
    fn domain_skill_overview_uses_preview_text() {
        let html = r#"<p>Site navigation.</p><span>SKILL.md</span></div><div><div><h1>Reference</h1><p>Read the <code>guide</code> for setup &amp; examples.</p><p>Later section.</p></div></div>"#;
        assert_eq!(
            description(html).as_deref(),
            Some("Read the guide for setup & examples.")
        );
    }
}
