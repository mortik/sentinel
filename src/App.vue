<script setup lang="ts">
import { computed, onMounted, onUnmounted, ref, watch } from "vue";
import type { UnlistenFn } from "@tauri-apps/api/event";
import { api, githubProblem, isRateLimit, on, type Config, type InputStatus, type Run, type Topic } from "./api";
import { topicOf } from "./topics";
import OverviewView from "./components/OverviewView.vue";
import RunsView from "./components/RunsView.vue";
import SchedulesView from "./components/SchedulesView.vue";
import SettingsView from "./components/SettingsView.vue";
import InboxView from "./components/InboxView.vue";
import TodoPanel from "./components/TodoPanel.vue";
import ReleasesView from "./components/ReleasesView.vue";
import DependabotView from "./components/DependabotView.vue";
import SentinelLogo from "./components/SentinelLogo.vue";
import EpicView from "./components/EpicView.vue";
import TopicBar from "./components/TopicBar.vue";
import NavIcon from "./components/NavIcon.vue";
import { applyTheme } from "./theme";

type View = { kind: "target"; id: string } | { kind: "epic"; topic: Topic } | { kind: "inbox" } | { kind: "todos" } | { kind: "releases" } | { kind: "dependabot" } | { kind: "runs" } | { kind: "schedules" } | { kind: "settings"; start?: string };

const config = ref<Config | null>(null);
const viewer = ref<string | null>(null);
const viewerError = ref<string | null>(null);
const view = ref<View>({ kind: "settings" });
const runs = ref<Run[]>([]);
const selectedRunId = ref<string | null>(null);
const pollError = ref<string | null>(null);
const inputStatus = ref<Record<string, InputStatus>>({});
const rejectedInputs = computed(() => {
  const labels: Record<string, string> = Object.fromEntries(
    (config.value?.inputs ?? []).filter((i) => i.enabled).map((i) => [i.id, i.label || i.source.kind]),
  );
  if (config.value?.telegram.enabled) labels.telegram = "Telegram bot";
  return Object.entries(inputStatus.value)
    .filter(([id, s]) => s.needsAuth && id in labels)
    .map(([id]) => labels[id]);
});
const lastPoll = ref<string | null>(null);
const unread = ref(0);
const openTodos = ref(0);

async function loadTodoCount() {
  openTodos.value = (await api.listTodos(false)).length;
}
const unlisten: UnlistenFn[] = [];

async function loadUnread() {
  const items = await api.listInbox(false);
  unread.value = items.filter((i) => !i.read).length;
}

const runningCount = computed(() => runs.value.filter((r) => r.status === "running" || r.status === "queued").length);
const currentTarget = computed(() =>
  view.value.kind === "target" ? config.value?.targets.find((t) => t.id === (view.value as { id: string }).id) : undefined,
);

const transition = ref("view");
watch(view, (next, prev) => {
  if (next.kind === "target" && prev?.kind === "target") {
    const ids = config.value?.targets.map((t) => t.id) ?? [];
    transition.value = ids.indexOf(next.id) >= ids.indexOf(prev.id) ? "sector-next" : "sector-prev";
  } else {
    transition.value = "view";
  }
});

const sectorMode = ref<"dashboard" | "stats">("dashboard");

const linkProblem = computed(() =>
  viewerError.value ? githubProblem(viewerError.value, "link") : pollError.value ? githubProblem(pollError.value, "scan") : null,
);

const lastTargetId = ref<string | null>(null);
watch(currentTarget, (t) => t && (lastTargetId.value = t.id));

function openDashboard() {
  const targets = config.value?.targets ?? [];
  const t = targets.find((t) => t.id === lastTargetId.value) ?? targets[0];
  if (t) view.value = { kind: "target", id: t.id };
}

type Page = { kind: "releases" | "dependabot" | "inbox" | "todos" | "runs" | "schedules"; label: string; count?: number; hot?: boolean };
const pages = computed<Page[]>(() => [
  { kind: "releases", label: "Releases" },
  { kind: "dependabot", label: "Dependabot" },
  { kind: "inbox", label: "Inbox", count: unread.value, hot: true },
  { kind: "todos", label: "Todos", count: openTodos.value },
  { kind: "runs", label: "Runs", count: runningCount.value, hot: true },
  { kind: "schedules", label: "Schedules" },
]);

const linkState = computed(() => {
  if (viewerError.value) return { bad: true, text: `GitHub link down: ${viewerError.value}` };
  if (pollError.value) return { bad: true, text: `Scan failed: ${pollError.value}` };
  if (lastPoll.value) return { bad: false, text: `Last scan ${new Date(lastPoll.value).toLocaleTimeString()}` };
  return { bad: false, text: "Link standby" };
});

// ⌘1–⌘9 (Ctrl elsewhere) jump to the nth sector.
function onKey(e: KeyboardEvent) {
  if (!(e.metaKey || e.ctrlKey) || e.altKey || e.shiftKey || !/^[1-9]$/.test(e.key)) return;
  const t = config.value?.targets[Number(e.key) - 1];
  if (!t) return;
  e.preventDefault();
  view.value = { kind: "target", id: t.id };
}
onMounted(() => window.addEventListener("keydown", onKey));
onUnmounted(() => window.removeEventListener("keydown", onKey));

async function loadViewer() {
  try {
    viewer.value = await api.getViewer();
    viewerError.value = null;
  } catch (e) {
    viewerError.value = String(e);
  }
}

function upsertRun(run: Run) {
  const i = runs.value.findIndex((r) => r.id === run.id);
  if (i >= 0) runs.value.splice(i, 1);
  runs.value.unshift(run);
}

function openRun(run: Run) {
  upsertRun(run);
  selectedRunId.value = run.id;
  view.value = { kind: "runs" };
}

async function onSaved(c: Config) {
  config.value = c;
  await loadViewer();
}

onMounted(async () => {
  config.value = await api.getConfig();
  applyTheme(config.value.theme);
  runs.value = await api.listRuns();
  const first = config.value.targets[0];
  if (first) view.value = { kind: "target", id: first.id };
  await loadViewer();
  await loadUnread();
  await loadTodoCount();
  unlisten.push(await on("inbox-changed", loadUnread));
  unlisten.push(await on("todos-changed", loadTodoCount));
  unlisten.push(await on<Run>("run-updated", upsertRun));
  unlisten.push(await on<string>("poll-error", (e) => (pollError.value = e)));
  inputStatus.value = await api.inputStatus();
  unlisten.push(await on<[string, InputStatus]>("input-status", ([id, st]) => (inputStatus.value = { ...inputStatus.value, [id]: st })));
  unlisten.push(
    await on<string>("poll-done", (at) => {
      pollError.value = null;
      lastPoll.value = at;
      if (viewerError.value) loadViewer();
    }),
  );
});

onUnmounted(() => unlisten.forEach((u) => u()));
</script>

<template>
  <div class="shell">
    <aside class="rail">
      <div class="brand rail-item" :data-label="viewer ? `Sentinel · ${viewer}` : 'Sentinel · GitHub not linked'">
        <SentinelLogo class="logo" />
      </div>

      <nav>
        <button
          class="rail-item"
          :class="{ active: view.kind === 'target' }"
          :disabled="!config?.targets.length"
          :data-label="config?.targets.length ? 'Dashboard' : 'Dashboard · add a sector in Settings'"
          aria-label="Dashboard"
          @click="openDashboard"
        >
          <NavIcon name="dashboard" />
        </button>
        <span class="rail-gap" />
        <button
          v-for="p in pages"
          :key="p.kind"
          class="rail-item"
          :class="{ active: view.kind === p.kind }"
          :data-label="p.count ? `${p.label} · ${p.count}` : p.label"
          :aria-label="p.label"
          @click="view = { kind: p.kind }"
        >
          <NavIcon :name="p.kind" />
          <span v-if="p.count" class="count" :class="{ hot: p.hot }">{{ p.count > 99 ? "99+" : p.count }}</span>
        </button>
      </nav>

      <button
        class="rail-item"
        :class="{ active: view.kind === 'settings' }"
        data-label="Settings"
        aria-label="Settings"
        @click="view = { kind: 'settings' }"
      >
        <NavIcon name="settings" />
      </button>
      <button class="rail-item scan" :class="{ bad: linkState.bad }" :data-label="`${linkState.text} · click to scan now`" aria-label="Scan now" @click="api.pollNow()">
        <NavIcon name="scan" />
        <span class="link-dot" />
      </button>
    </aside>

    <div class="stage">
    <TopicBar v-if="config" :config="config" @open-epic="(topic) => (view = { kind: 'epic', topic })" />
    <main class="main">
      <div v-if="linkProblem && view.kind !== 'settings' && view.kind !== 'target'" class="banner" :class="isRateLimit(linkProblem) ? 'warn-banner' : 'error'">
        {{ linkProblem }}
      </div>
      <div v-if="rejectedInputs.length && view.kind !== 'settings'" class="error banner">
        {{ rejectedInputs.join(", ") }} {{ rejectedInputs.length > 1 ? "were" : "was" }} rejected and paused:
        <a href="#" @click.prevent="view = { kind: 'settings' }">fix in Settings</a>
      </div>
      <Transition :name="transition" mode="out-in">
        <OverviewView
          v-if="view.kind === 'target' && currentTarget"
          :key="currentTarget.id"
          :target="currentTarget"
          :config="config!"
          :runs="runs"
          :link-problem="linkProblem"
          v-model:mode="sectorMode"
          @run-started="openRun"
          @open-settings="(start) => (view = { kind: 'settings', start })"
          @open-run="(id) => { selectedRunId = id; view = { kind: 'runs' }; }"
          @select-target="(id) => (view = { kind: 'target', id })"
          @open-epic="(e) => (view = { kind: 'epic', topic: topicOf(e, currentTarget!.id) })"
        />
        <EpicView
          v-else-if="view.kind === 'epic' && config"
          :key="view.topic.url"
          :topic="view.topic"
          :config="config"
          :runs="runs"
          @run-started="openRun"
          @open-run="(id) => { selectedRunId = id; view = { kind: 'runs' }; }"
        />
        <div v-else-if="view.kind === 'todos' && config" class="todos-page">
          <header>
            <div class="hud-label">Comms // local only</div>
            <h1><span class="glyph">◈</span>Todos</h1>
            <span class="hud-label">Things too small for an issue. Promote one when it grows.</span>
          </header>
          <TodoPanel :config="config" @run-started="openRun" />
        </div>
        <ReleasesView v-else-if="view.kind === 'releases' && config" :config="config" />
        <DependabotView v-else-if="view.kind === 'dependabot' && config" :config="config" @run-started="openRun" />
        <InboxView v-else-if="view.kind === 'inbox' && config" :config="config" @run-started="openRun" />
        <RunsView
          v-else-if="view.kind === 'runs' && config"
          v-model:selected="selectedRunId"
          :runs="runs"
          :config="config"
        />
        <SchedulesView
          v-else-if="view.kind === 'schedules' && config"
          :config="config"
          @saved="onSaved"
          @run-started="openRun"
          @open-run="(id) => { selectedRunId = id; view = { kind: 'runs' }; }"
        />
        <SettingsView v-else-if="view.kind === 'settings' && config" :config="config" :start="view.start" @saved="onSaved" />
      </Transition>
    </main>
    </div>
  </div>
</template>

<style scoped>
.shell {
  display: grid;
  grid-template-columns: 60px 1fr;
  height: 100vh;
}

.rail {
  background: var(--sidebar-bg);
  border-right: 1px solid var(--border);
  box-shadow: var(--sidebar-shadow);
  display: flex;
  flex-direction: column;
  align-items: center;
  gap: 4px;
  padding: 14px 0 12px;
  position: relative;
  z-index: 3;
}

.brand {
  padding-bottom: 12px;
  margin-bottom: 6px;
  border-bottom: 1px solid var(--border);
}

.logo {
  width: 32px;
  height: 32px;
  color: var(--accent);
  filter: var(--logo-glow);
}

nav {
  display: flex;
  flex-direction: column;
  align-items: center;
  gap: 4px;
  flex: 1;
}

.rail-gap {
  height: 8px;
}

.rail-item {
  position: relative;
  display: grid;
  place-items: center;
  width: 40px;
  height: 40px;
  padding: 0;
  border: 1px solid transparent;
  border-radius: 6px;
  background: transparent;
  color: var(--muted);
}

.rail-item svg {
  width: 20px;
  height: 20px;
}

button.rail-item:hover:not(:disabled) {
  box-shadow: none;
  color: var(--text);
  border-color: var(--border);
}

.rail-item.active {
  border-color: var(--accent-dim);
  background: linear-gradient(90deg, rgb(var(--accent-rgb) / 16%), rgb(var(--accent-rgb) / 4%));
  color: var(--accent);
  box-shadow: inset 0 0 14px rgb(var(--accent-rgb) / 10%);
}

.rail-item[data-label]:hover::after {
  content: attr(data-label);
  position: absolute;
  left: calc(100% + 10px);
  top: 50%;
  transform: translateY(-50%);
  white-space: nowrap;
  max-width: 360px;
  overflow: hidden;
  text-overflow: ellipsis;
  padding: 4px 9px;
  border: 1px solid var(--border-strong);
  border-radius: 4px;
  background: var(--bg-raised);
  backdrop-filter: blur(10px);
  color: var(--text);
  font-family: var(--font-ui);
  font-size: 13px;
  letter-spacing: 0.03em;
  pointer-events: none;
  z-index: 10;
}

.count {
  position: absolute;
  top: 1px;
  right: 0;
  min-width: 16px;
  padding: 0 4px;
  border-radius: 8px;
  font-family: var(--font-mono);
  font-size: 9.5px;
  line-height: 15px;
  text-align: center;
  color: var(--text);
  background: var(--inset-bg);
  border: 1px solid var(--border-strong);
}

.count.hot {
  color: var(--accent);
  border-color: var(--accent-dim);
}

.scan {
  color: var(--ok);
}

.scan.bad {
  color: var(--bad);
}

.link-dot {
  position: absolute;
  bottom: 6px;
  right: 6px;
  width: 6px;
  height: 6px;
  border-radius: 50%;
  background: currentcolor;
  box-shadow: var(--dot-glow);
  animation: pulse 2s ease-in-out infinite;
}

.stage {
  display: flex;
  flex-direction: column;
  min-width: 0;
  min-height: 0;
}

.main {
  flex: 1;
  min-height: 0;
  overflow-y: auto;
  min-width: 0;
}

.todos-page {
  padding: 24px 28px;
  display: flex;
  flex-direction: column;
  gap: 18px;
  max-width: 1000px;
}

.todos-page header {
  padding-bottom: 14px;
  border-bottom: 1px solid var(--border);
}

.todos-page h1 {
  margin: 2px 0;
  font-size: 26px;
  color: var(--heading);
  text-shadow: var(--title-glow);
}

.todos-page .glyph {
  color: var(--accent);
  margin-right: 10px;
  font-size: 0.8em;
}

.warn-banner {
  color: var(--warn);
  background: color-mix(in srgb, var(--warn) 7%, transparent);
  border: 1px solid color-mix(in srgb, var(--warn) 40%, transparent);
  border-radius: var(--radius);
  padding: 8px 12px;
}

.banner {
  margin: 16px 28px 0;
}
</style>
