<script setup lang="ts">
import { cached } from "../pageCache";
import { computed, onMounted, ref, watch } from "vue";
import { openUrl } from "@tauri-apps/plugin-opener";
import NavIcon from "./NavIcon.vue";
import { api, mergeBadge, terminalName, timeAgo, type Config, type Item, type Run } from "../api";
import { canWatchGreen, toggleWatchGreen, watchedGreen } from "../greenWatch";

const props = defineProps<{ config: Config }>();
const emit = defineEmits<{ "run-started": [run: Run] }>();

const CHECK_PROMPT =
  "Check this dependency update: read the changelog for breaking changes, check how we use the package, and say whether it is safe to merge.";

const sector = ref<string | null>(props.config.targets[0]?.id ?? null);
const items = cached<Item[]>(() => sector.value && `dependabot:${sector.value}`, []);
const loading = ref(false);
const error = ref<string | null>(null);
const fetchedAt = cached<string | null>(() => sector.value && `dependabot-at:${sector.value}`, null);
const busy = ref<string | null>(null);
const notice = ref<string | null>(null);

const command = computed(() => props.config.dependabotCommand.trim() || "/deps");

const repos = computed(() => {
  const byRepo = new Map<string, Item[]>();
  for (const i of items.value) byRepo.set(i.repo, [...(byRepo.get(i.repo) ?? []), i]);
  return [...byRepo.entries()].map(([repo, prs]) => ({
    repo,
    prs,
    passing: prs.filter((p) => p.checks === "SUCCESS").length,
    failing: prs.filter((p) => p.checks === "FAILURE" || p.checks === "ERROR").length,
  }));
});

async function load() {
  if (!sector.value) return;
  loading.value = true;
  error.value = null;
  try {
    items.value = await api.getDependabot(sector.value);
    fetchedAt.value = new Date().toISOString();
  } catch (e) {
    error.value = String(e);
  } finally {
    loading.value = false;
  }
}

async function act(key: string, fn: () => Promise<void>) {
  busy.value = key;
  error.value = null;
  notice.value = null;
  try {
    await fn();
  } catch (e) {
    error.value = String(e);
  } finally {
    busy.value = null;
  }
}

function runQueue(repo: string) {
  act(`run:${repo}`, async () => emit("run-started", await api.startRun(sector.value!, repo, null, command.value)));
}

function queueInTerminal(repo: string) {
  act(`term:${repo}`, async () => {
    await api.startTerminal(sector.value!, repo, null, command.value);
    notice.value = `Opened ${command.value} for ${repo} in ${terminalName(props.config.terminal)}.`;
  });
}

function check(pr: Item) {
  act(`check:${pr.url}`, async () => emit("run-started", await api.startRun(sector.value!, pr.repo, pr.number, CHECK_PROMPT)));
}

function checksBadge(i: Item) {
  switch (i.checks) {
    case "SUCCESS":
      return { cls: "ok", text: "checks ✓" };
    case "FAILURE":
    case "ERROR":
      return { cls: "bad", text: "checks ✗" };
    case "PENDING":
    case "EXPECTED":
      return { cls: "warn", text: "checks …" };
    default:
      return null;
  }
}

watch(sector, load);
onMounted(load);
</script>

<template>
  <div class="page">
    <header class="row head">
      <div>
        <div class="hud-label">Ops // dependency updates</div>
        <h1><span class="glyph">◈</span>Dependabot</h1>
        <span class="hud-label">
          Open Dependabot PRs per repo, passing ones first<template v-if="fetchedAt"> · synced {{ timeAgo(fetchedAt) }} ago</template>
        </span>
      </div>
      <span class="spacer" />
      <select v-model="sector" class="sector">
        <option v-for="t in config.targets" :key="t.id" :value="t.id">{{ t.label || t.scope }}</option>
      </select>
      <button :disabled="loading" @click="load">{{ loading ? "Loading…" : "Refresh" }}</button>
    </header>

    <p v-if="!config.targets.length" class="muted">Add a sector in Settings first.</p>
    <div v-if="error" class="error">{{ error }}</div>
    <div v-if="notice" class="muted">{{ notice }}</div>
    <p v-if="!loading && !error && sector && !repos.length" class="muted">No open Dependabot PRs in this sector.</p>

    <div class="grid">
      <section v-for="r in repos" :key="r.repo" class="panel repo">
        <header class="row repo-head">
          <h2 role="link" tabindex="0" @click="openUrl(`https://github.com/${r.repo}/pulls/app%2Fdependabot`)" @keydown.enter="openUrl(`https://github.com/${r.repo}/pulls/app%2Fdependabot`)">
            {{ r.repo }}
          </h2>
          <span class="badge info">{{ r.prs.length }} open</span>
          <span v-if="r.passing" class="badge ok">{{ r.passing }} passing</span>
          <span v-if="r.failing" class="badge bad">{{ r.failing }} failing</span>
          <span class="spacer" />
          <button :disabled="!!busy" title="Open an interactive claude in a new worktree with this command" @click="queueInTerminal(r.repo)">
            {{ busy === `term:${r.repo}` ? "Opening…" : `In ${terminalName(config.terminal)}` }}
          </button>
          <button class="primary" :disabled="!!busy" :title="`Start a Claude run with ${command} on this repo`" @click="runQueue(r.repo)">
            {{ busy === `run:${r.repo}` ? "Starting…" : `Run ${command}` }}
          </button>
        </header>

        <div v-for="pr in r.prs" :key="pr.url" class="pr row">
          <span v-if="checksBadge(pr)" class="badge" :class="checksBadge(pr)!.cls">{{ checksBadge(pr)!.text }}</span>
          <span v-if="mergeBadge(pr)" class="badge" :class="mergeBadge(pr)!.cls" :title="mergeBadge(pr)!.title">{{
            mergeBadge(pr)!.text
          }}</span>
          <span class="mono muted">#{{ pr.number }}</span>
          <span class="pr-title" role="link" tabindex="0" :title="pr.title" @click="openUrl(pr.url)" @keydown.enter="openUrl(pr.url)">
            {{ pr.title }}
          </span>
          <span class="mono muted">{{ timeAgo(pr.createdAt) }} ago</span>
          <button
            v-if="canWatchGreen(pr)"
            class="mini watch"
            :class="{ watching: watchedGreen.has(pr.url) }"
            :title="watchedGreen.has(pr.url) ? 'Stop waiting for green checks' : 'Notify me once its checks are green'"
            aria-label="Notify once checks are green"
            :aria-pressed="watchedGreen.has(pr.url)"
            @click="toggleWatchGreen(pr)"
          >
            <NavIcon name="bell" />
          </button>
          <button class="mini" :disabled="!!busy" title="Start a run that checks whether this update is safe to merge" @click="check(pr)">
            {{ busy === `check:${pr.url}` ? "…" : "Check" }}
          </button>
        </div>
      </section>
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

.sector {
  width: auto;
  max-width: 220px;
}

.grid {
  display: grid;
  grid-template-columns: repeat(auto-fill, minmax(520px, 1fr));
  gap: 18px;
  align-items: start;
}

.repo-head {
  padding: 10px 14px;
  border-bottom: 1px solid var(--border);
  background: linear-gradient(90deg, rgb(var(--accent-rgb) / 8%), transparent 70%);
  flex-wrap: wrap;
}

h2 {
  margin: 0;
  font-size: 14px;
  cursor: pointer;
}

h2:hover {
  color: var(--accent);
}

.pr {
  padding: 7px 14px;
  border-bottom: 1px solid rgb(var(--accent-rgb) / 7%);
}

.pr-title {
  flex: 1;
  min-width: 0;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
  cursor: pointer;
}

.pr-title:hover {
  color: var(--accent);
}

.mini {
  padding: 2px 10px;
  font-size: 12px;
}

.mini.watch {
  opacity: 0.45;
}

.mini.watch.watching {
  opacity: 1;
  border-color: var(--accent);
}

.watch svg {
  display: block;
  width: 14px;
  height: 14px;
}

.watch.watching svg {
  fill: currentcolor;
}
</style>
