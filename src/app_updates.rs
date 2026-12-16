use anyhow::{Context as _, Result, ensure};
use gpui::Context;
use semver::Version;
use serde::Deserialize;
use std::{path::PathBuf, time::Duration};

#[cfg(target_os = "macos")]
mod macos;

const CURRENT_VERSION: &str = env!("CARGO_PKG_VERSION");
pub(crate) const RELEASES_URL: &str = "https://github.com/MrLightful/bear/releases";
const LATEST_RELEASE_API: &str = "https://api.github.com/repos/MrLightful/bear/releases/latest";
#[cfg(all(feature = "qualification", target_os = "macos"))]
const QUALIFICATION_RELEASE: &str = "HUGGLER_UI_APP_RELEASE";

#[derive(Deserialize)]
struct Release {
    tag_name: String,
    draft: bool,
    prerelease: bool,
    #[serde(default)]
    assets: Vec<Asset>,
}

#[derive(Clone, Deserialize)]
struct Asset {
    name: String,
    size: u64,
    digest: Option<String>,
}

pub(crate) struct Update {
    pub version: Version,
    pub release_url: String,
    asset: Option<Asset>,
}

#[derive(Default)]
pub(crate) enum InstallStatus {
    #[default]
    Idle,
    Installing,
    Installed,
    Failed(String),
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum CheckStatus {
    Idle,
    Checking,
    Checked,
    Failed,
}

pub(crate) struct UpdateChecker {
    executor: tokio::runtime::Handle,
    pub(crate) status: CheckStatus,
    pub(crate) available: Option<Update>,
    pub(crate) install_status: InstallStatus,
    bundle: Option<PathBuf>,
}

impl UpdateChecker {
    pub(crate) fn new(executor: tokio::runtime::Handle) -> Self {
        Self {
            executor,
            status: CheckStatus::Idle,
            available: None,
            install_status: InstallStatus::Idle,
            bundle: installed_bundle(),
        }
    }

    pub(crate) fn check(&mut self, cx: &mut Context<Self>) {
        if self.status == CheckStatus::Checking || self.install_locked() {
            return;
        }
        self.status = CheckStatus::Checking;
        cx.notify();

        let request = self.executor.spawn(fetch_latest_update());
        cx.spawn(async move |checker, cx| {
            let result = request
                .await
                .context("Run Bear update check")
                .and_then(|result| result);
            let _ = checker.update(cx, |checker, cx| {
                checker.finish_check(result);
                cx.notify();
            });
        })
        .detach();
    }

    fn finish_check(&mut self, result: Result<Option<Update>>) {
        self.status = match result {
            Ok(available) => {
                if self.available.as_ref().map(|update| &update.version)
                    != available.as_ref().map(|update| &update.version)
                {
                    self.install_status = InstallStatus::Idle;
                }
                self.available = available;
                CheckStatus::Checked
            }
            Err(error) => {
                eprintln!("Could not check for Bear updates: {error:#}");
                CheckStatus::Failed
            }
        };
    }

    pub(crate) fn can_install(&self) -> bool {
        self.bundle.is_some()
            && self
                .available
                .as_ref()
                .is_some_and(|update| update.asset.is_some())
    }

    pub(crate) fn install_locked(&self) -> bool {
        matches!(
            self.install_status,
            InstallStatus::Installing | InstallStatus::Installed
        )
    }

    pub(crate) fn install(&mut self, cx: &mut Context<Self>) {
        if self.status == CheckStatus::Checking || self.install_locked() {
            return;
        }
        let (Some(bundle), Some(update)) = (self.bundle.clone(), &self.available) else {
            return;
        };
        let Some(asset) = update.asset.clone() else {
            return;
        };
        let version = update.version.clone();
        self.install_status = InstallStatus::Installing;
        cx.notify();

        let request = self.executor.spawn(install_update(bundle, version, asset));
        cx.spawn(async move |checker, cx| {
            let result = request
                .await
                .context("Run Bear update installer")
                .and_then(|result| result);
            let _ = checker.update(cx, |checker, cx| {
                checker.install_status = match result {
                    Ok(()) => InstallStatus::Installed,
                    Err(error) => {
                        eprintln!("Could not install Bear update: {error:#}");
                        InstallStatus::Failed(error.to_string())
                    }
                };
                cx.notify();
            });
        })
        .detach();
    }
}

fn installed_bundle() -> Option<PathBuf> {
    #[cfg(target_os = "macos")]
    {
        macos::installed_bundle()
    }
    #[cfg(not(target_os = "macos"))]
    None
}

async fn install_update(bundle: PathBuf, version: Version, asset: Asset) -> Result<()> {
    #[cfg(target_os = "macos")]
    {
        macos::install(bundle, version, asset).await
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = (bundle, version, asset);
        anyhow::bail!("In-app installation requires a macOS Bear app bundle");
    }
}

pub(crate) fn should_check_on_startup() -> bool {
    #[cfg(all(feature = "qualification", target_os = "macos"))]
    if crate::qualification::scripted() {
        return std::env::var_os(QUALIFICATION_RELEASE).is_some();
    }
    true
}

async fn fetch_latest_update() -> Result<Option<Update>> {
    #[cfg(all(feature = "qualification", target_os = "macos"))]
    if crate::qualification::scripted()
        && let Ok(release) = std::env::var(QUALIFICATION_RELEASE)
    {
        return newer_release(CURRENT_VERSION, serde_json::from_str(&release)?);
    }

    let client = reqwest::Client::builder()
        .user_agent(concat!("Bear/", env!("CARGO_PKG_VERSION")))
        .timeout(Duration::from_secs(10))
        .build()?;
    let response = client
        .get(LATEST_RELEASE_API)
        .header(reqwest::header::ACCEPT, "application/vnd.github+json")
        .send()
        .await?
        .error_for_status()?;
    let release = serde_json::from_slice(&response.bytes().await?)?;
    newer_release(CURRENT_VERSION, release)
}

pub(crate) fn open_release(url: &str, cx: &mut gpui::App) {
    #[cfg(all(feature = "qualification", target_os = "macos"))]
    if crate::qualification::record_open_url(url, cx) {
        return;
    }
    cx.open_url(url);
}

fn newer_release(current: &str, release: Release) -> Result<Option<Update>> {
    ensure!(
        !release.draft && !release.prerelease,
        "Expected a stable Bear release"
    );
    let tag = &release.tag_name;
    let version = Version::parse(
        tag.strip_prefix('v')
            .context("Expected a Bear version tag")?,
    )?;
    ensure!(version.pre.is_empty(), "Expected a stable Bear version");

    let current = Version::parse(current)?;
    let asset = macos_asset_name(&version, std::env::consts::ARCH).and_then(|name| {
        release.assets.into_iter().find(|asset| {
            asset.name == name
                && asset.size > 0
                && asset.digest.as_deref().is_some_and(|digest| {
                    digest.strip_prefix("sha256:").is_some_and(|sha256| {
                        sha256.len() == 64 && sha256.bytes().all(|byte| byte.is_ascii_hexdigit())
                    })
                })
        })
    });
    Ok(version.cmp_precedence(&current).is_gt().then(|| Update {
        version,
        release_url: format!("{RELEASES_URL}/tag/{tag}"),
        asset,
    }))
}

fn macos_asset_name(version: &Version, arch: &str) -> Option<String> {
    let arch = match arch {
        "aarch64" => "arm64",
        "x86_64" => "x86_64",
        _ => return None,
    };
    Some(format!("bear-{version}-macos-{arch}.zip"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn release(tag: &str) -> Release {
        Release {
            tag_name: tag.into(),
            draft: false,
            prerelease: false,
            assets: Vec::new(),
        }
    }

    #[test]
    fn offers_only_newer_versions_by_semver_precedence() {
        let update = newer_release("0.2.9", release("v0.2.10")).unwrap().unwrap();
        assert_eq!(update.version.to_string(), "0.2.10");
        assert_eq!(
            update.release_url,
            "https://github.com/MrLightful/bear/releases/tag/v0.2.10"
        );
        for current in ["0.2.10", "0.3.0", "0.2.10+local"] {
            assert!(
                newer_release(current, release("v0.2.10"))
                    .unwrap()
                    .is_none()
            );
        }
        assert!(
            newer_release("0.2.10-rc.1", release("v0.2.10"))
                .unwrap()
                .is_some()
        );
    }

    #[test]
    fn rejects_invalid_tags_and_unpublished_releases() {
        assert!(newer_release("0.2.9", release("v0.2.10-rc.1")).is_err());
        assert!(newer_release("0.2.9", release("v1/../../other")).is_err());
        let mut draft = release("v0.2.10");
        draft.draft = true;
        assert!(newer_release("0.2.9", draft).is_err());
        let mut prerelease = release("v0.2.10");
        prerelease.prerelease = true;
        assert!(newer_release("0.2.9", prerelease).is_err());
    }

    #[test]
    fn retains_confirmed_update_until_a_successful_check_replaces_it() {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .build()
            .unwrap();
        let mut checker = UpdateChecker::new(runtime.handle().clone());
        checker.finish_check(newer_release("0.2.9", release("v0.2.10")));
        checker.finish_check(Err(anyhow::anyhow!("Network unavailable")));
        assert!(checker.status == CheckStatus::Failed);
        assert_eq!(
            checker.available.as_ref().unwrap().version,
            Version::new(0, 2, 10)
        );

        checker.finish_check(Ok(None));
        assert!(checker.status == CheckStatus::Checked);
        assert!(checker.available.is_none());
    }
}
