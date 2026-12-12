# Pull request titles

- Use Conventional Commit titles for PRs into `main`, such as `feat(sidebar): add filters` or `fix: restore selection`. Use a lowercase type and include a scope if helpful.
- Release Please reads commits on `main`. Use the PR title as the squash commit subject. For other merge methods, use Conventional Commits on each commit that lands on `main`.
- Mark breaking changes with `!` before the colon or a `BREAKING CHANGE:` footer in the final commit.
- Keep the title Release Please generates for its release PRs. See [release instructions](docs/verification.md#publish-a-desktop-release).
