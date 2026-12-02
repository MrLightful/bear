mod detail;

use super::*;
use detail::SkillDetail;
use serde::Deserialize;
use std::time::Duration;
use url::Url;

const CATALOG: &str = "https://skills.sh";
const PREFETCH_ROWS: usize = 5;
const MAX_RESPONSE_BYTES: usize = 2 * 1024 * 1024;

async fn fetch_catalog_response(url: Url) -> anyhow::Result<Vec<u8>> {
    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(10))
        .build()?;
    let mut response = client.get(url).send().await?.error_for_status()?;
    let mut bytes = Vec::new();
    while let Some(chunk) = response.chunk().await? {
        anyhow::ensure!(
            bytes.len() + chunk.len() <= MAX_RESPONSE_BYTES,
            "skills.sh response is too large"
        );
        bytes.extend_from_slice(&chunk);
    }
    Ok(bytes)
}

#[derive(Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Skill {
    source: String,
    skill_id: String,
    name: String,
    installs: u64,
}

impl Skill {
    fn url(&self) -> Option<Url> {
        let mut url = Url::parse(CATALOG).ok()?;
        {
            let mut path = url.path_segments_mut().ok()?;
            if !self.source.contains('/') {
                path.push("site");
            }
            for segment in self.source.split('/').chain([self.skill_id.as_str()]) {
                if segment.is_empty() || matches!(segment, "." | "..") {
                    return None;
                }
                path.push(&segment.to_ascii_lowercase());
            }
        }
        Some(url)
    }
    fn install_count(&self) -> String {
        match self.installs {
            count if count >= 1_000_000_000 => format!("{}B+", count / 1_000_000_000),
            count if count >= 1_000_000 => format!("{}M+", count / 1_000_000),
            count if count >= 1_000 => format!("{}K+", count / 1_000),
            count => count.to_string(),
        }
    }

    fn row(&self, index: usize, cx: &Context<Skills>) -> Div {
        let skill = self.clone();
        let action = format!("Open {} on skills.sh", self.name);
        h_flex()
            .min_w_0()
            .h_full()
            .gap_3()
            .border_t_1()
            .border_color(cx.theme().border)
            .child(
                control!(
                    format!("View details for {} ({})", self.name, self.source),
                    Button::new(("skill-detail", index))
                        .ghost()
                        .w_full()
                        .min_w_0()
                        .h_10()
                        .px_1()
                        .justify_start()
                        .overflow_hidden()
                        .child(
                            v_flex()
                                .min_w_0()
                                .items_start()
                                .child(label(self.name.clone()).w_full().truncate())
                                .child(hint(self.source.clone(), cx).w_full().text_xs().truncate()),
                        )
                        .on_click(cx.listener(move |view, _, window, cx| {
                            view.open_detail(skill.clone(), window, cx);
                        }))
                )
                .flex_1()
                .min_w_0(),
            )
            .child(hint(format!("{} installs", self.install_count()), cx).text_xs())
            .when_some(self.url(), |row, url| {
                row.child(control!(
                    action.clone(),
                    Button::new(("open-skill", index))
                        .small()
                        .ghost()
                        .icon(IconName::ExternalLink)
                        .tooltip(action)
                        .on_click(move |_, _, cx| cx.open_url(url.as_str()))
                ))
            })
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct CatalogPage {
    skills: Vec<Skill>,
    #[serde(default)]
    has_more: bool,
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum Ranking {
    #[default]
    AllTime,
    Trending,
    Hot,
}

impl Ranking {
    const TABS: [(Self, &'static str); 3] = [
        (Self::AllTime, "All time"),
        (Self::Trending, "Trending"),
        (Self::Hot, "Hot"),
    ];

    fn path(self) -> &'static str {
        match self {
            Self::AllTime => "all-time",
            Self::Trending => "trending",
            Self::Hot => "hot",
        }
    }
}

#[derive(Clone)]
enum Request {
    Browse(Ranking, usize),
    Search(String),
}

impl Request {
    async fn fetch(self) -> anyhow::Result<CatalogPage> {
        // Use the public directory endpoints used by the skills.sh website.
        // The documented v1 endpoints require a Vercel project token.
        let mut url = match &self {
            Self::Browse(ranking, page) => {
                Url::parse(&format!("{CATALOG}/api/skills/{}/{page}", ranking.path()))?
            }
            Self::Search(_) => Url::parse(&format!("{CATALOG}/api/search"))?,
        };
        if let Self::Search(query) = &self {
            url.query_pairs_mut()
                .append_pair("q", query)
                .append_pair("limit", "50");
        }
        Ok(serde_json::from_slice(&fetch_catalog_response(url).await?)?)
    }
}

pub(super) struct Skills {
    input: Entity<InputState>,
    executor: tokio::runtime::Handle,
    query: String,
    ranking: Ranking,
    rows: Vec<Skill>,
    next_page: Option<usize>,
    failed: Option<Request>,
    pending: Option<Task<()>>,
    scroll: UniformListScrollHandle,
    detail: Option<SkillDetail>,
}

impl Skills {
    pub fn new(
        executor: tokio::runtime::Handle,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let input = cx.new(|cx| InputState::new(window, cx).placeholder("Search skills"));
        cx.subscribe(&input, |view, input, event, cx| {
            if matches!(event, InputEvent::Change) {
                let value = input.read(cx).value();
                let query = value.trim();
                if view.query != query {
                    view.query = query.to_owned();
                    view.reset_results();
                    if query.is_empty() {
                        view.load(Request::Browse(view.ranking, 0), cx);
                    } else if query.chars().count() >= 2 {
                        view.load(Request::Search(query.to_owned()), cx);
                    }
                    cx.notify();
                }
            }
        })
        .detach();
        Self {
            input,
            executor,
            query: String::new(),
            ranking: Ranking::default(),
            rows: Vec::new(),
            next_page: None,
            failed: None,
            pending: None,
            scroll: UniformListScrollHandle::new(),
            detail: None,
        }
    }

    fn reset_results(&mut self) {
        self.rows.clear();
        self.next_page = None;
        self.failed = None;
        self.pending = None;
        self.scroll
            .0
            .borrow()
            .base_handle
            .set_offset(Point::default());
    }

    fn load(&mut self, request: Request, cx: &mut Context<Self>) {
        self.failed = None;
        let executor = self.executor.clone();
        self.pending = Some(cx.spawn(async move |view, cx| {
            if matches!(request, Request::Search(_)) {
                smol::Timer::after(Duration::from_millis(300)).await;
            }
            let page = executor.spawn(request.clone().fetch()).await;
            let _ = view.update(cx, |view, cx| {
                match page {
                    Ok(Ok(page)) => {
                        view.next_page = match request {
                            Request::Browse(_, index) if page.has_more => Some(index + 1),
                            _ => None,
                        };
                        view.rows.extend(page.skills);
                    }
                    _ => view.failed = Some(request),
                }
                view.pending = None;
                cx.notify();
            });
        }));
        cx.notify();
    }

    fn prefetch_next_page(&self, window: &Window, cx: &mut Context<Self>) {
        let Some(page) = self.next_page else {
            return;
        };
        if self.pending.is_some() || self.failed.is_some() {
            return;
        }

        let ranking = self.ranking;
        // Start the request after layout and recheck in case another pass queued it.
        cx.defer_in(window, move |view, _, cx| {
            if view.ranking == ranking
                && view.query.is_empty()
                && view.detail.is_none()
                && view.next_page == Some(page)
                && view.pending.is_none()
                && view.failed.is_none()
            {
                view.load(Request::Browse(ranking, page), cx);
            }
        });
    }

    fn catalog_footer(&self, status: Option<&'static str>, cx: &Context<Self>) -> Div {
        h_flex()
            .gap_2()
            .when_some(status, |row, message| {
                row.child(control!(message, hint(message, cx)))
            })
            .when_some(self.failed.clone(), |row, request| {
                row.child(control!(
                    "Retry",
                    Button::new("retry-skills")
                        .small()
                        .label("Retry")
                        .on_click(cx.listener(move |view, _, _, cx| {
                            view.load(request.clone(), cx);
                        }))
                ))
            })
    }
}

impl Render for Skills {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if let Some(detail) = &self.detail {
            return detail.render(window, cx);
        }
        let browse = self.query.is_empty();
        let status = if self.pending.is_some() {
            Some(if browse {
                "Loading skills…"
            } else {
                "Searching…"
            })
        } else if self.failed.is_some() {
            Some("Couldn’t load skills from skills.sh.")
        } else if self.query.chars().count() == 1 {
            Some("Enter at least two characters to search.")
        } else if self.rows.is_empty() {
            Some("No skills found.")
        } else {
            None
        };

        let list = uniform_list(
            "skills-results",
            self.rows.len() + usize::from(status.is_some()),
            cx.processor(move |view, range: std::ops::Range<usize>, window, cx| {
                if !range.is_empty() && range.end.saturating_add(PREFETCH_ROWS) >= view.rows.len() {
                    view.prefetch_next_page(window, cx);
                }
                range
                    .map(|index| {
                        let row = match view.rows.get(index) {
                            Some(skill) => skill.row(index, cx),
                            None => view.catalog_footer(status, cx),
                        };
                        h_flex().w_full().h(rems(3.5)).justify_center().child(
                            v_flex()
                                .size_full()
                                .max_w(px(720.))
                                .px_4()
                                .justify_center()
                                .child(row),
                        )
                    })
                    .collect::<Vec<_>>()
            }),
        )
        .size_full()
        .pb_5()
        .with_sizing_behavior(ListSizingBehavior::Auto)
        .track_scroll(self.scroll.clone());

        v_flex()
            .flex_1()
            .min_h_0()
            .items_center()
            .child(
                v_flex()
                    .w_full()
                    .max_w(px(720.))
                    .px_4()
                    .pt_5()
                    .pb_3()
                    .gap_3()
                    .child(control!(
                        "Search skills",
                        Input::new(&self.input)
                            .prefix(Icon::new(IconName::Search))
                            .cleanable(true)
                    ))
                    .when(browse, |header| {
                        header.child(h_flex().gap_1().children(Ranking::TABS.map(
                            |(ranking, title)| {
                                control!(
                                    title,
                                    crate::ui::choice(
                                        ranking.path(),
                                        title,
                                        self.ranking == ranking
                                    )
                                    .on_click(cx.listener(
                                        move |view, _, _, cx| {
                                            if view.ranking != ranking {
                                                view.ranking = ranking;
                                                view.reset_results();
                                                view.load(Request::Browse(ranking, 0), cx);
                                            }
                                        }
                                    ))
                                )
                            },
                        )))
                    })
                    .when(!browse, |header| header.child(label("Search results"))),
            )
            .child(
                crate::ui::keyboard_scroll_viewport("skills-list", &self.scroll, window, cx)
                    .w_full()
                    .flex_1()
                    .min_h_0()
                    .child(list),
            )
    }
}

impl Desktop {
    pub(super) fn skills_page(&self, navigation_open: bool, cx: &Context<Self>) -> Div {
        v_flex()
            .flex_1()
            .min_h_0()
            .child(
                h_flex()
                    .h_10()
                    .flex_shrink_0()
                    .px_4()
                    .border_b_1()
                    .border_color(cx.theme().border)
                    .gap_2()
                    .child(self.navigation_toggle(navigation_open, cx))
                    .child(label("Skills")),
            )
            .children(self.skills.clone())
    }

    pub(super) fn open_skills(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.leave_settings(cx) {
            return;
        }
        self.dismiss_workspace_popovers();
        self.pause_remote_machine(cx);
        let skills = self.skills.get_or_insert_with(|| {
            cx.new(|cx| {
                let mut skills = Skills::new(self.executor.clone(), window, cx);
                skills.load(Request::Browse(skills.ranking, 0), cx);
                skills
            })
        });
        self.show_archive = false;
        self.show_skills = true;
        skills.read(cx).focus(window, cx);
        cx.notify();
    }
}

#[cfg(test)]
mod tests {
    use super::Skill;

    #[test]
    fn skill_urls_match_repository_and_domain_routes() {
        let mut skill = Skill {
            source: "Mintlify/Docs".into(),
            skill_id: "mintlify".into(),
            name: "Mintlify".into(),
            installs: 0,
        };
        assert_eq!(
            skill.url().unwrap().as_str(),
            "https://skills.sh/mintlify/docs/mintlify"
        );
        skill.source = "Mintlify.com".into();
        assert_eq!(
            skill.url().unwrap().as_str(),
            "https://skills.sh/site/mintlify.com/mintlify"
        );
    }
}
