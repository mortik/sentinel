# Changelog

## [1.1.0](https://github.com/sentinel-hud/sentinel/compare/v1.0.0...v1.1.0) (2026-12-11)


### Features

* an epic shows finished against open issues, checklist tasks and todos ([7acdc02](https://github.com/sentinel-hud/sentinel/commit/7acdc0210ec4b022d2158d5d312797cd1ebfdcca))
* backend creates issues and reports a pull request's size ([b9fa2f3](https://github.com/sentinel-hud/sentinel/commit/b9fa2f306a0eccc44eb10d428fbd51972b3ca5d6))
* backend for epics, the current topic and todos that belong to an epic ([7f88889](https://github.com/sentinel-hud/sentinel/commit/7f8888944d9dd2dece26a45a05a7e873c082ede8))
* ranked next steps and a focus epic card on the dashboard ([938283c](https://github.com/sentinel-hud/sentinel/commit/938283c633e068bbe7fc272e45b5d2660836a497))
* the current epic is a section at the top of the dashboard ([49f26a1](https://github.com/sentinel-hud/sentinel/commit/49f26a1f52124e526eec26f0d20cb66e1aefed30))
* the current epic shows GitHub's own progress ([4d69a47](https://github.com/sentinel-hud/sentinel/commit/4d69a47bc76e0972305ef1b3164f2fc40bcdf46d))
* Today shows events from several calendars ([07f70bc](https://github.com/sentinel-hud/sentinel/commit/07f70bc70d3cab8f908302d41115545843a210b6))
* todos are added in one place, with a choice of topic or epic ([83030cb](https://github.com/sentinel-hud/sentinel/commit/83030cb74234a2f8a70bab39b5b2d3b8fda1948c))
* todos can be given a topic and filtered by it ([a5efc4d](https://github.com/sentinel-hud/sentinel/commit/a5efc4d96cf88a9fc095ae8a3c2a2db4e3db0c0e))
* track the epic you are working on, with a page of what is open and done ([92ec54a](https://github.com/sentinel-hud/sentinel/commit/92ec54a9a5d547f8ed7f6af065564bda6ee5d5fa))


### Bug Fixes

* a merge stops counting as "main red" once main has passed since ([7b5717a](https://github.com/sentinel-hud/sentinel/commit/7b5717a78f2ddd34a68e0af1613b975792822115))
* an epic's checklist leaves out merged PRs of its sub-issues ([5198937](https://github.com/sentinel-hud/sentinel/commit/5198937530533d54cfb51156354a9535874ce1a0))
* Join finds call links in more calendar fields, and only on real call hosts ([824fe18](https://github.com/sentinel-hud/sentinel/commit/824fe18bb1d8c200f21be9825ee0ab39d9c5a0ef))
* no extra space under the focus card's todos ([80ab97b](https://github.com/sentinel-hud/sentinel/commit/80ab97bac33accc3169662596c663cc3204a2c32))
* run worktree setup inside the terminal session ([3c41ad9](https://github.com/sentinel-hud/sentinel/commit/3c41ad90a229425cf633dc3be795c768c9ef0253))
* show Starting… on the button that was clicked ([55f47a6](https://github.com/sentinel-hud/sentinel/commit/55f47a6837e61924b0e36d12337ab2772f8326d3))
* the focus epic's todos show once on the dashboard, without a + Topic button ([9986e04](https://github.com/sentinel-hud/sentinel/commit/9986e0445628ef9c1ce4066bedfa23cf92912f83))

## [1.0.0](https://github.com/sentinel-hud/sentinel/compare/v0.2.0...v1.0.0) (2026-12-10)


### ⚠ BREAKING CHANGES

* stop notifying whenever one of your PRs' checks finish green

### Features

* a sector can use the built-in header scene while a global picture is set ([4de37af](https://github.com/sentinel-hud/sentinel/commit/4de37affcb2b4295d4d8b4e9cb8036301da01318))
* animated first load and a scan line on refreshing cards ([35973b4](https://github.com/sentinel-hud/sentinel/commit/35973b4a264a9717bf1c9586d3f31562ea839e8c))
* bell on a PR notifies once its checks finish green ([d16a78d](https://github.com/sentinel-hud/sentinel/commit/d16a78d4814f67d2506ba396e2d379d127991105))
* check the sector's Claude login before a run ([ac298ec](https://github.com/sentinel-hud/sentinel/commit/ac298ec1f5acf4b230e1a996c57becfe2d41044f))
* choose local checkout and worktree folders with a folder picker ([070bf90](https://github.com/sentinel-hud/sentinel/commit/070bf9083c5d8290dba6b5918b5276d328ad7a4a))
* choose the header image with a file picker ([fe8afdc](https://github.com/sentinel-hud/sentinel/commit/fe8afdc990fa9752e4f59a4b2e75c83a4963de42))
* Claude runs and dependency bumps on the sector dashboard ([5beff62](https://github.com/sentinel-hud/sentinel/commit/5beff62f7e63d1f4ca20c00ff802abc8b6e1c930))
* Claude runs from inbox items get the whole discussion as context ([f867699](https://github.com/sentinel-hud/sentinel/commit/f8676992d308fd6653cac74a6280057d38a8030f))
* dashboard cards get their own colour and icon, plus a Daylight theme ([ce85b8c](https://github.com/sentinel-hud/sentinel/commit/ce85b8c149b8f85a578d0416f7f53c539a081e08))
* dashboard cards open full screen and can be resized ([9186f6a](https://github.com/sentinel-hud/sentinel/commit/9186f6aadcbc3de9d363813e478d02a8d05e0635))
* dashboard header can show your own picture ([6bcd105](https://github.com/sentinel-hud/sentinel/commit/6bcd105135a8eeb22798cd741fda9950e758a0d9))
* dashboard rows show a repo badge and keep their actions visible ([1f88bf8](https://github.com/sentinel-hud/sentinel/commit/1f88bf8bca33a34ac5dba3a2d4dc7098bc2e272b))
* each sector can have its own header image ([04757f8](https://github.com/sentinel-hud/sentinel/commit/04757f858e43ed82a23ad0972c983518492f427b))
* feeds track the source's status and mark resolved items done ([8f32b6c](https://github.com/sentinel-hud/sentinel/commit/8f32b6cbf480058f1cc8f3c2ac33b57be471fb65))
* find an issue's Claude session in a checkout's worktrees, even when started elsewhere ([2c66b9c](https://github.com/sentinel-hud/sentinel/commit/2c66b9c1107b6e973da1fbce1219e5884d2064b5))
* inbox cards on the sector dashboard ([4c30e59](https://github.com/sentinel-hud/sentinel/commit/4c30e593ab48f2ac4dcc078603c348871411a06b))
* inline buttons on Telegram messages ([0c6f005](https://github.com/sentinel-hud/sentinel/commit/0c6f0053fce878594070aa94dbe64fcd6eba3a64))
* list PRs to re-review after new commits or replies ([93c9c01](https://github.com/sentinel-hud/sentinel/commit/93c9c013fc569809a010ec9e54f0c2e24dffc173))
* local repos card shows unpushed work and cleans up gone branches ([6a7712b](https://github.com/sentinel-hud/sentinel/commit/6a7712b6163ed2beac4e7cda007d75c68b6d07a6))
* mark your PRs that are ready to merge or have a conflict ([c74302e](https://github.com/sentinel-hud/sentinel/commit/c74302efe9548b6322dd193ac9c4d198599760fc))
* milestones and epics cards on the sector dashboard ([86cc397](https://github.com/sentinel-hud/sentinel/commit/86cc3972e3fa164707684eaa7b50ea9038177625))
* narrow icon bar replaces the side nav, with ⌘1–⌘9 for sectors ([e59fe04](https://github.com/sentinel-hud/sentinel/commit/e59fe04ffb603ab7c97883d0a32beea578daecf8))
* notify on the desktop and Telegram only while you are away ([628cdeb](https://github.com/sentinel-hud/sentinel/commit/628cdeb179ab75d5e5d9cb5a6f84530c76871687))
* notify when a run needs approval, with /allow on Telegram ([744e2d5](https://github.com/sentinel-hud/sentinel/commit/744e2d542d902d4848885c24eef807ddae5ccb53))
* notify when your PRs' checks finish green ([f13a330](https://github.com/sentinel-hud/sentinel/commit/f13a3301c5ca894d803b88b07cedf3337f47de0b))
* Now strip on the sector dashboard lists what needs you ([4b927eb](https://github.com/sentinel-hud/sentinel/commit/4b927ebf5c4e120c4398dae71796f49bcd8bd1dd))
* one-click Fix CI, Address review and Review on dashboard rows ([7405c99](https://github.com/sentinel-hud/sentinel/commit/7405c99697b549d6113406f4b7eeea57d72861c5))
* pause inputs whose credentials are rejected and say how to fix them ([e996b2d](https://github.com/sentinel-hud/sentinel/commit/e996b2d6d74899c6b49e973e6b9a34079c1e88cb))
* per-sector stats page with your activity over 7, 30 or 90 days ([1ffd986](https://github.com/sentinel-hud/sentinel/commit/1ffd9863bcf8a388e039e4f8c827be5ef5ebd2fc))
* pick up a new GitHub token on 401 and explain auth failures ([c327f16](https://github.com/sentinel-hud/sentinel/commit/c327f166d5e99700d15308138eebd98eb18262d0))
* reopen an item's open run or terminal session instead of starting over ([66c0d0b](https://github.com/sentinel-hud/sentinel/commit/66c0d0bb9912a34778ce96665ebbdf63fa2c00a1))
* scheduled Claude runs with summary templates and Telegram delivery ([8b79045](https://github.com/sentinel-hud/sentinel/commit/8b79045651cbf1408d76e8006b264553644e1f54))
* sci-fi space header on the sector dashboard ([790586b](https://github.com/sentinel-hud/sentinel/commit/790586bc0375eba0db45d9ef9221acbfc958b975))
* sector dashboard keeps cards in two fixed columns ([f7a4d08](https://github.com/sentinel-hud/sentinel/commit/f7a4d0800f2bfab172bb5f7ecd0ac91935c66a2e))
* settings split into pages with a sidebar, sectors into tabs ([3689cc5](https://github.com/sentinel-hud/sentinel/commit/3689cc59ba9713a7f124116e934919e9c1850a12))
* show auto-merge and merge queue state on pull requests ([cd75568](https://github.com/sentinel-hud/sentinel/commit/cd75568060f773347915cc2a678b8c37e1dd3bdb))
* show GitHub sign-in, scopes and rate limit in Settings ([a4a8bf6](https://github.com/sentinel-hud/sentinel/commit/a4a8bf66b2c99d2be8079f82ba9b6b7a345a7bd2))
* show your recent merges with the CI on the default branch ([351f63e](https://github.com/sentinel-hud/sentinel/commit/351f63e281f1e3773f1695f9d9c422bd02b6399e))
* stats page shows the radar while loading and scan lines while refreshing ([0639fb2](https://github.com/sentinel-hud/sentinel/commit/0639fb284010b24d47ccc8538bead6a65d0bc96b))
* stop notifying whenever one of your PRs' checks finish green ([126d7c0](https://github.com/sentinel-hud/sentinel/commit/126d7c0175f7e68dd84af9e9401bd179e4cd544a))
* switch sectors from tabs in the dashboard header ([c522fa7](https://github.com/sentinel-hud/sentinel/commit/c522fa7c4d8b7ee804fad2e5bdfdf34c9ebb9054))
* terminal buttons name the configured terminal app ([91e6c61](https://github.com/sentinel-hud/sentinel/commit/91e6c6115870d31bcc664ae7e064ca269a0a865a))
* Today card labels each entry as event, meeting, task or focus time ([b8dabb7](https://github.com/sentinel-hud/sentinel/commit/b8dabb7eb59a39bfb22797a5649bbfcfa6416b5f))
* Today card reads Google Calendar through the Calendar API ([df12304](https://github.com/sentinel-hud/sentinel/commit/df123043cfe214b67567eafeb9703e0abd50367e))
* Today card with events from an iCal calendar ([3fa5002](https://github.com/sentinel-hud/sentinel/commit/3fa50020de12fc19e1949e03112aac2640e1c164))


### Bug Fixes

* Claude dialog opens in view, and the Claude button picks up an item's open run or session ([b6acd17](https://github.com/sentinel-hud/sentinel/commit/b6acd1736ef5554219738573ee31024c13a796c1))
* clear the GitHub banner after a good scan and show scan errors ([c0c5935](https://github.com/sentinel-hud/sentinel/commit/c0c5935c0470825a5e8691538b03ac5c4e2817be))
* clippy type-complexity error and repository URL ([#5](https://github.com/sentinel-hud/sentinel/issues/5)) ([b7cf645](https://github.com/sentinel-hud/sentinel/commit/b7cf645e8cb956c8dfda163f520ad1656115d073))
* dashboard drops week-old blocked runs and wraps local repo headers ([8837fab](https://github.com/sentinel-hud/sentinel/commit/8837fab8426d74c8311e2ac1ce35a476a2577e05))
* dashboard header content spans the full width again ([9ab5353](https://github.com/sentinel-hud/sentinel/commit/9ab53536ac96ffbbca3b30889fb0732256e3c3a4))
* keep toggle labels from selecting text and centre the inbox actions ([a6936cb](https://github.com/sentinel-hud/sentinel/commit/a6936cbf1506bc1666a8fc0ffe543369cc406f6a))
* one GitHub notice on the dashboard, and a rate limit reads as a pause, not a lost link ([2b62177](https://github.com/sentinel-hud/sentinel/commit/2b62177cadddcc62149aa10dae2327fe011e92e6))
* point an unlinked sector at AppSignal and give empty deploys context ([fce7db4](https://github.com/sentinel-hud/sentinel/commit/fce7db42a62fe859084fe604a1abd07c44a35885))
* recognise GitHub's RATE_LIMIT GraphQL error and back off until reset ([05cb7e7](https://github.com/sentinel-hud/sentinel/commit/05cb7e722b39d334bfd4a52131bf71ea3ce8242a))
* resuming in Orca shows the open terminal and brings Orca to the front ([b005762](https://github.com/sentinel-hud/sentinel/commit/b00576251ffd73c780c3f83ec97d02895b71d14d))
* route GitHub git traffic over HTTPS with the Sentinel token ([860d61b](https://github.com/sentinel-hud/sentinel/commit/860d61b5e9d058d24f50b13cb4b6bbb511794eef))
* sync package-lock.json to 0.2.0 ([d94c799](https://github.com/sentinel-hud/sentinel/commit/d94c79997017db123176599983d69df37121346b))
* Telegram only notifies once you are away from the computer, desktop notifications before that ([720886a](https://github.com/sentinel-hud/sentinel/commit/720886a00fde6d0d9b366a270161f3e76d634932))
* treat a worktree that is already gone as a notice, not an error ([ea7a5b6](https://github.com/sentinel-hud/sentinel/commit/ea7a5b6455aef0891cf19289bd6e1b0851ed4695))


### Reverts

* drop per-card colours and icons from the dashboard ([cc9654d](https://github.com/sentinel-hud/sentinel/commit/cc9654d1f24d437b18e74458945dc134adb0fe32))

## [0.2.0](https://github.com/mortik/sentinel/compare/v0.1.0...v0.2.0) (2026-12-02)


### Features

* AppSignal errors of the current deploy on the dashboard ([09ce13c](https://github.com/mortik/sentinel/commit/09ce13cdb455c906d10ceab87dbead0fa91d001a))
* classic dark and Solarized light themes ([71a47cc](https://github.com/mortik/sentinel/commit/71a47cc34aa2209f9cd2adc0a7671d1e8ff4d491))
* Dependabot page with /deps and check actions ([4293a23](https://github.com/mortik/sentinel/commit/4293a23a12cc908673e603888ebcc78484f5fbe1))
* Dependabot section on the dashboard ([c99deba](https://github.com/mortik/sentinel/commit/c99debaad23185f829f19deb0e8a2bed2a4bf334))
* Enter sends a run prompt, Cmd+Enter adds a line ([f21ab9a](https://github.com/mortik/sentinel/commit/f21ab9a6c36aa323e4ad3550e883b37496f9b67a))
* follow-ups continue the same run ([a5df764](https://github.com/mortik/sentinel/commit/a5df764288debcf8e6687e931f57b4664b86df52))
* JSON feeds with POST bodies, templates, revisions and a token field ([15538a4](https://github.com/mortik/sentinel/commit/15538a4e2a9d97047763e31ac411bb13ce80cf64))
* keep the last dashboard while it reloads ([f3caae5](https://github.com/mortik/sentinel/commit/f3caae57d774898ced40e2bcf9ae093fb5020508))
* limit an org sector to selected repos ([d3f82f3](https://github.com/mortik/sentinel/commit/d3f82f3d29cadbdd1921da849af657da76c782dc))
* local todo list ([b7159ac](https://github.com/mortik/sentinel/commit/b7159acb822312a2fcaf9687000626c024e45afc))
* named parameters for JSON feeds ([4e50b63](https://github.com/mortik/sentinel/commit/4e50b63cd1b521e02887369dca66a0c0d78594b2))
* next-release issues on the dashboard and releases page ([80408ae](https://github.com/mortik/sentinel/commit/80408ae0cd97bb0e3c5c278050d6281da6c4e73c))
* notify only about review requests, mentions and assignments ([f36ff40](https://github.com/mortik/sentinel/commit/f36ff40d231a9c8c2b3b64eb6ab73ffc1581a656))
* open a run's session in a terminal ([9b2794e](https://github.com/mortik/sentinel/commit/9b2794e6a757d64d06499bade498bb79b7468f2a))
* open terminals in Warp ([baebe0d](https://github.com/mortik/sentinel/commit/baebe0da15e08bf6cd22d90f6dc5362a18b240a1))
* order dashboard cards by what needs you first ([1443017](https://github.com/mortik/sentinel/commit/1443017fe4c0fe3fd17b986b351700795dd6563a))
* releases and deployments page ([3c2f062](https://github.com/mortik/sentinel/commit/3c2f0628155ebcc1fc4dc23d26effe13d142586e))
* retry failed runs ([a2648d6](https://github.com/mortik/sentinel/commit/a2648d66549647e793afa4c29df67ef6e7dc9e42))
* returning inbox items notify only when asked ([fa464f8](https://github.com/mortik/sentinel/commit/fa464f81376942d97878234fdc49cee2b83a9e58))
* runs use a PR's existing worktree ([cd11d35](https://github.com/mortik/sentinel/commit/cd11d354c314cf83e9ef1bfc738c84fdb4693e41))
* set up AppSignal with a token and an app picker ([76c2ee0](https://github.com/mortik/sentinel/commit/76c2ee08940120fa2496af6dbc285913be7d78c8))
* show open AppSignal errors for projects without releases ([edde24f](https://github.com/mortik/sentinel/commit/edde24fa2d477a78bc2b04ebe551492a1495f821))
* start a conversation straight in a terminal ([f80ee34](https://github.com/mortik/sentinel/commit/f80ee3426cc1de1ad33772b2897109684ca68c71))


### Bug Fixes

* check out a PR whose branch is in another worktree ([fa77da7](https://github.com/mortik/sentinel/commit/fa77da757815d0a4d14bfaec52d7a86faf298c27))
* clamp long AppSignal error messages on the dashboard ([26e03c0](https://github.com/mortik/sentinel/commit/26e03c0ebd04292787067cde9913c7b5afbdbeb2))
* mentions leave once answered and skip review requests ([b4e4200](https://github.com/mortik/sentinel/commit/b4e4200dc8178502820500c9c07783a68f144afc))
* retry a run whose worktree setup failed halfway ([3470ace](https://github.com/mortik/sentinel/commit/3470ace5c01f6bd778a317c615c3cc0edf73f0fd))
* Runs page crashed reading a run before it existed ([c66f805](https://github.com/mortik/sentinel/commit/c66f805fb708652166da04c03664d060e19f76f1))
* selects match text fields and line up with buttons ([39883c8](https://github.com/mortik/sentinel/commit/39883c832c7442487ea4f952a64f53d88efefe0d))
* Telegram accepts a chat id added during a long poll ([1b3ed75](https://github.com/mortik/sentinel/commit/1b3ed75325014c5029548c4dd2e6468f411a5111))

## 0.1.0 (2026-12-01)


### Features

* GitHub overview, comment triggers and Claude runs in worktrees ([3fa55df](https://github.com/mortik/sentinel/commit/3fa55df83544587e3a881c1cfe907c82308290c5))
* holo HUD interface ([0ad92f8](https://github.com/mortik/sentinel/commit/0ad92f832c76cea76f0bbfdda489cae2628c08cb))
* inbox inputs for Slack, Discord and generic JSON feeds ([2e6b61e](https://github.com/mortik/sentinel/commit/2e6b61ef1dc27ef74449c6bab905ca3c225ed153))
* Telegram bot for remote control ([b413bea](https://github.com/mortik/sentinel/commit/b413beab0f9763e069f2b9e877cd85d345fda0e8))
