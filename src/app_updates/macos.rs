use super::{Asset, CURRENT_VERSION, RELEASES_URL};
use crate::APP_ID;
use anyhow::{Context as _, Result, ensure};
use rustix::fs::{CWD, FlockOperation, RenameFlags, flock, renameat_with};
use semver::Version;
use sha2::{Digest, Sha256};
use std::{
    fs::File,
    io::{BufWriter, Write},
    path::{Path, PathBuf},
    time::Duration,
};
use tokio::process::Command;

pub(super) fn installed_bundle() -> Option<PathBuf> {
    let executable = std::env::current_exe().ok()?.canonicalize().ok()?;
    let bundle = executable.ancestors().nth(3)?;
    (bundle
        .extension()
        .is_some_and(|extension| extension == "app")
        && executable == bundle.join("Contents/MacOS/bear"))
    .then(|| bundle.to_path_buf())
}

pub(super) async fn install(bundle: PathBuf, version: Version, asset: Asset) -> Result<()> {
    let parent = bundle
        .parent()
        .context("Could not locate the Bear app folder.")?;
    let staging =
        tempfile::tempdir_in(parent).context("Could not create an update folder beside Bear.")?;
    let archive = staging.path().join("update.zip");
    download(&archive, &version, asset).await?;

    let expanded = staging.path().join("expanded");
    run(Command::new("/usr/bin/ditto")
        .args(["-x", "-k"])
        .arg(&archive)
        .arg(&expanded))
    .await
    .context("Could not unpack the Bear update.")?;
    let replacement = expanded.join("Bear.app");
    ensure!(
        !replacement.symlink_metadata()?.is_symlink()
            && replacement.join("Contents/MacOS/bear").is_file()
            && bundle_property(&replacement, "CFBundleIdentifier").await? == APP_ID
            && bundle_property(&replacement, "CFBundleExecutable").await? == "bear"
            && bundle_property(&replacement, "CFBundleShortVersionString").await?
                == version.to_string(),
        "The downloaded app does not match this Bear release."
    );
    run(Command::new("/usr/bin/codesign")
        .args(["--verify", "--deep", "--strict"])
        .arg(&replacement))
    .await
    .context("The downloaded app failed the macOS code signature check.")?;

    // Serialize swaps from multiple Bear processes. An older process must not
    // overwrite a bundle that another process has already updated.
    let directory = File::open(parent)?;
    flock(&directory, FlockOperation::NonBlockingLockExclusive)
        .context("Another Bear update is in progress.")?;
    let mut current = Version::parse(CURRENT_VERSION)?;
    current.pre = semver::Prerelease::EMPTY;
    current.build = semver::BuildMetadata::EMPTY;
    ensure!(
        bundle_property(&bundle, "CFBundleIdentifier").await? == APP_ID
            && bundle_property(&bundle, "CFBundleShortVersionString").await? == current.to_string(),
        "Bear changed on disk or is installed in a development bundle."
    );
    renameat_with(CWD, &replacement, CWD, &bundle, RenameFlags::EXCHANGE)
        .context("Could not replace the Bear app. Copy Bear to a writable Applications folder and try again.")?;
    Ok(())
}

async fn download(path: &Path, version: &Version, asset: Asset) -> Result<()> {
    let url = format!("{RELEASES_URL}/download/v{version}/{}", asset.name);
    let client = reqwest::Client::builder()
        .user_agent(concat!("Bear/", env!("CARGO_PKG_VERSION")))
        .connect_timeout(Duration::from_secs(10))
        .timeout(Duration::from_secs(600))
        .https_only(true);
    #[cfg(feature = "qualification")]
    let (url, client) = if crate::qualification::scripted()
        && let Ok(fixture) = std::env::var("HUGGLER_UI_APP_UPDATE_DOWNLOAD")
    {
        (fixture, client.https_only(false))
    } else {
        (url, client)
    };
    let mut response = client
        .build()?
        .get(url)
        .send()
        .await
        .and_then(reqwest::Response::error_for_status)
        .context("Could not download the Bear update.")?;
    let mut file = BufWriter::new(File::create(path)?);
    let mut sha256 = Sha256::new();
    let mut size = 0;
    while let Some(chunk) = response
        .chunk()
        .await
        .context("The Bear update download was interrupted.")?
    {
        size += chunk.len() as u64;
        ensure!(
            size <= asset.size,
            "The Bear update download exceeded its published size."
        );
        sha256.update(&chunk);
        file.write_all(&chunk)?;
    }
    file.flush()?;
    let digest = format!("sha256:{:x}", sha256.finalize());
    ensure!(
        size == asset.size
            && asset
                .digest
                .is_some_and(|expected| expected.eq_ignore_ascii_case(&digest)),
        "The Bear update download failed its checksum check."
    );
    Ok(())
}

async fn bundle_property(bundle: &Path, key: &str) -> Result<String> {
    run(Command::new("/usr/bin/plutil")
        .args(["-extract", key, "raw", "-o", "-"])
        .arg(bundle.join("Contents/Info.plist")))
    .await
    .with_context(|| format!("Could not read {key} from the Bear app."))
}

async fn run(command: &mut Command) -> Result<String> {
    let output = command.output().await?;
    ensure!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr).trim()
    );
    Ok(String::from_utf8(output.stdout)?.trim().to_owned())
}
