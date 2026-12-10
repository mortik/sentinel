<script setup lang="ts">
import { enterToSend } from "../enterToSend";
import { computed, nextTick, onMounted, onUnmounted, ref, watch } from "vue";
import type { UnlistenFn } from "@tauri-apps/api/event";
import { openUrl } from "@tauri-apps/plugin-opener";
import { api, on, terminalName, timeAgo, type Config, type Run, type RunEvent } from "../api";

const props = defineProps<{ runs: Run[]; config: Config }>();
const selected = defineModel<string | null>("selected");

const events = ref<RunEvent[]>([]);
const reply = ref("");
const busy = ref(false);
const error = ref<string | null>(null);
const logEl = ref<HTMLElement | null>(null);
let unlisten: UnlistenFn | undefined;

const run = computed(() => props.runs.find((r) => r.id === selected.value) ?? null);
const active = computed(() => run.value?.status === "running" || run.value?.status === "queued");

const allow = ref<Record<string, { rule: string; on: boolean }>>({});

watch(
  () => [run.value?.id, run.value?.denials.length],
  () => {
    allow.value = Object.fromEntries((run.value?.denials ?? []).map((d, i) => [String(i), { rule: d.rule, on: true }]));
  },
  { immediate: true },
);

function allowAndContinue() {
  if (!run.value) return;
  const id = run.value.id;
  const rules = Object.values(allow.value)
    .filter((a) => a.on && a.rule.trim())
    .map((a) => a.rule.trim());
  if (!rules.length) return;
  act(async () => {
    await api.allowAndContinue(id, rules);
  });
}

function targetLabel(id: string) {
  const t = props.config.targets.find((t) => t.id === id);
  return t ? t.label || t.scope : "removed target";
}

function sourceText(r: Run) {
  switch (r.source.kind) {
    case "githubComment":
      return `GitHub comment by ${r.source.author}`;
    case "telegram":
      return "Telegram";
    case "schedule":
      return `Schedule: ${r.source.name}`;
    default:
      return "Dashboard";
  }
}

function statusClass(s: Run["status"]) {
  return { done: "ok", failed: "bad", running: "info", queued: "info", stopped: "warn", interrupted: "warn" }[s];
}

async function scrollToEnd() {
  await nextTick();
  logEl.value?.scrollTo({ top: logEl.value.scrollHeight });
}

watch(
  selected,
  async (id) => {
    events.value = id ? await api.getRunEvents(id) : [];
    error.value = null;
    scrollToEnd();
  },
  { immediate: true },
);

async function act(fn: () => Promise<unknown>) {
  busy.value = true;
  error.value = null;
  try {
    await fn();
  } catch (e) {
    error.value = String(e);
  } finally {
    busy.value = false;
  }
}

function sendReply() {
  if (!run.value || busy.value || active.value || !reply.value.trim()) return;
  const id = run.value.id;
  act(async () => {
    await api.replyRun(id, reply.value.trim());
    reply.value = "";
  });
}

onMounted(async () => {
  if (!selected.value && props.runs[0]) selected.value = props.runs[0].id;
  unlisten = await on<RunEvent>("run-event", (ev) => {
    if (ev.runId === selected.value) {
      events.value.push(ev);
      scrollToEnd();
    }
  });
});
onUnmounted(() => unlisten?.());
</script>

<template>
  <div class="runs">
    <ul class="list">
      <li v-if="!runs.length" class="muted none">No runs yet. Start one from a target, a GitHub comment or Telegram.</li>
      <li v-for="r in runs" :key="r.id" :class="{ active: r.id === selected }" @click="selected = r.id">
        <div class="row">
          <span class="badge" :class="statusClass(r.status)">{{ r.status }}</span>
          <span v-if="r.denials.length && r.status !== 'running' && r.status !== 'queued'" class="badge warn">needs approval</span>
          <span class="loc">{{ r.repo }}<template v-if="r.number">#{{ r.number }}</template></span>
          <span class="spacer" />
          <span class="muted small">{{ timeAgo(r.createdAt) }}</span>
        </div>
        <div class="prompt muted">{{ r.prompt }}</div>
      </li>
    </ul>

    <section v-if="run" class="detail">
      <header class="row">
        <div>
          <h1>
            {{ run.repo }}<template v-if="run.number">#{{ run.number }}</template>
            <span class="badge" :class="statusClass(run.status)">{{ run.status }}</span>
          </h1>
          <div class="muted small">
            <code>{{ run.id }}</code> · {{ targetLabel(run.targetId) }} · {{ sourceText(run) }}
            <template v-if="run.branch"> · branch <code>{{ run.branch }}</code></template>
            <template v-if="run.costUsd != null"> · ${{ run.costUsd.toFixed(2) }}</template>
          </div>
          <div v-if="run.worktree" class="muted small"><code>{{ run.worktree }}</code></div>
        </div>
        <span class="spacer" />
        <button v-if="run.number" @click="openUrl(`https://github.com/${run.repo}/issues/${run.number}`)">GitHub</button>
        <button v-if="run.source.kind === 'githubComment'" @click="openUrl((run.source as any).commentUrl)">Comment</button>
        <button v-if="active" class="danger" :disabled="busy" @click="act(() => api.stopRun(run!.id))">Stop</button>
        <button
          v-if="!active && ['failed', 'interrupted', 'stopped'].includes(run.status)"
          class="primary"
          :disabled="busy"
          :title="run.sessionId ? 'Resume the session and continue where it stopped' : 'Start the run again with its original request'"
          @click="act(() => api.retryRun(run!.id))"
        >
          Retry
        </button>
        <template v-else-if="run.worktree">
          <button :disabled="busy" title="Continue this session interactively in a terminal" @click="act(() => api.openTerminal(run!.id))">
            Open in {{ terminalName(config.terminal) }}
          </button>
          <button :disabled="busy" title="git worktree remove --force" @click="act(() => api.removeWorktree(run!.id))">
            Remove worktree
          </button>
        </template>
      </header>

      <div class="request panel">
        <div class="hud-label">// Directive</div>
        <div class="directive">{{ run.prompt }}</div>
        <details v-if="run.context" class="context">
          <summary class="hud-label">// Context sent with it</summary>
          <pre>{{ run.context }}</pre>
        </details>
      </div>

      <div ref="logEl" class="log panel">
        <div v-for="e in events" :key="e.seq" class="ev" :class="e.kind">
          <span class="kind">{{ e.kind }}</span>
          <pre>{{ e.text }}</pre>
        </div>
        <div v-if="active" class="working"><span class="cursor" />Processing</div>
      </div>

      <div v-if="!active && run.denials.length" class="blocked panel">
        <div class="hud-label blocked-title">// Blocked — {{ run.denials.length }} tool call{{ run.denials.length > 1 ? "s" : "" }} needed approval</div>
        <div v-for="(d, i) in run.denials" :key="i" class="denial">
          <input v-model="allow[String(i)].on" type="checkbox" />
          <code class="detail">{{ d.detail }}</code>
          <input v-model="allow[String(i)].rule" class="rule" />
        </div>
        <div class="row">
          <span class="muted small">Checked rules are added to {{ targetLabel(run.targetId) }}'s allowed tools; the session then continues.</span>
          <span class="spacer" />
          <button v-if="run.worktree" :disabled="busy" @click="act(() => api.openTerminal(run!.id))">Open in {{ terminalName(config.terminal) }}</button>
          <button class="primary" :disabled="busy || !run.sessionId" @click="allowAndContinue">Allow &amp; continue</button>
        </div>
      </div>

      <div v-if="error" class="error">{{ error }}</div>

      <div v-if="!active && run.sessionId" class="reply">
        <textarea v-model="reply" rows="2" placeholder="Follow up in the same session and worktree…" @keydown="enterToSend($event, sendReply)" />
        <button class="primary" :disabled="busy || !reply.trim()" @click="sendReply">Send</button>
      </div>
    </section>
  </div>
</template>

<style scoped>
.runs {
  display: grid;
  grid-template-columns: 320px 1fr;
  height: 100vh;
}

.list {
  list-style: none;
  margin: 0;
  padding: 0;
  border-right: 1px solid var(--border);
  background: var(--inset-bg);
  overflow-y: auto;
}

.list li {
  padding: 10px 14px;
  border: 1px solid transparent;
  border-bottom-color: rgb(var(--accent-rgb) / 7%);
  cursor: pointer;
}

.list li:hover {
  background: var(--bg-hover);
}

.list li.active {
  background: linear-gradient(90deg, rgb(var(--accent-rgb) / 12%), rgb(var(--accent-rgb) / 3%));
  border-color: var(--accent-dim);
}

.none {
  cursor: default !important;
}

.loc {
  font-family: var(--font-mono);
  font-size: 12px;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}

.prompt {
  font-size: 12.5px;
  margin-top: 4px;
  display: -webkit-box;
  -webkit-line-clamp: 2;
  -webkit-box-orient: vertical;
  overflow: hidden;
}

.small {
  font-size: 12px;
}

.detail {
  display: flex;
  flex-direction: column;
  gap: 12px;
  padding: 20px 24px;
  min-width: 0;
  overflow: hidden;
}

h1 {
  margin: 0 0 4px;
  font-size: 20px;
  color: var(--heading);
  text-shadow: var(--title-glow);
  display: flex;
  gap: 8px;
  align-items: center;
}

.request {
  padding: 10px 14px;
  flex: none;
}

.directive {
  white-space: pre-wrap;
  max-height: 20vh;
  overflow-y: auto;
}

.context {
  margin-top: 8px;
}

.context summary {
  cursor: pointer;
  user-select: none;
}

.context pre {
  margin: 6px 0 0;
  max-height: 35vh;
  overflow: auto;
  white-space: pre-wrap;
  font-family: var(--font-mono);
  font-size: 12px;
  color: var(--muted);
}

.log {
  flex: 1;
  overflow-y: auto;
  background: var(--log-bg);
  padding: 10px 0;
}

.ev {
  display: grid;
  grid-template-columns: 90px 1fr;
  gap: 8px;
  padding: 3px 12px;
}

.ev .kind {
  font-family: var(--font-mono);
  font-size: 10px;
  letter-spacing: 0.1em;
  color: var(--accent-dim);
  text-transform: uppercase;
  padding-top: 2px;
}

.ev pre {
  margin: 0;
  white-space: pre-wrap;
  word-break: break-word;
}

.ev.tool pre,
.ev.tool_result pre {
  color: var(--muted);
}

.ev.tool_result pre {
  max-height: 120px;
  overflow: hidden;
}

.ev.directive {
  border-top: 1px solid var(--border);
  margin-top: 6px;
  padding-top: 8px;
}

.ev.directive .kind {
  color: var(--accent);
}

.ev.directive pre {
  color: var(--text);
}

.ev.result {
  border-top: 1px solid var(--border);
  margin-top: 6px;
  padding-top: 8px;
}

.ev.result .kind {
  color: var(--ok);
}

.ev.error .kind,
.ev.stderr .kind {
  color: var(--bad);
}

.working {
  display: flex;
  align-items: center;
  gap: 8px;
  padding: 6px 12px;
  font-family: var(--font-mono);
  font-size: 11px;
  letter-spacing: 0.12em;
  text-transform: uppercase;
  color: var(--accent);
}

.cursor {
  width: 8px;
  height: 14px;
  background: var(--accent);
  box-shadow: var(--glow);
  animation: pulse 1s steps(2) infinite;
}

.blocked {
  padding: 12px 14px;
  display: flex;
  flex-direction: column;
  gap: 8px;
  border-color: color-mix(in srgb, var(--warn) 45%, transparent);
}

.blocked::before,
.blocked::after {
  border-color: var(--warn);
}

.blocked-title {
  color: var(--warn);
}

.denial {
  display: grid;
  grid-template-columns: auto 1fr 260px;
  gap: 10px;
  align-items: center;
}

.denial .detail {
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
  color: var(--text);
}

.ev.denied .kind {
  color: var(--warn);
}

.reply {
  display: flex;
  gap: 8px;
  align-items: flex-end;
}
</style>
