# Changelog

## Unreleased

### Bug Fixes

* Hide conversations from the sidebar as soon as you archive them, and restore them if archiving fails. ([#104](https://github.com/MrLightful/bear/pull/104))

### Documentation

* Document how contributors should title pull requests and squash commits so Release Please can generate release notes. ([#105](https://github.com/MrLightful/bear/pull/105))

## [0.5.0](https://github.com/MrLightful/bear/compare/v0.4.0...v0.5.0) (2026-12-20)


### Features

* **background:** prioritize active tasks in the panel ([#123](https://github.com/MrLightful/bear/issues/123)) ([edc7956](https://github.com/MrLightful/bear/commit/edc7956ff710cd53e8173aa82a026f18efdf4655))
* **composer:** show context usage before MCP ([#126](https://github.com/MrLightful/bear/issues/126)) ([e2bc5e9](https://github.com/MrLightful/bear/commit/e2bc5e9beae434d2c7866cd7b010d4fa16d3eaed))


### Bug Fixes

* **conversation:** close workspace terminals on archive ([#124](https://github.com/MrLightful/bear/issues/124)) ([1e391cb](https://github.com/MrLightful/bear/commit/1e391cb91821ffb8d346f3dca78552535d354376))
* **conversation:** preserve scroll position while streaming ([#128](https://github.com/MrLightful/bear/issues/128)) ([4ae6fc9](https://github.com/MrLightful/bear/commit/4ae6fc92d9fcc621729720122bb4f9c2166ef8e0))
* **mcp:** make cross-project repositories discoverable ([#127](https://github.com/MrLightful/bear/issues/127)) ([f6113ee](https://github.com/MrLightful/bear/commit/f6113ee1a7fdab3f8db4c883ca943ec98136a6f1))
* **updates:** install macOS updates in place ([#121](https://github.com/MrLightful/bear/issues/121)) ([bcf148f](https://github.com/MrLightful/bear/commit/bcf148fe580c84942e3f1b11a31d30c44de58897))

## [0.4.0](https://github.com/MrLightful/bear/compare/v0.3.0...v0.4.0) (2026-12-15)


### Features

* **background:** keep apps running after agent replies ([#120](https://github.com/MrLightful/bear/issues/120)) ([671c184](https://github.com/MrLightful/bear/commit/671c184f9e33877e2e33e52a22d72700183d5819))


### Bug Fixes

* **ci:** consolidate Apple Silicon jobs ([#117](https://github.com/MrLightful/bear/issues/117)) ([9cdeafe](https://github.com/MrLightful/bear/commit/9cdeafed9a2d8cd70d78ff8f55fbd25c1f7d4c96))
* **conversation:** normalize embedded image previews ([#116](https://github.com/MrLightful/bear/issues/116)) ([94596d4](https://github.com/MrLightful/bear/commit/94596d443e2c2fca30deabbacf2141ffb79c98a8))
* **conversation:** unstash when sending a message ([#118](https://github.com/MrLightful/bear/issues/118)) ([8ab327e](https://github.com/MrLightful/bear/commit/8ab327e34c0bde09b446ec8f957fac04d2c8ab14))
* **sidebar:** left-align the Bear wordmark ([#114](https://github.com/MrLightful/bear/issues/114)) ([d568506](https://github.com/MrLightful/bear/commit/d568506910af2a9548fac997c62c41f1633cddc7))

## [0.3.0](https://github.com/MrLightful/bear/compare/v0.2.1...v0.3.0) (2026-12-13)


### Features

* add Bear app icon ([#112](https://github.com/MrLightful/bear/issues/112)) ([e341a8f](https://github.com/MrLightful/bear/commit/e341a8f5d580ad0148ee5492867ab93e9f5c4dff))
* add Bear app update checks ([#113](https://github.com/MrLightful/bear/issues/113)) ([fdc8af4](https://github.com/MrLightful/bear/commit/fdc8af469d492befe1ceda36dff8734c65d9ca17))
* **sidebar:** share the bear icon and BEAR wordmark with the README ([#109](https://github.com/MrLightful/bear/issues/109)) ([07f2b12](https://github.com/MrLightful/bear/commit/07f2b1284fc4db1684cb09f0889f638c0ef74b2d))


### Bug Fixes

* **conversation:** keep file and skill mentions as inline pills ([#110](https://github.com/MrLightful/bear/issues/110)) ([85ea7a9](https://github.com/MrLightful/bear/commit/85ea7a906809e256eb1cb3ac4dc69c853894c371))
* **notifications:** deliver macOS banners for background completions ([#107](https://github.com/MrLightful/bear/issues/107)) ([6a04f9b](https://github.com/MrLightful/bear/commit/6a04f9b3d00a985c7da83ff81fbb324874bc5cf9))
* **worktrees:** fetch the remote base before checkout ([#111](https://github.com/MrLightful/bear/issues/111)) ([686a67b](https://github.com/MrLightful/bear/commit/686a67bc33c56502bf74c7286ed3b7a3fbde9b20))

## [0.2.1](https://github.com/MrLightful/bear/compare/v0.2.0...v0.2.1) (2026-12-11)


### Bug Fixes

* **release:** ship macOS and Windows installers ([#102](https://github.com/MrLightful/bear/issues/102)) ([7ace0d5](https://github.com/MrLightful/bear/commit/7ace0d5e3af10386c6372d39e733980dadca0350))

## [0.2.0](https://github.com/MrLightful/bear/compare/v0.1.0...v0.2.0) (2026-12-10)

### Features

* Install Codex and Claude Agent from Bear’s provider settings on Windows and Linux (x64 and Arm64). ([#98](https://github.com/MrLightful/bear/pull/98))
* Show distinct icons in Overview for open, merged, closed, and draft pull requests. ([#95](https://github.com/MrLightful/bear/pull/95))

### Performance Improvements

* Render only visible and nearby rows in long conversation sidebars, and free image and PDF preview memory when switching conversations. Previews reload when you return. ([#96](https://github.com/MrLightful/bear/pull/96))

### Bug Fixes

* Launch Bear from Windows Explorer without opening a console window. ([#97](https://github.com/MrLightful/bear/pull/97))
* Restore the release packaging workflow by fixing its YAML. ([#99](https://github.com/MrLightful/bear/pull/99))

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
