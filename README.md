# Sentinel

A native desktop app (macOS, Linux, Windows; Tauri 2 + Vue 3) that shows what needs you on GitHub, per org or repo, and runs Claude Code on it — from the app, from GitHub comments, or from Telegram.

## What it shows

For each target (an org such as `fleetyards`, or a repo such as `fleetyards/fleetyards`):

- **Reviews** — open PRs waiting on your review, then PRs to **re-review**: someone else's open PR you reviewed or commented on, without a new review request, that got new commits or replies from people since your latest review or comment. PRs you approved are left out.
- **Assigned to you** — open issues assigned to you
- **Your pull requests** — with CI, review and merge state; ones ready to merge (green, approved, no conflict, not already on auto-merge or in the queue) come first, then ones with failing checks, a conflict or changes requested
  - **Recently merged** under them: your PRs merged into the default branch in the last day, with the CI of their merge commit. *Broke main* means the merge commit failed, the commit before passed, and the branch has not been green since; otherwise *was red*, *green again*, *CI running* or *green*. Red and running merges stay for three days.
- **Mentions** — open items mentioning you that are not yours, until you comment or review after the latest mention (bots and items already in review requests are left out)
- **Unassigned issues** — open issues nobody has picked up
- **Claude runs** — this sector's running and blocked runs, then the ones from the last day; a click opens the run
- **Milestones** — the next ten open milestones with open issues across the sector's repos, by due date, with their progress; your issues first, then unassigned ones
- **Epics** — open issues of type `Epic`, grouped by their project Status, with sub-issue progress (the card stays hidden when there are none)
- **Today** — today's events from Google Calendar and any number of other calendars' secret iCal addresses, side by side: the meeting you're in or the next one, a *Join* button for Meet/Zoom/Teams links, and your free time in blocks of 30 minutes or more until the workday ends. Google events you declined, cancelled ones, working-location and out-of-office entries are left out. Set it up in Settings → Calendar (see below)
- **Local repos** — for each configured checkout: its branch, uncommitted changes and commits ahead of or behind its upstream, local branches with commits on no remote, and branches whose remote branch is gone (usually merged). *Delete N gone branches* asks for a second click and deletes only branches that are still gone and not checked out
- **Dependency bumps** — open Dependabot PRs, each with *Check bump* to have Claude read the changelog and say whether it is safe to merge

**Stats** (the *Dashboard | Stats* switch in the sector header) shows your own activity in the sector over the last 7, 30 or 90 days, each number compared with the same span before it:

- **Pull requests**: opened, merged, median time to merge, and how many are open now
- **Reviews**: reviews given (approved, changes requested, commented), PRs reviewed, and the median time from a review request to your next review
- **Issues & comments**: issues you opened, closed issues assigned to you (GitHub search can't tell who closed one), and your comments on issues and PRs
- **Claude runs**: runs started in the sector, their success rate and cost, from Sentinel's own history

A bar chart shows the activity per day (per week for 90 days), and a table breaks it down by repository. Reviews and comments come from items updated in the window, up to 100 each; when a search hits that cap, the page says so.

**Next steps**, the first card, ranks what needs you. First what is broken: a merge of yours that broke the default branch, runs of this sector blocked on a tool call in the last two days, new errors from this deploy. Then the next task of your focus epic, if it belongs to this sector; your PRs with failing checks, a conflict, changes requested or ready to merge; review requests, with a reading time guessed from the size of the change; PRs to re-review; mentions; and inbox cards with open items. A click on a step opens it, its button does the next thing, usually with Claude, and *New issue* creates one.

Switch sectors with the tabs at the top of the dashboard header, or with ⌘1–⌘9 in the order of Settings. The narrow bar on the left opens the dashboard, Releases, Dependabot, Inbox, Todos, Runs, Schedules and Settings; hover an icon for its name. Counts on the icons show unread inbox items, open todos and active runs, and the bottom icon shows the GitHub link and scans on click.

The first load of a sector shows a radar with what it is fetching; afterwards a card whose data is refreshing gets a scan line along its top, and the header says what is syncing.

Cards keep their place on every poll. Each card has its own colour and icon; click a card's heading to see it full screen (Esc closes it), and drag its bottom edge to change its height (double-click the edge to reset). The *Daylight* theme in Settings is a bright alternative to the HUD.

Cards keep their place on every poll. The left column holds what needs you: errors, reviews, your PRs, mentions, inbox cards and assigned issues. The right column holds todos, the next release and the issue lists. Below 980 px wide they stack into one column.

Instead of the generic unassigned list, a target can define **open issue views**. Each view filters by:

- issue type, e.g. `Epic` (search `type:`)
- a ProjectV2 and its Status values, e.g. "Backlog"
- assignee
- extra search qualifiers

The project status is filtered in the app, on up to 100 search results, because GitHub search cannot filter on it. Project views need a token with `read:project`.

It refreshes on every poll (default 60 s). A desktop and Telegram notification goes out only for a new review request, a new unanswered mention or a newly assigned issue, and for a PR whose bell you turned on, once its checks finish green. None goes out while Sentinel is in front. In the background you get desktop notifications while you are using the computer, and Telegram messages once there was no keyboard or mouse input for a few minutes (5 by default, Settings → Telegram) or the screen is locked; on systems where Sentinel can't read the idle time, Telegram gets them whenever Sentinel is in the background. The bell shows on PRs with running or failing checks, on the dashboard and the Dependabot page; it turns itself off after notifying, or when the PR is merged or closed.

## Working on

The focus card on every dashboard shows the epic you are working on; other pages show it as a slim bar that leads back there. *Pick an epic* (later *Switch*) lists every sector's open issues of type `Epic`, the ones in progress first; paste an issue link to use any other issue. Switching parks the previous epic, with a note on where you left off. *Finished* only takes it off the list; nothing changes on GitHub.

*Work on* in the Epics card picks an epic too. The card, which *Show less* folds to its heading, shows:

- **Progress**: GitHub's own, with one segment per direct sub-issue, then finished against open issues, checklist tasks and todos
- **Tasks**: every issue below the epic, at any level and across repos, open ones first, with their open PRs, their state and a *Claude* button. *Mine* narrows them to those assigned to you; *New* creates a sub-issue
- **Todos**: your own, kept in Sentinel. They are added in the Todos card or on the Todos page: pick the topic or epic there or when editing a todo; the Todos page can filter by topic. While the focus card is open, the dashboard's Todos card leaves out the focus epic's todos, since the card shows them. *Issue* turns one into a sub-issue of the epic

Tasks are the checklist lines in the epic's text, except those under headings like *Done when* or *Acceptance criteria*, and those about one of its sub-issues. A task is finished once ticked, or once the issue it mentions first is closed or the pull request merged. The progress in the heading is GitHub's own, over the epic's direct sub-issues; an epic without any shows its tasks and todos instead. An open epic is read again at most every three minutes.

## Claude runs

Every run is `claude -p` in stream-json mode, started in a fresh git worktree named `sentinel-<run-id>`:

- an issue gets a new branch `claude/<number>-<run-id>`
- a PR is checked out with `gh pr checkout`; when the PR's branch already has a worktree, the run uses that one instead, unless it has uncommitted changes (a terminal session uses it anyway). *Remove worktree* never deletes a worktree Sentinel did not create

**Where the worktree goes**

- It follows the repo's own convention: the folder holding its existing linked worktrees, else `.worktrees/`. You can override this per checkout.
- A checkout can name a setup command (e.g. `bin/setup`), run in each new worktree, and a teardown command, run before *Remove worktree*.
- A repo without a configured checkout is cloned once into Sentinel's data folder.

**Blocked tools.** A tool call the run wasn't allowed to make is listed on the run. *Allow & continue* adds the suggested rule (e.g. `Bash(git push *)`) to the sector and resumes the session. GitHub and Telegram replies list the blocked calls too.

Follow-ups resume the same Claude session in the same worktree and continue the same run. **Retry** on a failed, stopped or interrupted run continues its session, or starts it over with the original request when it never got that far (e.g. the worktree could not be set up).

**Start in terminal** in the *Claude* / *Ask Claude…* dialog skips the headless run: it sets up a worktree the same way and opens an interactive `claude` there with your prompt (or none). Nothing is recorded under Runs, and the worktree stays until you remove it.

**Picking up where you left off.** A quick action (*Review*, *Fix CI*, *Address review*, *Check bump*) on an item that already has that run, still running or with its worktree in place, reads *Open Review* and opens the run instead of starting another. The *Claude* button picks up what the item already has: a running run (*Open run*), else a terminal session (*Resume*, reopened in your terminal), else a finished run whose worktree is still there; the small *+* next to it opens the dialog for something new, and the dialog lists the item's open runs. *Start in terminal* remembers the session it starts per item: the next start on the same item reopens that conversation in the same worktree (*Reopen in …*), sending what you typed as the next message. Sessions started elsewhere count too: a worktree of a configured checkout whose branch starts with the issue number (`feat/15729-…`) and that has a Claude conversation is offered as *Resume*, reopening its newest conversation. With Orca, *Resume* and *Open in Orca* switch to the terminal already open in that worktree instead of opening another, and bring Orca to the front. A session is forgotten once its worktree is gone.

**Open in terminal** continues a run's session interactively (`claude --resume`) in its worktree, with the sector's Claude account and model, so Claude asks for permissions as usual. It opens the system terminal (Terminal.app, `x-terminal-emulator`, `cmd`), an Orca tab, Warp (through a launch configuration Sentinel rewrites, `sentinel.yaml`), or a custom command with `{dir}`, `{command}` and `{title}` (Settings → General). The buttons name the terminal they open, e.g. *Open in Warp* or *Start in Ghostty*.

### Header image

Each sector can show its own picture behind its dashboard's title, for example a game screenshot or wallpaper: set *Header image* in the sector's settings. Sectors without one use the global *Dashboard header image* under Settings → Theme, and without that the built-in space scene; pick *Built-in space scene* to give one sector the scene while a global picture is set. The pictures stay on your machine; nothing is added to the repository.

### Google Calendar

Settings → Calendar → *Connect Google Calendar* signs in with Google in your browser and asks only for read-only calendar access. It needs an OAuth client of your own, set up once in the [Google Cloud console](https://console.cloud.google.com/apis/credentials):

1. Create or pick a project and enable the **Google Calendar API**.
2. Configure the OAuth consent screen: *Internal* for a Google Workspace account, or *External* with your own address as a test user.
3. Create an OAuth client ID of type **Desktop app** and paste its ID and secret into Settings.

The sign-in token is kept in `google.json` in Sentinel's data folder, readable only by you, not in the config. Afterwards you can tick which calendars the Today card shows (your primary one when none is ticked). *Disconnect* revokes the token. A Workspace admin can block third-party access to calendars; then add the iCal address instead.

### One Claude account per target

Each target can point at its own `CLAUDE_CONFIG_DIR`, so one org runs on a work subscription and another on a personal one. Log a directory in once:

```sh
CLAUDE_CONFIG_DIR=~/.claude-work claude auth login
```

Settings → *Check login* shows which account a directory is signed in to.

### Starting a run

- **Dashboard**: the *Claude* button on any item, or *Ask Claude…* for a whole repo.
  Rows whose state calls for one next step start it in one click, without the dialog: *Fix CI* on your PR with failing checks, *Address review* on your PR with changes requested, *Review* on a review request (the review stays local; nothing is posted).
- **GitHub comment**: write a comment whose line starts with the trigger (default `/claude`):

  ```
  /claude fix the failing test and push to this branch
  ```

  Only the users on the target's allow-list can trigger a run (empty list = only you). The app reacts with 👀 and posts the result as a comment, signed with the configured signature. Another trigger comment on the same issue or PR continues that session.
- **Telegram**: create a bot with @BotFather, enable it in Settings and add your chat id (the bot tells you the id when you first message it). Commands:
  - `/overview`
  - `/runs`
  - `/run owner/repo#123 <request>`
  - `/reply <run-id> <text>`
  - `/log <run-id>`
  - `/stop <run-id>`
  - `/allow <run-id>`

  Run messages carry buttons for what fits the run: *Allow & continue*, *Reply*, *Stop*, *Log* and *Runs*. *Reply* opens Telegram's reply field, and your answer continues the run. Inbox messages get an *Open* button. Desktop and Telegram notifications go out only while Sentinel's window doesn't have focus.

Runs are unattended and cannot ask for permission. Configure each target's permission mode and allowed tools (e.g. `Bash(gh *)`, `Bash(git push *)`) to match what its runs need.

## Releases

The Releases page shows, for each repo in a sector:

- its latest release, and how many commits on the default branch are not released yet
- a pending release-please PR, if one is open
- the latest GitHub deployment per environment, with state, ref and links
- recent runs of workflows whose name mentions deploy or release

Org sectors list the 20 most recently pushed repos that release or deploy at all.

## Dependabot

The Dependabot page lists each sector's open Dependabot PRs by repo, passing ones first. They stay off the dashboard's *Review requested* and *Mentions*.

- **Run /deps** starts a Claude run on the repo with the configured command (Settings → General, default `/deps`); *in terminal* runs it interactively instead. The command must exist for the sector's Claude account, e.g. as a skill.
- **Check** starts a run that reads a PR's changelog, checks how the repo uses the package and says whether it is safe to merge.

## Inbox

Inputs feed one inbox, with unread state, desktop notifications, optional Telegram forwarding and a *Claude* action per item.

- **Slack**: a user token (`xoxp-…`) from a workspace app. Your @mentions anywhere come from `search.messages`; watched channels come from `conversations.history`.
- **Discord**: a bot with the Message Content intent on the Gateway. It picks up messages in watched channels, mentions of your user id, and DMs to the bot, live.
- **JSON feed**: any JSON or GraphQL endpoint returning a list (GET, or POST with a JSON body). Set headers (e.g. `Authorization`), the path to the array, and dotted paths for id, title, body, author, created-at and link, or use a link template like `https://…/{id}`. Any field can also be a template (`{count}× in {namespace}`). A **revision** field brings an item back as unread when its value changes, even after you marked it done. That suits error incidents that recur. Such a returning item notifies only when the input's *Also when an item comes back* is on. The *AppSignal errors* and *Fleetyards feedback* presets are such feeds.
- **AppSignal errors**: paste your personal API token (AppSignal → Personal settings), click *Load apps* and pick the app. The request and field mapping are filled in and stay out of sight unless you open them. A sector can show the errors on its dashboard: those of the current deploy, or all open errors for a project that doesn't release. Without deploy markers in AppSignal, *current deploy* shows the open errors too.

The first fetch of a polled input is stored as already read, so adding an input doesn't flood you with history.

## Todos

A local list for things too small for an issue, stored only on your machine.

- **Adding:** use the Todos page, the todo panel on each sector's overview, *Todo* on an Inbox item, or `/todo <text>` on Telegram (`/todos` lists them, `/done <id>` ticks one off).
- **Escalating:** *Issue* creates a GitHub issue from the todo (its text as title, notes as body), then ticks it off with the link. *Claude* hands it to a run.

## Themes

Pick one in Settings → Theme; it applies at once and is remembered:

- **Holo HUD** (default): cyan glow, grid and scanlines
- **Classic dark**: a flat, quiet dashboard
- **Solarized light**: Solarized's warm paper tones, with darker body text for contrast

A theme is a set of CSS custom properties on `html[data-theme]` in `src/style.css`; components only read those tokens.

## Development

```sh
npm install
npm run tauri dev        # run the app
npm run tauri build      # bundles for the current OS (.app/.dmg, .deb/.AppImage, .msi)
cd src-tauri && cargo test --lib                 # unit tests
cd src-tauri && cargo test --lib -- --ignored    # live read-only GitHub query check (uses `gh auth token`)
```

GitHub access uses the token from Settings, or falls back to `gh auth token`. Config lives in the OS app-config dir (`config.json`, mode 600); run history is in `state.sqlite` in the app-data dir.

## Limitations

- GitHub comments are found by polling the search API, so a trigger takes up to one poll interval plus search indexing lag (usually seconds) to start.
- Only issue and PR conversation comments trigger runs, not inline review comments.
- Runs stop when the app quits; they show as `interrupted` on the next start.
