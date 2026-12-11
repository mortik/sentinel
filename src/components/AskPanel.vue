<script lang="ts">
export interface Asking {
  item: Item | null;
  inbox?: InboxItem;
  repo: string;
  prompt: string;
}
</script>

<script setup lang="ts">
import { computed, onMounted, ref } from "vue";
import { api, inboxPresets, terminalName, timeAgo, type Config, type InboxItem, type Item, type Run, type Target } from "../api";
import { PROMPT, type ClaudeItems } from "../claudeItems";
import { enterToSend } from "../enterToSend";

const props = defineProps<{ asking: Asking; target: Target; config: Config; claude: ClaudeItems }>();
const emit = defineEmits<{ cancel: []; "run-started": [run: Run]; "open-run": [id: string]; "terminal-started": [] }>();

const repo = ref(props.asking.repo);
const prompt = ref(props.asking.prompt);
const starting = ref<"run" | "terminal" | null>(null);
const startError = ref<string | null>(null);
const field = ref<HTMLTextAreaElement>();

onMounted(() => field.value?.focus({ preventScroll: true }));

const presets = computed(() => {
  if (props.asking.inbox) return inboxPresets;
  const item = props.asking.item;
  if (!item) return ["Summarise what is going on in this repository right now."];
  if (item.kind === "pr" && item.author === "dependabot")
    return [
      "Check this dependency update: read the changelog for breaking changes, check how we use the package, and say whether it is safe to merge.",
      "Fix what breaks with this dependency update and push the fix to its branch.",
    ];
  if (item.kind === "pr")
    return [
      PROMPT.review,
      PROMPT.fixCi,
      PROMPT.address,
    ];
  return [
    "Triage this issue: is it clear, reproducible, and where in the code would the fix go?",
    "Implement this issue on a new branch, run the relevant tests, push and open a draft PR.",
  ];
});

// The item's full record, discussion included, rides along with the request.
async function inboxContext() {
  const inbox = props.asking.inbox;
  if (!inbox) return undefined;
  const context = await api.inboxContext(inbox.id);
  await api.setInboxState([inbox.id], { read: true });
  return context;
}

async function start() {
  if (starting.value || !prompt.value.trim() || !repo.value.includes("/")) return;
  starting.value = "run";
  startError.value = null;
  try {
    const { item } = props.asking;
    const run = await api.startRun(props.target.id, repo.value, item?.number ?? null, prompt.value, await inboxContext());
    emit("run-started", run);
  } catch (e) {
    startError.value = String(e);
  } finally {
    starting.value = null;
  }
}

async function startInTerminal() {
  if (starting.value || !repo.value.includes("/")) return;
  starting.value = "terminal";
  startError.value = null;
  try {
    const { item } = props.asking;
    const context = await inboxContext();
    await api.startTerminal(props.target.id, repo.value, item?.number ?? null, [prompt.value.trim(), context].filter(Boolean).join("\n\n"));
    emit("terminal-started");
  } catch (e) {
    startError.value = String(e);
  } finally {
    starting.value = null;
  }
}

function checkoutOf(repo: string): string | null {
  const key = Object.keys(props.target.repoPaths).find((k) => k.toLowerCase() === repo.toLowerCase());
  return key ? props.target.repoPaths[key].path : null;
}
</script>

<template>
  <div class="ask panel">
    <div class="row">
      <strong v-if="asking.item">{{ asking.item.repo }}#{{ asking.item.number }} — {{ asking.item.title }}</strong>
      <template v-else-if="asking.inbox">
        <strong class="inbox-title">Claude on: {{ asking.inbox.title || asking.inbox.body.slice(0, 80) }}</strong>
        <input v-model="repo" placeholder="owner/repo" class="repo-input" />
      </template>
      <template v-else>
        <strong>Repository</strong>
        <input v-model="repo" placeholder="owner/repo" class="repo-input" />
      </template>
      <span class="spacer" />
      <button @click="emit('cancel')">Cancel</button>
    </div>
    <div v-if="asking.item && claude.openRunsFor(asking.item.repo, asking.item.number).length" class="open-runs">
      <span class="hud-label">Open runs</span>
      <button
        v-for="r in claude.openRunsFor(asking.item.repo, asking.item.number)"
        :key="r.id"
        class="open-run"
        :title="r.prompt"
        @click="emit('open-run', r.id)"
      >
        <span class="badge" :class="{ info: r.status === 'running' || r.status === 'queued' }">{{ r.status }}</span>
        <span class="open-run-text">{{ r.prompt }}</span>
        <span class="muted">{{ timeAgo(r.createdAt) }} ago</span>
      </button>
    </div>
    <div class="presets">
      <button v-for="p in presets" :key="p" class="preset" @click="prompt = p">{{ p }}</button>
    </div>
    <textarea ref="field" v-model="prompt" placeholder="What should Claude do?" rows="3" @keydown="enterToSend($event, start)" />
    <div v-if="startError" class="error">{{ startError }}</div>
    <div class="row">
      <span class="muted small">
        Runs as {{ target.claudeConfigDir || "the default Claude account" }} · {{ target.permissionMode }} ·
        {{ checkoutOf(repo) ? `worktree of ${checkoutOf(repo)}` : "no checkout configured, Sentinel clones it" }}
      </span>
      <span class="spacer" />
      <button
        :disabled="!!starting || !repo.includes('/')"
        :title="
          claude.sessionFor(repo, asking.item?.number ?? null)
            ? 'Reopen the conversation you started here, in its worktree. What you typed above is sent as the next message.'
            : 'Open an interactive claude in a new worktree, in your terminal. Nothing is recorded under Runs.'
        "
        @click="startInTerminal"
      >
        <template v-if="starting === 'terminal'">Starting…</template>
        <template v-else>
          {{ claude.sessionFor(repo, asking.item?.number ?? null) ? "Reopen" : "Start" }} in {{ terminalName(config.terminal) }}
        </template>
      </button>
      <button class="primary" :disabled="!!starting || !prompt.trim() || !repo.includes('/')" @click="start">
        {{ starting === "run" ? "Starting…" : "Start run" }}
      </button>
    </div>
  </div>
</template>

<style scoped>
.small {
  font-size: 12px;
}

/* Sticky, so it opens in view wherever the dashboard is scrolled. */
.ask {
  position: sticky;
  top: 12px;
  z-index: 6;
  padding: 14px;
  display: flex;
  flex-direction: column;
  gap: 10px;
  border-color: var(--accent-dim);
  background: var(--bg-raised);
  backdrop-filter: blur(14px);
  box-shadow: var(--glow), 0 12px 40px rgb(0 0 0 / 45%);
}

.repo-input {
  max-width: 260px;
}

.inbox-title {
  min-width: 0;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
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

.open-runs {
  display: flex;
  flex-direction: column;
  gap: 4px;
}

.open-run {
  display: flex;
  align-items: center;
  gap: 10px;
  text-align: left;
  text-transform: none;
  letter-spacing: 0;
  font-weight: 500;
  color: var(--text);
  padding: 5px 10px;
}

.open-run-text {
  flex: 1;
  min-width: 0;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}
</style>
