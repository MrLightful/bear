# Verify desktop changes

## State compatibility

The Huggler revision that adds cross-project tools upgrades the local SQLite database to schema 51. Keep a pre-upgrade state backup if you need to roll back to a Bear build that only understands schema 50.

## macOS desktop checks

Use Xcode, Python 3.12 or later, and a macOS GUI session. Run the commands from the Bear checkout. Build the qualification binary once for the [desktop coding checks](desktop-coding.md#reproduce-the-desktop-check) and the history check.

```sh
cargo fmt --manifest-path Cargo.toml -- --check
cargo clippy --locked --manifest-path Cargo.toml --features qualification --all-targets -- -D warnings
cargo build --locked --manifest-path Cargo.toml --features qualification --target-dir target/desktop
python3 scripts/check-desktop-history.py target/desktop/debug/bear
```

The response image check uses a scripted Codex app-server and a local HTTP fixture. It verifies previews while streaming and after reopening history, fallback for missing and out-of-checkout files, and user-initiated web loading.

```sh
python3 scripts/check-desktop-images.py target/desktop/debug/bear
```

The Mermaid check verifies the open-fence source view, rendering after the fence closes, the source toggle and clipboard, malformed-diagram fallback, and saved history at a narrow width.

```sh
python3 scripts/check-desktop-mermaid.py target/desktop/debug/bear
```

To verify background completion notifications, install a qualification bundle with its own bundle identifier in your Applications folder. Launch it once with `HUGGLER_STATE_DIR` set to a temporary directory and allow notifications in macOS. Quit the bundle, keep another app in focus, and run the check against the installed executable. The check uses isolated conversation state and verifies delivery through Notification Center.

```sh
python3 scripts/check-desktop-settings.py "$HOME/Applications/Bear Qualification.app/Contents/MacOS/bear" --background-notifications
```

The merged-PR settlement check drives the desktop with a local GitHub fixture. It verifies selected and background conversations, the persisted General setting, closed PRs, and edits or branch switches during a status request. It tracks each app PID and verifies exit.

```sh
python3 scripts/check-desktop-pull-requests.py target/desktop/debug/bear --settlement-only
```

### Capture a desktop screenshot baseline

Keep the macOS session unlocked and grant Screen Recording access to the process
hosting the check. Run the suite with the qualification binary built above.

```sh
python3 scripts/check-desktop-screenshots.py target/desktop/debug/bear .context/desktop-baseline
```

The suite drives the real window with an isolated checkout, preferences, and a
recorded provider fixture. It captures the starter and conversation setup, every
Settings page, project, branch and model pickers, the conversation and attention
states, file tree and changes panel, document and diff views, terminal, MCP status,
and image and PDF attachments. It also saves standalone component crops. Use
`--appearance light` for a separate light-mode baseline.

After a change, rebuild the qualification binary and compare a new capture with
the baseline.

```sh
python3 scripts/check-desktop-screenshots.py target/desktop/debug/bear \
  .context/desktop-current --baseline .context/desktop-baseline
```

Use an empty output directory each time. The comparison reports added, removed
and changed images and exits with status 1 if any differ. Compare captures using
the same macOS version, display scale, time zone and appearance. The qualification
build fixes transcript timestamps and durations during capture and hides the
blinking input caret. The comparison uses exact decoded pixel values. Use
`--check-only` in place of the output directory to exercise the scene checkpoints
and validate component bounds without Screen Recording access.

To add a scene, put a named `shot` in the script after the actions that open it
and supply a visible control as the readiness check. Pass `component=` with an
observed control name to save just its bounds. Register a new control with
`control!` or use `observe_bounds` for custom-painted components. See [the screenshot suite](../scripts/check-desktop-screenshots.py).

### Refresh the README screenshot

Run the capture script with a qualification build and Screen Recording access.
It opens an isolated demo workspace and writes `docs/images/bear-desktop.png`.

```sh
python3 scripts/capture-readme-screenshot.py target/desktop/debug/bear
```

Pass `--output` to save a preview elsewhere or `--check-only` to verify the
conversation statuses, Changes panel, queued messages, and scroll position without
capturing an image.

### Run provider and installation checks

The peer and recorded permission checks build and install their own temporary qualification bundles. Set up the release prerequisites below before running them.

```sh
python3 scripts/check-desktop-peers.py
python3 scripts/check-permission.py recorded-codex
```

For live checks, use an authenticated native Codex CLI on PATH or at `HUGGLER_CODEX`. The restart check verifies continuation after quit and reopen. To verify an upgrade, pass `--previous-app` with a signed qualification bundle with the same bundle identifier and a lower build number. The script works on a temporary installation.

```sh
python3 scripts/check-desktop.py
python3 scripts/check-permission.py codex
```

## Package the desktop app

On macOS, install the Rust license documentation and notice generator, fetch the locked desktop dependencies, then run the production packaging check in a GUI session.

```sh
rustup component add rust-docs
cargo install --locked cargo-about --version 0.9.1 --features cli
cargo fetch --locked --manifest-path Cargo.toml
python3 scripts/check-desktop-release.py target/distribution
```

The checker creates the app ZIP, verifies the bundle signature and launches the extracted app with a fresh home and a system-only PATH. The 0.0.1 check ran on an Apple Silicon development Mac. Qualification on a separate clean Mac, the macOS deployment floor and Gatekeeper assessment of a notarized download remain open. [Production checker](../scripts/check-desktop-release.py) · [0.0.1 qualification](https://github.com/MrLightful/huggler/blob/ef2ffe78541842fe3b13d7468e8fd330b0e674d4/docs/stage-7.md)

Open a **CI** run or run **Release candidates** from the GitHub Actions tab. Download the artifact for your platform and architecture from the run summary. Each archive includes the executable and its license notices.

| Platform | Architectures | Archive contents |
| --- | --- | --- |
| macOS | Apple Silicon, Intel | Ad-hoc signed `Bear.app` in a ZIP |
| Linux | x64, Arm64 | `bear` in a tar.gz built on Ubuntu 24.04 |
| Windows | x64, Arm64 | `bear.exe` in a ZIP |

The Linux executable links against system libraries. On Ubuntu 24.04, install `libfreetype6`, `libxcb1`, `libxkbcommon0`, and `libxkbcommon-x11-0` if they are missing.

Desktop runtime qualification runs on macOS. Linux and Windows release jobs build the packages and run native provider setup unit tests. The Windows jobs also check startup in command mode and the pull-request command streams. The macOS packaging job uses `--package-only`. Run the command above in a macOS GUI session to also verify launch, database creation, and quit. [Release candidates workflow](../.github/workflows/release-candidates.yml)

CI runs formatting, Clippy, and desktop unit tests in the Apple Silicon packaging job. If GitHub cancels the job before assigning a hosted runner, select **Re-run failed jobs** in the run summary to retry without rebuilding successful packages.

## Publish a desktop release

Use [Conventional Commits](https://www.conventionalcommits.org/) on `main`. For squash merges, put the conventional prefix on the PR title. Use `feat:` for a feature, `fix:` for a fix, and `!` or a `BREAKING CHANGE:` footer for breaking changes.

Release Please defaults to `0.1.0` for the first GitHub release. It opens or updates a release PR with the release version in `Cargo.toml` and `Cargo.lock` and release notes in `CHANGELOG.md`. Merge the release PR to create a `vMAJOR.MINOR.PATCH` tag and a draft GitHub release. The **Release** workflow builds the six archives from that tag, keeps them as Actions artifacts, and publishes the draft with all six attached. [Release workflow](../.github/workflows/release.yml)

To use the built-in token, enable **Allow GitHub Actions to create and approve pull requests** in the repository's Actions settings. Approve the workflow run from the release PR when GitHub asks. To trigger PR checks automatically, set a repository Actions secret named `RELEASE_PLEASE_TOKEN` to a fine-grained token scoped to Bear with **Contents** and **Pull requests** read/write access. [GitHub token behavior](https://docs.github.com/en/actions/concepts/security/github_token)

If packaging or upload fails after the draft is created, rerun the failed jobs or dispatch **Release** on `main` with the draft's tag in the **tag** input. The retry rebuilds from the same tag when dispatched manually and replaces any previously uploaded archives on the draft.
