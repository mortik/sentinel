<script setup lang="ts">
import { computed, nextTick, onMounted, onUnmounted, ref, watch } from "vue";
import type { UnlistenFn } from "@tauri-apps/api/event";
import { openUrl } from "@tauri-apps/plugin-opener";
import { api, githubProblem, on, type Config, type Item, type Topic } from "../api";
import { drop, epicState, epicProgress, loadEpic, park, setNote, targetOfRepo, topicOf, topics, trackTopics, workOn } from "../topics";

const props = defineProps<{ config: Config; embedded?: boolean }>();
const emit = defineEmits<{ "open-epic": [topic: Topic] }>();

trackTopics();

const current = computed(() => topics.value.current);
const state = computed(() => (current.value ? epicState(current.value.url) : null));
const title = computed(() => state.value?.tree?.epic.title ?? current.value?.title ?? "");
const progress = computed(() => (current.value ? epicProgress(current.value.url) : { done: 0, total: 0 }));

watch(
  () => current.value?.url,
  () => {
    if (current.value) void loadEpic(current.value);
  },
  { immediate: true },
);

const open = ref(false);
const query = ref("");
const note = ref("");
const error = ref<string | null>(null);
const busy = ref(false);
const loadingEpics = ref(false);
const epics = ref<[string, Item[]][]>([]);
const search = ref<HTMLInputElement>();

async function toggle() {
  open.value = !open.value;
  if (!open.value) return;
  query.value = "";
  error.value = null;
  note.value = current.value?.note ?? "";
  nextTick(() => search.value?.focus());
  loadingEpics.value = true;
  try {
    epics.value = await api.listEpics();
  } catch (e) {
    error.value = githubProblem(String(e), "scan");
  } finally {
    loadingEpics.value = false;
  }
}

const link = computed(() => query.value.trim().match(/^https:\/\/github\.com\/([^/]+\/[^/]+)\/issues\/(\d+)/));

const matches = (text: string) => text.toLowerCase().includes(query.value.trim().toLowerCase());
const parked = computed(() => topics.value.parked.filter((t) => matches(t.title)));

const status = (e: Item) => e.projects?.find((p) => p.status)?.status ?? "";
const started = (e: Item) => Number(/progress/i.test(status(e)));

const groups = computed(() => {
  const listed = new Set([current.value?.url, ...topics.value.parked.map((t) => t.url)]);
  return epics.value
    .map(([id, items]) => {
      const target = props.config.targets.find((t) => t.id === id);
      return {
        id,
        name: target?.label || target?.scope || "",
        items: items
          .filter((e) => !listed.has(e.url) && matches(`${e.title} #${e.number}`))
          .sort((a, b) => started(b) - started(a)),
      };
    })
    .filter((g) => g.items.length);
});

async function act(work: () => Promise<void>) {
  busy.value = true;
  error.value = null;
  try {
    await work();
    open.value = false;
  } catch (e) {
    error.value = String(e);
  } finally {
    busy.value = false;
  }
}

async function saveNote() {
  if (current.value && note.value.trim() !== current.value.note) await setNote(current.value.url, note.value.trim());
}

const pick = (topic: Topic) =>
  act(async () => {
    await saveNote();
    await workOn(topic);
    emit("open-epic", topic);
  });

const parkCurrent = () =>
  act(async () => {
    await saveNote();
    await park();
  });

const finish = () => act(async () => void (current.value && (await drop(current.value.url))));

async function pickFirst() {
  if (busy.value) return;
  const m = link.value;
  if (m) {
    await act(async () => {
      const { epic } = await api.getEpic(m[1], Number(m[2]));
      const topic = topicOf(epic, targetOfRepo(props.config, epic.repo)?.id ?? null);
      await saveNote();
      await workOn(topic);
      emit("open-epic", topic);
    });
    return;
  }
  const group = groups.value[0];
  if (parked.value[0]) await pick(parked.value[0]);
  else if (group) await pick(topicOf(group.items[0], group.id));
}

const root = ref<HTMLElement>();
const onPointer = (e: PointerEvent) => {
  if (!root.value?.contains(e.target as Node)) open.value = false;
};
const onKey = (e: KeyboardEvent) => {
  if (e.key === "Escape") open.value = false;
};

const unlisten: UnlistenFn[] = [];
onMounted(async () => {
  window.addEventListener("keydown", onKey);
  window.addEventListener("pointerdown", onPointer);
  unlisten.push(await on("poll-done", () => current.value && void loadEpic(current.value)));
});
onUnmounted(() => {
  window.removeEventListener("keydown", onKey);
  window.removeEventListener("pointerdown", onPointer);
  unlisten.forEach((u) => u());
});
</script>

<template>
  <div ref="root" class="topic-bar" :class="{ embedded }">
    <div class="row bar">
      <span class="hud-label nowrap">{{ embedded ? "Focus" : "Working on" }}</span>
      <template v-if="current">
        <h2 v-if="embedded" class="focus-title">
          <a href="#" title="Open in GitHub" @click.prevent="openUrl(current.url)"><span class="muted">#{{ current.number }}</span> {{ title }}</a>
        </h2>
        <button v-else class="topic" :title="current.note ? `Left off: ${current.note}` : 'Show it on the dashboard'" @click="emit('open-epic', current)">
          {{ title }}
        </button>
        <template v-if="progress.total && !embedded">
          <span class="progress" aria-hidden="true"><span :style="{ width: (progress.done / progress.total) * 100 + '%' }" /></span>
          <span class="mono nowrap">{{ progress.done }} of {{ progress.total }} · {{ Math.round((progress.done / progress.total) * 100) }}%</span>
        </template>
        <span v-if="state?.tree?.closed" class="badge ok">closed</span>
      </template>
      <span v-else class="muted">nothing picked</span>
      <span class="spacer" />
      <slot />
      <button :aria-expanded="open" @click="toggle">{{ open ? "Close" : current ? "Switch" : "Pick an epic" }}</button>
    </div>

    <template v-if="open">
      <div class="picker panel">
        <div v-if="current" class="row">
          <input v-model="note" placeholder="Where did you leave off? (optional)" aria-label="Where did you leave off?" />
          <button class="nowrap" :disabled="busy" title="Put it aside without picking another" @click="parkCurrent">Park</button>
          <button class="nowrap" :disabled="busy" title="Take it off the list; nothing changes on GitHub" @click="finish">Finished</button>
        </div>
        <form @submit.prevent="pickFirst">
          <input ref="search" v-model="query" placeholder="Find an epic, or paste an issue link" aria-label="Find an epic" />
        </form>
        <div v-if="error" class="error">{{ error }}</div>
        <p v-if="link" class="muted hint">{{ busy ? "Loading…" : "Press Enter to work on this issue." }}</p>
        <div v-else class="list">
          <template v-if="parked.length">
            <div class="hud-label">Parked</div>
            <div v-for="t in parked" :key="t.url" class="row">
              <button class="choice" :disabled="busy" @click="pick(t)">
                <span class="name">{{ t.title }}</span>
                <span v-if="t.note" class="muted note">{{ t.note }}</span>
              </button>
              <button class="danger" :aria-label="`Remove ${t.title}`" title="Remove from this list" @click="drop(t.url)">✕</button>
            </div>
          </template>
          <template v-for="g in groups" :key="g.id">
            <div class="hud-label">{{ g.name }}</div>
            <button v-for="e in g.items" :key="e.url" class="choice" :disabled="busy" @click="pick(topicOf(e, g.id))">
              <span class="name">{{ e.title }}</span>
              <span v-if="status(e)" class="badge">{{ status(e) }}</span>
              <span v-if="e.subIssues?.total" class="mono muted">{{ e.subIssues.completed }}/{{ e.subIssues.total }}</span>
            </button>
          </template>
          <p v-if="loadingEpics && !epics.length" class="muted hint">Loading epics…</p>
          <p v-else-if="!groups.length && !parked.length && !error" class="muted hint">
            {{ query ? "No epic matches." : "No open issues of type Epic. Paste a link to use any other issue." }}
          </p>
        </div>
      </div>
    </template>
  </div>
</template>

<style scoped>
.topic-bar {
  position: relative;
  z-index: 20;
  background: var(--bg-raised);
  border-bottom: 1px solid var(--border);
}

.topic-bar.embedded {
  background: linear-gradient(90deg, color-mix(in srgb, var(--accent) var(--head-tint), transparent), transparent 75%);
}

.embedded .bar {
  flex-wrap: wrap;
  padding: 8px 14px;
  gap: 6px;
}

.embedded .bar button,
.embedded .bar :slotted(button) {
  font-size: 12.5px;
  padding: 3px 9px;
}

.focus-title {
  order: -1;
  flex: 1 0 100%;
  margin: 0;
  font-size: 16px;
  line-height: 1.3;
  overflow-wrap: anywhere;
}

.focus-title a {
  color: var(--heading);
  text-decoration: none;
}

.focus-title a:hover {
  text-decoration: underline;
}

.bar button {
  flex: none;
}

.bar {
  min-height: 40px;
  padding: 5px 16px;
  gap: 12px;
}

.topic,
.bar button.topic {
  flex: 0 1 auto;
  min-width: 0;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
  border: none;
  background: none;
  padding: 2px 0;
  color: var(--heading);
  font-size: 15px;
  font-weight: 600;
  text-transform: none;
  letter-spacing: 0;
}

.mono {
  font-family: var(--font-mono);
  font-size: 12px;
}

.nowrap {
  white-space: nowrap;
  flex: none;
}

.progress {
  flex: none;
  width: 90px;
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

.picker {
  position: absolute;
  top: calc(100% + 6px);
  right: 16px;
  width: min(620px, calc(100% - 32px));
  padding: 12px;
  display: flex;
  flex-direction: column;
  gap: 10px;
  background: var(--page-bg);
  border-color: var(--border-strong);
  box-shadow: 0 12px 40px rgb(0 0 0 / 45%);
}

.picker input {
  width: 100%;
}

.list {
  display: flex;
  flex-direction: column;
  gap: 4px;
  max-height: 55vh;
  overflow-y: auto;
}

.list .hud-label {
  padding: 6px 2px 2px;
}

.choice {
  flex: 1;
  min-width: 0;
  display: flex;
  align-items: center;
  gap: 10px;
  text-align: left;
  text-transform: none;
  letter-spacing: 0;
  font-weight: 500;
  color: var(--text);
  border-color: var(--border);
}

.name,
.note {
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}

.name {
  flex: 1 1 auto;
  min-width: 0;
}

.note {
  flex: 0 1 45%;
}

.hint {
  margin: 4px 2px;
}
</style>
