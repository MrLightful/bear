# Changelog

## Unreleased

### Features

* Install Codex and Claude Agent from Bear’s provider settings on Windows and Linux (x64 and Arm64). ([#98](https://github.com/MrLightful/bear/pull/98))
* Show distinct icons in Overview for open, merged, closed, and draft pull requests. ([#95](https://github.com/MrLightful/bear/pull/95))

### Performance

* Render only visible and nearby rows in long conversation sidebars, and free image and PDF preview memory when switching conversations. Previews reload when you return. ([#96](https://github.com/MrLightful/bear/pull/96))

### Bug Fixes

* Launch Bear from Windows Explorer without opening a console window. ([#97](https://github.com/MrLightful/bear/pull/97))
* Restore the release packaging workflow by fixing its YAML. ([#99](https://github.com/MrLightful/bear/pull/99))

## [0.2.0](https://github.com/MrLightful/bear/compare/v0.1.0...v0.2.0) (2026-12-10)


### Features

* install Codex and Claude Agent on Windows and Linux ([10de62c](https://github.com/MrLightful/bear/commit/10de62cbf4226d696e9012fc964aac9f17d504d1))
* show pull request status icons in Overview ([19e1495](https://github.com/MrLightful/bear/commit/19e1495f2891fe51e6f58c9939f620bc68dcd581))


### Bug Fixes

* launch Bear on Windows without a console window ([524ac1c](https://github.com/MrLightful/bear/commit/524ac1cc1c949884e9d6e406bd45226f1f770b0c))
* restore release candidate packaging by fixing workflow YAML ([cb86d58](https://github.com/MrLightful/bear/commit/cb86d587eadb4ec2efa21b00bd6ff17da5d65aaf))


### Performance Improvements

* render only visible conversation sidebar rows and free unused previews ([ed4bd15](https://github.com/MrLightful/bear/commit/ed4bd157d1e228a7a1967d2ddd218657ea78c508))

## 0.1.0 (2026-12-05)


### Features

* add a Skills directory to Bear ([5b49114](https://github.com/MrLightful/bear/commit/5b49114b043ad24349bc851fe04846195df57c95))
* add Bear agent instructions and actionable follow-ups ([576e22c](https://github.com/MrLightful/bear/commit/576e22c690cb405d185a8b21e5e8f2b5be45e199))
* add conversation title generation setting ([0ad935a](https://github.com/MrLightful/bear/commit/0ad935af095b10aab3905bbb3dfd66214fefda32))
* adopt Huggler title generation and bounded conversation reads ([cfd747d](https://github.com/MrLightful/bear/commit/cfd747d8bf13e251637cb1184886c3e0a918a40a))
* allow directory mentions in chat ([003e6c0](https://github.com/MrLightful/bear/commit/003e6c0bc23c035ae12e654d659c0a15ede0fce9))
* allow directory mentions in chat ([b523a8d](https://github.com/MrLightful/bear/commit/b523a8d7954998004b88730bed60a0e55b14a2bc))
* archive conversations and reclaim worktrees ([2548368](https://github.com/MrLightful/bear/commit/2548368bb433c91ee59ecdd2e3db6806170a3e7f))
* archive conversations and reclaim worktrees ([7cb2e0a](https://github.com/MrLightful/bear/commit/7cb2e0ad721a4c18b5b6c493821707aa64c9985b))
* automate versioned Bear releases and executable publishing ([a8fd8f8](https://github.com/MrLightful/bear/commit/a8fd8f8aa8599e4f2380d272c52ea036c63f471e))
* automate versioned Bear releases and executable publishing ([cb23cac](https://github.com/MrLightful/bear/commit/cb23cacaf66d9a02768303c28d672cf821538887))
* expand keyboard shortcuts for primary desktop actions ([2fce948](https://github.com/MrLightful/bear/commit/2fce9485ebca47aa48ce9f06fc7d050a7ce85821))
* suggest follow-up prompts in completed replies ([158aec8](https://github.com/MrLightful/bear/commit/158aec8f0f5a9e211c5d664e9ce4ddd2ac357d10))
* suggest follow-up prompts in completed replies ([921c0ef](https://github.com/MrLightful/bear/commit/921c0ef41f700511e7c9e97b93a0088b6f6acd20))
* support multiple repositories in saved projects ([c35d63a](https://github.com/MrLightful/bear/commit/c35d63a0268368de3e8c8963bb57da0f7a1035bb))
* support multiple side chats per conversation ([03f5c71](https://github.com/MrLightful/bear/commit/03f5c71793de5ec3408b057ad7d46fcbecc39bb2))


### Bug Fixes

* guide agents to share screenshots inline from the checkout ([#70](https://github.com/MrLightful/bear/issues/70)) ([0a7ee63](https://github.com/MrLightful/bear/commit/0a7ee6314bef8385fc54606152a0c0bb8888326b))
* include pinned Huggler source in package notices ([ce6060b](https://github.com/MrLightful/bear/commit/ce6060b221a4c504559197a1530397fb71ddc04a))
* include source notices for pinned Huggler ([62d6be3](https://github.com/MrLightful/bear/commit/62d6be3bb3c46a5b7170a2d4385cc5a50fb85f87))
* make long backlog drafts scrollable ([9a7e521](https://github.com/MrLightful/bear/commit/9a7e521fc914563e759ea9c4c8b49d15226920cf))
* make long backlog drafts scrollable ([5b3293d](https://github.com/MrLightful/bear/commit/5b3293ddb94ad54d1a9ba785613746fb6d6e58e1))
* open multi-repository projects in one conversation ([ead49e8](https://github.com/MrLightful/bear/commit/ead49e81382eabd7df36832c41e72b9bcdbf83b9))
* restore Rust formatting for desktop CI ([e52713d](https://github.com/MrLightful/bear/commit/e52713d590d20d7accb18d44a08685b39b99a2ef))
* use icon-only hover feedback for tab actions ([4e5981c](https://github.com/MrLightful/bear/commit/4e5981cc8ffefe00f8213c64928d4a12bca84556))
* use icon-only hover feedback for tab actions ([6dd78a2](https://github.com/MrLightful/bear/commit/6dd78a241b046cb2bfad22a98115b68bb88b3a1b))
* wrap text in Markdown table cells ([f2b777d](https://github.com/MrLightful/bear/commit/f2b777d017a9778be6841f317b652ec4777a50fa))
