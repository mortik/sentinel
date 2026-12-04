<script setup lang="ts">
import { computed, onMounted, onUnmounted, reactive, ref } from "vue";
import type { UnlistenFn } from "@tauri-apps/api/event";
import {
  api,
  newSchedule,
  on,
  scheduleTemplates,
  timeAgo,
  type Config,
  type Run,
  type Schedule,
  type ScheduleStatus,
} from "../api";

const props = defineProps<{ config: Config }>();
const emit = defineEmits<{ saved: [config: Config]; "run-started": [run: Run]; "open-run": [id: string] }>();

const draft = reactive<{ schedules: Schedule[] }>({ schedules: JSON.parse(JSON.stringify(props.config.schedules ?? [])) });
const status = ref<Record<string, ScheduleStatus>>({});
const saving = ref(false);
const message = ref<{ ok: boolean; text: string } | null>(null);
const busy = ref<string | null>(null);
const unlisten: UnlistenFn[] = [];

const DAYS = ["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"];

const dirty = computed(() => JSON.stringify(draft.schedules) !== JSON.stringify(props.config.schedules ?? []));

async function loadStatus() {
  status.value = await api.scheduleStatus();
}

function add(key: string) {
  const template = scheduleTemplates.find((t) => t.key === key);
  if (!template) return;
  draft.schedules.push(template.make(newSchedule(props.config.targets[0]?.id ?? ""), props.config));
}

function remove(s: Schedule) {
  draft.schedules.splice(draft.schedules.indexOf(s), 1);
}

function toggleDay(s: Schedule, day: number) {
  const i = s.days.indexOf(day);
  if (i >= 0) s.days.splice(i, 1);
  else s.days.push(day);
  s.days.sort();
}

function reposOf(targetId: string): string[] {
  const t = props.config.targets.find((t) => t.id === targetId);
  if (!t) return [];
  const repos = Object.keys(t.repoPaths);
  return t.scope.includes("/") && !repos.includes(t.scope) ? [t.scope, ...repos] : repos;
}

function when(s: Schedule) {
  if (s.every === "hours") return `every ${s.everyHours} h`;
  if (s.every === "week") return `${s.days.map((d) => DAYS[d]).join(", ") || "no day picked"} at ${s.time}`;
  return `daily at ${s.time}`;
}

function at(iso: string) {
  return new Date(iso).toLocaleString([], { weekday: "short", hour: "2-digit", minute: "2-digit" });
}

async function save() {
  saving.value = true;
  message.value = null;
  try {
    const saved = await api.saveConfig({ ...props.config, schedules: JSON.parse(JSON.stringify(draft.schedules)) });
    emit("saved", saved);
    message.value = { ok: true, text: "Saved." };
    await loadStatus();
  } catch (e) {
    message.value = { ok: false, text: String(e) };
  } finally {
    saving.value = false;
  }
}

async function runNow(s: Schedule) {
  busy.value = s.id;
  message.value = null;
  try {
    emit("run-started", await api.runSchedule(s.id));
  } catch (e) {
    message.value = { ok: false, text: String(e) };
  } finally {
    busy.value = null;
  }
}

onMounted(async () => {
  await loadStatus();
  unlisten.push(await on("schedules-changed", loadStatus));
});
onUnmounted(() => unlisten.forEach((u) => u()));
</script>

<template>
  <div class="page">
    <header class="row head">
      <div>
        <div class="hud-label">Claude // on a timer</div>
        <h1><span class="glyph">◈</span>Schedules</h1>
        <span class="hud-label">Runs that start on their own and report to Telegram</span>
      </div>
      <span class="spacer" />
      <select class="add" value="" @change="add(($event.target as HTMLSelectElement).value); ($event.target as HTMLSelectElement).value = ''">
        <option value="" disabled>Add schedule…</option>
        <option v-for="t in scheduleTemplates" :key="t.key" :value="t.key">{{ t.label }}</option>
      </select>
      <button class="primary" :disabled="saving || !dirty" @click="save">{{ saving ? "Saving…" : "Save" }}</button>
    </header>

    <div v-if="message" :class="message.ok ? 'ok-line' : 'error'">{{ message.text }}</div>
    <p class="muted small">
      Schedules run while Sentinel is open. A run missed while it was closed or asleep starts once when it is back. Runs are
      read-only unless you pick another mode, and their result goes to Telegram and Runs.
    </p>
    <p v-if="!draft.schedules.length" class="muted">No schedules yet: add one from a template above.</p>

    <section v-for="s in draft.schedules" :key="s.id" class="card panel" :class="{ paused: !s.enabled }">
      <div class="row">
        <input v-model="s.name" class="grow name" placeholder="Name" />
        <label class="check"><input v-model="s.enabled" type="checkbox" /> Enabled</label>
        <button
          :disabled="dirty || busy === s.id"
          :title="dirty ? 'Save first' : 'Start this schedule now'"
          @click="runNow(s)"
        >
          {{ busy === s.id ? "Starting…" : "Run now" }}
        </button>
        <button class="danger" @click="remove(s)">Remove</button>
      </div>

      <div class="status-line mono">
        <span>{{ when(s) }}</span>
        <template v-if="s.enabled && status[s.id]?.nextAt"> · next {{ at(status[s.id].nextAt!) }}</template>
        <template v-if="!s.enabled"> · paused</template>
        <template v-if="status[s.id]?.lastRunAt">
          · last
          <a href="#" @click.prevent="emit('open-run', status[s.id].lastRunId!)">{{ timeAgo(status[s.id].lastRunAt!) }} ago</a>
        </template>
      </div>

      <div class="cols">
        <label>
          Sector
          <select v-model="s.targetId">
            <option v-for="t in config.targets" :key="t.id" :value="t.id">{{ t.label || t.scope }}</option>
          </select>
        </label>
        <label>
          Repository
          <input v-model="s.repo" :list="`repos-${s.id}`" :placeholder="reposOf(s.targetId)[0] ?? 'owner/repo'" />
          <datalist :id="`repos-${s.id}`">
            <option v-for="r in reposOf(s.targetId)" :key="r" :value="r" />
          </datalist>
        </label>
        <label>
          Repeats
          <select v-model="s.every">
            <option value="day">Daily</option>
            <option value="week">Weekly</option>
            <option value="hours">Every few hours</option>
          </select>
        </label>
        <label v-if="s.every !== 'hours'">
          At
          <input v-model="s.time" type="time" />
        </label>
        <label v-else>
          Every (hours)
          <input v-model.number="s.everyHours" type="number" min="1" max="168" />
        </label>
      </div>

      <div v-if="s.every === 'week'" class="chips">
        <label v-for="(d, i) in DAYS" :key="d" class="chip" :class="{ on: s.days.includes(i) }">
          <input type="checkbox" :checked="s.days.includes(i)" @change="toggleDay(s, i)" /> {{ d }}
        </label>
      </div>

      <label>
        Prompt
        <textarea v-model="s.prompt" rows="4" placeholder="What should Claude do each time?" />
      </label>

      <div class="cols">
        <label>
          Allowed to
          <select v-model="s.permissionMode">
            <option :value="null">Only read (plan mode)</option>
            <option value="acceptEdits">Edit files (acceptEdits)</option>
            <option value="default">Ask per tool (default)</option>
          </select>
        </label>
      </div>
      <div class="row toggles">
        <label class="check" title="Attach the sector's dashboard: reviews, your PRs, mentions, the next release, errors and open inbox items">
          <input v-model="s.includeOverview" type="checkbox" /> Include the sector's dashboard
        </label>
        <label class="check"><input v-model="s.telegram" type="checkbox" /> Post the result to Telegram</label>
        <label class="check"><input v-model="s.notify" type="checkbox" /> Desktop notification</label>
      </div>
    </section>
  </div>
</template>

<style scoped>
.page {
  padding: 24px 28px;
  display: flex;
  flex-direction: column;
  gap: 18px;
  max-width: 1100px;
}

.head {
  align-items: flex-end;
  padding-bottom: 14px;
  border-bottom: 1px solid var(--border);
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

.add {
  width: auto;
}

.small {
  font-size: 12.5px;
}

p {
  margin: 0;
}

.card {
  padding: 16px 18px;
  display: flex;
  flex-direction: column;
  gap: 10px;
}

.card.paused {
  opacity: 0.65;
}

.name {
  font-weight: 600;
}

.grow {
  flex: 1;
  min-width: 0;
}

.mono {
  font-family: var(--font-mono);
  font-size: 11.5px;
}

.status-line {
  color: var(--muted);
}

label {
  display: flex;
  flex-direction: column;
  gap: 4px;
  font-size: 12px;
  font-weight: 600;
  text-transform: uppercase;
  letter-spacing: 0.1em;
  color: var(--muted);
}

label input,
label select,
label textarea {
  color: var(--text);
  font-size: 14px;
  text-transform: none;
  letter-spacing: normal;
  font-weight: 400;
}

label.check {
  flex-direction: row;
  align-items: center;
  gap: 6px;
  color: var(--text);
  font-size: 14px;
  text-transform: none;
  letter-spacing: 0.02em;
  font-weight: 400;
  white-space: nowrap;
}

.cols {
  display: grid;
  grid-template-columns: repeat(auto-fit, minmax(200px, 1fr));
  gap: 10px;
}

.toggles {
  flex-wrap: wrap;
  gap: 8px 18px;
}

.chips {
  display: flex;
  flex-wrap: wrap;
  gap: 6px;
}

.chip {
  text-transform: none;
  letter-spacing: 0.02em;
  flex-direction: row;
  align-items: center;
  gap: 5px;
  font-size: 13px;
  font-weight: 400;
  color: var(--text);
  border: 1px solid var(--border);
  padding: 2px 10px 2px 6px;
  cursor: pointer;
}

.chip.on {
  border-color: var(--accent);
  background: color-mix(in srgb, var(--accent) 12%, transparent);
}

.ok-line {
  color: var(--ok);
  font-family: var(--font-mono);
  font-size: 12px;
}
</style>
