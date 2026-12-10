<script setup lang="ts">
import { computed, ref, watch } from "vue";
import { api, timeAgo, type SectorStats, type StatsEvent, type Target } from "../api";
import { cached } from "../pageCache";
import BootRadar from "./BootRadar.vue";

const props = defineProps<{ target: Target }>();

const SPANS = [7, 30, 90] as const;
type Span = (typeof SPANS)[number];

function storedSpan(): Span {
  try {
    const v = Number(localStorage.getItem("stats-span"));
    return (SPANS as readonly number[]).includes(v) ? (v as Span) : 30;
  } catch {
    return 30;
  }
}

const days = ref<Span>(storedSpan());
watch(days, (d) => {
  try {
    localStorage.setItem("stats-span", String(d));
  } catch {
    /* per-viewer convenience only */
  }
});

const stats = cached<SectorStats | null>(() => `stats:${props.target.id}:${days.value}`, null);
const loading = ref(false);
const error = ref<string | null>(null);

async function load() {
  loading.value = true;
  error.value = null;
  try {
    stats.value = await api.sectorStats(props.target.id, days.value);
  } catch (e) {
    error.value = String(e);
  } finally {
    loading.value = false;
  }
}
watch(days, load, { immediate: true });

const bootTitle = computed(() => `Gathering your activity // last ${days.value} days and the ${days.value} before`);

const DAY = 86_400_000;
const bounds = computed(() => {
  const end = stats.value ? new Date(stats.value.fetchedAt).getTime() : Date.now();
  return { end, mid: end - days.value * DAY, start: end - 2 * days.value * DAY };
});

const t = (iso: string) => new Date(iso).getTime();
const inCurrent = (iso: string) => t(iso) >= bounds.value.mid;
const inPrevious = (iso: string) => t(iso) >= bounds.value.start && t(iso) < bounds.value.mid;

function split<T>(list: T[], at: (x: T) => string) {
  return { now: list.filter((x) => inCurrent(at(x))), before: list.filter((x) => inPrevious(at(x))) };
}

function median(values: number[]): number | null {
  if (!values.length) return null;
  const s = [...values].sort((a, b) => a - b);
  const m = Math.floor(s.length / 2);
  return s.length % 2 ? s[m] : (s[m - 1] + s[m]) / 2;
}

function duration(secs: number | null): string {
  if (secs == null) return "–";
  if (secs < 3600) return `${Math.max(1, Math.round(secs / 60))}m`;
  if (secs < 2 * 86400) return `${(secs / 3600).toFixed(secs < 36000 ? 1 : 0)}h`;
  return `${(secs / 86400).toFixed(1)}d`;
}

const ev = (e: StatsEvent) => e.at;

type Tile = { label: string; value: string; delta?: string; hint?: string };

const groups = computed(() => {
  const s = stats.value;
  if (!s) return [];
  const opened = split(s.prsOpened, ev);
  const merged = split(s.prsMerged, ev);
  const mergeSecs = (list: StatsEvent[]) =>
    median(list.filter((e) => e.openedAt).map((e) => (t(e.at) - t(e.openedAt!)) / 1000));
  const reviews = split(s.reviews, ev);
  const prsReviewed = (list: StatsEvent[]) => new Set(list.map((e) => `${e.repo}#${e.number}`)).size;
  const waits = split(s.responses, (r) => r.requestedAt);
  const waitSecs = (list: typeof s.responses) => median(list.map((r) => r.secs));
  const byState = (state: string) => reviews.now.filter((r) => r.state === state).length;
  const issuesOpened = split(s.issuesOpened, ev);
  const issuesClosed = split(s.issuesClosed, ev);
  const comments = split(s.comments, ev);
  const runs = split(s.runs, (r) => r.createdAt);
  const cost = (list: typeof s.runs) => list.reduce((sum, r) => sum + (r.costUsd ?? 0), 0);
  const succeeded = (list: typeof s.runs) => list.filter((r) => r.status === "done").length;
  const finished = (list: typeof s.runs) => list.filter((r) => !["running", "queued"].includes(r.status)).length;
  const rate = (list: typeof s.runs) => (finished(list) ? Math.round((succeeded(list) / finished(list)) * 100) : null);

  const count = (label: string, x: { now: unknown[]; before: unknown[] }, hint?: string): Tile => ({
    label,
    value: String(x.now.length),
    delta: change(x.now.length, x.before.length),
    hint,
  });

  return [
    {
      title: "Pull requests",
      tiles: [
        count("Opened", opened),
        count("Merged", merged),
        {
          label: "Median time to merge",
          value: duration(mergeSecs(merged.now)),
          delta: timeChange(mergeSecs(merged.now), mergeSecs(merged.before)),
        },
        { label: "Open now", value: String(s.openPrs), hint: "Right now, not for the period" },
      ] as Tile[],
    },
    {
      title: "Reviews",
      tiles: [
        count("Reviews given", reviews, `${byState("APPROVED")} approved · ${byState("CHANGES_REQUESTED")} changes requested · ${byState("COMMENTED")} commented`),
        {
          label: "PRs reviewed",
          value: String(prsReviewed(reviews.now)),
          delta: change(prsReviewed(reviews.now), prsReviewed(reviews.before)),
        },
        {
          label: "Median response",
          value: duration(waitSecs(waits.now)),
          delta: timeChange(waitSecs(waits.now), waitSecs(waits.before)),
          hint: "From a review request to you until your next review",
        },
      ] as Tile[],
    },
    {
      title: "Issues & comments",
      tiles: [
        count("Issues opened", issuesOpened),
        count("Issues closed", issuesClosed, "Closed issues assigned to you"),
        count("Comments", comments, "On issues and PRs, not inline review comments"),
      ] as Tile[],
    },
    {
      title: "Claude runs",
      tiles: [
        count("Runs started", runs),
        {
          label: "Succeeded",
          value: rate(runs.now) == null ? "–" : `${rate(runs.now)}%`,
          hint: `${succeeded(runs.now)} of ${finished(runs.now)} finished runs`,
        },
        {
          label: "Cost",
          value: `$${cost(runs.now).toFixed(2)}`,
          delta: money(cost(runs.now), cost(runs.before)),
        },
      ] as Tile[],
    },
  ];
});

function change(now: number, before: number): string {
  const d = now - before;
  return d === 0 ? "same as before" : `${d > 0 ? "+" : "−"}${Math.abs(d)} vs before`;
}

function timeChange(now: number | null, before: number | null): string | undefined {
  if (now == null || before == null) return undefined;
  if (Math.abs(now - before) < 60) return "same as before";
  return `${now < before ? "faster" : "slower"} by ${duration(Math.abs(now - before))}`;
}

function money(now: number, before: number): string {
  const d = now - before;
  return Math.abs(d) < 0.005 ? "same as before" : `${d > 0 ? "+" : "−"}$${Math.abs(d).toFixed(2)} vs before`;
}

// Bars of all activity: per day for 7 and 30 days, per week for 90.
const buckets = computed(() => {
  const s = stats.value;
  if (!s) return [];
  const size = days.value === 90 ? 7 * DAY : DAY;
  const n = Math.ceil((days.value * DAY) / size);
  const { mid } = bounds.value;
  const out = Array.from({ length: n }, (_, i) => ({
    start: mid + i * size,
    prs: 0,
    reviews: 0,
    issues: 0,
    comments: 0,
  }));
  const add = (iso: string, key: "prs" | "reviews" | "issues" | "comments") => {
    const i = Math.floor((t(iso) - mid) / size);
    if (i >= 0 && i < n) out[i][key]++;
  };
  s.prsOpened.forEach((e) => add(e.at, "prs"));
  s.prsMerged.forEach((e) => add(e.at, "prs"));
  s.reviews.forEach((e) => add(e.at, "reviews"));
  s.issuesOpened.forEach((e) => add(e.at, "issues"));
  s.issuesClosed.forEach((e) => add(e.at, "issues"));
  s.comments.forEach((e) => add(e.at, "comments"));
  return out.map((b) => ({ ...b, total: b.prs + b.reviews + b.issues + b.comments }));
});

const peak = computed(() => Math.max(1, ...buckets.value.map((b) => b.total)));
const totals = computed(() => {
  const sum = (key: "prs" | "reviews" | "issues" | "comments" | "total") => buckets.value.reduce((n, b) => n + b[key], 0);
  return [
    { label: "PRs opened and merged", count: sum("prs") },
    { label: "Reviews", count: sum("reviews") },
    { label: "Issues", count: sum("issues") },
    { label: "Comments", count: sum("comments") },
    { label: "All", count: sum("total") },
  ];
});
const hovered = ref<number | null>(null);

function bucketLabel(start: number) {
  const d = new Date(start);
  const day = d.toLocaleDateString([], { month: "short", day: "numeric" });
  return days.value === 90 ? `Week of ${day}` : d.toLocaleDateString([], { weekday: "short", month: "short", day: "numeric" });
}

const axisTicks = computed(() => {
  const n = buckets.value.length;
  const every = n <= 7 ? 1 : n <= 13 ? 2 : 7;
  return buckets.value
    .map((b, i) => ({ i, label: new Date(b.start).toLocaleDateString([], { month: "short", day: "numeric" }) }))
    .filter(({ i }) => i % every === 0);
});

const repos = computed(() => {
  const s = stats.value;
  if (!s) return [];
  const rows = new Map<string, { repo: string; prs: number; merged: number; reviews: number; issues: number; comments: number }>();
  const row = (repo: string) => {
    if (!rows.has(repo)) rows.set(repo, { repo, prs: 0, merged: 0, reviews: 0, issues: 0, comments: 0 });
    return rows.get(repo)!;
  };
  s.prsOpened.filter((e) => inCurrent(e.at)).forEach((e) => row(e.repo).prs++);
  s.prsMerged.filter((e) => inCurrent(e.at)).forEach((e) => row(e.repo).merged++);
  s.reviews.filter((e) => inCurrent(e.at)).forEach((e) => row(e.repo).reviews++);
  [...s.issuesOpened, ...s.issuesClosed].filter((e) => inCurrent(e.at)).forEach((e) => row(e.repo).issues++);
  s.comments.filter((e) => inCurrent(e.at)).forEach((e) => row(e.repo).comments++);
  const total = (r: { prs: number; merged: number; reviews: number; issues: number; comments: number }) =>
    r.prs + r.merged + r.reviews + r.issues + r.comments;
  return [...rows.values()].sort((a, b) => total(b) - total(a));
});
</script>

<template>
  <div class="stats">
    <div class="row toolbar">
      <div class="spans" role="radiogroup" aria-label="Time span">
        <button
          v-for="d in SPANS"
          :key="d"
          role="radio"
          :aria-checked="days === d"
          :class="{ on: days === d }"
          @click="days = d"
        >
          {{ d }} days
        </button>
      </div>
      <span class="hud-label">compared with the {{ days }} days before</span>
      <span class="spacer" />
      <span v-if="stats && loading" class="hud-label syncing">refreshing…</span>
      <span v-else-if="stats" class="hud-label">as {{ stats.login }} · fetched {{ timeAgo(stats.fetchedAt) }} ago</span>
      <button :disabled="loading" @click="load">{{ loading ? "Loading…" : "Refresh" }}</button>
    </div>

    <div v-if="error" class="error">{{ error }}</div>
    <p v-if="stats?.truncated.length" class="muted small">
      Some searches hit GitHub's result limit, so the oldest {{ stats.truncated.join(", ") }} may be missing, mostly in the
      earlier period.
    </p>
    <BootRadar
      v-if="!stats && !error"
      :title="bootTitle"
      :steps="[
        { label: 'Pull requests, reviews, issues and comments from GitHub', done: false, active: loading },
        { label: 'Claude runs from this Mac', done: false, active: loading },
      ]"
    />

    <template v-if="stats">
      <section class="panel chart-panel">
        <span v-if="loading" class="scan" aria-hidden="true" />
        <header class="row">
          <h2>Your activity per {{ days === 90 ? "week" : "day" }}</h2>
          <span class="spacer" />
          <span class="hud-label totals">
            <span v-for="k in totals" :key="k.label">{{ k.label }} <b>{{ k.count }}</b></span>
          </span>
        </header>
        <div class="chart" @mouseleave="hovered = null">
          <div class="bars" :style="{ gridTemplateColumns: `repeat(${buckets.length}, 1fr)` }">
            <div
              v-for="(b, i) in buckets"
              :key="b.start"
              class="slot"
              :class="{ dim: hovered !== null && hovered !== i }"
              @mouseenter="hovered = i"
            >
              <template v-if="b.total">
                <span class="count">{{ b.total }}</span>
                <div class="bar" :style="{ height: `calc((100% - var(--count-h)) * ${b.total / peak})` }" />
              </template>
            </div>
          </div>
          <div class="axis" :style="{ gridTemplateColumns: `repeat(${buckets.length}, 1fr)` }">
            <span v-for="tick in axisTicks" :key="tick.i" :style="{ gridColumn: tick.i + 1 }">{{ tick.label }}</span>
          </div>
          <div v-if="hovered !== null" class="tip" :style="{ '--at': `${((hovered + 0.5) / buckets.length) * 100}%` }">
            <strong>{{ bucketLabel(buckets[hovered].start) }}</strong>
            <span>{{ buckets[hovered].total }} in all</span>
            <span class="muted">
              {{ buckets[hovered].prs }} PR · {{ buckets[hovered].reviews }} review · {{ buckets[hovered].issues }} issue ·
              {{ buckets[hovered].comments }} comment
            </span>
          </div>
        </div>
      </section>

      <div class="groups">
        <section v-for="g in groups" :key="g.title" class="group">
          <h2>{{ g.title }}</h2>
          <div class="tiles">
            <div v-for="tile in g.tiles" :key="tile.label" class="tile panel">
              <span v-if="loading" class="scan" aria-hidden="true" />
              <span class="hud-label">{{ tile.label }}</span>
              <span class="value">{{ tile.value }}</span>
              <span v-if="tile.delta" class="delta">{{ tile.delta }}</span>
              <span v-if="tile.hint" class="hint">{{ tile.hint }}</span>
            </div>
          </div>
        </section>
      </div>

      <section v-if="repos.length" class="group">
        <h2>By repository · last {{ days }} days</h2>
        <div class="panel table-wrap">
        <span v-if="loading" class="scan" aria-hidden="true" />
        <table>
          <thead>
            <tr>
              <th>Repository</th>
              <th>PRs opened</th>
              <th>Merged</th>
              <th>Reviews</th>
              <th>Issues</th>
              <th>Comments</th>
            </tr>
          </thead>
          <tbody>
            <tr v-for="r in repos" :key="r.repo">
              <td><code>{{ r.repo.split("/")[1] }}</code></td>
              <td>{{ r.prs }}</td>
              <td>{{ r.merged }}</td>
              <td>{{ r.reviews }}</td>
              <td>{{ r.issues }}</td>
              <td>{{ r.comments }}</td>
            </tr>
          </tbody>
        </table>
        </div>
      </section>
    </template>
  </div>
</template>

<style scoped>
/* A scan line runs along the top of a panel while the stats refresh. */
.scan {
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
  animation: panel-scan 1.1s linear infinite;
  pointer-events: none;
}

@keyframes panel-scan {
  from {
    background-position: -40% 0;
  }

  to {
    background-position: 140% 0;
  }
}

.syncing {
  color: var(--accent);
  animation: pulse 1.6s ease-in-out infinite;
}

.stats {
  display: flex;
  flex-direction: column;
  gap: 18px;
}

.toolbar {
  gap: 12px;
  flex-wrap: wrap;
}

.spans {
  display: inline-flex;
  border: 1px solid var(--border-strong);
  border-radius: var(--radius);
  overflow: hidden;
}

.spans button {
  border: none;
  border-radius: 0;
  background: transparent;
  color: var(--muted);
  padding: 5px 14px;
}

.spans button + button {
  border-left: 1px solid var(--border-strong);
}

.spans button.on {
  color: var(--accent);
  background: rgb(var(--accent-rgb) / 14%);
}

h2 {
  margin: 0;
  font-size: 15px;
  color: var(--accent);
}

.small {
  font-size: 12px;
}

.chart-panel {
  padding: 14px 16px 12px;
  display: flex;
  flex-direction: column;
  gap: 12px;
}

.chart {
  position: relative;
}

.bars {
  display: grid;
  gap: 2px;
  --count-h: 18px;
  height: calc(160px + var(--count-h));
  align-items: end;
  border-bottom: 1px solid var(--border);
}

.slot {
  height: 100%;
  min-width: 0;
  display: flex;
  flex-direction: column;
  justify-content: flex-end;
  cursor: default;
}

.slot.dim .bar {
  opacity: 0.45;
}

.count {
  flex: none;
  height: var(--count-h);
  font-family: var(--font-mono);
  font-size: 11px;
  line-height: var(--count-h);
  text-align: center;
  color: var(--text-soft);
}

.bar {
  flex: none;
  transition: opacity 0.12s;
  width: 100%;
  min-height: 2px;
  border-radius: 4px 4px 0 0;
  background: var(--accent);
  box-shadow: 0 0 10px rgb(var(--accent-rgb) / 30%);
}

.axis {
  display: grid;
  gap: 2px;
  margin-top: 6px;
  font-family: var(--font-mono);
  font-size: 10.5px;
  color: var(--muted);
}

.axis span {
  white-space: nowrap;
}

.tip {
  position: absolute;
  top: -6px;
  left: var(--at);
  /* Shifted left by the same share of its own width, so it never leaves the chart. */
  transform: translate(calc(var(--at) * -1), -100%);
  display: flex;
  flex-direction: column;
  gap: 2px;
  padding: 6px 10px;
  border: 1px solid var(--border-strong);
  border-radius: 4px;
  background: linear-gradient(var(--bg-raised), var(--bg-raised)), var(--void);
  font-size: 12.5px;
  white-space: nowrap;
  pointer-events: none;
  z-index: 2;
}

.totals {
  display: flex;
  flex-wrap: wrap;
  gap: 4px 16px;
}

.totals b {
  color: var(--heading);
}

.groups {
  display: grid;
  grid-template-columns: repeat(auto-fit, minmax(max(480px, 34%), 1fr));
  gap: 18px;
}

.group {
  container-type: inline-size;
  display: flex;
  flex-direction: column;
  gap: 10px;
}

.tiles {
  flex: 1;
  display: grid;
  grid-auto-flow: column;
  grid-auto-columns: minmax(0, 1fr);
  gap: 10px;
}

@container (max-width: 640px) {
  .tiles {
    grid-auto-flow: row;
    grid-auto-columns: auto;
    grid-template-columns: repeat(2, minmax(0, 1fr));
  }

  .tile:last-child:nth-child(odd) {
    grid-column: 1 / -1;
  }
}

.tile {
  padding: 12px 14px;
  display: flex;
  flex-direction: column;
  gap: 4px;
}

.value {
  font-family: var(--font-display);
  font-size: 28px;
  font-weight: 700;
  color: var(--heading);
  line-height: 1.15;
}

.delta,
.hint {
  font-size: 12.5px;
  color: var(--muted);
}

.delta {
  color: var(--text-soft);
}

.table-wrap {
  overflow: hidden;
}

table {
  width: 100%;
  border-collapse: collapse;
  font-size: 13.5px;
}

th,
td {
  padding: 7px 12px;
  text-align: right;
  border-bottom: 1px solid var(--border);
}

th:first-child,
td:first-child {
  text-align: left;
}

th {
  font-family: var(--font-mono);
  font-size: 11px;
  font-weight: 600;
  text-transform: uppercase;
  letter-spacing: 0.08em;
  color: var(--muted);
}

tbody tr:last-child td {
  border-bottom: none;
}
</style>
