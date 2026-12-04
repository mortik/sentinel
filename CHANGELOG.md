# Changelog

## [0.3.0](https://github.com/mortik/sentinel/compare/v0.2.0...v0.3.0) (2026-12-04)


### Features

* check the sector's Claude login before a run ([ac298ec](https://github.com/mortik/sentinel/commit/ac298ec1f5acf4b230e1a996c57becfe2d41044f))
* Claude runs from inbox items get the whole discussion as context ([f867699](https://github.com/mortik/sentinel/commit/f8676992d308fd6653cac74a6280057d38a8030f))
* feeds track the source's status and mark resolved items done ([8f32b6c](https://github.com/mortik/sentinel/commit/8f32b6cbf480058f1cc8f3c2ac33b57be471fb65))
* inbox cards on the sector dashboard ([4c30e59](https://github.com/mortik/sentinel/commit/4c30e593ab48f2ac4dcc078603c348871411a06b))
* inline buttons on Telegram messages ([0c6f005](https://github.com/mortik/sentinel/commit/0c6f0053fce878594070aa94dbe64fcd6eba3a64))
* notify on the desktop and Telegram only while you are away ([628cdeb](https://github.com/mortik/sentinel/commit/628cdeb179ab75d5e5d9cb5a6f84530c76871687))
* notify when a run needs approval, with /allow on Telegram ([744e2d5](https://github.com/mortik/sentinel/commit/744e2d542d902d4848885c24eef807ddae5ccb53))
* notify when your PRs' checks finish green ([f13a330](https://github.com/mortik/sentinel/commit/f13a3301c5ca894d803b88b07cedf3337f47de0b))
* pause inputs whose credentials are rejected and say how to fix them ([e996b2d](https://github.com/mortik/sentinel/commit/e996b2d6d74899c6b49e973e6b9a34079c1e88cb))
* pick up a new GitHub token on 401 and explain auth failures ([c327f16](https://github.com/mortik/sentinel/commit/c327f166d5e99700d15308138eebd98eb18262d0))
* scheduled Claude runs with summary templates and Telegram delivery ([8b79045](https://github.com/mortik/sentinel/commit/8b79045651cbf1408d76e8006b264553644e1f54))
* show auto-merge and merge queue state on pull requests ([cd75568](https://github.com/mortik/sentinel/commit/cd75568060f773347915cc2a678b8c37e1dd3bdb))
* show GitHub sign-in, scopes and rate limit in Settings ([a4a8bf6](https://github.com/mortik/sentinel/commit/a4a8bf66b2c99d2be8079f82ba9b6b7a345a7bd2))


### Bug Fixes

* clear the GitHub banner after a good scan and show scan errors ([c0c5935](https://github.com/mortik/sentinel/commit/c0c5935c0470825a5e8691538b03ac5c4e2817be))
* keep toggle labels from selecting text and centre the inbox actions ([a6936cb](https://github.com/mortik/sentinel/commit/a6936cbf1506bc1666a8fc0ffe543369cc406f6a))
* point an unlinked sector at AppSignal and give empty deploys context ([fce7db4](https://github.com/mortik/sentinel/commit/fce7db42a62fe859084fe604a1abd07c44a35885))
* route GitHub git traffic over HTTPS with the Sentinel token ([860d61b](https://github.com/mortik/sentinel/commit/860d61b5e9d058d24f50b13cb4b6bbb511794eef))
* sync package-lock.json to 0.2.0 ([d94c799](https://github.com/mortik/sentinel/commit/d94c79997017db123176599983d69df37121346b))
* treat a worktree that is already gone as a notice, not an error ([ea7a5b6](https://github.com/mortik/sentinel/commit/ea7a5b6455aef0891cf19289bd6e1b0851ed4695))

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
