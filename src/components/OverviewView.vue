<script setup lang="ts">
import { cached } from "../pageCache";
import { enterToSend } from "../enterToSend";
import { computed, nextTick, onMounted, onUnmounted, reactive, ref, watch } from "vue";
import type { UnlistenFn } from "@tauri-apps/api/event";
import { openUrl } from "@tauri-apps/plugin-opener";
import {
  api,
  checksFailing,
  inboxPresets,
  mergeBadge,
  on,
  readyToMerge,
  timeAgo,
  type Config,
  type ErrorIncident,
  type InboxItem,
  type CalendarEvent,
  type Item,
  type LocalRepo,
  type MergedPr,
  type Overview,
  type Run,
  type Target,
  terminalName,
  githubProblem,
  isRateLimit,
  type TerminalSession,
} from "../api";
import TodoPanel from "./TodoPanel.vue";
import InboxCard from "./InboxCard.vue";
import StatsView from "./StatsView.vue";
import { canWatchGreen, toggleWatchGreen, watchedGreen } from "../greenWatch";

const props = defineProps<{
  target: Target;
  config: Config;
  runs: Run[];
  mode: "dashboard" | "stats";
  linkProblem: string | null;
}>();
const emit = defineEmits<{ "run-started": [run: Run]; "open-settings": [start?: string]; "open-run": [id: string]; "select-target": [id: string]; "update:mode": [mode: "dashboard" | "stats"] }>();

// A sector not yet linked to AppSignal still gets the card, pointing at the
// setting, as soon as there is an AppSignal input to link.
const appsignalUnlinked = computed(
  () =>
    !props.target.appsignalInputId &&
    props.config.inputs.some((i) => i.source.kind === "feed" && i.source.url.includes("appsignal.com")),
);

const overview = cached<Overview | null>(() => `overview:${props.target.id}`, null);
const bumps = cached<Item[] | null>(() => `bumps:${props.target.id}`, null);
const localRepos = cached<LocalRepo[]>(() => `local:${props.target.id}`, []);
const heroImage = ref<string | null>(null);
const heroStyle = computed(() => (heroImage.value ? { "--hero-image": `url("${heroImage.value}")` } : {}));
watch(
  () => [props.target.id, props.target.headerImage, props.config.headerImage],
  async () => {
    const id = props.target.id;
    const image = await api.headerImage(id).catch(() => null);
    if (id === props.target.id) heroImage.value = image;
  },
  { immediate: true },
);

const googleConnected = ref(false);
const hasCalendar = computed(() => googleConnected.value || !!props.config.calendarUrl?.trim());
const calendar = cached<{ events: CalendarEvent[]; error: string | null }>(() => "calendar", { events: [], error: null });
const loading = ref(false);
const error = ref<string | null>(null);
const asking = ref<{ item: Item | null; inbox?: InboxItem; repo: string; prompt: string } | null>(null);
const starting = ref(false);
const startError = ref<string | null>(null);
let unlisten: UnlistenFn | undefined;
let unlistenSessions: UnlistenFn | undefined;

// Shipped first: those are what the next release already carries.
const nextRelease = computed(() => {
  const repos = overview.value?.nextRelease ?? [];
  return {
    items: repos.flatMap((r) => [...r.shipped, ...r.inProgress]),
    shipped: new Set(repos.flatMap((r) => r.shipped.map((i) => i.url))),
    since: repos.map((r) => (repos.length > 1 ? `${r.repo.split("/")[1]} since ${r.sinceTag}` : `since ${r.sinceTag}`)).join(" · "),
  };
});

function needsAction(i: Item) {
  return checksFailing(i) || i.mergeable === "CONFLICTING" || i.reviewDecision === "CHANGES_REQUESTED";
}

// Ready to merge on top, then what needs fixing, then the rest.
const prRank = (i: Item) => (readyToMerge(i) ? 0 : needsAction(i) ? 1 : 2);

const inboxCards = computed(() =>
  props.target.inboxInputIds.flatMap((id) => props.config.inputs.filter((i) => i.id === id)),
);
const inboxCounts = reactive<Record<string, number>>({});

// `hint` explains the card on hover; `note` is data worth showing in the header.
type Section = { key: string; title: string; hint: string; note?: string; items: Item[]; error?: string | null; mixedKinds?: boolean };
type Card =
  | { key: string; type: "errors" }
  | { key: string; type: "inbox"; input: Config["inputs"][number] }
  | { key: string; type: "todos" }
  | { key: string; type: "runs" }
  | { key: string; type: "epics" }
  | { key: string; type: "milestones" }
  | { key: string; type: "local" }
  | { key: string; type: "today" }
  | { key: string; type: "section"; s: Section };

// Cards keep their place on every poll so you can find them without looking:
// what needs you on the left, reference lists on the right.
const columns = computed<Card[][]>(() => {
  const o = overview.value;
  const section = (s: Section): Card => ({
    key: s.key,
    type: "section",
    s: { ...s, mixedKinds: new Set(s.items.map((i) => i.kind)).size > 1 },
  });
  const left: Card[] = [];
  const right: Card[] = [
    ...(hasCalendar.value ? [{ key: "today", type: "today" } as Card] : []),
    { key: "todos", type: "todos" },
  ];
  if (o?.errors || o?.errorsError || appsignalUnlinked.value) left.push({ key: "errors", type: "errors" });
  if (!o) return [left, right];
  left.push(
    section({
      key: "reviews",
      title: "Reviews",
      hint: "PRs waiting on your review, then ones you reviewed or commented on that moved on since",
      items: [...o.reviews, ...(o.rereviews ?? [])],
    }),
    section({
      key: "myPrs",
      title: "Your pull requests",
      hint: "Open PRs you authored; ready to merge first, then failing, conflicting or with changes requested",
      items: [...o.myPrs].sort((a, b) => prRank(a) - prRank(b)),
    }),
    section({ key: "mentioned", title: "Mentions", hint: "Mentions you have not answered yet", items: o.mentioned }),
    ...inboxCards.value.map((input): Card => ({ key: input.id, type: "inbox", input })),
    section({ key: "assigned", title: "Assigned to you", hint: "Open issues on your plate", items: o.assigned }),
    { key: "runs", type: "runs" },
  );
  if (o.nextRelease.length)
    right.push(section({
        key: "nextRelease",
        title: "Next release",
        hint: "Shipped since the last release tag, then open PRs",
        note: nextRelease.value.since,
        items: nextRelease.value.items,
      }));
  if (o.milestones?.length) right.push({ key: "milestones", type: "milestones" });
  if (o.epics?.length) right.push({ key: "epics", type: "epics" });
  if (bumps.value?.length)
    right.push(section({ key: "bumps", title: "Dependency bumps", hint: "Open Dependabot PRs; check one with Claude", items: bumps.value }));
  right.push(
    ...(o.views.length
      ? o.views.map((v) => section({ key: v.id, title: v.title, hint: v.query, items: v.items, error: v.error }))
      : [section({ key: "unassigned", title: "Unassigned issues", hint: "Open issues nobody has picked up", items: o.unassigned })]),
  );
  if (localRepos.value.length) right.push({ key: "local", type: "local" });
  return [left, right];
});

type NowEntry = { text: string; title: string; target: string } | { text: string; title: string; run: string };
type NowGroup = { label: string; cls: "bad" | "warn" | "ok" | "info"; card: string; entries: NowEntry[] };
const NOW_MAX = 3;
const BLOCKED_RUN_DAYS = 2;

const prEntry = (i: Item): NowEntry => ({ text: `#${i.number}`, title: `${i.repo}#${i.number} ${i.title}`, target: i.url });

// Everything that needs you, most urgent first, across the cards.
const nowGroups = computed<NowGroup[]>(() => {
  const o = overview.value;
  const since = Date.now() - BLOCKED_RUN_DAYS * 86_400_000;
  const blocked = props.runs.filter(
    (r) =>
      r.targetId === props.target.id &&
      r.denials.length &&
      r.status !== "running" &&
      r.status !== "queued" &&
      Date.parse(r.finishedAt ?? r.createdAt) > since,
  );
  const mine = o?.myPrs ?? [];
  const groups: NowGroup[] = [
    {
      label: "Run blocked",
      cls: "bad",
      card: "",
      entries: blocked.map((r) => ({
        text: r.number ? `#${r.number}` : r.repo.split("/")[1],
        title: `${r.repo}: ${r.prompt.slice(0, 120)}\n${r.denials.length} tool call(s) need approval`,
        run: r.id,
      })),
    },
    {
      label: "New errors",
      cls: "bad",
      card: "errors",
      entries: (o?.errors?.incidents ?? [])
        .filter((e) => e.new)
        .map((e) => ({ text: `#${e.number}`, title: `${e.name}${e.message ? `: ${e.message}` : ""}`, target: `error:${e.number}` })),
    },
    {
      label: "Main red",
      cls: "bad",
      card: "myPrs",
      entries: (o?.merged ?? [])
        .filter((m) => m.status === "red")
        .map((m) => ({ text: `#${m.number}`, title: `${m.repo}#${m.number} ${m.title} turned the default branch red`, target: `merged:${m.url}` })),
    },
    { label: "Checks failing", cls: "bad", card: "myPrs", entries: mine.filter(checksFailing).map(prEntry) },
    { label: "Conflict", cls: "bad", card: "myPrs", entries: mine.filter((i) => i.mergeable === "CONFLICTING").map(prEntry) },
    {
      label: "Changes requested",
      cls: "warn",
      card: "myPrs",
      entries: mine.filter((i) => i.reviewDecision === "CHANGES_REQUESTED").map(prEntry),
    },
    { label: "Ready to merge", cls: "ok", card: "myPrs", entries: mine.filter(readyToMerge).map(prEntry) },
    { label: "Review", cls: "info", card: "reviews", entries: (o?.reviews ?? []).map(prEntry) },
    { label: "Re-review", cls: "info", card: "reviews", entries: (o?.rereviews ?? []).map(prEntry) },
    { label: "Mentions", cls: "info", card: "mentioned", entries: (o?.mentioned ?? []).map(prEntry) },
    ...inboxCards.value.map(
      (input): NowGroup => ({
        label: input.label,
        cls: "info",
        card: input.id,
        entries: inboxCounts[input.id] ? [{ text: `${inboxCounts[input.id]}×`, title: `Open items from ${input.label}`, target: `card:${input.id}` }] : [],
      }),
    ),
  ];
  return groups
    .filter((g) => g.entries.length)
    .map((g) =>
      g.entries.length > NOW_MAX && g.card
        ? { ...g, entries: [{ text: `${g.entries.length}×`, title: g.entries.map((e) => e.title).join("\n"), target: `card:${g.card}` }] }
        : g,
    );
});

function jump(entry: NowEntry) {
  if ("run" in entry) return emit("open-run", entry.run);
  const node = entry.target.startsWith("card:")
    ? document.getElementById(`card-${entry.target.slice(5)}`)
    : document.querySelector(`[data-key="${CSS.escape(entry.target)}"]`);
  if (!node) return;
  node.scrollIntoView({ behavior: matchMedia("(prefers-reduced-motion: reduce)").matches ? "auto" : "smooth", block: "center" });
  node.classList.remove("flash");
  void (node as HTMLElement).offsetWidth;
  node.classList.add("flash");
  setTimeout(() => node.classList.remove("flash"), 1800);
}


// Click a card's heading to see it full screen; Esc or the backdrop closes it.
const expanded = ref<string | null>(null);
function toggleExpand(e: MouseEvent) {
  const el = e.target as HTMLElement;
  if (el.closest("button, input, select, a, label, textarea")) return;
  const key = el.closest("h2")?.closest<HTMLElement>(".card-wrap")?.dataset.card;
  if (key) expanded.value = expanded.value === key ? null : key;
}

// Card list heights the person dragged, kept across sectors and restarts.
const HEIGHTS_KEY = "sentinel-card-heights";
const heights = reactive<Record<string, number>>(JSON.parse(localStorage.getItem(HEIGHTS_KEY) ?? "{}"));
const cardStyle = (card: Card) => (heights[card.key] ? { "--list-h": `${heights[card.key]}px` } : {});
function startResize(e: PointerEvent, key: string) {
  const list = (e.currentTarget as HTMLElement).parentElement?.querySelector("ul");
  if (!list) return;
  e.preventDefault();
  const startY = e.clientY;
  const startH = list.getBoundingClientRect().height;
  const move = (m: PointerEvent) => (heights[key] = Math.max(120, Math.round(startH + m.clientY - startY)));
  const up = () => {
    window.removeEventListener("pointermove", move);
    window.removeEventListener("pointerup", up);
    localStorage.setItem(HEIGHTS_KEY, JSON.stringify(heights));
  };
  window.addEventListener("pointermove", move);
  window.addEventListener("pointerup", up);
}
function resetHeight(key: string) {
  delete heights[key];
  localStorage.setItem(HEIGHTS_KEY, JSON.stringify(heights));
}

// A repo sector names its only repo in the header already.
const showRepoBadge = computed(() => !props.target.scope.includes("/"));
const repoLabel = (repo: string) => repo.split("/")[1] ?? repo;

const MERGED: Record<MergedPr["status"], { cls: string; text: string; title: string }> = {
  red: { cls: "bad", text: "broke main", title: "The merge commit's checks failed, the commit before passed, and the branch has not been green since" },
  alreadyRed: { cls: "warn", text: "was red", title: "The merge commit's checks failed, but so did the commit before" },
  fixed: { cls: "ok", text: "green again", title: "The merge commit's checks failed; the branch is green again" },
  pending: { cls: "warn", text: "CI running", title: "Checks on the merge commit are still running" },
  green: { cls: "ok", text: "green", title: "Checks on the merge commit passed" },
};

const now = ref(Date.now());
const clock = setInterval(() => (now.value = Date.now()), 30_000);
const MIN_FREE_MINUTES = 30;
const hhmm = (iso: string | number) => new Date(iso).toLocaleTimeString([], { hour: "2-digit", minute: "2-digit" });
const minutesUntil = (t: number) => Math.round((t - now.value) / 60_000);
const span = (m: number) => (m >= 60 ? `${Math.floor(m / 60)} h${m % 60 ? ` ${m % 60} min` : ""}` : `${m} min`);

// What the day still holds: the meeting you're in, the next one, and the
// free blocks between now and the end of the workday.
const today = computed(() => {
  const timed = calendar.value.events.filter((e) => !e.allDay);
  const current = timed.find((e) => Date.parse(e.start) <= now.value && Date.parse(e.end) > now.value) ?? null;
  const next = timed.find((e) => Date.parse(e.start) > now.value) ?? null;
  const [h, m] = (props.config.workdayEnd || "18:00").split(":").map(Number);
  const end = new Date(now.value);
  end.setHours(h, m || 0, 0, 0);
  const free: { from: number; to: number }[] = [];
  let cursor = now.value;
  for (const e of timed) {
    const s = Date.parse(e.start);
    const f = Date.parse(e.end);
    if (f <= cursor) continue;
    if (s > cursor) free.push({ from: cursor, to: Math.min(s, end.getTime()) });
    cursor = Math.max(cursor, f);
  }
  if (cursor < end.getTime()) free.push({ from: cursor, to: end.getTime() });
  const blocks = free.filter((b) => b.to - b.from >= MIN_FREE_MINUTES * 60_000);
  const freeMinutes = Math.round(blocks.reduce((sum, b) => sum + (b.to - b.from), 0) / 60_000);
  return { current, next, blocks, freeMinutes };
});

// Deleting asks twice: the first click arms the button for a few seconds.
const armedDelete = ref<string | null>(null);
const deleting = ref<string | null>(null);
const localNote = ref<string | null>(null);
async function deleteGone(r: LocalRepo) {
  if (armedDelete.value !== r.repo) {
    armedDelete.value = r.repo;
    setTimeout(() => armedDelete.value === r.repo && (armedDelete.value = null), 4000);
    return;
  }
  armedDelete.value = null;
  deleting.value = r.repo;
  try {
    const gone = await api.deleteGoneBranches(props.target.id, r.repo, r.gone.map((b) => b.name));
    localNote.value = `${repoLabel(r.repo)}: deleted ${gone.length} branch${gone.length === 1 ? "" : "es"}`;
    localRepos.value = await api.localRepos(props.target.id);
  } catch (e) {
    localNote.value = String(e);
  } finally {
    deleting.value = null;
  }
}

const MILESTONE_ISSUES = 5;
const expandedMilestones = reactive(new Set<string>());
const milestoneDue = (m: { dueOn: string | null }) => {
  if (!m.dueOn) return "no due date";
  const days = Math.round((Date.parse(m.dueOn) - Date.now()) / 86_400_000);
  return days < 0 ? `${-days}d overdue` : days === 0 ? "due today" : `due in ${days}d`;
};
const percent = (done: number, total: number) => (total ? Math.round((done / total) * 100) : 0);

// Epics grouped by their project Status, in the order the statuses first appear.
const epicGroups = computed(() => {
  const groups = new Map<string, Item[]>();
  for (const e of overview.value?.epics ?? []) {
    const status = e.projects?.find((p) => p.status)?.status ?? "No status";
    groups.set(status, [...(groups.get(status) ?? []), e]);
  }
  return [...groups].sort(([a], [b]) => Number(a === "No status") - Number(b === "No status"));
});

const RUN_RECENT_HOURS = 24;
const RUN_MAX = 8;
const runStatusClass = (s: Run["status"]) =>
  ({ done: "ok", failed: "bad", running: "info", queued: "info", stopped: "warn", interrupted: "warn" })[s];
const runBlocked = (r: Run) => r.denials.length > 0 && r.status !== "running" && r.status !== "queued";
const finishedSince = (r: Run, ms: number) => Date.parse(r.finishedAt ?? r.createdAt) > Date.now() - ms;
// This sector's runs: active and blocked ones first, then what finished in the last day.
const sectorRuns = computed(() => {
  const rank = (r: Run) =>
    r.status === "running" || r.status === "queued" ? 0 : runBlocked(r) && finishedSince(r, BLOCKED_RUN_DAYS * 86_400_000) ? 1 : 2;
  return props.runs
    .filter((r) => r.targetId === props.target.id && (rank(r) < 2 || finishedSince(r, RUN_RECENT_HOURS * 3_600_000)))
    .sort((a, b) => rank(a) - rank(b) || b.createdAt.localeCompare(a.createdAt))
    .slice(0, RUN_MAX);
});

const PROMPT = {
  review: "Review this pull request. Point out bugs and risky changes, with file:line references.",
  fixCi: "Fix the failing CI checks on this PR and push the fix to its branch.",
  address: "Address the unresolved review comments on this PR and push the changes.",
};

// The one next step a row's state calls for, started without the dialog.
function quickAction(i: Item, card: string) {
  if (i.kind !== "pr") return null;
  if (card === "myPrs" && checksFailing(i))
    return { label: "Fix CI", prompt: PROMPT.fixCi, title: "Start a Claude run that fixes the failing checks and pushes to the PR branch" };
  if (card === "myPrs" && i.reviewDecision === "CHANGES_REQUESTED")
    return { label: "Address review", prompt: PROMPT.address, title: "Start a Claude run that addresses the review comments and pushes" };
  if (card === "bumps")
    return {
      label: "Check bump",
      prompt: "Check this dependency update: read the changelog for breaking changes, check how we use the package, and say whether it is safe to merge.",
      title: "Start a Claude run that checks this update; nothing is merged or posted",
    };
  if (card === "reviews")
    return { label: "Review", prompt: PROMPT.review, title: "Start a Claude run that reviews this PR locally; nothing is posted to GitHub" };
  return null;
}

const quickStarting = ref<string | null>(null);

const terminalSessions = ref<TerminalSession[]>([]);

async function loadSessions() {
  terminalSessions.value = await api.terminalSessions(props.target.id).catch(() => []);
}

const sameRepo = (a: string, b: string) => a.toLowerCase() === b.toLowerCase();

function sessionFor(repo: string, number: number | null) {
  return terminalSessions.value.find((s) => sameRepo(s.repo, repo) && s.number === number) ?? null;
}

// Runs on the item that can still be picked up: running, or with their worktree in place. Newest first.
function openRunsFor(repo: string, number: number | null) {
  return props.runs.filter(
    (r) =>
      r.targetId === props.target.id &&
      sameRepo(r.repo, repo) &&
      r.number === number &&
      (r.worktree || r.status === "running" || r.status === "queued"),
  );
}

function quickRun(i: Item, prompt: string) {
  return openRunsFor(i.repo, i.number).find((r) => r.prompt === prompt) ?? null;
}

// What the Claude button picks up instead of a new prompt: a running run,
// then a terminal session, then a finished run whose worktree is still there.
function resumable(i: Item): { kind: "run"; id: string } | { kind: "terminal" } | null {
  const runs = openRunsFor(i.repo, i.number);
  const active = runs.find((r) => r.status === "running" || r.status === "queued");
  if (active) return { kind: "run", id: active.id };
  if (sessionFor(i.repo, i.number)) return { kind: "terminal" };
  return runs[0] ? { kind: "run", id: runs[0].id } : null;
}

const resuming = ref<string | null>(null);

async function claude(i: Item) {
  const r = resumable(i);
  if (!r) return ask(i);
  if (r.kind === "run") return emit("open-run", r.id);
  resuming.value = i.url;
  error.value = null;
  try {
    await api.startTerminal(props.target.id, i.repo, i.number, "");
  } catch (e) {
    error.value = String(e);
  } finally {
    resuming.value = null;
  }
}

function claudeTitle(i: Item) {
  const runs = openRunsFor(i.repo, i.number).length;
  const session = sessionFor(i.repo, i.number);
  const parts = [
    runs ? `${runs} open run${runs === 1 ? "" : "s"}` : "",
    session ? `a ${terminalName(props.config.terminal)} session` : "",
  ].filter(Boolean);
  const r = resumable(i);
  if (!r) return "Start a Claude run on this item";
  const action = r.kind === "run" ? "Opens the latest run" : `Reopens the session in ${terminalName(props.config.terminal)}`;
  return `Has ${parts.join(" and ")}. ${action}; + starts something new`;
}

async function startQuick(i: Item, prompt: string) {
  const existing = quickRun(i, prompt);
  if (existing) {
    emit("open-run", existing.id);
    return;
  }
  if (quickStarting.value) return;
  quickStarting.value = i.url;
  error.value = null;
  try {
    emit("run-started", await api.startRun(props.target.id, i.repo, i.number, prompt));
  } catch (e) {
    error.value = String(e);
  } finally {
    quickStarting.value = null;
  }
}

const presets = computed(() => {
  if (asking.value?.inbox) return inboxPresets;
  const item = asking.value?.item;
  if (!item) return ["Summarise what is going on in this repository right now."];
  if (item.kind === "pr" && item.author === "dependabot")
    return [
      "Check this dependency update: read the changelog for breaking changes, check how we use the package, and say whether it is safe to merge.",
      "Fix what breaks with this dependency update and push the fix to its branch.",
    ];
  if (item.kind === "pr")
    return [
      PROMPT.review,
      PROMPT.fixCi,
      PROMPT.address,
    ];
  return [
    "Triage this issue: is it clear, reproducible, and where in the code would the fix go?",
    "Implement this issue on a new branch, run the relevant tests, push and open a draft PR.",
  ];
});

// The app's GitHub link problem and this page's own load error, once each.
const notices = computed(() => {
  const texts = [props.linkProblem, error.value ? githubProblem(error.value, "scan") : null].filter(
    (t): t is string => !!t,
  );
  return [...new Set(texts)].map((text) => ({ text, warn: isRateLimit(text) }));
});

type Source = "overview" | "bumps" | "local" | "calendar";
const SOURCE_LABELS: Record<Source, string> = {
  overview: "reviews, pull requests and issues",
  bumps: "dependency bumps",
  local: "local checkouts",
  calendar: "calendar",
};
const refreshing = reactive<Record<Source, boolean>>({ overview: false, bumps: false, local: false, calendar: false });
const fetched = reactive<Record<Source, boolean>>({ overview: false, bumps: false, local: false, calendar: false });
const syncing = computed(() => (Object.keys(refreshing) as Source[]).filter((k) => refreshing[k]).map((k) => SOURCE_LABELS[k]));

async function track<T>(source: Source, work: Promise<T>): Promise<T> {
  refreshing[source] = true;
  try {
    return await work;
  } finally {
    refreshing[source] = false;
    fetched[source] = true;
  }
}

// Each source lands on its own, so a slow one doesn't hold back the others.
async function load() {
  loading.value = true;
  const id = props.target.id;
  await Promise.all([
    track("overview", api.getOverview(id))
      .then((o) => {
        overview.value = o;
        error.value = null;
      })
      .catch((e) => (error.value = String(e))),
    track("bumps", api.getDependabot(id).catch(() => null)).then((b) => (bumps.value = b)),
    track("local", api.localRepos(id).catch(() => [])).then((l) => (localRepos.value = l)),
    hasCalendar.value
      ? track(
          "calendar",
          api
            .calendarToday()
            .then((events) => (calendar.value = { events, error: null }))
            .catch((e) => (calendar.value = { events: calendar.value.events, error: String(e) })),
        )
      : null,
  ]);
  loading.value = false;
}

const bootSteps = computed(() =>
  (["overview", "bumps", "local", ...(hasCalendar.value ? ["calendar"] : [])] as Source[]).map((key) => ({
    key,
    label: SOURCE_LABELS[key].charAt(0).toUpperCase() + SOURCE_LABELS[key].slice(1),
  })),
);

function cardSource(card: Card): Source | null {
  if (card.type === "section") return card.s.key === "bumps" ? "bumps" : "overview";
  if (card.type === "errors" || card.type === "milestones" || card.type === "epics") return "overview";
  if (card.type === "local") return "local";
  if (card.type === "today") return "calendar";
  return null;
}

function cardRefreshing(card: Card) {
  const source = cardSource(card);
  return !!source && refreshing[source];
}

function ask(item: Item | null) {
  startError.value = null;
  const repo = item?.repo ?? (props.target.scope.includes("/") ? props.target.scope : Object.keys(props.target.repoPaths)[0] ?? "");
  asking.value = { item, repo, prompt: "" };
  nextTick(() => document.querySelector<HTMLTextAreaElement>(".ask textarea")?.focus({ preventScroll: true }));
}

function askInbox(item: InboxItem) {
  ask(null);
  if (!asking.value) return;
  asking.value.inbox = item;
  asking.value.prompt = inboxPresets[1];
}

// The item's full record, discussion included, rides along with the request.
async function inboxContext() {
  const inbox = asking.value?.inbox;
  if (!inbox) return undefined;
  const context = await api.inboxContext(inbox.id);
  await api.setInboxState([inbox.id], { read: true });
  return context;
}

function investigate(incident: ErrorIncident) {
  ask(null);
  if (!asking.value) return;
  asking.value.prompt = [
    `Investigate AppSignal incident #${incident.number}: ${incident.name}${incident.message ? ` — ${incident.message}` : ""}.`,
    incident.action ? `It happens in ${incident.action} (${incident.namespace ?? "unknown namespace"}).` : "",
    overview.value?.errors?.deploy
      ? `It occurred ${incident.inDeploy} times since the current deploy${incident.new ? ", which introduced it" : ""}.`
      : `It is open and occurred ${incident.total} times.`,
    incident.url ? `AppSignal: ${incident.url}` : "",
    "Find the cause in the code and propose a fix; open a draft PR if the fix is clear.",
  ]
    .filter(Boolean)
    .join(" ");
}

async function start() {
  if (!asking.value || starting.value || !asking.value.prompt.trim() || !asking.value.repo.includes("/")) return;
  starting.value = true;
  startError.value = null;
  try {
    const { item, repo, prompt } = asking.value;
    const run = await api.startRun(props.target.id, repo, item?.number ?? null, prompt, await inboxContext());
    asking.value = null;
    emit("run-started", run);
  } catch (e) {
    startError.value = String(e);
  } finally {
    starting.value = false;
  }
}

async function startInTerminal() {
  if (!asking.value || starting.value || !asking.value.repo.includes("/")) return;
  starting.value = true;
  startError.value = null;
  try {
    const { item, repo, prompt } = asking.value;
    const context = await inboxContext();
    await api.startTerminal(props.target.id, repo, item?.number ?? null, [prompt.trim(), context].filter(Boolean).join("\n\n"));
    asking.value = null;
    await loadSessions();
  } catch (e) {
    startError.value = String(e);
  } finally {
    starting.value = false;
  }
}

function checkoutOf(repo: string): string | null {
  const key = Object.keys(props.target.repoPaths).find((k) => k.toLowerCase() === repo.toLowerCase());
  return key ? props.target.repoPaths[key].path : null;
}

// Only states that ask for attention; green checks and a pending review are the quiet default.
function stateBadges(i: Item) {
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

const LABEL_MAX = 2;

const onKey = (e: KeyboardEvent) => {
  if (e.key === "Escape") expanded.value = null;
};
onMounted(async () => {
  window.addEventListener("keydown", onKey);
  googleConnected.value = !!(await api.googleStatus().catch(() => null));
  await Promise.all([load(), loadSessions()]);
  unlisten = await on("poll-done", () => {
    load();
    loadSessions();
  });
  unlistenSessions = await on("terminal-sessions-changed", loadSessions);
});
onUnmounted(() => {
  clearInterval(clock);
  window.removeEventListener("keydown", onKey);
  unlisten?.();
  unlistenSessions?.();
});
</script>

<template>
  <div class="page">
    <header class="head hero" :style="heroStyle">
      <div class="row hero-top">
      <nav v-if="config.targets.length > 1" class="sector-tabs" aria-label="Sectors">
        <button
          v-for="(t, ti) in config.targets"
          :key="t.id"
          :class="{ on: t.id === target.id }"
          :aria-current="t.id === target.id ? 'page' : undefined"
          :title="ti < 9 ? `${t.scope} · ⌘${ti + 1}` : t.scope"
          @click="t.id !== target.id && emit('select-target', t.id)"
        >
          {{ t.label || t.scope || "Untitled" }}
        </button>
      </nav>
      <span class="spacer" />
      <div class="mode-switch" role="tablist" aria-label="View">
        <button role="tab" :aria-selected="mode === 'dashboard'" :class="{ on: mode === 'dashboard' }" @click="emit('update:mode', 'dashboard')">
          Dashboard
        </button>
        <button role="tab" :aria-selected="mode === 'stats'" :class="{ on: mode === 'stats' }" @click="emit('update:mode', 'stats')">
          Stats
        </button>
      </div>
      </div>
      <div class="row hero-main">
        <div>
          <div class="hud-label">Sector // {{ target.scope.includes("/") ? "repository" : "organization" }}</div>
          <h1><span class="glyph">◈</span>{{ target.label || target.scope }}</h1>
          <span class="hud-label">{{ target.scope }}<template v-if="target.repos?.length"> · {{ target.repos.length }} selected repo{{ target.repos.length === 1 ? "" : "s" }}</template><template v-if="syncing.length"> · <span class="syncing">syncing {{ syncing.join(", ") }}</span></template><template v-else-if="overview"> · synced {{ timeAgo(overview.fetchedAt) }} ago</template></span>
        </div>
        <span class="spacer" />
        <template v-if="mode === 'dashboard'">
          <button @click="ask(null)">Ask Claude…</button>
          <button :disabled="loading" @click="load">{{ loading ? "Loading…" : "Refresh" }}</button>
        </template>
      </div>
    </header>

    <StatsView v-if="mode === 'stats'" :target="target" />
    <template v-else>
    <div v-if="asking" class="ask panel">
      <div class="row">
        <strong v-if="asking.item">{{ asking.item.repo }}#{{ asking.item.number }} — {{ asking.item.title }}</strong>
        <template v-else-if="asking.inbox">
          <strong class="inbox-title">Claude on: {{ asking.inbox.title || asking.inbox.body.slice(0, 80) }}</strong>
          <input v-model="asking.repo" placeholder="owner/repo" class="repo-input" />
        </template>
        <template v-else>
          <strong>Repository</strong>
          <input v-model="asking.repo" placeholder="owner/repo" class="repo-input" />
        </template>
        <span class="spacer" />
        <button @click="asking = null">Cancel</button>
      </div>
      <div v-if="asking.item && openRunsFor(asking.item.repo, asking.item.number).length" class="open-runs">
        <span class="hud-label">Open runs</span>
        <button
          v-for="r in openRunsFor(asking.item.repo, asking.item.number)"
          :key="r.id"
          class="open-run"
          :title="r.prompt"
          @click="emit('open-run', r.id); asking = null"
        >
          <span class="badge" :class="{ info: r.status === 'running' || r.status === 'queued' }">{{ r.status }}</span>
          <span class="open-run-text">{{ r.prompt }}</span>
          <span class="muted">{{ timeAgo(r.createdAt) }} ago</span>
        </button>
      </div>
      <div class="presets">
        <button v-for="p in presets" :key="p" class="preset" @click="asking.prompt = p">{{ p }}</button>
      </div>
      <textarea v-model="asking.prompt" placeholder="What should Claude do?" rows="3" @keydown="enterToSend($event, start)" />
      <div v-if="startError" class="error">{{ startError }}</div>
      <div class="row">
        <span class="muted small">
          Runs as {{ target.claudeConfigDir || "the default Claude account" }} · {{ target.permissionMode }} ·
          {{ checkoutOf(asking.repo) ? `worktree of ${checkoutOf(asking.repo)}` : "no checkout configured, Sentinel clones it" }}
        </span>
        <span class="spacer" />
        <button
          :disabled="starting || !asking.repo.includes('/')"
          :title="
            sessionFor(asking.repo, asking.item?.number ?? null)
              ? 'Reopen the conversation you started here, in its worktree. What you typed above is sent as the next message.'
              : 'Open an interactive claude in a new worktree, in your terminal. Nothing is recorded under Runs.'
          "
          @click="startInTerminal"
        >
          {{ sessionFor(asking.repo, asking.item?.number ?? null) ? "Reopen" : "Start" }} in {{ terminalName(config.terminal) }}
        </button>
        <button class="primary" :disabled="starting || !asking.prompt.trim() || !asking.repo.includes('/')" @click="start">
          {{ starting ? "Starting…" : "Start run" }}
        </button>
      </div>
    </div>

    <div v-for="n in notices" :key="n.text" class="notice" :class="{ warn: n.warn }" role="status">
      <span class="notice-mark" aria-hidden="true">{{ n.warn ? "⏸" : "!" }}</span>
      <span>{{ n.text }}<template v-if="n.warn && overview"> · showing the data from {{ timeAgo(overview.fetchedAt) }} ago</template></span>
    </div>

    <nav v-if="nowGroups.length" class="now panel" aria-label="Needs you now">
      <span class="hud-label now-label">Now</span>
      <span v-for="g in nowGroups" :key="g.label" class="now-group badge" :class="g.cls">
        {{ g.label }}
        <button v-for="(entry, n) in g.entries" :key="n" class="now-jump" :title="entry.title" @click="jump(entry)">
          {{ entry.text }}
        </button>
      </span>
    </nav>

    <div v-if="expanded" class="backdrop" @click="expanded = null" />
    <div v-if="!overview && !error" class="boot" role="status" aria-live="polite">
      <div class="radar" aria-hidden="true">
        <span class="ring r1" />
        <span class="ring r2" />
        <span class="ring r3" />
        <span class="sweep" />
        <span class="blip b1" />
        <span class="blip b2" />
        <span class="blip b3" />
      </div>
      <div class="boot-text">
        <div class="hud-label">Scanning sector // {{ target.label || target.scope }}</div>
        <ul class="boot-steps">
          <li v-for="step in bootSteps" :key="step.key" :class="{ done: fetched[step.key], active: refreshing[step.key] }">
            <span class="boot-mark">{{ fetched[step.key] ? "✓" : "" }}</span>{{ step.label }}
          </li>
        </ul>
      </div>
    </div>
    <div v-else class="cols" @click="toggleExpand">
      <div v-for="(col, c) in columns" :key="c" class="col">
        <div
          v-for="(card, ci) in col"
          :key="card.key"
          class="card-wrap"
          :class="{ expanded: expanded === card.key, refreshing: cardRefreshing(card) }"
          :style="[cardStyle(card), { '--i': ci + c }]"
          :data-card="card.key"
        >
          <section v-if="card.type === 'errors'" id="card-errors" class="card panel">
            <header class="row card-head">
              <h2>
                {{ overview?.errors?.deploy || appsignalUnlinked ? "Errors this release" : "Open errors" }}
              </h2>
              <span class="count" :class="{ zero: !overview?.errors?.incidents.length }">
                {{ overview?.errors?.incidents.length ?? 0 }}
              </span>
              <span class="spacer" />
              <span v-if="overview?.errors?.deploy" class="muted small hint">
                deploy {{ overview.errors.deploy.shortRevision }} · deployed {{ timeAgo(overview.errors.deploy.deployedAt) }} ago
              </span>
              <span v-else-if="overview?.errors && target.appsignalScope !== 'open'" class="muted small hint">
                no deploys reported to AppSignal
              </span>
            </header>
            <div v-if="appsignalUnlinked && !overview?.errors" class="none row">
              <span class="muted">This sector is not linked to an AppSignal input yet.</span>
              <span class="spacer" />
              <button class="nowrap" @click="emit('open-settings', `sector:${target.id}:dashboard`)">Link AppSignal</button>
            </div>
            <p v-else-if="overview?.errorsError" class="error view-error">{{ overview.errorsError }}</p>
            <p v-else-if="!overview?.errors?.incidents.length" class="none muted">
              <template v-if="overview?.errors?.deploy">
                No errors since deploy {{ overview.errors.deploy.shortRevision }}
                <template v-if="overview.errors.deploy.previousShortRevision">
                  · the previous deploy {{ overview.errors.deploy.previousShortRevision }} had
                  {{ overview.errors.deploy.previousExceptionCount ?? 0 }}
                </template>
              </template>
              <template v-else>No open errors</template>
            </p>
            <ul v-else>
              <li v-for="e in overview.errors!.incidents" :key="e.number" class="item" :data-key="`error:${e.number}`">
                <div class="item-main" role="link" tabindex="0" @click="e.url && openUrl(e.url)" @keydown.enter="e.url && openUrl(e.url)">
                  <div class="title">
                    {{ e.name }}
                  </div>
                  <div v-if="e.message" class="muted err-message" :title="e.message">{{ e.message }}</div>
                  <div class="meta muted">
                    <span class="mono">#{{ e.number }}</span> ·
                    <template v-if="overview.errors?.deploy">{{ e.inDeploy }}× this deploy · {{ e.total }} total</template>
                    <template v-else>
                      {{ e.total }}×<template v-if="e.lastOccurredAt"> · last {{ timeAgo(e.lastOccurredAt) }} ago</template>
                    </template>
                    <template v-if="e.action"> · {{ e.action }}</template>
                    <span v-if="e.new" class="badge bad">new</span>
                    <span v-if="e.state === 'WIP'" class="badge warn">in progress</span>
                    <span v-else-if="e.state === 'CLOSED'" class="badge">closed</span>
                    <span v-if="e.namespace" class="badge">{{ e.namespace }}</span>
                  </div>
                </div>
                <button class="ask-btn" title="Start a Claude run to investigate this error" @click="investigate(e)">Claude</button>
              </li>
            </ul>
          </section>
          <InboxCard
            v-else-if="card.type === 'inbox'"
            :id="`card-${card.input.id}`"
            :input="card.input"
            @count="(c) => (inboxCounts[card.input.id] = c)"
            @ask="askInbox"
          />
          <section v-else-if="card.type === 'today'" id="card-today" class="card panel">
            <header class="row card-head">
              <h2>Today</h2>
              <span class="count" :class="{ zero: !calendar.events.length }">{{ calendar.events.length }}</span>
              <span class="spacer" />
              <span class="muted small hint">{{ new Date(now).toLocaleDateString([], { weekday: "long", day: "numeric", month: "long" }) }}</span>
            </header>
            <p v-if="calendar.error" class="error view-error">{{ calendar.error }}</p>
            <div class="today-banner">
              <span v-if="today.current">
                <strong>Now:</strong> {{ today.current.title }} · until {{ hhmm(today.current.end) }}
              </span>
              <span v-else-if="today.next">
                <strong>Next:</strong> {{ today.next.title }} · in {{ span(minutesUntil(Date.parse(today.next.start))) }}
              </span>
              <span v-else>Nothing else today</span>
              <span class="spacer" />
              <span
                v-if="today.freeMinutes"
                class="badge ok"
                :title="today.blocks.map((b) => `${hhmm(b.from)}–${hhmm(b.to)}`).join('\n')"
              >{{ span(today.freeMinutes) }} free until {{ config.workdayEnd || "18:00" }}</span>
            </div>
            <ul v-if="calendar.events.length">
              <li
                v-for="e in calendar.events"
                :key="e.start + e.title"
                class="event"
                :class="{ past: !e.allDay && Date.parse(e.end) <= now, live: today.current === e }"
              >
                <span class="mono event-time">{{ e.allDay ? "all day" : `${hhmm(e.start)}–${hhmm(e.end)}` }}</span>
                <span class="event-title">
                  {{ e.title }}
                  <span v-if="e.location && !e.location.startsWith('http')" class="muted small"> · {{ e.location }}</span>
                </span>
                <button v-if="e.link && !(Date.parse(e.end) <= now)" class="more nowrap" @click="openUrl(e.link)">Join</button>
              </li>
            </ul>
            <p v-else-if="!calendar.error" class="none muted">No events today</p>
          </section>
          <section v-else-if="card.type === 'local'" id="card-local" class="card panel">
            <header class="row card-head">
              <h2 title="Your checkouts: uncommitted work, unpushed branches, branches whose remote is gone">Local repos</h2>
            </header>
            <p v-if="localNote" class="none muted small">{{ localNote }}</p>
            <ul>
              <li v-for="r in localRepos" :key="r.repo" class="group">
                <div class="group-head static">
                  <span class="repo-badge" :title="r.path">{{ repoLabel(r.repo) }}</span>
                  <template v-if="r.error">
                    <span class="error small">{{ r.error }}</span>
                  </template>
                  <template v-else>
                    <span class="mono small">{{ r.branch }}</span>
                    <span v-if="r.dirty" class="badge warn" title="Uncommitted changes in the main checkout">{{ r.dirty }} changed</span>
                    <span v-if="r.behind" class="badge info" :title="`${r.behind} commits behind its upstream`">↓{{ r.behind }}</span>
                    <span v-if="r.ahead" class="badge warn" :title="`${r.ahead} commits not pushed`">↑{{ r.ahead }}</span>
                    <span v-if="!r.dirty && !r.ahead && !r.behind" class="badge ok">clean</span>
                    <span class="spacer" />
                    <button
                      v-if="r.gone.length"
                      class="more nowrap"
                      :class="{ danger: armedDelete === r.repo }"
                      :disabled="deleting === r.repo"
                      :title="r.gone.map((b) => b.name).join('\n')"
                      @click="deleteGone(r)"
                    >
                      {{
                        deleting === r.repo
                          ? "Deleting…"
                          : armedDelete === r.repo
                            ? `Really delete ${r.gone.length}?`
                            : `Delete ${r.gone.length} gone branch${r.gone.length === 1 ? "" : "es"}`
                      }}
                    </button>
                  </template>
                </div>
                <div v-for="b in r.unpushed" :key="b.name" class="sub-row static" :title="`${b.unpushed} commit(s) on no remote`">
                  <span class="mono sub-title">{{ b.name }}</span>
                  <span class="badge warn">{{ b.unpushed }} unpushed</span>
                  <span class="mono muted small">{{ timeAgo(b.committedAt) }} ago</span>
                </div>
              </li>
            </ul>
          </section>
          <section v-else-if="card.type === 'milestones'" id="card-milestones" class="card panel">
            <header class="row card-head">
              <h2 title="Next open milestones by due date; your issues first, then unassigned">Milestones</h2>
              <span class="count">{{ overview?.milestones?.length ?? 0 }}</span>
            </header>
            <ul>
              <li v-for="m in overview?.milestones ?? []" :key="m.url" class="group">
                <div class="group-head" role="link" tabindex="0" @click="openUrl(m.url)" @keydown.enter="openUrl(m.url)">
                  <span v-if="showRepoBadge" class="repo-badge" :title="m.repo">{{ repoLabel(m.repo) }}</span>
                  <strong class="group-title">{{ m.title }}</strong>
                  <span class="spacer" />
                  <span class="mono muted small">{{ milestoneDue(m) }}</span>
                  <span class="progress" :title="`${m.closed} of ${m.open + m.closed} closed`">
                    <span :style="{ width: percent(m.closed, m.open + m.closed) + '%' }" />
                  </span>
                  <span class="mono small">{{ m.closed }}/{{ m.open + m.closed }}</span>
                </div>
                <div
                  v-for="i in expandedMilestones.has(m.url) ? m.issues : m.issues.slice(0, MILESTONE_ISSUES)"
                  :key="i.url"
                  class="sub-row"
                  :data-key="i.url"
                  role="link"
                  tabindex="0"
                  @click="openUrl(i.url)"
                  @keydown.enter="openUrl(i.url)"
                >
                  <span class="mono muted">#{{ i.number }}</span>
                  <span class="sub-title">{{ i.title }}</span>
                  <span v-if="i.issueType" class="badge info">{{ i.issueType }}</span>
                  <span class="muted small">{{ i.assignees.join(", ") || "unassigned" }}</span>
                </div>
                <button
                  v-if="m.issues.length > MILESTONE_ISSUES"
                  class="more"
                  @click="expandedMilestones.has(m.url) ? expandedMilestones.delete(m.url) : expandedMilestones.add(m.url)"
                >
                  {{ expandedMilestones.has(m.url) ? "show fewer" : `${m.open - MILESTONE_ISSUES} more` }}
                </button>
              </li>
            </ul>
          </section>
          <section v-else-if="card.type === 'epics'" id="card-epics" class="card panel">
            <header class="row card-head">
              <h2 title="Open epics by project status, with their sub-issues">Epics</h2>
              <span class="count">{{ overview?.epics?.length ?? 0 }}</span>
            </header>
            <ul>
              <li v-for="[status, epics] in epicGroups" :key="status" class="group">
                <div class="group-head static">
                  <span class="badge info">{{ status }}</span>
                  <span class="muted small">{{ epics.length }}</span>
                </div>
                <div
                  v-for="e in epics"
                  :key="e.url"
                  class="sub-row"
                  :data-key="e.url"
                  role="link"
                  tabindex="0"
                  @click="openUrl(e.url)"
                  @keydown.enter="openUrl(e.url)"
                >
                  <span v-if="showRepoBadge" class="repo-badge" :title="e.repo">{{ repoLabel(e.repo) }}</span>
                  <span class="sub-title">{{ e.title }}</span>
                  <span class="muted small">{{ e.assignees.join(", ") || e.author }}</span>
                  <template v-if="e.subIssues?.total">
                    <span class="progress" :title="`${e.subIssues.completed} of ${e.subIssues.total} sub-issues done`">
                      <span :style="{ width: percent(e.subIssues.completed, e.subIssues.total) + '%' }" />
                    </span>
                    <span class="mono small">{{ e.subIssues.completed }}/{{ e.subIssues.total }}</span>
                  </template>
                </div>
              </li>
            </ul>
          </section>
          <section v-else-if="card.type === 'runs'" id="card-runs" class="card panel">
            <header class="row card-head">
              <h2 title="Running and blocked runs, then the last day's">Claude runs</h2>
              <span class="count" :class="{ zero: !sectorRuns.length }">{{ sectorRuns.length }}</span>
            </header>
            <p v-if="!sectorRuns.length" class="none muted">No runs today</p>
            <ul v-else>
              <li v-for="r in sectorRuns" :key="r.id" class="item" :data-key="`run:${r.id}`">
                <span v-if="showRepoBadge" class="repo-badge" :title="r.repo">{{ repoLabel(r.repo) }}</span>
                <div class="item-main" role="link" tabindex="0" @click="emit('open-run', r.id)" @keydown.enter="emit('open-run', r.id)">
                  <div class="title run-prompt">{{ r.prompt }}</div>
                  <div class="meta muted">
                    <span class="badge" :class="runStatusClass(r.status)">{{ r.status }}</span>
                    <span v-if="runBlocked(r)" class="badge warn">needs approval</span>
                    <span v-if="r.number" class="mono">#{{ r.number }}</span>
                    <span class="mono">{{ timeAgo(r.createdAt) }} ago</span>
                    <span v-if="r.costUsd" class="mono">${{ r.costUsd.toFixed(2) }}</span>
                  </div>
                </div>
              </li>
            </ul>
          </section>
          <TodoPanel
            v-else-if="card.type === 'todos'"
            id="card-todos"
            :config="config"
            :target-id="target.id"
            compact
            @run-started="(r) => emit('run-started', r)"
          />
          <section v-else :id="`card-${card.s.key}`" class="card panel">
            <header class="row card-head">
              <h2 :title="card.s.hint">{{ card.s.title }}</h2>
              <span class="count" :class="{ zero: !card.s.items.length }">{{ card.s.items.length }}</span>
              <span class="spacer" />
              <span v-if="card.s.note" class="muted small hint">{{ card.s.note }}</span>
            </header>
            <p v-if="card.s.error" class="error view-error">{{ card.s.error }}</p>
            <p v-else-if="!card.s.items.length" class="none muted">All clear</p>
            <ul>
              <li v-for="i in card.s.items" :key="i.url" class="item" :data-key="i.url" :class="{ ready: card.s.key === 'myPrs' && readyToMerge(i) }">
                <span v-if="showRepoBadge" class="repo-badge" :title="i.repo">{{ repoLabel(i.repo) }}</span>
                <div class="item-main" role="link" tabindex="0" @click="openUrl(i.url)" @keydown.enter="openUrl(i.url)">
                  <div class="title">
                    <span v-if="card.s.mixedKinds" class="kind" :class="i.kind">{{ i.kind === "pr" ? "PR" : "Issue" }}</span>
                    {{ i.title }}
                  </div>
                  <div class="meta muted">
                    <span class="mono" :title="`${i.repo}#${i.number}`">#{{ i.number }}</span> · {{ i.author }} · <span class="mono">{{ timeAgo(i.updatedAt) }} ago</span>
                    <template v-if="card.s.key === 'nextRelease'">
                      <span v-if="nextRelease.shipped.has(i.url)" class="badge ok">shipped</span>
                      <span v-else class="badge info">PR open</span>
                    </template>
                    <template v-if="i.rereview">
                      <span
                        class="badge warn"
                        :title="`You reviewed or commented ${timeAgo(i.rereview.since)} ago and no new review is requested${i.rereview.verdict === 'CHANGES_REQUESTED' ? '; your last verdict: changes requested' : ''}`"
                      >re-review</span>
                      <span v-if="i.rereview.newCommits" class="badge info" title="New or rewritten commits since your last review or comment">new commits</span>
                      <span v-if="i.rereview.replies" class="badge info" title="Reviews, thread replies and comments by others since your last review or comment">
                        ↩ {{ i.rereview.replies }} repl{{ i.rereview.replies === 1 ? "y" : "ies" }}
                      </span>
                    </template>
                    <span v-if="i.isDraft" class="badge">draft</span>
                    <span v-if="i.issueType" class="badge info">{{ i.issueType }}</span>
                    <span v-for="p in (i.projects ?? []).filter((p) => p.status)" :key="p.number" class="badge">{{ p.status }}</span>
                    <span v-for="b in stateBadges(i)" :key="b.text" class="badge" :class="b.cls" :title="b.title">{{ b.text }}</span>
                    <span v-for="l in i.labels.slice(0, LABEL_MAX)" :key="l.name" class="label" :style="{ '--c': '#' + l.color }">{{ l.name }}</span>
                    <span v-if="i.labels.length > LABEL_MAX" class="muted small" :title="i.labels.slice(LABEL_MAX).map((l) => l.name).join('\n')">
                      +{{ i.labels.length - LABEL_MAX }}
                    </span>
                  </div>
                </div>
                <div class="actions">
                  <button
                    v-if="canWatchGreen(i)"
                    class="watch-btn"
                    :class="{ on: watchedGreen.has(i.url) }"
                    :title="watchedGreen.has(i.url) ? 'Stop waiting for green checks' : 'Notify me once its checks are green'"
                    @click="toggleWatchGreen(i)"
                  >
                    🔔
                  </button>
                  <button
                    v-if="quickAction(i, card.s.key)"
                    class="quick-btn nowrap"
                    :class="{ resume: quickRun(i, quickAction(i, card.s.key)!.prompt) }"
                    :title="
                      quickRun(i, quickAction(i, card.s.key)!.prompt)
                        ? `Open the ${quickAction(i, card.s.key)!.label} run from ${timeAgo(quickRun(i, quickAction(i, card.s.key)!.prompt)!.createdAt)} ago (${quickRun(i, quickAction(i, card.s.key)!.prompt)!.status})`
                        : quickAction(i, card.s.key)!.title
                    "
                    :disabled="!!quickStarting && !quickRun(i, quickAction(i, card.s.key)!.prompt)"
                    @click="startQuick(i, quickAction(i, card.s.key)!.prompt)"
                  >
                    {{
                      quickStarting === i.url
                        ? "Starting…"
                        : quickRun(i, quickAction(i, card.s.key)!.prompt)
                          ? `Open ${quickAction(i, card.s.key)!.label}`
                          : quickAction(i, card.s.key)!.label
                    }}
                  </button>
                  <span class="claude-btns">
                    <button
                      class="ask-btn"
                      :class="{ live: resumable(i) }"
                      :title="claudeTitle(i)"
                      :disabled="resuming === i.url"
                      @click="claude(i)"
                    >
                      {{
                        resuming === i.url
                          ? "Opening…"
                          : resumable(i)?.kind === "run"
                            ? "Open run"
                            : resumable(i)?.kind === "terminal"
                              ? "Resume"
                              : "Claude"
                      }}
                    </button>
                    <button v-if="resumable(i)" class="ask-btn new-btn" title="New Claude prompt for this item" @click="ask(i)">+</button>
                  </span>
                </div>
              </li>
            </ul>
            <div v-if="card.s.key === 'myPrs' && overview?.merged?.length" class="merged">
              <div class="hud-label merged-label">Recently merged · CI on the default branch</div>
              <div
                v-for="m in overview.merged"
                :key="m.url"
                class="item merged-item"
                :class="{ broke: m.status === 'red' }"
                :data-key="`merged:${m.url}`"
                role="link"
                tabindex="0"
                @click="openUrl(m.url)"
                @keydown.enter="openUrl(m.url)"
              >
                <span class="badge" :class="MERGED[m.status].cls" :title="MERGED[m.status].title">{{ MERGED[m.status].text }}</span>
                <span class="merged-title">{{ m.title }}</span>
                <span class="mono muted nowrap">{{ m.repo }}#{{ m.number }} · {{ timeAgo(m.mergedAt) }} ago</span>
              </div>
            </div>
          </section>
          <div
            class="resizer"
            title="Drag to resize · double-click to reset"
            @pointerdown="startResize($event, card.key)"
            @dblclick="resetHeight(card.key)"
          />
        </div>
      </div>
    </div>
    </template>
  </div>
</template>

<style scoped>
.page {
  padding: 24px 28px;
  display: flex;
  flex-direction: column;
  gap: 18px;
}

.head {
  align-items: flex-end;
  padding-bottom: 14px;
  border-bottom: 1px solid var(--border);
}

.hero {
  position: relative;
  margin: -24px -28px 0;
  padding: 24px 28px 34px;
  min-height: 200px;
  border: none;
  border-radius: 0;
  overflow: hidden;
  display: flex;
  flex-direction: column;
  align-items: stretch;
  justify-content: space-between;
  gap: 18px;
}

/* The picture lives on its own layer so it can fade into the page at the bottom. */
.hero::before {
  content: "";
  position: absolute;
  inset: 0;
  background:
    linear-gradient(90deg, rgb(4 8 20 / 88%) 0%, rgb(4 8 20 / 62%) 30%, rgb(4 8 20 / 0%) 55%),
    linear-gradient(270deg, rgb(4 8 20 / 70%) 0%, rgb(4 8 20 / 0%) 25%),
    linear-gradient(0deg, rgb(4 8 20 / 45%) 0%, rgb(4 8 20 / 0%) 60%),
    var(--hero-image, url("../assets/header-space.svg")) center / cover no-repeat,
    #050816;
  mask-image: linear-gradient(to bottom, #000 86%, transparent);
}

.hero-main {
  align-items: flex-end;
}

.hero > * {
  position: relative;
  z-index: 1;
}

.hero::after {
  content: "";
  position: absolute;
  inset: 0;
  background: linear-gradient(105deg, transparent 35%, rgb(160 230 255 / 16%) 48%, rgb(255 255 255 / 22%) 50%, transparent 62%);
  transform: translateX(-100%);
  animation: hero-sweep 0.9s 0.1s cubic-bezier(0.3, 0.6, 0.2, 1);
  pointer-events: none;
}

@keyframes tab-pop {
  from {
    transform: scale(0.85);
    box-shadow: 0 0 0 rgb(111 232 255 / 0%);
  }
}

@keyframes hero-sweep {
  to {
    transform: translateX(100%);
  }
}

.hero-top {
  align-items: flex-start;
  gap: 12px;
}

.mode-switch {
  display: inline-flex;
  flex: none;
  border: 1px solid rgb(160 210 255 / 30%);
  border-radius: 999px;
  background: rgb(4 8 20 / 78%);
  backdrop-filter: blur(8px);
  padding: 2px;
}

.hero .mode-switch button {
  border: none;
  border-radius: 999px;
  background: transparent;
  color: #e6f1ff;
  padding: 3px 14px;
  font-size: 13px;
  font-weight: 600;
  letter-spacing: 0.05em;
  text-shadow: 0 1px 2px rgb(0 0 0 / 70%);
}

.hero .mode-switch button.on {
  color: #04101c;
  text-shadow: none;
  background: #6fe8ff;
}

.sector-tabs {
  display: flex;
  flex-wrap: wrap;
  gap: 6px;
}

.hero .sector-tabs button {
  padding: 5px 14px;
  border-radius: 999px;
  border: 1px solid rgb(160 210 255 / 30%);
  background: rgb(4 8 20 / 78%);
  backdrop-filter: blur(8px);
  color: #e6f1ff;
  font-size: 14px;
  font-weight: 600;
  letter-spacing: 0.05em;
  text-shadow: 0 1px 2px rgb(0 0 0 / 70%);
}

.hero .sector-tabs button:hover:not(:disabled) {
  color: #fff;
  border-color: rgb(160 210 255 / 60%);
  background: rgb(10 18 36 / 88%);
  box-shadow: none;
}

.hero .sector-tabs button.on {
  animation: tab-pop 0.32s cubic-bezier(0.3, 1.6, 0.5, 1);
  color: #04101c;
  text-shadow: none;
  border-color: #6fe8ff;
  background: #6fe8ff;
  box-shadow: 0 0 14px rgb(111 232 255 / 45%);
}

.hero button {
  background: rgb(4 8 20 / 55%);
  backdrop-filter: blur(6px);
}

.hero h1 {
  color: #f2f8ff;
  text-shadow: 0 0 18px rgb(90 220 255 / 45%), 0 2px 6px rgb(0 0 0 / 60%);
}

.hero .glyph {
  color: #6fe8ff;
}

.hero .hud-label {
  color: rgb(214 232 255 / 78%);
  text-shadow: 0 1px 3px rgb(0 0 0 / 70%);
}

h1 {
  margin: 2px 0;
  font-size: 26px;
  letter-spacing: var(--heading-tracking);
  color: var(--heading);
  text-shadow: var(--title-glow);
}

.glyph {
  color: var(--accent);
  margin-right: 10px;
  font-size: 0.8em;
}

h2 {
  margin: 0;
  font-size: 14px;
  color: var(--accent);
}

.small {
  font-size: 12px;
}

.mono {
  font-family: var(--font-mono);
  font-size: 11.5px;
}

/* Sticky, so it opens in view wherever the dashboard is scrolled. */
.ask {
  position: sticky;
  top: 12px;
  z-index: 6;
  padding: 14px;
  display: flex;
  flex-direction: column;
  gap: 10px;
  border-color: var(--accent-dim);
  background: var(--bg-raised);
  backdrop-filter: blur(14px);
  box-shadow: var(--glow), 0 12px 40px rgb(0 0 0 / 45%);
}

.repo-input {
  max-width: 260px;
}

.inbox-title {
  min-width: 0;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}

.presets {
  display: flex;
  flex-wrap: wrap;
  gap: 6px;
}

.preset {
  font-size: 12px;
  text-transform: none;
  letter-spacing: 0.02em;
  padding: 3px 10px;
  color: var(--text);
  border-color: var(--border);
}

.now {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  gap: 8px 10px;
  padding: 10px 14px;
}

.now-label {
  margin-right: 2px;
}

.now-group {
  font-size: 11.5px;
  padding: 2px 4px 2px 8px;
}

.now-jump {
  font-family: var(--font-mono);
  font-size: 11px;
  text-transform: none;
  letter-spacing: 0;
  padding: 0 6px;
  color: inherit;
  border-color: currentcolor;
  background: transparent;
}

.now-jump:hover {
  background: color-mix(in srgb, currentcolor 15%, transparent);
}

.flash {
  animation: flash 1.8s ease-out;
}

@keyframes flash {
  0%,
  30% {
    background: rgb(var(--accent-rgb) / 22%);
  }
  100% {
    background: transparent;
  }
}

.card-wrap {
  position: relative;
  animation: card-in 0.4s calc(var(--i, 0) * 45ms) cubic-bezier(0.2, 0.8, 0.2, 1) both;
}

@keyframes card-in {
  from {
    opacity: 0;
    transform: translateY(10px);
  }
}

/* A scan line runs along the top of a card while its data refreshes. */
.card-wrap.refreshing::before {
  content: "";
  position: absolute;
  top: 0;
  left: 1px;
  right: 1px;
  height: 2px;
  z-index: 3;
  border-radius: 2px;
  background: linear-gradient(90deg, transparent, var(--accent), transparent) no-repeat;
  background-size: 35% 100%;
  box-shadow: 0 0 8px rgb(var(--accent-rgb) / 40%);
  animation: card-scan 1.1s linear infinite;
  pointer-events: none;
}

@keyframes card-scan {
  from {
    background-position: -40% 0;
  }

  to {
    background-position: 140% 0;
  }
}

.notice {
  display: flex;
  align-items: center;
  gap: 10px;
  padding: 8px 14px;
  border-radius: var(--radius);
  font-size: 13.5px;
  color: var(--bad);
  background: color-mix(in srgb, var(--bad) 7%, transparent);
  border: 1px solid color-mix(in srgb, var(--bad) 35%, transparent);
}

.notice.warn {
  color: var(--warn);
  background: color-mix(in srgb, var(--warn) 7%, transparent);
  border-color: color-mix(in srgb, var(--warn) 35%, transparent);
}

.notice-mark {
  display: inline-grid;
  place-items: center;
  flex: none;
  width: 20px;
  height: 20px;
  border-radius: 50%;
  border: 1px solid currentcolor;
  font-size: 11px;
  font-weight: 700;
}

.syncing {
  color: #6fe8ff;
  animation: pulse 1.6s ease-in-out infinite;
}

.boot {
  display: flex;
  align-items: center;
  justify-content: center;
  gap: 40px;
  padding: 70px 20px;
  animation: card-in 0.4s ease-out both;
}

.radar {
  position: relative;
  width: 150px;
  height: 150px;
  flex: none;
  border-radius: 50%;
  border: 1px solid rgb(var(--accent-rgb) / 45%);
  background: radial-gradient(circle, rgb(var(--accent-rgb) / 10%), transparent 70%);
  box-shadow: 0 0 30px rgb(var(--accent-rgb) / 15%), inset 0 0 20px rgb(var(--accent-rgb) / 10%);
  overflow: hidden;
}

.ring {
  position: absolute;
  inset: 0;
  margin: auto;
  border-radius: 50%;
  border: 1px solid rgb(var(--accent-rgb) / 22%);
}

.r1 {
  width: 33%;
  height: 33%;
}

.r2 {
  width: 66%;
  height: 66%;
}

.r3 {
  width: 100%;
  height: 100%;
  border: none;
  background:
    linear-gradient(rgb(var(--accent-rgb) / 18%), rgb(var(--accent-rgb) / 18%)) center / 1px 100% no-repeat,
    linear-gradient(rgb(var(--accent-rgb) / 18%), rgb(var(--accent-rgb) / 18%)) center / 100% 1px no-repeat;
}

.sweep {
  position: absolute;
  inset: 0;
  border-radius: 50%;
  background: conic-gradient(from 0deg, transparent 0deg 290deg, rgb(var(--accent-rgb) / 50%) 360deg);
  animation: radar-spin 2s linear infinite;
}

@keyframes radar-spin {
  to {
    transform: rotate(360deg);
  }
}

.blip {
  position: absolute;
  width: 6px;
  height: 6px;
  border-radius: 50%;
  background: var(--accent);
  box-shadow: 0 0 10px var(--accent);
  opacity: 0;
  animation: blip 2s ease-out infinite;
}

.b1 {
  top: 26%;
  left: 62%;
  animation-delay: 0.25s;
}

.b2 {
  top: 64%;
  left: 70%;
  animation-delay: 0.75s;
}

.b3 {
  top: 58%;
  left: 24%;
  animation-delay: 1.45s;
}

@keyframes blip {
  0% {
    opacity: 0;
    transform: scale(0.4);
  }

  8% {
    opacity: 1;
    transform: scale(1.3);
  }

  60% {
    opacity: 0;
    transform: scale(1);
  }
}

.boot-text {
  display: flex;
  flex-direction: column;
  gap: 12px;
  min-width: 260px;
}

.boot-steps {
  list-style: none;
  margin: 0;
  padding: 0;
  display: flex;
  flex-direction: column;
  gap: 7px;
  font-family: var(--font-mono);
  font-size: 13px;
  color: var(--muted);
}

.boot-steps li {
  display: flex;
  align-items: center;
  gap: 10px;
  transition: color 0.2s;
}

.boot-steps li.active {
  color: var(--text);
}

.boot-steps li.active::after {
  content: "▍";
  color: var(--accent);
  animation: pulse 0.9s steps(2) infinite;
}

.boot-steps li.done {
  color: var(--ok);
}

.boot-mark {
  display: inline-grid;
  place-items: center;
  width: 16px;
  height: 16px;
  border: 1px solid currentcolor;
  border-radius: 3px;
  font-size: 11px;
}

.card-wrap :deep(h2) {
  cursor: pointer;
}

.resizer {
  position: absolute;
  left: 0;
  right: 0;
  bottom: -7px;
  height: 12px;
  cursor: ns-resize;
  touch-action: none;
  z-index: 2;
}

.resizer::after {
  content: "";
  position: absolute;
  left: 50%;
  top: 4px;
  width: 44px;
  height: 4px;
  margin-left: -22px;
  border-radius: 2px;
  background: var(--accent);
  opacity: 0;
  transition: opacity 0.15s;
}

.card-wrap:hover > .resizer::after {
  opacity: 0.35;
}

.resizer:hover::after {
  opacity: 0.85;
}

.card-wrap.expanded {
  position: fixed;
  inset: 40px 56px;
  z-index: 40;
  overflow-y: auto;
}

.card-wrap.expanded > :first-child {
  min-height: 100%;
}

.card-wrap.expanded :deep(ul) {
  max-height: none;
}

.card-wrap.expanded > .resizer {
  display: none;
}

.backdrop {
  position: fixed;
  inset: 0;
  z-index: 39;
  background: rgb(2 6 16 / 60%);
  backdrop-filter: blur(2px);
}

.cols {
  display: grid;
  grid-template-columns: minmax(0, 1.6fr) minmax(320px, 1fr);
  gap: 18px;
  align-items: start;
}

.col {
  display: flex;
  flex-direction: column;
  gap: 18px;
  min-width: 0;
}

@media (max-width: 980px) {
  .cols {
    grid-template-columns: minmax(0, 1fr);
  }
}

.card-head {
  padding: 10px 14px;
  border-bottom: var(--head-rule-w) solid color-mix(in srgb, var(--accent) var(--head-rule-mix), var(--border));
  background: linear-gradient(90deg, color-mix(in srgb, var(--accent) var(--head-tint), transparent), transparent 75%);
}

.hint {
  font-size: 12.5px;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
  max-width: 55%;
}

.view-error {
  margin: 10px 14px;
}

.count {
  font-family: var(--font-mono);
  font-size: 13px;
  font-weight: 600;
  color: var(--accent);
  text-shadow: var(--glow);
}

.count.zero {
  color: var(--muted);
  text-shadow: none;
}

.none {
  margin: 0;
  padding: 14px;
}

ul {
  list-style: none;
  margin: 0;
  padding: 0;
  max-height: var(--list-h, 400px);
  overflow-y: auto;
}

.item {
  display: flex;
  align-items: center;
  gap: 8px 12px;
  padding: 11px 16px;
  border-bottom: 1px solid rgb(var(--accent-rgb) / 7%);
  transition: background 0.12s;
}

.item:last-child {
  border-bottom: none;
}

.item:hover {
  background: var(--bg-hover);
}

.item.ready {
  box-shadow: inset 3px 0 0 var(--ok);
  background: color-mix(in srgb, var(--ok) 6%, transparent);
}

.today-banner {
  display: flex;
  align-items: center;
  gap: 8px;
  padding: 11px 16px;
  font-size: 15px;
  border-bottom: 1px solid rgb(var(--accent-rgb) / 7%);
  background: color-mix(in srgb, var(--accent) 6%, transparent);
}

.event {
  display: flex;
  align-items: center;
  gap: 12px;
  padding: 9px 16px;
  font-size: 15px;
  border-bottom: 1px solid rgb(var(--accent-rgb) / 7%);
}

.event:last-child {
  border-bottom: none;
}

.event.past {
  opacity: 0.5;
}

.event.live {
  box-shadow: inset 3px 0 0 var(--accent);
  background: color-mix(in srgb, var(--accent) 8%, transparent);
}

.event-time {
  flex: none;
  width: 92px;
  font-size: 13px;
}

.event-title {
  flex: 1;
  min-width: 0;
}

.group {
  padding: 8px 14px 10px;
  border-bottom: 1px solid rgb(var(--accent-rgb) / 7%);
}

.group:last-child {
  border-bottom: none;
}

.group-head {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  gap: 6px 8px;
  cursor: pointer;
}

.group-head.static {
  cursor: default;
}

.group-title {
  color: var(--heading);
}

.sub-row {
  display: flex;
  align-items: center;
  gap: 8px;
  padding: 4px 0 4px 10px;
  font-size: 15px;
  cursor: pointer;
  border-radius: 4px;
}

.sub-row.static {
  cursor: default;
}

.more.danger {
  color: var(--bad);
  border-color: var(--bad);
}

.sub-row:hover {
  background: var(--bg-hover);
}

.sub-title {
  flex: 1;
  min-width: 0;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}

.progress {
  flex: none;
  width: 64px;
  height: 5px;
  border-radius: 3px;
  overflow: hidden;
  background: color-mix(in srgb, var(--accent) 15%, transparent);
}

.progress > span {
  display: block;
  height: 100%;
  background: var(--accent);
}

.more {
  margin: 4px 0 0 10px;
  font-size: 12.5px;
  padding: 1px 8px;
}

.run-prompt {
  display: -webkit-box;
  -webkit-box-orient: vertical;
  -webkit-line-clamp: 2;
  overflow: hidden;
  font-weight: 500;
}

.item-main {
  flex: 1;
  min-width: 0;
  cursor: pointer;
}

.repo-badge {
  flex: none;
  align-self: flex-start;
  margin-top: 2px;
  min-width: 92px;
  max-width: 180px;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
  text-align: center;
  font-family: var(--font-mono);
  font-size: 12px;
  font-weight: 600;
  padding: 2px 6px;
  border-radius: 4px;
  color: var(--text-soft);
  background: var(--inset-bg);
  border: 1px solid var(--border-strong);
}

.actions {
  flex: none;
  display: flex;
  flex-direction: column;
  align-items: flex-end;
  gap: 5px;
}

.title {
  font-weight: 600;
  font-size: 16px;
  line-height: 1.3;
  overflow-wrap: anywhere;
}

.item:hover .title {
  color: var(--heading);
}

.kind {
  font-family: var(--font-mono);
  font-size: 11px;
  font-weight: 600;
  letter-spacing: 0.08em;
  padding: 1px 5px;
  margin-right: 6px;
  vertical-align: 2px;
  border: 1px solid currentcolor;
}

.kind.pr {
  color: var(--ok);
}

.nowrap {
  white-space: nowrap;
  flex: none;
}

.err-message {
  display: -webkit-box;
  -webkit-box-orient: vertical;
  -webkit-line-clamp: 2;
  overflow: hidden;
  overflow-wrap: anywhere;
  font-size: 15px;
  line-height: 1.35;
  margin-top: 2px;
}

.kind.issue {
  color: var(--accent);
}

.meta {
  font-size: 15px;
  display: flex;
  flex-wrap: wrap;
  gap: 4px 6px;
  align-items: center;
  margin-top: 3px;
}

.label {
  font-family: var(--font-mono);
  font-size: 11.5px;
  padding: 0 6px;
  color: color-mix(in srgb, var(--c) 70%, var(--label-mix));
  background: color-mix(in srgb, var(--c) 14%, transparent);
  border: 1px solid color-mix(in srgb, var(--c) 50%, transparent);
}

.ask-btn {
  font-size: 12.5px;
  padding: 3px 10px;
  opacity: 0.45;
}

.merged {
  border-top: 1px solid var(--border);
  padding-top: 6px;
}

.merged-label {
  padding: 4px 14px;
}

.merged-item {
  cursor: pointer;
  font-size: 15px;
}

.merged-item.broke {
  box-shadow: inset 3px 0 0 var(--bad);
  background: color-mix(in srgb, var(--bad) 7%, transparent);
}

.merged-title {
  flex: 1;
  min-width: 0;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}

.quick-btn {
  font-size: 12.5px;
  padding: 3px 10px;
}

.quick-btn.resume {
  border-style: dashed;
}

.claude-btns {
  display: inline-flex;
  gap: 4px;
}

.new-btn {
  padding: 3px 7px;
}

.ask-btn.live {
  opacity: 1;
  border-color: var(--accent-dim);
}

.ask-btn.live::before {
  content: "";
  display: inline-block;
  width: 6px;
  height: 6px;
  margin-right: 6px;
  border-radius: 50%;
  background: var(--accent);
  box-shadow: var(--dot-glow);
  vertical-align: 1px;
}

.open-runs {
  display: flex;
  flex-direction: column;
  gap: 4px;
}

.open-run {
  display: flex;
  align-items: center;
  gap: 10px;
  text-align: left;
  text-transform: none;
  letter-spacing: 0;
  font-weight: 500;
  color: var(--text);
  padding: 5px 10px;
}

.open-run-text {
  flex: 1;
  min-width: 0;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}

.watch-btn {
  font-size: 12.5px;
  padding: 3px 8px;
  opacity: 0.45;
}

.watch-btn.on {
  opacity: 1;
  border-color: var(--accent);
}

.item:hover .ask-btn,
.ask-btn:focus-visible,
.item:hover .watch-btn,
.watch-btn:focus-visible {
  opacity: 1;
}
</style>
