<script setup lang="ts">
import { computed, onMounted, onUnmounted, ref } from "vue";
import type { UnlistenFn } from "@tauri-apps/api/event";
import { api, on, type Config, type InputStatus, type Run } from "./api";
import OverviewView from "./components/OverviewView.vue";
import RunsView from "./components/RunsView.vue";
import SchedulesView from "./components/SchedulesView.vue";
import SettingsView from "./components/SettingsView.vue";
import InboxView from "./components/InboxView.vue";
import TodoPanel from "./components/TodoPanel.vue";
import ReleasesView from "./components/ReleasesView.vue";
import DependabotView from "./components/DependabotView.vue";
import SentinelLogo from "./components/SentinelLogo.vue";
import { applyTheme } from "./theme";

type View = { kind: "target"; id: string } | { kind: "inbox" } | { kind: "todos" } | { kind: "releases" } | { kind: "dependabot" } | { kind: "runs" } | { kind: "schedules" } | { kind: "settings"; start?: string };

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
    <aside class="sidebar">
      <div class="brand">
        <SentinelLogo class="logo" />
        <div>
          <div class="wordmark">SENTINEL</div>
          <div class="hud-label">{{ viewer ? `op // ${viewer}` : "op // unlinked" }}</div>
        </div>
      </div>

      <nav>
        <div class="hud-label nav-label">// Sectors</div>
        <button
          v-for="t in config?.targets ?? []"
          :key="t.id"
          class="nav-item"
          :class="{ active: view.kind === 'target' && view.id === t.id }"
          @click="view = { kind: 'target', id: t.id }"
        >
          <span class="nav-text">{{ t.label || t.scope || "Untitled" }}</span>
          <span class="tag">{{ t.scope.includes("/") ? "REPO" : "ORG" }}</span>
        </button>
        <p v-if="config && !config.targets.length" class="muted empty">No sectors yet. Add a target in Settings.</p>

        <div class="hud-label nav-label">// Ops</div>
        <button class="nav-item" :class="{ active: view.kind === 'releases' }" @click="view = { kind: 'releases' }">
          <span class="nav-text">Releases</span>
        </button>
        <button class="nav-item" :class="{ active: view.kind === 'dependabot' }" @click="view = { kind: 'dependabot' }">
          <span class="nav-text">Dependabot</span>
        </button>

        <div class="hud-label nav-label">// Comms</div>
        <button class="nav-item" :class="{ active: view.kind === 'inbox' }" @click="view = { kind: 'inbox' }">
          <span class="nav-text">Inbox</span>
          <span v-if="unread" class="badge info">{{ unread }} new</span>
        </button>
        <button class="nav-item" :class="{ active: view.kind === 'todos' }" @click="view = { kind: 'todos' }">
          <span class="nav-text">Todos</span>
          <span v-if="openTodos" class="tag">{{ openTodos }} open</span>
        </button>

        <div class="hud-label nav-label">// Claude</div>
        <button class="nav-item" :class="{ active: view.kind === 'runs' }" @click="view = { kind: 'runs' }">
          <span class="nav-text">Runs</span>
          <span v-if="runningCount" class="badge info">{{ runningCount }} active</span>
        </button>
        <button class="nav-item" :class="{ active: view.kind === 'schedules' }" @click="view = { kind: 'schedules' }">
          <span class="nav-text">Schedules</span>
        </button>
        <button class="nav-item" :class="{ active: view.kind === 'settings' }" @click="view = { kind: 'settings' }">
          <span class="nav-text">Settings</span>
        </button>
      </nav>

      <div class="status">
        <div class="link-state" :class="{ bad: !!pollError || !!viewerError }">
          <span class="dot" />
          <span v-if="viewerError">GitHub link down</span>
          <span v-else-if="pollError" :title="pollError">Scan failed</span>
          <span v-else-if="lastPoll">Scan {{ new Date(lastPoll).toLocaleTimeString() }}</span>
          <span v-else>Link standby</span>
        </div>
        <button class="scan" @click="api.pollNow()">Scan</button>
      </div>
    </aside>

    <main class="main">
      <div v-if="viewerError && view.kind !== 'settings'" class="error banner">
        GitHub is not connected: {{ viewerError }}
      </div>
      <div v-else-if="pollError && view.kind !== 'settings'" class="error banner">
        Scan failed: {{ pollError }}
      </div>
      <div v-if="rejectedInputs.length && view.kind !== 'settings'" class="error banner">
        {{ rejectedInputs.join(", ") }} {{ rejectedInputs.length > 1 ? "were" : "was" }} rejected and paused:
        <a href="#" @click.prevent="view = { kind: 'settings' }">fix in Settings</a>
      </div>
      <OverviewView
        v-if="view.kind === 'target' && currentTarget"
        :key="currentTarget.id"
        :target="currentTarget"
        :config="config!"
        :runs="runs"
        @run-started="openRun"
        @open-settings="(start) => (view = { kind: 'settings', start })"
        @open-run="(id) => { selectedRunId = id; view = { kind: 'runs' }; }"
        @select-target="(id) => (view = { kind: 'target', id })"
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
    </main>
  </div>
</template>

<style scoped>
.shell {
  display: grid;
  grid-template-columns: 240px 1fr;
  height: 100vh;
}

.sidebar {
  background: var(--sidebar-bg);
  border-right: 1px solid var(--border);
  box-shadow: var(--sidebar-shadow);
  display: flex;
  flex-direction: column;
  padding: 18px 12px 14px;
  gap: 18px;
  overflow-y: auto;
  position: relative;
  z-index: 1;
}

.brand {
  display: flex;
  align-items: center;
  gap: 10px;
  padding: 0 6px 14px;
  border-bottom: 1px solid var(--border);
}

.logo {
  width: 38px;
  height: 38px;
  color: var(--accent);
  filter: var(--logo-glow);
  flex: none;
}

.wordmark {
  font-family: var(--font-display);
  font-weight: 800;
  font-size: 17px;
  letter-spacing: calc(var(--heading-tracking) * 2 + 0.06em);
  color: var(--accent);
  text-shadow: var(--title-glow);
}

nav {
  display: flex;
  flex-direction: column;
  gap: 3px;
  flex: 1;
}

.nav-label {
  padding: 14px 8px 6px;
}

.nav-item {
  display: flex;
  align-items: center;
  gap: 8px;
  text-align: left;
  padding: 7px 10px;
  border: 1px solid transparent;
  background: transparent;
  color: var(--text);
  font-size: 14px;
  letter-spacing: 0.08em;
}

.nav-item:hover:not(:disabled) {
  box-shadow: none;
  border-color: var(--border);
}

.nav-item.active {
  border-color: var(--accent-dim);
  background: linear-gradient(90deg, rgb(var(--accent-rgb) / 14%), rgb(var(--accent-rgb) / 3%));
  color: var(--accent);
  box-shadow: inset 0 0 14px rgb(var(--accent-rgb) / 10%);
}

.nav-text {
  flex: 1;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}

.tag {
  font-family: var(--font-mono);
  font-size: 9.5px;
  letter-spacing: 0.1em;
  color: var(--muted);
}

.empty {
  padding: 0 8px;
  font-size: 13px;
}

.status {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 8px;
  padding: 10px 6px 0;
  border-top: 1px solid var(--border);
}

.link-state {
  display: flex;
  align-items: center;
  gap: 7px;
  font-family: var(--font-mono);
  font-size: 10.5px;
  text-transform: uppercase;
  letter-spacing: 0.08em;
  color: var(--ok);
}

.link-state.bad {
  color: var(--bad);
}

.dot {
  width: 6px;
  height: 6px;
  border-radius: 50%;
  background: currentcolor;
  box-shadow: var(--dot-glow);
  animation: pulse 2s ease-in-out infinite;
}

.scan {
  font-size: 11px;
  padding: 3px 10px;
}

.main {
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

.banner {
  margin: 16px 28px 0;
}
</style>
