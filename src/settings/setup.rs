use anyhow::{Context as _, Result, ensure};
use async_process::Command;
use futures_lite::future::race;
use gpui::BackgroundExecutor;
use huggler::{Provider, ProviderInstance};
use semver::Version;
use std::{
    fs::{self, File},
    io,
    path::{Path, PathBuf},
    time::Duration,
};

pub(super) const CODEX_GUIDE: &str = "https://github.com/openai/codex#installation";
pub(super) const CODEX_AUTH_GUIDE: &str = "https://developers.openai.com/codex/auth";
pub(super) const CLAUDE_GUIDE: &str =
    "https://github.com/agentclientprotocol/claude-agent-acp#standalone-executables";
pub(super) const CLAUDE_AUTH_GUIDE: &str = "https://code.claude.com/docs/en/agent-sdk/quickstart";

pub fn executable_exists(path: &Path) -> bool {
    resolve_executable(path).is_some()
}

fn resolve_executable(path: &Path) -> Option<PathBuf> {
    if path.is_absolute() {
        executable_at(path.to_owned())
    } else {
        on_path(path)
    }
}

pub(super) fn on_path(name: &Path) -> Option<PathBuf> {
    std::env::var_os("PATH")
        .iter()
        .flat_map(std::env::split_paths)
        .map(|dir| dir.join(name))
        .find_map(executable_at)
}

fn executable_at(path: PathBuf) -> Option<PathBuf> {
    #[cfg(windows)]
    if path.extension().is_none() {
        // npm installs an extensionless shell script alongside its Windows shim.
        return ["exe", "com", "cmd", "bat"]
            .into_iter()
            .map(|extension| path.with_extension(extension))
            .find(|candidate| is_executable(candidate));
    }
    is_executable(&path).then_some(path)
}

fn is_executable(path: &Path) -> bool {
    #[cfg(unix)]
    use std::os::unix::fs::PermissionsExt as _;

    fs::metadata(path).is_ok_and(|metadata| {
        metadata.is_file() && {
            #[cfg(unix)]
            {
                metadata.permissions().mode() & 0o111 != 0
            }
            #[cfg(not(unix))]
            {
                true
            }
        }
    })
}

#[cfg(windows)]
fn desktop_path(name: &Path) -> Option<PathBuf> {
    dirs::home_dir()
        .map(|home| home.join(".local/bin"))
        .into_iter()
        .chain(dirs::data_local_dir().map(|dir| dir.join("Microsoft/WinGet/Links")))
        .chain(dirs::data_dir().map(|dir| dir.join("npm")))
        .find_map(|dir| executable_at(dir.join(name)))
}

#[cfg(not(windows))]
fn desktop_path(name: &Path) -> Option<PathBuf> {
    // Scripted checks supply their own HOME and PATH with recorded fixtures.
    let system_bins: &[&str] = if scripted_qualification() {
        &[]
    } else {
        &["/opt/homebrew/bin", "/usr/local/bin"]
    };
    dirs::home_dir()
        .into_iter()
        .map(|home| home.join(".local/bin"))
        .chain(system_bins.iter().map(PathBuf::from))
        .find_map(|dir| executable_at(dir.join(name)))
}

#[cfg(unix)]
pub(crate) fn desktop_executable(name: &Path) -> Option<PathBuf> {
    on_path(name).or_else(|| desktop_path(name))
}

#[cfg(not(windows))]
fn scripted_qualification() -> bool {
    #[cfg(all(feature = "qualification", target_os = "macos"))]
    return crate::qualification::scripted();
    #[cfg(not(all(feature = "qualification", target_os = "macos")))]
    false
}

pub fn default_executable(state: &Path, provider: Provider, name: &Path) -> PathBuf {
    let managed = Release::for_provider(provider);
    if let Some(release) = managed
        && release.complete(&release.directory(state))
    {
        return release.executable(state);
    }
    #[cfg(windows)]
    if let Some(path) = resolve_executable(name) {
        return path;
    }
    #[cfg(not(windows))]
    if executable_exists(name) {
        return name.to_owned();
    }
    desktop_path(name)
        .or_else(|| {
            let directory = match provider {
                Provider::Grok => ".grok/bin",
                Provider::OpenCode => ".opencode/bin",
                _ => return None,
            };
            executable_at(dirs::home_dir()?.join(directory).join(name))
        })
        .or_else(|| managed.map(|release| release.executable(state)))
        .unwrap_or_else(|| name.to_owned())
}

#[derive(Clone, Copy)]
pub(super) struct Release {
    version: &'static str,
    url: &'static str,
    sha256: &'static str,
    size: u64,
    directory: &'static str,
    program: &'static str,
    required_paths: &'static [&'static str],
}

impl Release {
    pub(super) fn for_provider(provider: Provider) -> Option<Self> {
        let (version, url, sha256, size) = match (
            provider,
            std::env::consts::OS,
            std::env::consts::ARCH,
        ) {
            (Provider::Codex, "macos", "aarch64") => (
                "0.170.0",
                "https://github.com/openai/codex/releases/download/rust-v0.170.0/codex-package-aarch64-apple-darwin.tar.gz",
                "975524bf13aedd1b122d8d0e00c09ee67091b8f688c0b374943dbb3cf22c7893",
                173593904,
            ),
            (Provider::Codex, "macos", "x86_64") => (
                "0.170.0",
                "https://github.com/openai/codex/releases/download/rust-v0.170.0/codex-package-x86_64-apple-darwin.tar.gz",
                "2e971524460a570b913dbdc9b49e5e9c14556e44e7f62f00b95b4a8f1e2cdf25",
                188621592,
            ),
            (Provider::Codex, "windows", "aarch64") => (
                "0.170.0",
                "https://github.com/openai/codex/releases/download/rust-v0.170.0/codex-package-aarch64-pc-windows-msvc.tar.gz",
                "11a5c2cc39c1405317d3f7d117b727845bec166a9f8d0636c265e9bfdd5aa354",
                194503978,
            ),
            (Provider::Codex, "windows", "x86_64") => (
                "0.170.0",
                "https://github.com/openai/codex/releases/download/rust-v0.170.0/codex-package-x86_64-pc-windows-msvc.tar.gz",
                "6ff4b22c63645ffd83aed9b722cbb0b9e5b79dc6e8916f50e362b3015fb327a9",
                210098091,
            ),
            (Provider::Codex, "linux", "aarch64") => (
                "0.170.0",
                "https://github.com/openai/codex/releases/download/rust-v0.170.0/codex-package-aarch64-unknown-linux-musl.tar.gz",
                "3f7e1ae38c4fe27322e082b855e8eec936d08fa538d62b71c07e2a53f34e8847",
                195884517,
            ),
            (Provider::Codex, "linux", "x86_64") => (
                "0.170.0",
                "https://github.com/openai/codex/releases/download/rust-v0.170.0/codex-package-x86_64-unknown-linux-musl.tar.gz",
                "a77ff87be7ba809d715728270a78f5ce3527dc07529416d1ef8929b90b8475eb",
                193641516,
            ),
            (Provider::ClaudeAgent, "macos", "aarch64") => (
                "0.109.0",
                "https://github.com/agentclientprotocol/claude-agent-acp/releases/download/v0.109.0/claude-agent-acp-darwin-arm64.zip",
                "603fdb593f00335a996986f9ed9f8a84928dad4b20e08b25862782fd770b2a28",
                198976966,
            ),
            (Provider::ClaudeAgent, "macos", "x86_64") => (
                "0.109.0",
                "https://github.com/agentclientprotocol/claude-agent-acp/releases/download/v0.109.0/claude-agent-acp-darwin-x64.zip",
                "c8d7f0c4f11c951656c1c87add9faffd8036cd8cbcd9658057e3a6774535e4f2",
                209935200,
            ),
            (Provider::ClaudeAgent, "windows", "aarch64") => (
                "0.109.0",
                "https://github.com/agentclientprotocol/claude-agent-acp/releases/download/v0.109.0/claude-agent-acp-windows-arm64.zip",
                "a48776ae4a586f35de016191ad9c4bfe67858f48f703b1fd33ebc606c68ce4c7",
                221644415,
            ),
            (Provider::ClaudeAgent, "windows", "x86_64") => (
                "0.109.0",
                "https://github.com/agentclientprotocol/claude-agent-acp/releases/download/v0.109.0/claude-agent-acp-windows-x64.zip",
                "1e756ae33179821d52077d9c7c43e42b849f97a1074a50189f149aa15720519a",
                233036143,
            ),
            (Provider::ClaudeAgent, "linux", "aarch64") => (
                "0.109.0",
                "https://github.com/agentclientprotocol/claude-agent-acp/releases/download/v0.109.0/claude-agent-acp-linux-arm64.tar.gz",
                "0f0d9b0360b60937a93f4b9e1547f833584f75bcd4208740735fef19445e2edd",
                221777386,
            ),
            (Provider::ClaudeAgent, "linux", "x86_64") => (
                "0.109.0",
                "https://github.com/agentclientprotocol/claude-agent-acp/releases/download/v0.109.0/claude-agent-acp-linux-x64.tar.gz",
                "fb4b81b5aa630a917b6b0ad602dccf21a71ea88e3f59d7737da0acf7e11578ca",
                222488425,
            ),
            _ => return None,
        };
        let (directory, program, required_paths): (_, _, &[_]) = match provider {
            Provider::Codex if cfg!(windows) => (
                "codex",
                "bin/codex.exe",
                &[
                    "bin/codex-code-mode-host.exe",
                    "bin/codex-exec-server.exe",
                    "codex-path/rg.exe",
                    "codex-resources/codex-command-runner.exe",
                    "codex-resources/codex-windows-sandbox-setup.exe",
                    "codex-package.json",
                ],
            ),
            Provider::Codex if cfg!(target_os = "linux") => (
                "codex",
                "bin/codex",
                &[
                    "bin/codex-code-mode-host",
                    "bin/codex-exec-server",
                    "codex-path/rg",
                    "codex-resources/bwrap",
                    "codex-package.json",
                ],
            ),
            Provider::Codex => ("codex", "bin/codex", &["bin/codex-code-mode-host"]),
            Provider::ClaudeAgent if cfg!(windows) => {
                ("claude-agent", "claude-agent-acp.exe", &["claude.exe"])
            }
            Provider::ClaudeAgent => ("claude-agent", "claude-agent-acp", &["claude"]),
            _ => unreachable!(),
        };
        Some(Self {
            version,
            url,
            sha256,
            size,
            directory,
            program,
            required_paths,
        })
    }

    fn directory(self, state: &Path) -> PathBuf {
        state.join("providers").join(self.directory)
    }

    fn executable(self, state: &Path) -> PathBuf {
        self.directory(state).join(self.program)
    }

    pub(super) fn for_instance(state: &Path, instance: &ProviderInstance) -> Option<Self> {
        Self::for_provider(instance.driver)
            .filter(|release| release.executable(state) == instance.executable)
    }

    fn complete(self, directory: &Path) -> bool {
        is_executable(&directory.join(self.program))
            && self.required_paths.iter().all(|path| {
                let file = directory.join(path);
                if *path == "codex-package.json" {
                    file.is_file()
                } else {
                    is_executable(&file)
                }
            })
    }

    pub(super) fn update_version(self, current: &Version) -> Option<&'static str> {
        let available = Version::parse(self.version).expect("managed release version");
        available
            .cmp_precedence(current)
            .is_gt()
            .then_some(self.version)
    }

    pub(super) fn install(self, state: &Path, update: bool) -> Result<()> {
        let providers = state.join("providers");
        fs::create_dir_all(&providers).context("Could not open the provider folder.")?;
        let stage = tempfile::tempdir_in(&providers).context("Could not prepare the download.")?;
        let archive = stage.path().join("release");
        let download = installer_command("curl")?
            .args([
                "-q",
                "--fail",
                "--silent",
                "--location",
                "--proto",
                "=https",
                "--proto-redir",
                "=https",
                "--connect-timeout",
                "15",
                "--max-time",
                "300",
                "--max-filesize",
            ])
            .arg(self.size.to_string())
            .arg("--output")
            .arg(&archive)
            .arg(self.url)
            .status()
            .context("Could not start the download.")?;
        ensure!(
            download.success(),
            "Download failed. Check your connection and try again."
        );
        self.install_archive(&archive, stage.path(), &providers, update)
    }

    fn install_archive(
        self,
        archive: &Path,
        stage: &Path,
        providers: &Path,
        update: bool,
    ) -> Result<()> {
        use sha2::{Digest, Sha256};

        let mut file = File::open(archive).context("Could not read the download.")?;
        let mut hash = Sha256::new();
        let length = io::copy(&mut file, &mut hash).context("Could not verify the download.")?;
        ensure!(
            length == self.size && format!("{:x}", hash.finalize()) == self.sha256,
            "The download did not match the published release. Try again."
        );

        let unpacked = stage.join("runtime");
        fs::create_dir(&unpacked).context("Could not prepare the provider folder.")?;
        // The digest pins the entire vendor archive. Keep its companion binaries and resources together.
        let status = installer_command("tar")?
            .arg("-xf")
            .arg(archive)
            .arg("-C")
            .arg(&unpacked)
            .output()
            .context("Could not unpack the download.")?;
        ensure!(
            status.status.success(),
            "Could not unpack the download. Check available disk space."
        );
        ensure!(
            self.complete(&unpacked),
            "The download is missing required files."
        );
        let destination = providers.join(self.directory);
        self.publish(&unpacked, &destination, update)
    }

    fn publish(self, unpacked: &Path, destination: &Path, update: bool) -> Result<()> {
        // Separate Bear processes can install into the same data directory.
        #[cfg(windows)]
        let _publication_lock = {
            let file = File::options()
                .read(true)
                .write(true)
                .create(true)
                .truncate(false)
                .open(destination.with_extension("lock"))
                .context("Could not open the provider installation lock.")?;
            file.lock()
                .context("Could not lock the provider installation.")?;
            file
        };
        if update {
            return swap_release(unpacked, destination)
                .context("Could not replace the provider files.");
        }
        let Err(error) = fs::rename(unpacked, destination) else {
            return Ok(());
        };
        if self.complete(destination) {
            // Another window may already have published a complete release.
            return Ok(());
        }
        if fs::symlink_metadata(destination).is_ok_and(|metadata| metadata.is_dir()) {
            return swap_release(unpacked, destination)
                .context("Could not repair the provider files.");
        }
        Err(error).context("Could not save the provider files.")
    }
}

fn installer_command(name: &str) -> Result<std::process::Command> {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt as _;
        use windows_sys::Win32::System::Threading::CREATE_NO_WINDOW;

        let root =
            std::env::var_os("SystemRoot").context("Could not find the Windows directory.")?;
        let executable = PathBuf::from(root)
            .join("System32")
            .join(name)
            .with_extension("exe");
        let mut command = std::process::Command::new(executable);
        command.creation_flags(CREATE_NO_WINDOW);
        Ok(command)
    }
    #[cfg(not(windows))]
    Ok(std::process::Command::new(Path::new("/usr/bin").join(name)))
}

pub(super) fn executable_available(state: &Path, instance: &ProviderInstance) -> bool {
    match Release::for_instance(state, instance) {
        Some(release) => release.complete(&release.directory(state)),
        None => executable_exists(&instance.executable),
    }
}

#[cfg(target_os = "macos")]
fn swap_release(staged: &Path, installed: &Path) -> io::Result<()> {
    use std::ffi::CString;
    let staged = CString::new(staged.as_os_str().as_encoded_bytes())?;
    let installed = CString::new(installed.as_os_str().as_encoded_bytes())?;
    // Both directories were staged on the same filesystem. Swap the complete packages atomically.
    if unsafe { libc::renamex_np(staged.as_ptr(), installed.as_ptr(), libc::RENAME_SWAP) } == 0 {
        Ok(())
    } else {
        Err(io::Error::last_os_error())
    }
}

#[cfg(windows)]
fn swap_release(staged: &Path, installed: &Path) -> io::Result<()> {
    let parent = installed
        .parent()
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "missing provider directory"))?;
    let backup = tempfile::tempdir_in(parent)?;
    let previous = backup.path().join("previous");
    fs::rename(installed, &previous)?;
    if let Err(error) = fs::rename(staged, installed) {
        if let Err(restore_error) = fs::rename(&previous, installed) {
            let backup_path = backup.keep();
            return Err(io::Error::other(format!(
                "{error}. Could not restore the previous provider files from {}: {restore_error}",
                backup_path.join("previous").display()
            )));
        }
        return Err(error);
    }
    Ok(())
}

#[cfg(target_os = "linux")]
fn swap_release(staged: &Path, installed: &Path) -> io::Result<()> {
    use rustix::fs::{CWD, RenameFlags, renameat_with};

    renameat_with(CWD, staged, CWD, installed, RenameFlags::EXCHANGE).map_err(Into::into)
}

#[cfg(not(any(target_os = "macos", target_os = "linux", windows)))]
fn swap_release(_: &Path, _: &Path) -> io::Result<()> {
    Err(io::ErrorKind::Unsupported.into())
}

fn probe_command(executable: &Path) -> Command {
    #[cfg(windows)]
    let resolved = resolve_executable(executable);
    #[cfg(windows)]
    let executable = resolved.as_deref().unwrap_or(executable);
    #[allow(unused_mut)]
    let mut command = Command::new(executable);
    #[cfg(windows)]
    {
        use async_process::windows::CommandExt as _;
        use windows_sys::Win32::System::Threading::CREATE_NO_WINDOW;

        command.creation_flags(CREATE_NO_WINDOW);
    }
    command
}

pub(super) async fn version(
    instance: &ProviderInstance,
    executor: &BackgroundExecutor,
) -> Option<Version> {
    let mut command = probe_command(&instance.executable);
    command.arg("--version").envs(instance.environment());
    let output = race(
        async { command.kill_on_drop(true).output().await.ok() },
        async {
            executor.timer(Duration::from_secs(2)).await;
            None
        },
    )
    .await?;
    if !output.status.success() {
        return None;
    }
    String::from_utf8_lossy(&output.stdout)
        .split_whitespace()
        .filter(|word| word.len() <= 64)
        .find_map(|word| Version::parse(word.trim_start_matches('v')).ok())
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Account {
    SignedIn,
    SignedOut,
    Unknown,
}

fn codex_command(instance: &ProviderInstance) -> Command {
    let mut command = probe_command(&instance.executable);
    command.args(&instance.args).envs(instance.environment());
    if let Some(home) = &instance.home {
        command.env("CODEX_HOME", home);
    }
    command
}

fn claude_command(instance: &ProviderInstance) -> Option<Command> {
    let cli = if let Some(path) = instance
        .environment()
        .get("CLAUDE_CODE_EXECUTABLE")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("CLAUDE_CODE_EXECUTABLE").map(PathBuf::from))
    {
        path
    } else {
        resolve_executable(&instance.executable)
            .and_then(|path| fs::canonicalize(path).ok())
            .and_then(|path| executable_at(path.with_file_name("claude")))
            .or_else(|| on_path(Path::new("claude")))
            .or_else(|| desktop_path(Path::new("claude")))?
    };
    let mut command = probe_command(&cli);
    command.envs(instance.environment());
    if let Some(home) = &instance.home {
        command.env("CLAUDE_CONFIG_DIR", home);
    }
    Some(command)
}

pub(super) async fn account(instance: &ProviderInstance, executor: &BackgroundExecutor) -> Account {
    let mut command = match instance.driver {
        Provider::Codex => {
            let mut command = codex_command(instance);
            command.args(["login", "status"]);
            command
        }
        Provider::ClaudeAgent => {
            let Some(mut command) = claude_command(instance) else {
                return Account::Unknown;
            };
            command.args(["auth", "status", "--json"]);
            command
        }
        _ => return Account::Unknown,
    };
    let output = race(
        async { command.kill_on_drop(true).output().await.ok() },
        async {
            executor.timer(Duration::from_secs(8)).await;
            None
        },
    )
    .await;
    let Some(output) = output else {
        return Account::Unknown;
    };
    if instance.driver == Provider::ClaudeAgent {
        return match serde_json::from_slice::<serde_json::Value>(&output.stdout)
            .ok()
            .and_then(|status| status["loggedIn"].as_bool())
        {
            Some(true) => Account::SignedIn,
            Some(false) => Account::SignedOut,
            None => Account::Unknown,
        };
    }
    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    if output.status.success() {
        if stdout
            .lines()
            .chain(stderr.lines())
            .map(str::trim)
            .any(|line| {
                line.starts_with("Logged in using ") || line.starts_with("API key configured")
            })
        {
            Account::SignedIn
        } else {
            Account::Unknown
        }
    } else if stdout
        .lines()
        .chain(stderr.lines())
        .any(|line| line.trim() == "Not logged in")
    {
        Account::SignedOut
    } else {
        Account::Unknown
    }
}

pub(super) fn codex_login_command(instance: &ProviderInstance) -> String {
    fn quote(value: &str) -> String {
        #[cfg(windows)]
        return format!("'{}'", value.replace('\'', "''"));
        #[cfg(not(windows))]
        format!("'{}'", value.replace('\'', "'\"'\"'"))
    }

    fn assignment(key: &str, value: &str) -> String {
        #[cfg(windows)]
        return format!("$env:{key} = {};", quote(value));
        #[cfg(not(windows))]
        format!("{key}={}", quote(value))
    }

    let mut command = Vec::new();
    if let Some(home) = instance
        .home
        .clone()
        .or_else(|| instance.environment().get("CODEX_HOME").map(PathBuf::from))
        .or_else(|| std::env::var_os("CODEX_HOME").map(PathBuf::from))
    {
        command.push(assignment("CODEX_HOME", &home.to_string_lossy()));
    } else if let Some(home) = instance.environment().get("HOME") {
        command.push(assignment("HOME", home));
    }
    #[cfg(windows)]
    command.push("&".into());
    command.push(quote(&instance.executable.to_string_lossy()));
    command.extend(instance.args.iter().map(|arg| quote(arg)));
    command.push("login".into());
    command.join(" ")
}

#[cfg(all(test, windows))]
#[test]
fn managed_windows_codex_requires_the_full_runtime() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let release = Release::for_provider(Provider::Codex).unwrap();
    let directory = release.directory(temp.path());
    let instance = ProviderInstance::new("codex", Provider::Codex, release.executable(temp.path()));
    assert!(instance.executable.ends_with("bin/codex.exe"));
    for path in std::iter::once(release.program).chain(release.required_paths.iter().copied()) {
        let file = directory.join(path);
        fs::create_dir_all(file.parent().unwrap())?;
        assert!(!executable_available(temp.path(), &instance));
        fs::write(file, "fixture")?;
    }
    assert!(executable_available(temp.path(), &instance));
    Ok(())
}

#[cfg(all(test, windows))]
#[test]
fn codex_login_command_uses_powershell_syntax() {
    let mut instance = ProviderInstance::new(
        "codex",
        Provider::Codex,
        r"C:\Bear Data\providers\codex\bin\codex.exe",
    );
    instance.home = Some(r"C:\Alex's config".into());
    assert_eq!(
        codex_login_command(&instance),
        r"$env:CODEX_HOME = 'C:\Alex''s config'; & 'C:\Bear Data\providers\codex\bin\codex.exe' login"
    );
}

#[cfg(all(test, windows))]
#[test]
fn resolves_windows_provider_executable_suffixes() -> Result<()> {
    let directory = tempfile::tempdir()?;
    let adapter = directory.path().join("claude-agent-acp");
    let shim = adapter.with_extension("cmd");
    let native = adapter.with_extension("exe");
    fs::write(&adapter, "#!/bin/sh")?;
    assert_eq!(resolve_executable(&adapter), None);
    fs::write(&shim, [])?;
    assert_eq!(resolve_executable(&adapter), Some(shim.clone()));
    fs::write(&native, [])?;
    assert_eq!(resolve_executable(&adapter), Some(native));
    assert_eq!(resolve_executable(&shim), Some(shim));
    Ok(())
}

#[cfg(all(test, windows))]
#[test]
fn publishes_and_repairs_managed_windows_claude() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let release = Release::for_provider(Provider::ClaudeAgent).unwrap();
    let installed = release.directory(temp.path());
    fs::create_dir_all(&installed)?;
    let instance = ProviderInstance::new(
        "claudeAgent",
        Provider::ClaudeAgent,
        release.executable(temp.path()),
    );
    assert_eq!(
        instance.executable.file_name().unwrap(),
        "claude-agent-acp.exe"
    );
    assert!(!executable_available(temp.path(), &instance));

    let staged = temp.path().join("staged");
    fs::create_dir(&staged)?;
    fs::write(staged.join("claude-agent-acp.exe"), "adapter")?;
    assert!(!release.complete(&staged));
    fs::write(staged.join("claude.exe"), "companion")?;
    release.publish(&staged, &installed, false)?;

    assert!(executable_available(temp.path(), &instance));
    assert_eq!(
        fs::read_to_string(installed.join("claude.exe"))?,
        "companion"
    );
    Ok(())
}

#[cfg(all(test, any(target_os = "macos", target_os = "linux")))]
mod tests {
    use super::*;
    use std::{collections::BTreeMap, os::unix::fs::PermissionsExt as _};

    #[test]
    fn installation_repairs_an_incomplete_managed_package() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let release = Release::for_provider(Provider::Codex).unwrap();
        let installed = release.directory(temp.path());
        let staged = temp.path().join("staged");
        for (directory, executable, content) in [
            (&installed, release.program, "incomplete executable"),
            (&staged, release.program, "new executable"),
        ]
        .into_iter()
        .chain(
            release
                .required_paths
                .iter()
                .map(|path| (&staged, *path, "new companion")),
        ) {
            let path = directory.join(executable);
            fs::create_dir_all(path.parent().unwrap())?;
            fs::write(&path, content)?;
            fs::set_permissions(&path, fs::Permissions::from_mode(0o755))?;
        }
        let instance =
            ProviderInstance::new("codex", Provider::Codex, release.executable(temp.path()));
        assert!(!executable_available(temp.path(), &instance));

        release.publish(&staged, &installed, false)?;

        assert!(executable_available(temp.path(), &instance));
        assert_eq!(
            fs::read_to_string(installed.join(release.program))?,
            "new executable"
        );
        assert_eq!(
            fs::read_to_string(staged.join(release.program))?,
            "incomplete executable"
        );
        Ok(())
    }

    #[test]
    fn codex_login_uses_the_same_config_directory_without_copying_credentials() -> Result<()> {
        let mut instance = ProviderInstance::new("codex", Provider::Codex, "/apps/Codex CLI");
        instance.set_environment(BTreeMap::from([
            ("CODEX_HOME".into(), "/config/alex's codex".into()),
            ("OPENAI_API_KEY".into(), "fixture credential".into()),
        ]))?;
        assert_eq!(
            codex_login_command(&instance),
            "CODEX_HOME='/config/alex'\"'\"'s codex' '/apps/Codex CLI' login"
        );
        instance.home = Some("/explicit config".into());
        assert_eq!(
            codex_login_command(&instance),
            "CODEX_HOME='/explicit config' '/apps/Codex CLI' login"
        );
        Ok(())
    }

    #[test]
    fn provider_update_swaps_complete_directories() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let installed = temp.path().join("installed");
        let staged = temp.path().join("staged");
        fs::create_dir(&installed)?;
        fs::create_dir(&staged)?;
        fs::write(installed.join("provider"), "old executable")?;
        fs::write(staged.join("provider"), "new executable")?;
        fs::write(staged.join("companion"), "new companion")?;

        swap_release(&staged, &installed)?;

        assert_eq!(
            fs::read_to_string(installed.join("provider"))?,
            "new executable"
        );
        assert_eq!(
            fs::read_to_string(installed.join("companion"))?,
            "new companion"
        );
        assert_eq!(
            fs::read_to_string(staged.join("provider"))?,
            "old executable"
        );
        Ok(())
    }
}
