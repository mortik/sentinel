import { invoke } from "@tauri-apps/api/core";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";

export interface TelegramConfig {
  enabled: boolean;
  botToken: string;
  allowedChatIds: number[];
  idleMinutes: number;
}

export interface Target {
  id: string;
  scope: string;
  label: string;
  claudeConfigDir: string | null;
  repoPaths: Record<string, Checkout>;
  trigger: string;
  allowedUsers: string[];
  permissionMode: string;
  allowedTools: string[];
  model: string | null;
  watchComments: boolean;
  notifyNewItems: boolean;
  views: IssueView[];
  repos: string[];
  appsignalInputId: string | null;
  inboxInputIds: string[];
  appsignalScope: "deploy" | "open";
  headerImage: string;
}

export interface Checkout {
  path: string;
  worktreeDir: string;
  setup: string;
  teardown: string;
}

export interface Denial {
  tool: string;
  detail: string;
  rule: string;
}

export interface IssueView {
  id: string;
  title: string;
  issueTypes: string[];
  project: number | null;
  statuses: string[];
  assignee: "any" | "me" | "none";
  extra: string;
}

export interface OwnerMeta {
  issueTypes: string[];
  projects: { number: number; title: string; statuses: string[] }[];
  repos: string[];
}

export interface Config {
  githubToken: string | null;
  claudeBin: string;
  pollIntervalSecs: number;
  commentSignature: string;
  theme: string;
  terminal: string;
  dependabotCommand: string;
  telegram: TelegramConfig;
  calendars: { name: string; url: string }[];
  workdayEnd: string;
  googleClientId: string;
  googleClientSecret: string;
  googleCalendars: string[];
  headerImage: string;
  targets: Target[];
  inputs: Input[];
  schedules: Schedule[];
}

export interface SlackSource {
  kind: "slack";
  token: string;
  channels: string[];
  mentions: boolean;
}

export interface DiscordSource {
  kind: "discord";
  botToken: string;
  userId: string;
  channelIds: string[];
  mentions: boolean;
}

export interface FeedSource {
  kind: "feed";
  url: string;
  token: string;
  params: { name: string; value: string }[];
  headers: { name: string; value: string }[];
  itemsPath: string;
  idField: string;
  titleField: string;
  bodyField: string;
  authorField: string;
  createdField: string;
  urlField: string;
  urlTemplate: string;
  intervalSecs: number;
  method: "GET" | "POST";
  body: string;
  revisionField: string;
  doneField: string;
  doneValues: string;
  detailUrl: string;
}

export type InputSource = SlackSource | DiscordSource | FeedSource;

export interface Input {
  id: string;
  label: string;
  enabled: boolean;
  notify: boolean;
  forwardTelegram: boolean;
  notifyAgain: boolean;
  targetId: string | null;
  source: InputSource;
}

export interface InboxItem {
  id: string;
  inputId: string;
  kind: InputSource["kind"];
  channel: string | null;
  title: string | null;
  body: string;
  url: string | null;
  author: string | null;
  createdAt: string;
  receivedAt: string;
  read: boolean;
  done: boolean;
  sourceState: string | null;
  sourceDone: boolean | null;
}

export const inboxPresets = [
  "Create a GitHub issue for this with a clear title, context and acceptance criteria. Reply with its link.",
  "Investigate this report in the code and summarise the likely cause and where a fix would go.",
  "Draft a short, friendly reply to this message that I can send myself.",
];

export interface Todo {
  id: string;
  text: string;
  notes: string;
  targetId: string | null;
  link: string | null;
  /** URL of the epic it belongs to. */
  epic: string | null;
  done: boolean;
  createdAt: string;
  doneAt: string | null;
}

export interface RepoReleases {
  repo: string;
  url: string;
  defaultBranch: string | null;
  latestRelease: { tag: string; name: string | null; url: string; publishedAt: string | null; prerelease: boolean } | null;
  unreleasedCommits: number | null;
  shippedIssues: Item[];
  inProgressIssues: Item[];
  releasePr: { number: number; title: string; url: string } | null;
  environments: {
    environment: string;
    state: string | null;
    refName: string | null;
    sha: string;
    createdAt: string;
    creator: string | null;
    logUrl: string | null;
    environmentUrl: string | null;
  }[];
  workflowRuns: {
    name: string;
    status: string;
    conclusion: string | null;
    url: string;
    branch: string | null;
    event: string;
    createdAt: string;
  }[];
}

export interface InputStatus {
  ok: boolean;
  message: string;
  at: string;
  needsAuth: boolean;
}

export interface TestResult {
  message: string;
  items: InboxItem[];
}

export interface Label {
  name: string;
  color: string;
}

export interface Item {
  kind: "pr" | "issue";
  repo: string;
  number: number;
  title: string;
  url: string;
  author: string;
  createdAt: string;
  updatedAt: string;
  isDraft: boolean;
  reviewDecision: string | null;
  autoMerge?: string | null;
  mergeQueue?: { position: number | null; state: string } | null;
  mergeable?: "MERGEABLE" | "CONFLICTING" | "UNKNOWN" | null;
  checks: string | null;
  labels: Label[];
  assignees: string[];
  commentCount: number;
  /** Lines a pull request adds and deletes. */
  changedLines?: number | null;
  issueType: string | null;
  projects?: { number: number; status: string | null }[];
  rereview?: Rereview;
  subIssues?: { total: number; completed: number };
}

/** An issue below an epic, at any level. */
export interface EpicChild extends Item {
  /** 0 for the epic's own sub-issues. */
  depth: number;
  closed: boolean;
  closedAt: string | null;
  dropped: boolean;
  prs: Item[];
}

/** A checklist line of the epic's text that is not also a sub-issue. */
export interface EpicTask {
  text: string;
  done: boolean;
  url: string | null;
  item: Item | null;
}

export interface EpicTree {
  tasks: EpicTask[];
  epic: Item;
  closed: boolean;
  children: EpicChild[];
}

export interface Topic {
  url: string;
  repo: string;
  number: number;
  title: string;
  targetId: string | null;
  note: string;
}

export interface Topics {
  current: Topic | null;
  parked: Topic[];
}

export interface CalendarEvent {
  title: string;
  kind: "event" | "meeting" | "task" | "focus";
  start: string;
  end: string;
  allDay: boolean;
  location: string | null;
  link: string | null;
  calendar: string;
}

export interface LocalBranch {
  name: string;
  committedAt: string;
  unpushed: number;
}

/** A configured checkout: uncommitted work, unpushed branches and branches whose remote is gone. */
export interface LocalRepo {
  repo: string;
  path: string;
  branch: string;
  dirty: number;
  ahead: number;
  behind: number;
  unpushed: LocalBranch[];
  gone: LocalBranch[];
  error: string | null;
}

/** An open milestone with its open issues: yours first, then unassigned ones. */
export interface Milestone {
  repo: string;
  title: string;
  url: string;
  dueOn: string | null;
  open: number;
  closed: number;
  issues: Item[];
}

/** Someone else's PR you reviewed or commented on, with activity since. */
export interface Rereview {
  since: string;
  newCommits: boolean;
  replies: number;
  verdict: string | null;
}

export interface ViewResult {
  id: string;
  title: string;
  query: string;
  items: Item[];
  error: string | null;
}

export interface Overview {
  reviews: Item[];
  rereviews?: Item[];
  myPrs: Item[];
  assigned: Item[];
  mentioned: Item[];
  unassigned: Item[];
  views: ViewResult[];
  nextRelease: NextRelease[];
  merged?: MergedPr[];
  epics?: Item[];
  milestones?: Milestone[];
  errors: AppErrors | null;
  errorsError: string | null;
  fetchedAt: string;
}

/** Your PR merged into the default branch, with the CI of its merge commit. */
export interface MergedPr {
  repo: string;
  number: number;
  title: string;
  url: string;
  mergedAt: string;
  /** `red`: this merge turned the branch red and it has not been green since. */
  status: "red" | "alreadyRed" | "fixed" | "pending" | "green";
}

export interface ErrorIncident {
  number: number;
  name: string;
  message: string | null;
  state: string;
  inDeploy: number;
  total: number;
  new: boolean;
  lastOccurredAt: string | null;
  namespace: string | null;
  action: string | null;
  url: string | null;
}

export interface GithubHealth {
  scopes: string[] | null;
  rateRemaining: number | null;
  rateLimit: number | null;
  rateReset: number | null;
  blockedUntil: number | null;
}

export interface GithubStatus {
  source: "settings" | "gh";
  login: string | null;
  error: string | null;
  missingScopes: string[];
  health: GithubHealth | null;
}

export interface AppsignalApp {
  id: string;
  name: string;
  environment: string;
  orgSlug: string;
  orgName: string;
}

export interface Deploy {
  revision: string;
  shortRevision: string;
  deployedAt: string;
  exceptionCount: number;
  previousShortRevision: string | null;
  previousExceptionCount: number | null;
}

export interface AppErrors {
  deploy: Deploy | null;
  incidents: ErrorIncident[];
}

export interface NextRelease {
  repo: string;
  sinceTag: string;
  since: string;
  shipped: Item[];
  inProgress: Item[];
}

export type Source =
  | { kind: "dashboard" }
  | { kind: "githubComment"; commentUrl: string; author: string }
  | { kind: "telegram"; chatId: number }
  | { kind: "schedule"; scheduleId: string; name: string; permissionMode: string | null; telegram: boolean; notify: boolean };

export interface Run {
  id: string;
  targetId: string;
  repo: string;
  number: number | null;
  prompt: string;
  source: Source;
  status: "queued" | "running" | "done" | "failed" | "stopped" | "interrupted";
  worktree: string | null;
  branch: string | null;
  sessionId: string | null;
  result: string | null;
  costUsd: number | null;
  createdAt: string;
  finishedAt: string | null;
  denials: Denial[];
  context: string | null;
}

export interface StatsEvent {
  repo: string;
  number: number;
  title: string;
  url: string;
  at: string;
  openedAt: string | null;
  state: string | null;
}

export interface SectorStats {
  login: string;
  since: string;
  fetchedAt: string;
  truncated: string[];
  prsOpened: StatsEvent[];
  prsMerged: StatsEvent[];
  reviews: StatsEvent[];
  responses: { repo: string; number: number; requestedAt: string; secs: number }[];
  issuesOpened: StatsEvent[];
  issuesClosed: StatsEvent[];
  comments: StatsEvent[];
  openPrs: number;
  runs: { createdAt: string; status: string; costUsd: number | null }[];
}

export interface TerminalSession {
  targetId: string;
  repo: string;
  number: number | null;
  dir: string;
  sessionId: string;
  startedAt: string;
}

export interface RunEvent {
  runId: string;
  seq: number;
  ts: string;
  kind: string;
  text: string;
}

export interface ClaudeAccount {
  loggedIn?: boolean;
  email?: string;
  subscriptionType?: string;
  planTier?: string;
  authMethod?: string;
}

export const api = {
  getConfig: () => invoke<Config>("get_config"),
  saveConfig: (config: Config) => invoke<Config>("save_config", { config }),
  setTheme: (theme: string) => invoke<void>("set_theme", { theme }),
  getViewer: () => invoke<string>("get_viewer"),
  githubStatus: () => invoke<GithubStatus>("github_status"),
  getOverview: (targetId: string) => invoke<Overview>("get_overview", { targetId }),
  calendarToday: () => invoke<{ events: CalendarEvent[]; errors: string[] }>("calendar_today"),
  pickImage: () => invoke<string | null>("pick_image"),
  pickFolder: (title: string) => invoke<string | null>("pick_folder", { title }),
  headerImage: (targetId: string) => invoke<string | null>("header_image", { targetId }),
  googleStatus: () => invoke<string | null>("google_status"),
  googleConnect: (clientId: string, clientSecret: string) => invoke<string>("google_connect", { clientId, clientSecret }),
  googleDisconnect: () => invoke<void>("google_disconnect"),
  googleCalendars: () => invoke<{ id: string; name: string; primary: boolean }[]>("google_calendars"),
  localRepos: (targetId: string) => invoke<LocalRepo[]>("local_repos", { targetId }),
  deleteGoneBranches: (targetId: string, repo: string, branches: string[]) =>
    invoke<string[]>("delete_gone_branches", { targetId, repo, branches }),
  getDependabot: (targetId: string) => invoke<Item[]>("get_dependabot", { targetId }),
  getReleases: (targetId: string) => invoke<RepoReleases[]>("get_releases", { targetId }),
  ownerMeta: (owner: string) => invoke<OwnerMeta>("owner_meta", { owner }),
  listRuns: () => invoke<Run[]>("list_runs"),
  listInbox: (includeDone: boolean) => invoke<InboxItem[]>("list_inbox", { includeDone }),
  inboxContext: (id: string) => invoke<string>("inbox_context", { id }),
  scheduleStatus: () => invoke<Record<string, ScheduleStatus>>("schedule_status"),
  runSchedule: (id: string) => invoke<Run>("run_schedule", { id }),
  setInboxState: (ids: string[], state: { read?: boolean; done?: boolean }) =>
    invoke<void>("set_inbox_state", { ids, read: state.read ?? null, done: state.done ?? null }),
  listTodos: (includeDone: boolean) => invoke<Todo[]>("list_todos", { includeDone }),
  addTodo: (text: string, opts: { notes?: string; targetId?: string | null; link?: string | null; epic?: string | null } = {}) =>
    invoke<Todo>("add_todo", { text, notes: opts.notes ?? null, targetId: opts.targetId ?? null, link: opts.link ?? null, epic: opts.epic ?? null }),
  updateTodo: (todo: Todo) => invoke<Todo>("update_todo", { todo }),
  deleteTodo: (id: string) => invoke<void>("delete_todo", { id }),
  promoteTodo: (id: string, repo: string) => invoke<Todo>("promote_todo", { id, repo }),
  getTopics: () => invoke<Topics>("get_topics"),
  setTopics: (topics: Topics) => invoke<void>("set_topics", { topics }),
  createIssue: (repo: string, title: string, epic: string | null) => invoke<string>("create_issue", { repo, title, epic }),
  getEpic: (repo: string, number: number) => invoke<EpicTree>("get_epic", { repo, number }),
  listEpics: () => invoke<[string, Item[]][]>("list_epics"),
  inputStatus: () => invoke<Record<string, InputStatus>>("input_status"),
  testInput: (input: Input) => invoke<TestResult>("test_input", { input }),
  appsignalApps: (token: string) => invoke<AppsignalApp[]>("appsignal_apps", { token }),
  getRunEvents: (id: string) => invoke<RunEvent[]>("get_run_events", { id }),
  startRun: (targetId: string, repo: string, number: number | null, prompt: string, context?: string) =>
    invoke<Run>("start_run", { targetId, repo, number, prompt, context: context ?? null }),
  replyRun: (id: string, prompt: string) => invoke<Run>("reply_run", { id, prompt }),
  retryRun: (id: string) => invoke<Run>("retry_run", { id }),
  allowAndContinue: (id: string, rules: string[]) => invoke<Run>("allow_and_continue", { id, rules }),
  stopRun: (id: string) => invoke<boolean>("stop_run", { id }),
  openTerminal: (id: string) => invoke<void>("open_terminal", { id }),
  sectorStats: (targetId: string, days: number) => invoke<SectorStats>("sector_stats", { targetId, days }),
  terminalSessions: (targetId: string) => invoke<TerminalSession[]>("terminal_sessions", { targetId }),
  startTerminal: (targetId: string, repo: string, number: number | null, prompt: string) =>
    invoke<string>("start_terminal", { targetId, repo, number, prompt }),
  removeWorktree: (id: string) => invoke<void>("remove_worktree", { id }),
  pollNow: () => invoke<void>("poll_now"),
  watchedGreen: () => invoke<string[]>("watched_green"),
  setWatchGreen: (pr: { url: string; repo: string; number: number; title: string }, on: boolean) =>
    invoke<void>("set_watch_green", { url: pr.url, repo: pr.repo, number: pr.number, title: pr.title, on }),
  claudeAccount: (configDir: string | null) =>
    invoke<ClaudeAccount>("claude_account", { configDir }),
  loginCommand: (configDir: string) => invoke<string>("login_command", { configDir }),
};

export const WARP_TERMINAL = "warp";
export const ORCA_TERMINAL = "orca terminal create --worktree path:{dir} --title {title} --command {command} --focus";

/** The app "Open in …" buttons name, from the terminal setting. */
export function terminalName(terminal: string): string {
  const cmd = terminal.trim();
  if (!cmd) return navigator.userAgent.includes("Mac") ? "Terminal" : "terminal";
  if (cmd === WARP_TERMINAL) return "Warp";
  if (cmd === ORCA_TERMINAL) return "Orca";
  // `open -na Ghostty …` / `open -a "iTerm" …` name the app after -a.
  const app = cmd.match(/^open\b.*?\s-[a-zA-Z]*a\s+("[^"]+"|'[^']+'|\S+)/)?.[1];
  const name = (app ?? cmd.split(/\s+/)[0]).replace(/^["']|["']$/g, "").replace(/\.app$/, "");
  const base = name.split("/").pop() || name;
  return base === base.toLowerCase() ? base.charAt(0).toUpperCase() + base.slice(1) : base;
}

export function on<T>(event: string, handler: (payload: T) => void): Promise<UnlistenFn> {
  return listen<T>(event, (e) => handler(e.payload));
}

export function newTarget(): Target {
  return {
    id: crypto.randomUUID(),
    scope: "",
    label: "",
    claudeConfigDir: null,
    repoPaths: {},
    trigger: "/claude",
    allowedUsers: [],
    permissionMode: "acceptEdits",
    allowedTools: [],
    model: null,
    watchComments: true,
    notifyNewItems: true,
    views: [],
    repos: [],
    appsignalInputId: null,
    inboxInputIds: [],
    appsignalScope: "deploy",
    headerImage: "",
  };
}

export function newView(): IssueView {
  return {
    id: crypto.randomUUID(),
    title: "",
    issueTypes: [],
    project: null,
    statuses: [],
    assignee: "any",
    extra: "",
  };
}

export const isRateLimit = (message: string) => /rate limit/i.test(message);

/** A GitHub link problem as one line: a rate limit is a pause, not a lost link. */
export function githubProblem(message: string, kind: "link" | "scan"): string {
  if (isRateLimit(message)) return message.replace(/^.*?(GitHub rate limit)/i, "$1");
  return kind === "link" ? `GitHub is not connected: ${message}` : `Scan failed: ${message}`;
}

export function timeAgo(iso: string): string {
  const s = Math.round((Date.now() - new Date(iso).getTime()) / 1000);
  if (s < 60) return `${s}s`;
  if (s < 3600) return `${Math.floor(s / 60)}m`;
  if (s < 86400) return `${Math.floor(s / 3600)}h`;
  return `${Math.floor(s / 86400)}d`;
}

function baseInput(label: string, source: InputSource): Input {
  return { id: crypto.randomUUID(), label, enabled: true, notify: true, forwardTelegram: false, notifyAgain: false, targetId: null, source };
}

export function newFeedSource(): FeedSource {
  return {
    kind: "feed",
    url: "",
    token: "",
    params: [],
    headers: [],
    itemsPath: "items",
    idField: "id",
    titleField: "title",
    bodyField: "body",
    authorField: "author",
    createdField: "createdAt",
    urlField: "url",
    urlTemplate: "",
    intervalSecs: 120,
    method: "GET",
    body: "",
    revisionField: "",
    doneField: "",
    doneValues: "",
    detailUrl: "",
  };
}

const appsignalQuery = `query($appId: String!, $limit: Int, $state: IncidentStateEnum) {
  app(id: $appId) {
    exceptionIncidents(limit: $limit, state: $state) {
      number count lastOccurredAt exceptionName namespace actionNames firstBacktraceLine
    }
  }
}`;

export const inputPresets: { key: string; label: string; make: () => Input }[] = [
  {
    key: "slack",
    label: "Slack",
    make: () => baseInput("Slack", { kind: "slack", token: "", channels: [], mentions: true }),
  },
  {
    key: "discord",
    label: "Discord",
    make: () => baseInput("Discord", { kind: "discord", botToken: "", userId: "", channelIds: [], mentions: true }),
  },
  { key: "feed", label: "JSON feed", make: () => baseInput("Feed", newFeedSource()) },
  {
    key: "fleetyards-feedback",
    label: "Fleetyards feedback",
    make: () =>
      baseInput("Fleetyards feedback", {
        ...newFeedSource(),
        url: "https://admin.fleetyards.net/api/v1/feedback",
        headers: [{ name: "Authorization", value: "Bearer {token}" }],
        titleField: "featureName",
        bodyField: "message",
        authorField: "username",
        urlField: "",
        urlTemplate: "https://admin.fleetyards.net/feedback/{id}",
        doneField: "state",
        doneValues: "resolved",
        detailUrl: "https://admin.fleetyards.net/api/v1/feedback/{id}",
      }),
  },
  {
    key: "appsignal",
    label: "AppSignal errors",
    make: () =>
      baseInput("AppSignal", {
        ...newFeedSource(),
        url: "https://appsignal.com/graphql?token={token}",
        params: [
          { name: "appId", value: "" },
          { name: "orgSlug", value: "" },
        ],
        method: "POST",
        body: JSON.stringify({ query: appsignalQuery, variables: { appId: "{appId}", limit: 50, state: "OPEN" } }, null, 2),
        itemsPath: "data.app.exceptionIncidents",
        idField: "number",
        titleField: "{exceptionName}",
        bodyField: "{count}× in {namespace} · {actionNames.0}\n{firstBacktraceLine}",
        authorField: "",
        createdField: "lastOccurredAt",
        urlField: "",
        urlTemplate: "https://appsignal.com/{orgSlug}/sites/{appId}/exceptions/incidents/{number}",
        revisionField: "count",
      }),
  },
];

export const sourceTag: Record<InputSource["kind"], string> = { slack: "SLK", discord: "DSC", feed: "FEED" };

export function reposOfTarget(target: Target | undefined): string[] {
  if (!target) return [];
  const repos = Object.keys(target.repoPaths);
  return target.scope.includes("/") && !repos.includes(target.scope) ? [target.scope, ...repos] : repos;
}

/** Merge queue position and state, or that auto-merge is on; a queued PR shows only the queue. */
/** Green, approved (or no review required), no conflict, and not already left to auto-merge or the queue. */
export function readyToMerge(i: Item) {
  return (
    i.kind === "pr" &&
    !i.isDraft &&
    i.checks === "SUCCESS" &&
    i.mergeable === "MERGEABLE" &&
    (i.reviewDecision === "APPROVED" || i.reviewDecision === null) &&
    !i.autoMerge &&
    !i.mergeQueue
  );
}

export function checksFailing(i: Item) {
  return i.checks === "FAILURE" || i.checks === "ERROR";
}

export function mergeBadge(i: { autoMerge?: string | null; mergeQueue?: { position: number | null; state: string } | null }) {
  const q = i.mergeQueue;
  if (q) {
    const at = q.position ? ` #${q.position}` : "";
    switch (q.state) {
      case "MERGEABLE":
        return { cls: "ok", text: `merging${at}`, title: "In the merge queue and about to merge" };
      case "UNMERGEABLE":
        return { cls: "bad", text: "queue failed", title: "The merge queue could not merge it" };
      case "LOCKED":
        return { cls: "warn", text: `queue${at} locked`, title: "Queue entry locked" };
      case "AWAITING_CHECKS":
        return { cls: "info", text: `queue${at} · checks`, title: "In the merge queue, waiting for checks" };
      default:
        return { cls: "info", text: `queue${at}`, title: "In the merge queue" };
    }
  }
  if (i.autoMerge)
    return { cls: "info", text: "auto-merge", title: `Merges (${i.autoMerge.toLowerCase()}) once requirements pass` };
  return null;
}

export interface Schedule {
  id: string;
  name: string;
  enabled: boolean;
  targetId: string;
  repo: string;
  prompt: string;
  every: "day" | "week" | "hours";
  /** Local time, HH:MM. */
  time: string;
  /** 0 = Monday. */
  days: number[];
  everyHours: number;
  /** null = read-only (plan). */
  permissionMode: string | null;
  includeOverview: boolean;
  telegram: boolean;
  notify: boolean;
}

export interface ScheduleStatus {
  lastRunAt: string | null;
  lastRunId: string | null;
  nextAt: string | null;
}

export function newSchedule(targetId: string): Schedule {
  return {
    id: crypto.randomUUID(),
    name: "",
    enabled: true,
    targetId,
    repo: "",
    prompt: "",
    every: "day",
    time: "08:00",
    days: [0],
    everyHours: 24,
    permissionMode: null,
    includeOverview: true,
    telegram: true,
    notify: true,
  };
}

export const scheduleTemplates: { key: string; label: string; make: (s: Schedule, config: Config) => Schedule }[] = [
  {
    key: "daily",
    label: "Daily summary",
    make: (s) => ({
      ...s,
      name: "Daily summary",
      every: "day",
      time: "08:00",
      includeOverview: true,
      prompt:
        "Write my daily summary from the sector data below and what changed in the last 24 hours (use `gh` for merged PRs and failed CI runs since yesterday). Cover: what needs me today (reviews, mentions, assignments), my PRs and whether they can merge, CI failures, new errors since the deploy, and new feedback. Keep it short, group by urgency and end with the three things I should do first.",
    }),
  },
  {
    key: "weekly",
    label: "Weekly report",
    make: (s) => ({
      ...s,
      name: "Weekly report",
      every: "week",
      days: [0],
      time: "09:00",
      includeOverview: true,
      prompt:
        "Write a weekly report for the last 7 days: what shipped (releases and merged PRs, via `gh`), open work and its state, PRs and issues with no activity for a week, error trends, feedback themes, and anything that needs a decision. Keep it skimmable with short sections.",
    }),
  },
  {
    key: "deps",
    label: "Dependency check",
    make: (s, config) => ({
      ...s,
      name: "Dependency check",
      every: "week",
      days: [0],
      time: "07:00",
      includeOverview: false,
      // Merging updates needs more than read-only.
      permissionMode: config.targets.find((t) => t.id === s.targetId)?.permissionMode ?? "acceptEdits",
      prompt: config.dependabotCommand || "/deps",
    }),
  },
  { key: "blank", label: "Blank prompt", make: (s) => ({ ...s, name: "New schedule" }) },
];

/** Only states that ask for attention; green checks and a pending review are the quiet default. */
export function stateBadges(i: Item) {
  if (i.kind !== "pr") return [];
  if (readyToMerge(i)) return [{ cls: "ok", text: "ready to merge", title: "Checks green, approved or no review needed, no conflict" }];
  const badges: { cls: string; text: string; title?: string }[] = [];
  if (i.reviewDecision === "APPROVED") badges.push({ cls: "ok", text: "approved" });
  if (i.reviewDecision === "CHANGES_REQUESTED") badges.push({ cls: "bad", text: "changes requested" });
  if (checksFailing(i)) badges.push({ cls: "bad", text: "checks failing" });
  if (i.checks === "PENDING" || i.checks === "EXPECTED") badges.push({ cls: "warn", text: "checks running" });
  if (i.mergeable === "CONFLICTING") badges.push({ cls: "bad", text: "conflict", title: "Merge conflict with the base branch" });
  const merge = mergeBadge(i);
  if (merge) badges.push(merge);
  return badges;
}
