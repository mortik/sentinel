<script setup lang="ts">
import { computed, onMounted, onUnmounted, ref, watch } from "vue";
import type { UnlistenFn } from "@tauri-apps/api/event";
import { openUrl } from "@tauri-apps/plugin-opener";
import { api, on, reposOfTarget, timeAgo, type Config, type Run, type Todo } from "../api";
import { loadChoices, topicChoices, topics } from "../topics";

const props = defineProps<{ config: Config; targetId?: string | null; compact?: boolean; epic?: { url: string; repo: string } }>();
const emit = defineEmits<{ "run-started": [run: Run]; promoted: [] }>();

const todos = ref<Todo[]>([]);
const showDone = ref(false);
const text = ref("");
const newTarget = ref<string | null>(null);
const sectorFilter = ref<string | null>(null);
const newTopic = ref<string | null>(null);
const topicFilter = ref<string | null>(null);
const editing = ref<Todo | null>(null);
const action = ref<{ todo: Todo; mode: "issue" | "claude"; targetId: string; repo: string; prompt: string } | null>(null);
const busy = ref(false);
const error = ref<string | null>(null);
let unlisten: UnlistenFn | undefined;

const scoped = computed(() => props.targetId !== undefined && props.targetId !== null);
const visible = computed(() =>
  todos.value.filter((t) => {
    if (props.epic) return t.epic === props.epic.url;
    if (topicFilter.value && t.epic !== topicFilter.value) return false;
    const sector = scoped.value ? props.targetId : sectorFilter.value;
    return !sector || t.targetId === sector;
  }),
);
const openCount = computed(() => visible.value.filter((t) => !t.done).length);

function sectorName(id: string | null) {
  const t = props.config.targets.find((t) => t.id === id);
  return t ? t.label || t.scope : null;
}

// A sector's list offers your topics and that sector's epics.
const choices = computed(() => topicChoices.value.filter((c) => !c.epic || !scoped.value || c.targetId === props.targetId));

const topicTitle = (url: string) => topicChoices.value.find((t) => t.url === url)?.title ?? `Epic #${url.split("/").pop()}`;

async function setTopic(t: Todo, epic: string | null) {
  await api.updateTodo({ ...t, epic });
}

// A topic taken off the list must not keep filtering.
watch(choices, (list) => {
  const gone = (url: string | null) => !!url && !list.some((t) => t.url === url);
  if (gone(topicFilter.value)) topicFilter.value = null;
  if (gone(newTopic.value)) newTopic.value = null;
});

async function load() {
  todos.value = await api.listTodos(showDone.value);
}

async function add() {
  if (!text.value.trim()) return;
  const targetId = scoped.value ? props.targetId! : (newTarget.value ?? sectorFilter.value);
  await api.addTodo(text.value, { targetId, epic: props.epic?.url ?? newTopic.value ?? topicFilter.value });
  text.value = "";
}

async function toggle(t: Todo) {
  await api.updateTodo({ ...t, done: !t.done });
}

function edit(t: Todo) {
  editing.value = editing.value?.id === t.id ? null : { ...t };
}

async function saveEdit() {
  if (!editing.value || !editing.value.text.trim()) return;
  await api.updateTodo(editing.value);
  editing.value = null;
}

function startAction(t: Todo, mode: "issue" | "claude") {
  error.value = null;
  const targetId = t.targetId ?? props.config.targets[0]?.id ?? "";
  const target = props.config.targets.find((x) => x.id === targetId);
  action.value = {
    todo: t,
    mode,
    targetId,
    repo: props.epic?.repo ?? reposOfTarget(target)[0] ?? "",
    prompt: "Take care of this small task. Keep the change minimal; push a branch and open a draft PR if code changes.",
  };
}

async function runAction() {
  const a = action.value;
  if (!a || !a.repo.includes("/")) return;
  busy.value = true;
  error.value = null;
  try {
    if (a.mode === "issue") {
      await api.promoteTodo(a.todo.id, a.repo);
      emit("promoted");
    } else {
      const task = [a.todo.text, a.todo.notes].filter(Boolean).join("\n\n");
      const run = await api.startRun(a.targetId, a.repo, null, a.prompt, `--- Todo ---\n${task}`);
      emit("run-started", run);
    }
    action.value = null;
  } catch (e) {
    error.value = String(e);
  } finally {
    busy.value = false;
  }
}

async function remove(t: Todo) {
  await api.deleteTodo(t.id);
}

onMounted(async () => {
  void loadChoices();
  await load();
  unlisten = await on("todos-changed", load);
});
onUnmounted(() => unlisten?.());
</script>

<template>
  <section class="panel todos" :class="{ compact }">
    <header class="row head">
      <h2>Todos</h2>
      <span class="count" :class="{ zero: !openCount }">{{ openCount }}</span>
      <span class="spacer" />
      <select v-if="!scoped && !compact" v-model="sectorFilter" class="sector-filter">
        <option :value="null">All sectors</option>
        <option v-for="t in config.targets" :key="t.id" :value="t.id">{{ t.label || t.scope }}</option>
      </select>
      <select v-if="!compact && !epic && choices.length" v-model="topicFilter" class="sector-filter" aria-label="Show todos of topic">
        <option :value="null">All topics</option>
        <option v-for="t in choices" :key="t.url" :value="t.url">{{ t.title }}</option>
      </select>
      <label class="check"><input v-model="showDone" type="checkbox" @change="load" /> Done</label>
    </header>

    <form v-if="!epic" class="add row" @submit.prevent="add">
      <input v-model="text" placeholder="Something small to do… (Enter)" />
      <select v-if="!scoped" v-model="newTarget" class="sector-select" title="Sector">
        <option :value="null">{{ sectorFilter ? sectorName(sectorFilter) : "No sector" }}</option>
        <option v-for="t in config.targets" :key="t.id" :value="t.id">{{ t.label || t.scope }}</option>
      </select>
      <select v-if="!topicFilter" v-model="newTopic" class="topic-select" title="Topic" aria-label="Topic">
        <option :value="null">No topic</option>
        <option v-for="t in choices" :key="t.url" :value="t.url">{{ t.title }}</option>
      </select>
      <button type="submit" :disabled="!text.trim()">Add</button>
    </form>

    <div v-if="action" class="action">
      <div class="row">
        <strong>{{ action.mode === "issue" ? "Promote to issue" : "Hand to Claude" }}: {{ action.todo.text }}</strong>
        <span class="spacer" />
        <button @click="action = null">Cancel</button>
      </div>
      <div class="row">
        <select v-if="action.mode === 'claude'" v-model="action.targetId" class="sector-select">
          <option v-for="t in config.targets" :key="t.id" :value="t.id">{{ t.label || t.scope }}</option>
        </select>
        <input v-model="action.repo" :list="`todo-repos-${action.todo.id}`" placeholder="owner/repo" />
        <datalist :id="`todo-repos-${action.todo.id}`">
          <option v-for="r in reposOfTarget(config.targets.find((t) => t.id === action!.targetId))" :key="r" :value="r" />
        </datalist>
      </div>
      <textarea v-if="action.mode === 'claude'" v-model="action.prompt" rows="2" />
      <p v-else class="muted small">Creates the issue with the todo as title and its notes as body, then ticks the todo off with the link.<template v-if="action.todo.epic"> The issue becomes a sub-issue of the todo's epic.</template></p>
      <div v-if="error" class="error">{{ error }}</div>
      <div class="row">
        <span class="spacer" />
        <button class="primary" :disabled="busy || !action.repo.includes('/')" @click="runAction">
          {{ busy ? "Working…" : action.mode === "issue" ? "Create issue" : "Start run" }}
        </button>
      </div>
    </div>

    <p v-if="!visible.length" class="none muted">Nothing queued</p>
    <ul>
      <li v-for="t in visible" :key="t.id" :class="{ done: t.done }">
        <div class="line">
          <input type="checkbox" :checked="t.done" :aria-label="`Done: ${t.text}`" @change="toggle(t)" />
          <div class="text" role="button" tabindex="0" @click="edit(t)" @keydown.enter="edit(t)">
            <span>{{ t.text }}</span>
            <span v-if="t.notes" class="has-notes" title="Has notes">≡</span>
            <span v-if="!scoped && sectorName(t.targetId)" class="badge">{{ sectorName(t.targetId) }}</span>
            <span v-if="!epic && t.epic" class="badge info topic-badge" :title="topicTitle(t.epic)"><span>{{ topicTitle(t.epic) }}</span></span>
            <span class="age mono">{{ timeAgo(t.done ? (t.doneAt ?? t.createdAt) : t.createdAt) }} ago</span>
          </div>
          <button
            v-if="!t.done && topics.current && t.epic !== topics.current.url"
            class="to-topic"
            :title="`Move to the current topic: ${topics.current.title}`"
            @click="setTopic(t, topics.current.url)"
          >
            + Topic
          </button>
          <div class="actions">
            <button v-if="t.link" title="Open link" @click="openUrl(t.link)">Link</button>
            <template v-if="!t.done">
              <button title="Hand this to Claude" @click="startAction(t, 'claude')">Claude</button>
              <button title="Turn into a GitHub issue" @click="startAction(t, 'issue')">Issue</button>
            </template>
            <button class="danger" title="Delete" @click="remove(t)">✕</button>
          </div>
        </div>
        <form v-if="editing?.id === t.id" class="edit" @submit.prevent="saveEdit">
          <input v-model="editing.text" />
          <textarea v-model="editing.notes" rows="3" placeholder="Notes" />
          <div class="row">
            <select v-model="editing.targetId" class="sector-select">
              <option :value="null">No sector</option>
              <option v-for="x in config.targets" :key="x.id" :value="x.id">{{ x.label || x.scope }}</option>
            </select>
            <select v-model="editing.epic" class="sector-select" title="Topic" aria-label="Topic">
              <option :value="null">No topic</option>
              <option v-if="editing.epic && !choices.some((x) => x.url === editing!.epic)" :value="editing.epic">{{ topicTitle(editing.epic) }}</option>
              <option v-for="x in choices" :key="x.url" :value="x.url">{{ x.title }}</option>
            </select>
            <span class="spacer" />
            <button type="button" @click="editing = null">Cancel</button>
            <button type="submit" class="primary">Save</button>
          </div>
        </form>
      </li>
    </ul>
  </section>
</template>

<style scoped>
.head {
  padding: 10px 14px;
  border-bottom: var(--head-rule-w) solid color-mix(in srgb, var(--accent) var(--head-rule-mix), var(--border));
  background: linear-gradient(90deg, color-mix(in srgb, var(--accent) var(--head-tint), transparent), transparent 75%);
}

h2 {
  margin: 0;
  font-size: 14px;
  color: var(--accent);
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

.check {
  display: flex;
  align-items: center;
  gap: 5px;
  font-size: 12px;
  text-transform: uppercase;
  letter-spacing: 0.08em;
  color: var(--muted);
}

.sector-filter,
.sector-select {
  width: auto;
  max-width: 180px;
}

.compact .add {
  flex-wrap: wrap;
}

.compact .add input {
  flex: 1 0 100%;
}

.compact .add .topic-select {
  flex: 1 1 0;
  width: 0;
  min-width: 0;
  max-width: none;
}

.topic-select {
  width: auto;
  max-width: 130px;
}

.to-topic {
  flex: none;
  font-size: 12.5px;
  padding: 2px 8px;
}

.topic-badge {
  flex: 0 1 auto;
  min-width: 0;
  max-width: 140px;
}

.topic-badge > span {
  overflow: hidden;
  text-overflow: ellipsis;
}

.add {
  padding: 10px 14px;
  border-bottom: 1px solid rgb(var(--accent-rgb) / 7%);
}

.action {
  margin: 10px 14px;
  padding: 10px 12px;
  border: 1px dashed var(--accent-dim);
  display: flex;
  flex-direction: column;
  gap: 8px;
}

.small {
  font-size: 12px;
  margin: 0;
}

.none {
  margin: 0;
  padding: 14px;
}

ul {
  list-style: none;
  margin: 0;
  padding: 0;
  --list-default-h: 400px;
  max-height: var(--list-h, var(--list-default-h));
  overflow-y: auto;
}

.compact ul {
  --list-default-h: 300px;
}

li {
  border-bottom: 1px solid rgb(var(--accent-rgb) / 7%);
}

li:last-child {
  border-bottom: none;
}

.line {
  display: flex;
  align-items: center;
  gap: 10px;
  padding: 9px 16px;
}

.line:hover {
  background: var(--bg-hover);
}

.text {
  flex: 1;
  min-width: 0;
  display: flex;
  align-items: center;
  gap: 8px;
  cursor: pointer;
  font-weight: 600;
  font-size: 16px;
}

.text > span:first-child {
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}

.compact .text {
  flex-wrap: wrap;
  gap: 2px 8px;
}

.compact .text > span:first-child {
  flex: 1 0 100%;
  white-space: normal;
  overflow-wrap: anywhere;
}

.compact .age {
  margin-left: 0;
}

li.done .text > span:first-child {
  text-decoration: line-through;
  color: var(--muted);
}

.has-notes {
  color: var(--accent-dim);
}

.age {
  margin-left: auto;
  color: var(--muted);
  font-size: 12.5px;
  flex: none;
}

.mono {
  font-family: var(--font-mono);
}

.actions {
  display: flex;
  gap: 5px;
  opacity: 0;
}

.actions button {
  font-size: 12.5px;
  padding: 2px 8px;
}

.line:hover .actions,
.actions:focus-within {
  opacity: 1;
}

.edit {
  display: flex;
  flex-direction: column;
  gap: 8px;
  padding: 4px 14px 12px 38px;
}
</style>
