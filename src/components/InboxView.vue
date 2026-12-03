<script setup lang="ts">
import { computed, onMounted, onUnmounted, ref, watch } from "vue";
import type { UnlistenFn } from "@tauri-apps/api/event";
import { openUrl } from "@tauri-apps/plugin-opener";
import { api, on, sourceTag, timeAgo, type Config, type InboxItem, type Run } from "../api";

const props = defineProps<{ config: Config }>();
const emit = defineEmits<{ "run-started": [run: Run] }>();

const items = ref<InboxItem[]>([]);
const showDone = ref(false);
const filter = ref<string | null>(null);
const expanded = ref<string | null>(null);
const asking = ref<{ item: InboxItem; targetId: string; repo: string; prompt: string } | null>(null);
const busy = ref(false);
const error = ref<string | null>(null);
const unlisten: UnlistenFn[] = [];

const inputs = computed(() => props.config.inputs);
const inputById = computed(() => Object.fromEntries(inputs.value.map((i) => [i.id, i])));
const visible = computed(() => items.value.filter((i) => !filter.value || i.inputId === filter.value));
const unreadBy = computed(() => {
  const counts: Record<string, number> = {};
  for (const i of items.value) if (!i.read && !i.done) counts[i.inputId] = (counts[i.inputId] ?? 0) + 1;
  return counts;
});
const unreadTotal = computed(() => Object.values(unreadBy.value).reduce((a, b) => a + b, 0));

const presets = [
  "Create a GitHub issue for this with a clear title, context and acceptance criteria. Reply with its link.",
  "Investigate this report in the code and summarise the likely cause and where a fix would go.",
  "Draft a short, friendly reply to this message that I can send myself.",
];

async function load() {
  items.value = await api.listInbox(showDone.value);
}

function label(item: InboxItem) {
  return inputById.value[item.inputId]?.label ?? item.kind;
}

async function toggleExpand(item: InboxItem) {
  expanded.value = expanded.value === item.id ? null : item.id;
  if (!item.read) {
    item.read = true;
    await api.setInboxState([item.id], { read: true });
  }
}

async function setDone(item: InboxItem, done: boolean) {
  await api.setInboxState([item.id], { done, read: true });
}

async function saveTodo(item: InboxItem) {
  const text = (item.title && item.title !== "Mention" ? item.title : item.body).split("\n")[0].slice(0, 120);
  const source = [label(item), item.channel, item.author].filter(Boolean).join(" · ");
  await api.addTodo(text, {
    notes: `${item.body}\n\n${source}`,
    targetId: inputById.value[item.inputId]?.targetId ?? null,
    link: item.url,
  });
  await api.setInboxState([item.id], { read: true, done: true });
}

async function markAllRead() {
  const ids = visible.value.filter((i) => !i.read).map((i) => i.id);
  if (ids.length) await api.setInboxState(ids, { read: true });
}

function reposOf(targetId: string): string[] {
  const t = props.config.targets.find((t) => t.id === targetId);
  if (!t) return [];
  const repos = Object.keys(t.repoPaths);
  return t.scope.includes("/") && !repos.includes(t.scope) ? [t.scope, ...repos] : repos;
}

function ask(item: InboxItem) {
  error.value = null;
  const targetId = inputById.value[item.inputId]?.targetId ?? props.config.targets[0]?.id ?? "";
  asking.value = { item, targetId, repo: reposOf(targetId)[0] ?? "", prompt: presets[0] };
}

watch(
  () => asking.value?.targetId,
  (id, old) => {
    if (asking.value && id && old && id !== old) asking.value.repo = reposOf(id)[0] ?? "";
  },
);

async function start() {
  const a = asking.value;
  if (!a) return;
  const i = a.item;
  const where = [label(i), i.channel].filter(Boolean).join(" ");
  const context = [
    `Source: ${where}${i.author ? `, from ${i.author}` : ""}, ${new Date(i.createdAt).toUTCString()}`,
    i.title ? `Title: ${i.title}` : null,
    i.url ? `Link: ${i.url}` : null,
    "",
    i.body,
  ]
    .filter((l) => l !== null)
    .join("\n");
  busy.value = true;
  error.value = null;
  try {
    const run = await api.startRun(a.targetId, a.repo, null, `${a.prompt}\n\n--- Inbox item ---\n${context}`);
    await api.setInboxState([i.id], { read: true });
    asking.value = null;
    emit("run-started", run);
  } catch (e) {
    error.value = String(e);
  } finally {
    busy.value = false;
  }
}

watch(showDone, load);

onMounted(async () => {
  await load();
  unlisten.push(await on("inbox-changed", load));
});
onUnmounted(() => unlisten.forEach((u) => u()));
</script>

<template>
  <div class="page">
    <header class="row head">
      <div>
        <div class="hud-label">Comms // all channels</div>
        <h1><span class="glyph">◈</span>Inbox</h1>
        <span class="hud-label">{{ unreadTotal }} unread · {{ items.length }} {{ showDone ? "total" : "open" }}</span>
      </div>
      <span class="spacer" />
      <div class="head-actions">
        <label class="check"><input v-model="showDone" type="checkbox" /> Show done</label>
        <button :disabled="!visible.some((i) => !i.read)" @click="markAllRead">Mark all read</button>
      </div>
    </header>

    <div class="filters">
      <button class="chip" :class="{ on: !filter }" @click="filter = null">All</button>
      <button v-for="i in inputs" :key="i.id" class="chip" :class="{ on: filter === i.id }" @click="filter = i.id">
        <span class="tag">{{ sourceTag[i.source.kind] }}</span>
        {{ i.label }}
        <span v-if="unreadBy[i.id]" class="n">{{ unreadBy[i.id] }}</span>
      </button>
    </div>

    <p v-if="!inputs.length" class="muted">No inputs yet. Add Slack, Discord or a JSON feed under Settings → Inputs.</p>

    <div v-if="asking" class="ask panel">
      <div class="row">
        <strong>Claude on: {{ asking.item.title || asking.item.body.slice(0, 80) }}</strong>
        <span class="spacer" />
        <button @click="asking = null">Cancel</button>
      </div>
      <div class="cols">
        <label>
          Sector
          <select v-model="asking.targetId">
            <option v-for="t in config.targets" :key="t.id" :value="t.id">{{ t.label || t.scope }}</option>
          </select>
        </label>
        <label>
          Repository
          <input v-model="asking.repo" list="inbox-repos" placeholder="owner/repo" />
          <datalist id="inbox-repos">
            <option v-for="r in reposOf(asking.targetId)" :key="r" :value="r" />
          </datalist>
        </label>
      </div>
      <div class="presets">
        <button v-for="p in presets" :key="p" class="preset" @click="asking.prompt = p">{{ p }}</button>
      </div>
      <textarea v-model="asking.prompt" rows="3" />
      <div v-if="error" class="error">{{ error }}</div>
      <div class="row">
        <span class="muted small">The item's text and link are appended to the request.</span>
        <span class="spacer" />
        <button class="primary" :disabled="busy || !asking.prompt.trim() || !asking.repo.includes('/')" @click="start">
          {{ busy ? "Starting…" : "Start run" }}
        </button>
      </div>
    </div>

    <section class="panel list">
      <p v-if="!visible.length" class="none hud-label">// No transmissions</p>
      <article
        v-for="i in visible"
        :key="i.id"
        class="item"
        :class="{ unread: !i.read, done: i.done, open: expanded === i.id }"
      >
        <span class="tag" :class="i.kind">{{ sourceTag[i.kind] }}</span>
        <div class="content" role="button" tabindex="0" @click="toggleExpand(i)" @keydown.enter="toggleExpand(i)">
          <div class="meta">
            <span class="src">{{ label(i) }}<template v-if="i.channel"> · {{ i.channel }}</template></span>
            <span v-if="i.author" class="author">{{ i.author }}</span>
            <span class="mono muted">T-{{ timeAgo(i.createdAt) }}</span>
            <span v-if="i.title === 'Mention'" class="badge info">mention</span>
            <span v-if="i.sourceState" class="badge" :class="i.sourceDone ? 'ok' : 'info'" title="Status at the source">{{
              i.sourceState.toLowerCase().replace(/_/g, " ")
            }}</span>
            <span v-if="i.done && !i.sourceDone" class="badge ok">done</span>
          </div>
          <div v-if="i.title && i.title !== 'Mention'" class="title">{{ i.title }}</div>
          <div class="body">{{ i.body }}</div>
        </div>
        <div class="actions">
          <button v-if="i.url" title="Open at the source" @click="openUrl(i.url)">Open</button>
          <button title="Start a Claude run with this item" @click="ask(i)">Claude</button>
          <button v-if="!i.done" title="Save as a todo and mark done" @click="saveTodo(i)">Todo</button>
          <button v-if="!i.done" @click="setDone(i, true)">Done</button>
          <button v-else @click="setDone(i, false)">Reopen</button>
        </div>
      </article>
    </section>
  </div>
</template>

<style scoped>
.page {
  padding: 24px 28px;
  display: flex;
  flex-direction: column;
  gap: 16px;
}

.head {
  align-items: flex-end;
  padding-bottom: 14px;
  border-bottom: 1px solid var(--border);
}

h1 {
  margin: 2px 0;
  font-size: 26px;
  color: var(--heading);
  text-shadow: var(--title-glow);
}

.glyph {
  color: var(--accent);
  margin-right: 10px;
  font-size: 0.8em;
}

.head-actions {
  display: flex;
  align-items: center;
  gap: 14px;
}

.check {
  display: flex;
  align-items: center;
  gap: 6px;
  font-size: 13px;
  text-transform: uppercase;
  letter-spacing: 0.08em;
  color: var(--muted);
}

.filters {
  display: flex;
  flex-wrap: wrap;
  gap: 6px;
}

.chip {
  display: inline-flex;
  align-items: center;
  gap: 6px;
  color: var(--text);
  border-color: var(--border);
  font-size: 12px;
  padding: 4px 10px;
}

.chip.on {
  color: var(--accent);
  border-color: var(--accent);
  background: rgb(var(--accent-rgb) / 12%);
}

.n {
  font-family: var(--font-mono);
  font-size: 10.5px;
  color: var(--void);
  background: var(--accent);
  padding: 0 5px;
}

.tag {
  font-family: var(--font-mono);
  font-size: 9.5px;
  font-weight: 600;
  letter-spacing: 0.08em;
  color: var(--muted);
}

.item .tag {
  border: 1px solid currentcolor;
  padding: 1px 5px;
  align-self: flex-start;
  margin-top: 2px;
  min-width: 42px;
  text-align: center;
}

.tag.slack {
  color: var(--slack);
}

.tag.discord {
  color: var(--discord);
}

.tag.feed {
  color: var(--warn);
}

.ask {
  padding: 14px;
  display: flex;
  flex-direction: column;
  gap: 10px;
  border-color: var(--accent-dim);
}

.cols {
  display: grid;
  grid-template-columns: 1fr 1fr;
  gap: 10px;
}

.cols label {
  display: flex;
  flex-direction: column;
  gap: 4px;
  font-size: 12px;
  font-weight: 600;
  text-transform: uppercase;
  letter-spacing: 0.1em;
  color: var(--muted);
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

.small {
  font-size: 12px;
}

.none {
  margin: 0;
  padding: 16px;
}

.item {
  display: flex;
  gap: 12px;
  padding: 11px 14px;
  border-bottom: 1px solid rgb(var(--accent-rgb) / 7%);
}

.item:last-child {
  border-bottom: none;
}

.item:hover {
  background: var(--bg-hover);
}

.item.unread {
  background: linear-gradient(90deg, rgb(var(--accent-rgb) / 7%), transparent 60%);
}

.item.unread .src {
  color: var(--accent);
}

.item.done {
  opacity: 0.55;
}

.content {
  flex: 1;
  min-width: 0;
  cursor: pointer;
}

.meta {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  gap: 4px 10px;
  font-size: 13px;
}

.src {
  font-weight: 700;
  letter-spacing: 0.04em;
}

.author {
  color: var(--heading);
}

.mono {
  font-family: var(--font-mono);
  font-size: 11px;
}

.title {
  font-weight: 600;
  margin-top: 3px;
}

.body {
  margin-top: 3px;
  white-space: pre-wrap;
  word-break: break-word;
  color: var(--text-soft);
  display: -webkit-box;
  -webkit-line-clamp: 3;
  -webkit-box-orient: vertical;
  overflow: hidden;
}

.item.open .body {
  -webkit-line-clamp: unset;
  display: block;
}

.actions {
  display: flex;
  gap: 6px;
  align-items: flex-start;
  opacity: 0;
}

.actions button {
  font-size: 11px;
  padding: 3px 9px;
}

.item:hover .actions,
.item.open .actions,
.actions:focus-within {
  opacity: 1;
}
</style>
