<script setup lang="ts">
import { cached } from "../pageCache";
import { onMounted, ref, watch } from "vue";
import { openUrl } from "@tauri-apps/plugin-opener";
import { api, timeAgo, type Config, type RepoReleases } from "../api";

const props = defineProps<{ config: Config }>();

const sector = ref<string | null>(props.config.targets[0]?.id ?? null);
const repos = cached<RepoReleases[]>(() => sector.value && `releases:${sector.value}`, []);
const loading = ref(false);
const error = ref<string | null>(null);
const fetchedAt = cached<string | null>(() => sector.value && `releases-at:${sector.value}`, null);

async function load() {
  if (!sector.value) return;
  loading.value = true;
  error.value = null;
  try {
    repos.value = await api.getReleases(sector.value);
    fetchedAt.value = new Date().toISOString();
  } catch (e) {
    error.value = String(e);
  } finally {
    loading.value = false;
  }
}

function deployClass(state: string | null) {
  switch (state) {
    case "SUCCESS":
    case "ACTIVE":
      return "ok";
    case "FAILURE":
    case "ERROR":
      return "bad";
    case "IN_PROGRESS":
    case "QUEUED":
    case "PENDING":
    case "WAITING":
      return "warn";
    default:
      return "";
  }
}

function runClass(r: RepoReleases["workflowRuns"][number]) {
  if (r.status !== "completed") return "warn";
  if (r.conclusion === "success") return "ok";
  if (r.conclusion === "failure" || r.conclusion === "timed_out") return "bad";
  return "";
}

function runLabel(r: RepoReleases["workflowRuns"][number]) {
  return r.status === "completed" ? (r.conclusion ?? "done") : r.status.replace("_", " ");
}

watch(sector, load);
onMounted(load);
</script>

<template>
  <div class="page">
    <header class="row head">
      <div>
        <div class="hud-label">Ops // ship log</div>
        <h1><span class="glyph">◈</span>Releases</h1>
        <span class="hud-label">
          Latest release, unreleased work and deployments per repo<template v-if="fetchedAt"> · synced {{ timeAgo(fetchedAt) }} ago</template>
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
    <p v-if="!loading && !error && sector && !repos.length" class="muted">No repo in this sector releases or deploys yet.</p>

    <div class="grid">
      <section v-for="r in repos" :key="r.repo" class="panel repo">
        <header class="row repo-head">
          <h2 role="link" tabindex="0" @click="openUrl(r.url)" @keydown.enter="openUrl(r.url)">{{ r.repo }}</h2>
          <span class="spacer" />
          <span v-if="r.defaultBranch" class="mono muted">{{ r.defaultBranch }}</span>
        </header>

        <div class="release row">
          <template v-if="r.latestRelease">
            <button class="tag-btn" title="Open the release" @click="openUrl(r.latestRelease.url)">{{ r.latestRelease.tag }}</button>
            <span v-if="r.latestRelease.prerelease" class="badge warn">pre-release</span>
            <span v-if="r.latestRelease.publishedAt" class="mono muted">{{ timeAgo(r.latestRelease.publishedAt) }} ago</span>
            <span v-if="r.unreleasedCommits" class="badge info">{{ r.unreleasedCommits }} unreleased</span>
            <span v-else-if="r.unreleasedCommits === 0" class="badge ok">up to date</span>
          </template>
          <span v-else class="muted">No releases</span>
          <span class="spacer" />
          <button v-if="r.releasePr" class="pr" :title="r.releasePr.title" @click="openUrl(r.releasePr.url)">
            Release PR #{{ r.releasePr.number }}
          </button>
        </div>

        <div v-if="r.shippedIssues.length || r.inProgressIssues.length" class="block">
          <div class="hud-label">// Next release · {{ r.shippedIssues.length }} shipped · {{ r.inProgressIssues.length }} in progress</div>
          <div
            v-for="i in [...r.shippedIssues, ...r.inProgressIssues]"
            :key="i.url"
            class="run row"
            role="link"
            tabindex="0"
            @click="openUrl(i.url)"
            @keydown.enter="openUrl(i.url)"
          >
            <span v-if="r.shippedIssues.includes(i)" class="badge ok">shipped</span>
            <span v-else class="badge info">PR open</span>
            <span class="mono muted">#{{ i.number }}</span>
            <span class="run-name issue-title">{{ i.title }}</span>
          </div>
        </div>

        <div v-if="r.environments.length" class="block">
          <div class="hud-label">// Environments</div>
          <div v-for="e in r.environments" :key="e.environment" class="env row">
            <span class="env-name">{{ e.environment }}</span>
            <span class="badge" :class="deployClass(e.state)">{{ (e.state ?? "unknown").toLowerCase().replace("_", " ") }}</span>
            <span class="mono muted">{{ e.refName ?? e.sha.slice(0, 7) }}</span>
            <span class="mono muted">{{ timeAgo(e.createdAt) }} ago</span>
            <span v-if="e.creator" class="muted">{{ e.creator }}</span>
            <span class="spacer" />
            <button v-if="e.environmentUrl" class="mini" @click="openUrl(e.environmentUrl)">Open</button>
            <button v-if="e.logUrl" class="mini" @click="openUrl(e.logUrl)">Log</button>
          </div>
        </div>

        <div v-if="r.workflowRuns.length" class="block">
          <div class="hud-label">// Deploy &amp; release runs</div>
          <div v-for="w in r.workflowRuns" :key="w.url" class="run row" role="link" tabindex="0" @click="openUrl(w.url)" @keydown.enter="openUrl(w.url)">
            <span class="badge" :class="runClass(w)">{{ runLabel(w) }}</span>
            <span class="run-name">{{ w.name }}</span>
            <span v-if="w.branch" class="mono muted">{{ w.branch }}</span>
            <span class="spacer" />
            <span class="mono muted">{{ timeAgo(w.createdAt) }} ago</span>
          </div>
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
  grid-template-columns: repeat(auto-fill, minmax(460px, 1fr));
  gap: 18px;
  align-items: start;
}

.repo-head {
  padding: 10px 14px;
  border-bottom: 1px solid var(--border);
  background: linear-gradient(90deg, rgb(var(--accent-rgb) / 8%), transparent 70%);
}

h2 {
  margin: 0;
  font-size: 14px;
  color: var(--accent);
  cursor: pointer;
  text-transform: none;
  letter-spacing: 0.02em;
}

.mono {
  font-family: var(--font-mono);
  font-size: 11.5px;
}

.release {
  padding: 12px 14px;
  flex-wrap: wrap;
}

.tag-btn {
  font-family: var(--font-mono);
  font-size: 13px;
  font-weight: 600;
  text-transform: none;
  letter-spacing: 0;
  padding: 2px 10px;
}

.pr {
  font-size: 11px;
}

.block {
  padding: 8px 14px 12px;
  border-top: 1px solid rgb(var(--accent-rgb) / 7%);
  display: flex;
  flex-direction: column;
  gap: 5px;
}

.env,
.run {
  font-size: 13px;
  flex-wrap: wrap;
  row-gap: 2px;
}

.env-name {
  font-weight: 700;
  min-width: 90px;
}

.run {
  cursor: pointer;
  padding: 2px 4px;
  margin: 0 -4px;
}

.run:hover {
  background: var(--bg-hover);
}

.run-name {
  font-weight: 600;
}

.issue-title {
  flex: 1;
  min-width: 0;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}

.mini {
  font-size: 10.5px;
  padding: 1px 8px;
}
</style>
