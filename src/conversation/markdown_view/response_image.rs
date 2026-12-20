use super::{InlineImage, PreviewScroll, ResponseRenderContext, checkout_relative};
use crate::conversation::{
    attachments::bounded_image_preview,
    document_tabs::{Document, open_workspace_file},
    pull_requests,
    transcript::transcript_muted,
};
use anyhow::{Context as _, Result, ensure};
use base64::{Engine, engine::general_purpose::STANDARD};
use gpui::{prelude::*, *};
use gpui_component::{button::Button, tooltip::Tooltip, v_flex};
use percent_encoding::percent_decode_str;
use std::{
    io::Read,
    path::{Path, PathBuf},
    sync::{Arc, LazyLock},
    time::Duration,
};
use url::Url;

const IMAGE_LIMIT: usize = 8 * 1024 * 1024;

#[derive(Hash)]
enum Source {
    File { checkout: PathBuf, path: PathBuf },
    Embedded(String),
    Web(Url),
}

impl Source {
    fn parse(value: &str, checkout: Option<&Path>) -> Option<Self> {
        if value.is_empty() || value.starts_with("//") {
            return None;
        }
        if let Ok(mut url) = Url::parse(value) {
            url.set_fragment(None);
            return match url.scheme() {
                "data" if url.path().starts_with("image/") && value.len() <= IMAGE_LIMIT * 2 => {
                    Some(Self::Embedded(url.path().to_owned()))
                }
                "http" | "https" if url.username().is_empty() && url.password().is_none() => {
                    Some(Self::Web(url))
                }
                "file" if url.host_str().is_none() => Some(Self::File {
                    checkout: checkout?.to_owned(),
                    path: url.to_file_path().ok()?,
                }),
                _ => None,
            };
        }
        let path = value.split(['?', '#']).next()?;
        let path = percent_decode_str(path).decode_utf8().ok()?;
        Some(Self::File {
            checkout: checkout?.to_owned(),
            path: PathBuf::from(path.as_ref()),
        })
    }

    async fn load(self: Arc<Self>) -> Result<Arc<RenderImage>> {
        if let Self::Web(url) = self.as_ref() {
            let bytes = download(url).await?;
            return tokio::task::spawn_blocking(move || decode(&bytes)).await?;
        }
        tokio::task::spawn_blocking(move || decode(&self.read()?)).await?
    }

    fn read(&self) -> Result<Vec<u8>> {
        match self {
            Self::File { checkout, path } => {
                let file = open_workspace_file(checkout, checkout_relative(checkout, path)?)?;
                ensure!(file.metadata()?.is_file(), "Expected a regular image file");
                let mut bytes = Vec::new();
                file.take((IMAGE_LIMIT + 1) as u64)
                    .read_to_end(&mut bytes)?;
                Ok(bytes)
            }
            Self::Embedded(data) => {
                let (mime, encoded) = data.split_once(',').context("Invalid image data URL")?;
                let bytes = percent_decode_str(encoded).collect::<Vec<_>>();
                if mime.ends_with(";base64") {
                    Ok(STANDARD.decode(bytes)?)
                } else {
                    Ok(bytes)
                }
            }
            Self::Web(_) => unreachable!("web images are downloaded"),
        }
    }
}

pub(in crate::conversation) async fn load_github_avatar(value: String) -> Option<Arc<RenderImage>> {
    let url = Url::parse(&value).ok()?;
    if url.scheme() != "https"
        || url.host_str() != Some("avatars.githubusercontent.com")
        || !url.username().is_empty()
        || url.password().is_some()
        || url.port().is_some()
    {
        return None;
    }
    static AVATAR_CLIENT: LazyLock<reqwest::Result<reqwest::Client>> =
        LazyLock::new(|| image_client(reqwest::redirect::Policy::none()));
    let bytes = download_with_client(&url, AVATAR_CLIENT.as_ref().ok()?)
        .await
        .ok()?;
    // The tooltip displays a 16-point avatar. Keep enough pixels for HiDPI.
    tokio::task::spawn_blocking(move || bounded_image_preview(&bytes, false, (48, 48)))
        .await
        .ok()
        .flatten()
}

async fn download(url: &Url) -> Result<Vec<u8>> {
    static CLIENT: LazyLock<reqwest::Result<reqwest::Client>> =
        LazyLock::new(|| image_client(reqwest::redirect::Policy::default()));
    let client = CLIENT
        .as_ref()
        .map_err(|error| anyhow::anyhow!("Image HTTP client: {error}"))?;
    download_with_client(url, client).await
}

fn image_client(redirect: reqwest::redirect::Policy) -> reqwest::Result<reqwest::Client> {
    reqwest::Client::builder()
        .redirect(redirect)
        .timeout(Duration::from_secs(15))
        .build()
}

async fn download_with_client(url: &Url, client: &reqwest::Client) -> Result<Vec<u8>> {
    let mut response = client.get(url.clone()).send().await?.error_for_status()?;
    let mut bytes = Vec::new();
    while let Some(chunk) = response.chunk().await? {
        ensure!(
            bytes.len() + chunk.len() <= IMAGE_LIMIT,
            "Image exceeds size limit"
        );
        bytes.extend_from_slice(&chunk);
    }
    Ok(bytes)
}

fn decode(bytes: &[u8]) -> Result<Arc<RenderImage>> {
    ensure!(bytes.len() <= IMAGE_LIMIT, "Image exceeds size limit");
    bounded_image_preview(bytes, false, (1400, 1120)).context("Unsupported or invalid image")
}

enum Preview {
    Pending,
    Loading,
    Ready(Arc<RenderImage>),
    Unavailable,
}

fn load(
    source: Arc<Source>,
    executor: &tokio::runtime::Handle,
    scroll: PreviewScroll,
    cx: &mut Context<Preview>,
) {
    let task = executor.spawn(source.load());
    cx.spawn(async move |state, cx| {
        let image = task.await.ok().and_then(Result::ok);
        let _ = state.update(cx, |preview, cx| {
            scroll.content_changed();
            *preview = image.map_or(Preview::Unavailable, Preview::Ready);
            cx.notify();
        });
    })
    .detach();
}

pub(super) fn render(
    id: &str,
    InlineImage {
        destination,
        alt,
        link,
    }: InlineImage<'_>,
    images: &ResponseRenderContext<'_>,
    window: &mut Window,
    cx: &mut App,
) -> Div {
    let label = if alt.trim().is_empty() { "Image" } else { alt };
    let Some(source) = Source::parse(destination, images.checkout).map(Arc::new) else {
        return status(label, "Image unavailable", cx);
    };
    // Keep the user's web load when streaming becomes a saved reply. Local
    // previews get a fresh read, since the file may have changed during the run.
    let scope = match source.as_ref() {
        Source::Web(_) => images.run.0.as_str(),
        _ => id,
    };
    let key = SharedString::from(format!("response-image-{scope}-{}", gpui::hash(&source)));
    let preview = window.use_keyed_state(key, cx, |_, cx| {
        cx.on_release(|preview, cx| {
            if let Preview::Ready(image) = preview {
                cx.drop_image(image.clone(), None);
            }
        })
        .detach();
        if matches!(source.as_ref(), Source::Web(_)) {
            Preview::Pending
        } else {
            load(
                source.clone(),
                images.executor,
                images.preview_scroll.clone(),
                cx,
            );
            Preview::Loading
        }
    });
    match preview.read(cx) {
        Preview::Pending => {
            let Source::Web(url) = source.as_ref() else {
                unreachable!("only web images need a click to load")
            };
            let host = url.host_str().unwrap_or_default();
            let caption = format!("{label} · {host}");
            let executor = images.executor.clone();
            let scroll = images.preview_scroll.clone();
            v_flex()
                .items_start()
                .gap_1()
                .child(div().text_color(transcript_muted(cx)).child(caption))
                .child(control!(
                    format!("load-response-image/{label}"),
                    Button::new(SharedString::from(id.to_owned()))
                        .outline()
                        .label("Load image")
                        .on_click(move |_, _, cx| {
                            preview.update(cx, |preview, cx| {
                                *preview = Preview::Loading;
                                load(source.clone(), &executor, scroll.clone(), cx);
                                cx.notify();
                            });
                        })
                ))
        }
        Preview::Loading => status(label, "Loading image…", cx),
        Preview::Ready(image) => {
            let size = image.size(0);
            let ratio = size.width.0 as f32 / size.height.0 as f32;
            // The child's vertical padding uses the frame's resolved width,
            // so it reserves exactly the height that the image will paint.
            let frame = div()
                .relative()
                .w(px(640_f32.min(ratio * 480.)))
                .max_w_full()
                .child(div().pt(relative(ratio.recip())))
                .child(img(image.clone()).absolute().top_0().left_0().size_full());
            #[cfg(all(feature = "qualification", target_os = "macos"))]
            let frame = crate::qualification::observe(
                SharedString::from(format!("response-image/{label}")),
                frame,
            );
            let frame = frame.id(SharedString::from(id.to_owned()));
            v_flex()
                .w_full()
                .gap_1()
                .child(image_action(frame, link, &source, images))
                .when(!alt.trim().is_empty(), |image| {
                    image.child(
                        div()
                            .text_color(transcript_muted(cx))
                            .child(label.to_owned()),
                    )
                })
        }
        Preview::Unavailable => status(label, "Image unavailable", cx),
    }
}

fn image_action(
    frame: Stateful<Div>,
    link: Option<&str>,
    source: &Source,
    images: &ResponseRenderContext<'_>,
) -> Stateful<Div> {
    if let Some(url) = link.map(str::to_owned) {
        return frame
            .cursor_pointer()
            .on_click(move |_, _, cx| pull_requests::open_link(&url, cx));
    }
    let (Source::File { checkout, path }, Some(desktop)) = (source, images.desktop.clone()) else {
        return frame;
    };
    let (checkout, path) = (checkout.clone(), path.clone());
    frame
        .cursor_pointer()
        .tooltip(|window, cx| Tooltip::new("Open file preview").build(window, cx))
        .on_click(move |_, window, cx| {
            let Ok(relative) = checkout_relative(&checkout, &path) else {
                return;
            };
            let _ = desktop.update(cx, |desktop, cx| {
                if desktop
                    .current
                    .as_ref()
                    .is_some_and(|thread| desktop.workspaces[&thread.id].root == checkout)
                {
                    desktop.open_sidebar_document(
                        Document::File(relative.into()),
                        true,
                        window,
                        cx,
                    );
                }
            });
        })
}

fn status(label: &str, status: &str, cx: &App) -> Div {
    control!(
        format!("response-image-status/{label}/{status}"),
        div()
            .text_color(transcript_muted(cx))
            .child(if label == "Image" {
                status.to_owned()
            } else {
                format!("{label} · {status}")
            })
    )
}

#[cfg(test)]
mod tests {
    use super::Source;

    #[test]
    fn remote_responses_only_use_self_contained_or_web_images() {
        for path in ["chart.png", "/tmp/chart.png", "file:///tmp/chart.png"] {
            assert!(Source::parse(path, None).is_none());
        }
        assert!(matches!(
            Source::parse("https://example.com/chart.png", None),
            Some(Source::Web(_))
        ));
        assert!(matches!(
            Source::parse("data:image/png;base64,AA==", None),
            Some(Source::Embedded(_))
        ));
    }
}
