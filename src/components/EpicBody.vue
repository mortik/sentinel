<script setup lang="ts">
import { computed, onMounted, onUnmounted, ref } from "vue";
import type { UnlistenFn } from "@tauri-apps/api/event";
import { openUrl } from "@tauri-apps/plugin-opener";
import { api, githubProblem, on, reposOfTarget, stateBadges, type Config, type EpicChild, type Item, type Run, type Target, type Topic } from "../api";
import { useClaudeItems } from "../claudeItems";
import { epicState, epicTally, loadEpic, targetOfRepo } from "../topics";
import NewIssue from "./NewIssue.vue";
import AskPanel, { type Asking } from "./AskPanel.vue";
import TodoPanel from "./TodoPanel.vue";

const props = defineProps<{ topic: Topic; config: Config; runs: Run[] }>();
const emit = defineEmits<{ "run-started": [run: Run]; "open-run": [id: string] }>();

const state = computed(() => epicState(props.topic.url));
const tree = computed(() => state.value?.tree ?? null);

const target = computed(
  () => props.config.targets.find((t) => t.id === props.topic.targetId) ?? targetOfRepo(props.config, props.topic.repo),
);

const tally = computed(() => epicTally(props.topic.url));
const hasTodos = computed(() => tally.value.some((t) => t.label === "Todos"));

interface Row {
  key: string;
  title: string;
  url: string | null;
  done: boolean;
  dropped: boolean;
  depth: number;
  assignees: string[];
  item: Item | null;
  prs: Item[];
  mine: boolean;
}

const me = ref("");
const mineIn = (logins: string[]) => logins.includes(me.value);

// Open work first; nesting only shows there, since a done list mixes levels.
const rows = computed<Row[]>(() => {
  const { children = [], tasks = [] } = tree.value ?? {};
  const all: Row[] = [
    ...children.map((c) => ({
      key: c.url,
      title: c.title,
      url: c.url,
      done: c.closed,
      dropped: c.dropped,
      depth: c.closed ? 0 : c.depth,
      assignees: c.assignees,
      item: c,
      prs: c.prs,
      mine: mineIn(c.assignees),
    })),
    ...tasks.map((t) => ({
      key: t.text,
      title: t.text,
      url: t.url,
      done: t.done,
      dropped: false,
      depth: 0,
      assignees: t.item?.assignees ?? [],
      item: t.item,
      prs: t.item?.kind === "pr" && !t.done ? [t.item] : [],
      mine: mineIn(t.item?.assignees ?? []),
    })),
  ];
  return all.sort((a, b) => Number(a.done) - Number(b.done));
});

const open = (list: Row[]) => list.filter((r) => !r.done).length;
const mine = computed(() => rows.value.filter((r) => r.mine));
const picked = ref<"mine" | "all" | null>(null);
const filter = computed(() => picked.value ?? (open(mine.value) ? "mine" : "all"));
const shown = computed(() => (filter.value === "mine" ? mine.value : rows.value));
const hidden = computed(() => open(rows.value) - open(shown.value));

const people = (logins: string[]) => logins.map((l) => (l === me.value ? "you" : `@${l}`)).join(", ");
const creating = ref(false);

// Children follow their parent, so the nearest shallower item before a child is its parent.
const parents = computed(() => {
  const out = new Map<string, EpicChild>();
  const path: EpicChild[] = [];
  for (const c of tree.value?.children ?? []) {
    path.length = c.depth;
    if (c.depth) out.set(c.url, path[c.depth - 1]);
    path[c.depth] = c;
  }
  return out;
});

// `target` can be missing when the epic lies outside every sector; nothing calls in then.
const claude = useClaudeItems({
  get target() {
    return target.value as Target;
  },
  get config() {
    return props.config;
  },
  get runs() {
    return props.runs;
  },
});

const asking = ref<Asking | null>(null);
const opening = ref<string | null>(null);
const error = ref<string | null>(null);

function ask(c: Item) {
  asking.value = { item: c, repo: c.repo, prompt: "" };
}

async function openClaude(c: Item) {
  const r = claude.resumable(c);
  if (!r) return ask(c);
  if (r.kind === "run") return emit("open-run", r.id);
  opening.value = c.url;
  error.value = null;
  try {
    await api.startTerminal(target.value!.id, c.repo, c.number, "");
  } catch (e) {
    error.value = String(e);
  } finally {
    opening.value = null;
  }
}

function claudeLabel(c: Item) {
  if (opening.value === c.url) return "Opening…";
  const kind = claude.resumable(c)?.kind;
  return kind === "run" ? "Open run" : kind === "terminal" ? "Resume" : "Claude";
}

const loadSessions = () => (target.value ? claude.loadSessions() : Promise.resolve());

const unlisten: UnlistenFn[] = [];
onMounted(async () => {
  void api.getViewer().then((login) => (me.value = login), () => {});
  void loadEpic(props.topic);
  void loadSessions();
  unlisten.push(
    await on("poll-done", () => {
      void loadEpic(props.topic);
      void loadSessions();
    }),
  );
  unlisten.push(await on("terminal-sessions-changed", loadSessions));
});
onUnmounted(() => unlisten.forEach((u) => u()));
</script>

<template>
  <div class="body">
    <div v-if="tally.length" class="tally" role="status">
      <span v-for="t in tally" :key="t.label">
        <strong>{{ t.label }}</strong> {{ t.done }} finished, {{ t.total - t.done }} open
      </span>
    </div>

    <p v-if="topic.note" class="muted note">Left off: {{ topic.note }}</p>

    <div v-if="state?.error" class="error">{{ githubProblem(state.error, "scan") }}</div>
    <div v-if="error" class="error">{{ error }}</div>

    <AskPanel
      v-if="asking && target"
      :key="asking.item?.url"
      :asking="asking"
      :target="target"
      :config="config"
      :claude="claude"
      @cancel="asking = null"
      @run-started="(run) => { asking = null; emit('run-started', run); }"
      @open-run="(id) => emit('open-run', id)"
      @terminal-started="() => { asking = null; loadSessions(); }"
    />

    <section>
      <div class="row tasks-head">
        <h3>Tasks</h3>
        <span class="spacer" />
        <div class="filter" role="group" aria-label="Show">
          <button :class="{ on: filter === 'mine' }" :aria-pressed="filter === 'mine'" @click="picked = 'mine'">Mine · {{ open(mine) }}</button>
          <button :class="{ on: filter === 'all' }" :aria-pressed="filter === 'all'" @click="picked = 'all'">All · {{ open(rows) }}</button>
        </div>
        <button title="Create an issue below this epic" @click="creating = !creating">New</button>
      </div>
      <NewIssue
        v-if="creating"
        class="create"
        :repo="topic.repo"
        :repos="reposOfTarget(target)"
        :epic="topic.url"
        @created="loadEpic(topic, true)"
        @close="creating = false"
      />
      <p v-if="!tree && !state?.error" class="none muted">Loading the epic…</p>
      <p v-else-if="tree && !rows.length" class="none muted">This epic has no sub-issues or checklist yet.</p>
      <ul>
        <li v-for="r in shown" :key="r.key" :class="{ done: r.done }" :style="{ paddingLeft: `${r.depth * 16}px` }">
          <span class="box" :class="{ full: r.done }" :aria-label="r.done ? 'finished' : 'open'" role="img" />
          <div class="main">
            <div class="line">
              <span
                class="title"
                :class="{ plain: !r.url }"
                :title="r.title"
                :role="r.url ? 'link' : undefined"
                :tabindex="r.url ? 0 : undefined"
                @click="r.url && openUrl(r.url)"
                @keydown.enter="r.url && openUrl(r.url)"
              ><span v-if="r.item" class="muted">#{{ r.item.number }}</span> {{ r.title }}</span>
              <span v-if="r.dropped" class="badge">not planned</span>
              <span class="muted who">{{ people(r.assignees) }}</span>
            </div>
            <div v-if="!r.done && r.item && parents.get(r.item.url)?.closed" class="muted meta">in {{ parents.get(r.item.url)!.title }} (closed)</div>
            <div v-for="p in r.done ? [] : r.prs" :key="p.url" class="meta">
              <a href="#" @click.prevent="openUrl(p.url)">PR #{{ p.number }}</a>
              <span v-if="p.isDraft" class="badge">draft</span>
              <span v-for="b in stateBadges(p)" :key="b.text" class="badge" :class="b.cls" :title="b.title">{{ b.text }}</span>
            </div>
          </div>
          <span v-if="target && r.item && !r.done" class="claude-btns">
            <button :class="{ live: claude.resumable(r.item) }" :title="claude.claudeTitle(r.item)" :disabled="opening === r.item.url" @click="openClaude(r.item)">
              {{ claudeLabel(r.item) }}
            </button>
            <button v-if="claude.resumable(r.item)" title="New Claude prompt for this item" @click="ask(r.item)">+</button>
          </span>
        </li>
      </ul>
      <p v-if="hidden" class="muted hidden-note">{{ hidden }} open hidden: not assigned to you</p>
    </section>

    <TodoPanel
      v-if="hasTodos"
      :key="topic.url"
      :config="config"
      :target-id="target?.id ?? null"
      :epic="{ url: topic.url, repo: topic.repo }"
      compact
      class="todos"
      @run-started="(run) => emit('run-started', run)"
      @promoted="loadEpic(topic, true)"
    />
  </div>
</template>

<style scoped>
.body {
  padding: 10px 14px 12px;
  display: flex;
  flex-direction: column;
  gap: 10px;
}

.note {
  margin: 0;
}

.tally {
  display: flex;
  flex-wrap: wrap;
  gap: 2px 16px;
  color: var(--text-soft);
}

h3 {
  margin: 0;
  font-size: 13px;
  color: var(--accent);
}

.tasks-head {
  flex-wrap: wrap;
  padding-bottom: 6px;
  border-bottom: 1px solid var(--border);
}

.tasks-head button,
.claude-btns button {
  font-size: 12.5px;
  padding: 2px 8px;
}

.filter {
  display: inline-flex;
  gap: 4px;
}

.filter button {
  color: var(--muted);
  border-color: var(--border);
}

.filter .on {
  color: var(--accent);
  border-color: var(--accent);
  background: rgb(var(--accent-rgb) / 12%);
}

.create {
  margin: 10px 0;
}

.none,
.hidden-note {
  margin: 8px 0 0;
}

ul {
  list-style: none;
  margin: 0;
  padding: 0;
  max-height: 360px;
  overflow-y: auto;
}

li {
  display: flex;
  align-items: flex-start;
  gap: 9px;
  padding: 7px 0;
}

.box {
  flex: none;
  width: 11px;
  height: 11px;
  margin-top: 6px;
  border: 2px solid var(--accent);
  border-radius: 3px;
}

.box.full {
  background: var(--accent);
}

.main {
  flex: 1;
  min-width: 0;
}

.line {
  display: flex;
  align-items: baseline;
  gap: 8px;
}

.title {
  flex: 1;
  min-width: 0;
  font-weight: 600;
  overflow-wrap: anywhere;
  cursor: pointer;
}

.title.plain {
  cursor: default;
}

.done .title {
  font-weight: 500;
  color: var(--muted);
  text-decoration: line-through;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}

.who {
  flex: none;
  max-width: 40%;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
  font-size: 13px;
}

.meta {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  gap: 4px 8px;
  font-size: 13px;
}

.meta a {
  color: var(--accent);
}

.claude-btns {
  flex: none;
  display: inline-flex;
  gap: 4px;
}

.claude-btns .live {
  border-color: var(--accent);
}

/* Flat inside the card's own panel. */
.todos {
  border: none;
  background: none;
  box-shadow: none;
  backdrop-filter: none;
  margin: 0 -14px;
}

/* The rows carry their own padding. */
.todos:last-child {
  margin-bottom: -12px;
}

.todos::before,
.todos::after {
  display: none;
}
</style>
