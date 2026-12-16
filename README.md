<h1 align="center">
  <img src="assets/icons/bear-wordmark.svg" width="154" height="44" alt="BEAR">
</h1>

Bear is an opinionated coding agent orchestration app. It doesn't innovate. It brings my favorite features from other tools together in one simple app. **Bare** minimum that I need.

Largely inspired by [Conductor](https://www.conductor.build/). Also by [T3 Code](https://t3.codes/), [Claude](https://claude.ai/), and more.

![Bear in dark mode showing Ready, Working, and Needs attention conversations, a scrolled webhook conversation with two queued messages, the Changes panel, side chat, and terminal test results](docs/images/bear-desktop.png)

## Features

- **Provider support.** Use different coding agents from the same app.
- **Follow-ups.** Pick a suggested next step below the agent's reply to send it as your next message.
- **Backlog.** Save a task as a draft and send it when you're ready to start.
- **Skills Explorer.** Browse and search for skills to use with your coding agent.
- **Composer shortcuts.** Type `@` to include a file, `/` to choose a skill, or `#` to reference a GitHub pull request.
- **`/btw` and `/side`.** Ask a quick question in a side chat that can pick up where the main conversation left off.
- **Background processes.** Ask the agent to keep a local app or dev server running after it replies. Open **Background** to see recent output and stop it. Commands launched through Bear are shared across conversations in the same checkout and stop when Bear quits.
- **Tool Call Traces.** Open a tool call to see what the agent sent and what came back.
- **No accounts.** Use Bear without signing up. Bear has no analytics or tracking.

## Supported providers

[Codex](https://openai.com/codex/), [Claude Code](https://claude.com/product/claude-code), [Cursor](https://cursor.com/), [Grok Build](https://docs.grok.com/build/overview), [fx](https://fx.sh/docs/getting-started/installation), [Kiro](https://kiro.dev/), [OpenCode](https://opencode.ai/), [Antigravity](https://antigravity.google/), [Pi](https://docs.pi.dev/latest/quickstart), [Muse Code](https://dev.meta.ai/docs/muse-code).

## Getting started

Download Bear from [GitHub Releases](https://github.com/MrLightful/bear/releases).

Bear checks for a newer stable release at startup. On macOS, **Update** beside the Bear logo installs it in place when Bear is running from an app bundle in a writable folder. Quit and reopen Bear after the update finishes. You can also check and install from **Settings → General → Check for Updates**. For manual installs, open **View Release** from General and quit Bear before replacing it.

- **macOS:** When a release includes a DMG, open the one for Apple Silicon (arm64) or Intel (x86_64) and drag Bear to Applications. The ZIP contains the same app.
- **Windows:** When a release includes a setup executable, use the one for x64 or ARM64. The ZIP is the portable alternative.
- **Linux:** Extract the archive for your architecture and run `bear`.

The current release pipeline does not use Apple Developer ID notarization or Windows Authenticode signing. Your operating system may warn about the download.

### Run from source

On macOS, you'll need Git, Xcode, Rust/Cargo 1.94.1 or later, and a signed-in Codex CLI. Run this from the repository root.

```sh
cargo run --locked --manifest-path Cargo.toml --target-dir target/desktop
```

## Documentation

- [Desktop workflow and provider setup](docs/desktop-coding.md)
- [Verification and packaging](docs/verification.md)
- [Product overview](PRODUCT.md)
- [Design guidelines](DESIGN.md)
- [Huggler, the orchestration engine behind Bear](https://github.com/MrLightful/huggler).

## License

[MIT](LICENSE)
