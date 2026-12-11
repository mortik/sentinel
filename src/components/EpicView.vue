<script setup lang="ts">
import { computed, onMounted, onUnmounted, ref } from "vue";
import type { UnlistenFn } from "@tauri-apps/api/event";
import { openUrl } from "@tauri-apps/plugin-opener";
import { api, githubProblem, on, stateBadges, timeAgo, type Config, type EpicChild, type Run, type Target, type Topic } from "../api";
import { useClaudeItems } from "../claudeItems";
import { epicState, findTopic, loadEpic, park, setNote, targetOfRepo, topics, workOn } from "../topics";
import AskPanel, { type Asking } from "./AskPanel.vue";
import TodoPanel from "./TodoPanel.vue";

const props = defineProps<{ topic: Topic; config: Config; runs: Run[] }>();
const emit = defineEmits<{ "run-started": [run: Run]; "open-run": [id: string] }>();

const state = computed(() => epicState(props.topic.url));
const tree = computed(() => state.value?.tree ?? null);
const title = computed(() => tree.value?.epic.title ?? props.topic.title);
const isCurrent = computed(() => topics.value.current?.url === props.topic.url);
const saved = computed(() => findTopic(props.topic.url));

const target = computed(
  () => props.config.targets.find((t) => t.id === props.topic.targetId) ?? targetOfRepo(props.config, props.topic.repo),
);

const progress = computed(() => tree.value?.epic.subIssues ?? { total: 0, completed: 0 });
const openItems = computed(() => tree.value?.children.filter((c) => !c.closed) ?? []);
const doneItems = computed(() =>
  (tree.value?.children.filter((c) => c.closed) ?? []).sort((a, b) => (b.closedAt ?? "").localeCompare(a.closedAt ?? "")),
);
const manyRepos = computed(() => new Set(tree.value?.children.map((c) => c.repo)).size > 1);
const showDone = ref(false);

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

function ask(c: EpicChild) {
  asking.value = { item: c, repo: c.repo, prompt: "" };
}

async function openClaude(c: EpicChild) {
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

function claudeLabel(c: EpicChild) {
  if (opening.value === c.url) return "Opening…";
  const kind = claude.resumable(c)?.kind;
  return kind === "run" ? "Open run" : kind === "terminal" ? "Resume" : "Claude";
}

const loadSessions = () => (target.value ? claude.loadSessions() : Promise.resolve());
const refresh = () => Promise.all([loadEpic(props.topic, true), loadSessions()]);

const unlisten: UnlistenFn[] = [];
onMounted(async () => {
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
  <div class="page">
    <header>
      <div class="hud-label">Epic // {{ topic.repo }}#{{ topic.number }}</div>
      <div class="row head">
        <h1>{{ title }}</h1>
        <span class="spacer" />
        <button @click="openUrl(topic.url)">Open in GitHub</button>
        <button :disabled="state?.loading" @click="refresh">{{ state?.loading ? "Loading…" : "Refresh" }}</button>
        <button v-if="isCurrent" title="Put it aside; find it again under Switch" @click="park">Park</button>
        <button v-else class="primary" @click="workOn(topic)">Work on this</button>
      </div>
      <div v-if="tree" class="row">
        <template v-if="progress.total">
          <span class="progress" aria-hidden="true"><span :style="{ width: (progress.completed / progress.total) * 100 + '%' }" /></span>
          <span>{{ progress.completed }} of {{ progress.total }} done</span>
        </template>
        <span v-if="tree.closed" class="badge ok">closed on GitHub</span>
        <span v-if="tree.epic.assignees.length" class="muted">{{ tree.epic.assignees.join(", ") }}</span>
      </div>
      <input
        v-if="saved"
        class="left-off"
        :value="saved.note"
        placeholder="Where did you leave off?"
        aria-label="Where did you leave off?"
        @change="setNote(topic.url, ($event.target as HTMLInputElement).value.trim())"
      />
    </header>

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

    <div class="cols">
      <div class="col">
        <section class="panel">
          <div class="row card-head">
            <h2>Open</h2>
            <span class="count">{{ openItems.length }}</span>
          </div>
          <p v-if="!tree && !state?.error" class="none muted">Loading the epic…</p>
          <p v-else-if="tree && !tree.children.length" class="none muted">This epic has no sub-issues yet.</p>
          <p v-else-if="tree && !openItems.length" class="none muted">Everything is done.</p>
          <ul>
            <li v-for="c in openItems" :key="c.url" class="item" :style="{ paddingLeft: `${16 + c.depth * 22}px` }">
              <div class="main">
                <div class="title" role="link" tabindex="0" @click="openUrl(c.url)" @keydown.enter="openUrl(c.url)">{{ c.title }}</div>
                <div class="meta muted">
                  <span class="mono">{{ manyRepos ? c.repo.split("/")[1] : "" }}#{{ c.number }}</span>
                  <span v-if="c.issueType" class="badge">{{ c.issueType }}</span>
                  <span>{{ c.assignees.length ? c.assignees.join(", ") : "unassigned" }}</span>
                  <span v-if="c.subIssues?.total" class="mono">{{ c.subIssues.completed }}/{{ c.subIssues.total }} done</span>
                  <span v-if="parents.get(c.url)?.closed">in {{ parents.get(c.url)!.title }} (closed)</span>
                </div>
                <div v-for="p in c.prs" :key="p.url" class="meta">
                  <a href="#" @click.prevent="openUrl(p.url)">PR #{{ p.number }}</a>
                  <span v-if="p.isDraft" class="badge">draft</span>
                  <span v-for="b in stateBadges(p)" :key="b.text" class="badge" :class="b.cls" :title="b.title">{{ b.text }}</span>
                </div>
              </div>
              <span v-if="target" class="claude-btns">
                <button :class="{ live: claude.resumable(c) }" :title="claude.claudeTitle(c)" :disabled="opening === c.url" @click="openClaude(c)">
                  {{ claudeLabel(c) }}
                </button>
                <button v-if="claude.resumable(c)" title="New Claude prompt for this item" @click="ask(c)">+</button>
              </span>
            </li>
          </ul>
        </section>

        <section v-if="doneItems.length" class="panel">
          <button class="row card-head fold" :aria-expanded="showDone" @click="showDone = !showDone">
            <h2>Done</h2>
            <span class="count">{{ doneItems.length }}</span>
            <span class="spacer" />
            <span class="muted">{{ showDone ? "Hide" : "Show" }}</span>
          </button>
          <ul v-if="showDone">
            <li v-for="c in doneItems" :key="c.url" class="item done">
              <div class="main">
                <div class="title" role="link" tabindex="0" @click="openUrl(c.url)" @keydown.enter="openUrl(c.url)">{{ c.title }}</div>
                <div class="meta muted">
                  <span class="mono">{{ manyRepos ? c.repo.split("/")[1] : "" }}#{{ c.number }}</span>
                  <span v-if="c.closedAt">{{ timeAgo(c.closedAt) }} ago</span>
                  <span v-if="c.dropped" class="badge">not planned</span>
                </div>
              </div>
            </li>
          </ul>
        </section>
      </div>

      <div class="col">
        <TodoPanel
          :key="topic.url"
          :config="config"
          :target-id="target?.id ?? null"
          :epic="{ url: topic.url, repo: topic.repo }"
          compact
          @run-started="(run) => emit('run-started', run)"
          @promoted="loadEpic(topic, true)"
        />
      </div>
    </div>
  </div>
</template>

<style scoped>
.page {
  padding: 24px 28px;
  display: flex;
  flex-direction: column;
  gap: 18px;
}

header {
  display: flex;
  flex-direction: column;
  gap: 8px;
  padding-bottom: 14px;
  border-bottom: 1px solid var(--border);
}

.head button {
  flex: none;
}

h1 {
  margin: 0;
  min-width: 0;
  font-size: 24px;
  color: var(--heading);
  text-shadow: var(--title-glow);
  overflow-wrap: anywhere;
}

h2 {
  margin: 0;
  font-size: 14px;
  color: var(--accent);
}

.left-off {
  max-width: 640px;
}

.progress {
  width: 180px;
  height: 6px;
  border-radius: 3px;
  overflow: hidden;
  background: color-mix(in srgb, var(--accent) 15%, transparent);
}

.progress > span {
  display: block;
  height: 100%;
  background: var(--accent);
}

.cols {
  display: grid;
  grid-template-columns: minmax(0, 1.6fr) minmax(300px, 1fr);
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

.fold {
  width: 100%;
  border-width: 0 0 var(--head-rule-w);
  border-radius: 0;
}

.count {
  font-family: var(--font-mono);
  font-size: 13px;
  font-weight: 600;
  color: var(--accent);
}

.none {
  margin: 0;
  padding: 14px;
}

ul {
  list-style: none;
  margin: 0;
  padding: 0;
}

.item {
  display: flex;
  align-items: center;
  gap: 12px;
  padding: 11px 16px;
  border-bottom: 1px solid rgb(var(--accent-rgb) / 7%);
}

.item:last-child {
  border-bottom: none;
}

.item:hover {
  background: var(--bg-hover);
}

.main {
  flex: 1;
  min-width: 0;
}

.title {
  font-weight: 600;
  font-size: 16px;
  line-height: 1.3;
  overflow-wrap: anywhere;
  cursor: pointer;
}

.done .title {
  color: var(--muted);
}

.meta {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  gap: 4px 10px;
  margin-top: 3px;
  font-size: 14px;
}

.meta a {
  color: var(--accent);
}

.mono {
  font-family: var(--font-mono);
  font-size: 12px;
}

.claude-btns {
  flex: none;
  display: inline-flex;
  gap: 4px;
}

.claude-btns button {
  font-size: 12.5px;
  padding: 3px 10px;
}

.claude-btns .live {
  border-color: var(--accent);
}
</style>
