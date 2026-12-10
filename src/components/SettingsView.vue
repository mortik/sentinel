<script setup lang="ts">
import { computed, onMounted, onUnmounted, reactive, ref, watch } from "vue";
import type { UnlistenFn } from "@tauri-apps/api/event";
import { openUrl } from "@tauri-apps/plugin-opener";
import {
  ORCA_TERMINAL,
  WARP_TERMINAL,
  api,
  inputPresets,
  newTarget,
  newView,
  on,
  sourceTag,
  timeAgo,
  type AppsignalApp,
  type ClaudeAccount,
  type GithubStatus,
  type Config,
  type Input,
  type InputStatus,
  type IssueView,
  type OwnerMeta,
  type Target,
  type TestResult,
} from "../api";
import { applyTheme, themes } from "../theme";

const props = defineProps<{ config: Config; start?: string }>();
const emit = defineEmits<{ saved: [config: Config] }>();

const draft = reactive<Config>(JSON.parse(JSON.stringify(props.config)));
draft.googleCalendars ??= [];
for (const t of draft.targets) t.headerImage ??= "";

const savedJson = ref(JSON.stringify(draft));
const dirty = computed(() => JSON.stringify(draft) !== savedJson.value);

const systemPages = [
  { id: "general", label: "General" },
  { id: "theme", label: "Theme" },
  { id: "calendar", label: "Calendar" },
  { id: "telegram", label: "Telegram" },
];

type SectorTab = "basics" | "dashboard" | "claude";
const sectorTabs: { id: SectorTab; label: string }[] = [
  { id: "basics", label: "Basics" },
  { id: "dashboard", label: "Dashboard" },
  { id: "claude", label: "Claude" },
];

const page = ref("general");
const sectorTab = ref<SectorTab>("basics");

function go(id: string, tab: SectorTab = "basics") {
  page.value = id;
  sectorTab.value = tab;
}

// `sector:<id>` or `sector:<id>:<tab>` opens that sector, any other page id that page.
watch(
  () => props.start,
  (start) => {
    if (!start) return;
    const [kind, id, tab] = start.split(":");
    if (kind === "sector" && id) go(`sector:${id}`, (tab as SectorTab) || "basics");
    else go(start);
  },
  { immediate: true },
);

const pageTitle = computed(() => {
  const [kind, id] = page.value.split(":");
  if (kind === "sector") {
    const t = draft.targets.find((t) => t.id === id);
    return t?.label || t?.scope || "New sector";
  }
  if (kind === "input") {
    const i = draft.inputs.find((i) => i.id === id);
    return i?.label || i?.source.kind || "Input";
  }
  return systemPages.find((p) => p.id === page.value)?.label ?? "Settings";
});

watch(dirty, (d) => d && (message.value = null));

const googleEmail = ref<string | null>(null);
const googleBusy = ref(false);
const googleError = ref<string | null>(null);
const googleCalendarList = ref<{ id: string; name: string; primary: boolean }[]>([]);

async function loadGoogle() {
  googleEmail.value = await api.googleStatus();
  googleCalendarList.value = googleEmail.value ? await api.googleCalendars().catch(() => []) : [];
}

async function connectGoogle() {
  googleBusy.value = true;
  googleError.value = null;
  try {
    // Later token refreshes read the client ID and secret from the saved config.
    await save();
    googleEmail.value = await api.googleConnect(draft.googleClientId, draft.googleClientSecret);
    await loadGoogle();
  } catch (e) {
    googleError.value = String(e);
  } finally {
    googleBusy.value = false;
  }
}

async function disconnectGoogle() {
  googleBusy.value = true;
  try {
    await api.googleDisconnect();
    googleEmail.value = null;
    googleCalendarList.value = [];
  } finally {
    googleBusy.value = false;
  }
}

function toggleGoogleCalendar(id: string) {
  const i = draft.googleCalendars.indexOf(id);
  if (i >= 0) draft.googleCalendars.splice(i, 1);
  else draft.googleCalendars.push(id);
}

onMounted(loadGoogle);

async function pickFolder<K extends string>(into: Record<K, string>, key: K, title: string) {
  const path = await api.pickFolder(title);
  if (path) into[key] = path;
}

const BUILTIN_HEADER = "builtin";
const ownPicking = reactive<Record<string, boolean>>({});

function ownHeader(t: Target) {
  return !!t.headerImage && t.headerImage !== BUILTIN_HEADER;
}

function setHeader(t: Target, value: string) {
  ownPicking[t.id] = false;
  t.headerImage = value;
}

async function chooseOwnHeader(t: Target) {
  ownPicking[t.id] = true;
  if (!ownHeader(t)) t.headerImage = "";
  await pickHeaderImage(t);
}

function fileName(path: string) {
  return path.trim().split("/").pop() || path;
}

async function pickHeaderImage(into: { headerImage: string }) {
  const path = await api.pickImage();
  if (path) into.headerImage = path;
}
const saving = ref(false);
const message = ref<{ ok: boolean; text: string } | null>(null);
const accounts = reactive<Record<string, ClaudeAccount | string>>({});
const loginCmds = reactive<Record<string, string>>({});
const newRepo = reactive<Record<string, { repo: string; path: string }>>({});

const theme = ref(props.config.theme || "holo");

type TerminalMode = "system" | "orca" | "warp" | "custom";

const terminalMode = ref<TerminalMode>(
  !draft.terminal.trim()
    ? "system"
    : draft.terminal === ORCA_TERMINAL
      ? "orca"
      : draft.terminal === WARP_TERMINAL
        ? "warp"
        : "custom",
);

function pickTerminal(mode: TerminalMode) {
  terminalMode.value = mode;
  if (mode === "system") draft.terminal = "";
  if (mode === "orca") draft.terminal = ORCA_TERMINAL;
  if (mode === "warp") draft.terminal = WARP_TERMINAL;
  if (mode === "custom" && [ORCA_TERMINAL, WARP_TERMINAL].includes(draft.terminal)) draft.terminal = "";
}

async function pickTheme(id: string) {
  theme.value = id;
  applyTheme(id);
  await api.setTheme(id);
  props.config.theme = id;
}

const statuses = reactive<Record<string, InputStatus>>({});
const tests = reactive<Record<string, TestResult | string>>({});
let unlistenStatus: UnlistenFn | undefined;

onMounted(async () => {
  Object.assign(statuses, await api.inputStatus());
  unlistenStatus = await on<[string, InputStatus]>("input-status", ([id, st]) => (statuses[id] = st));
});
onUnmounted(() => unlistenStatus?.());

const github = ref<GithubStatus | null>(null);
const checkingGithub = ref(false);

async function checkGithub() {
  checkingGithub.value = true;
  try {
    github.value = await api.githubStatus();
  } finally {
    checkingGithub.value = false;
  }
}
onMounted(checkGithub);

function clock(unix: number) {
  return new Date(unix * 1000).toLocaleTimeString([], { hour: "2-digit", minute: "2-digit" });
}

const githubRate = computed(() => {
  const h = github.value?.health;
  if (!h || h.rateRemaining == null || h.rateLimit == null) return null;
  const blocked = h.blockedUntil && h.blockedUntil * 1000 > Date.now();
  if (blocked) return { low: true, text: `rate limited until ${clock(h.blockedUntil!)}` };
  const reset = h.rateReset ? ` · resets ${clock(h.rateReset)}` : "";
  return { low: h.rateRemaining < h.rateLimit * 0.1, text: `${h.rateRemaining}/${h.rateLimit} requests left${reset}` };
});

const newParam = reactive<Record<string, string>>({});

function isAppsignal(input: Input) {
  return input.source.kind === "feed" && input.source.url.includes("appsignal.com");
}

const appsignalInputs = computed(() => draft.inputs.filter(isAppsignal));

const appsignalApps = reactive<Record<string, AppsignalApp[] | string>>({});
const showAdvanced = reactive<Record<string, boolean>>({});

async function loadAppsignalApps(input: Input) {
  if (input.source.kind !== "feed") return;
  appsignalApps[input.id] = "Loading…";
  try {
    appsignalApps[input.id] = await api.appsignalApps(input.source.token);
  } catch (e) {
    appsignalApps[input.id] = String(e);
  }
}

function appsignalChoices(input: Input): AppsignalApp[] {
  const apps = appsignalApps[input.id];
  return Array.isArray(apps) ? apps : [];
}

function feedParam(input: Input, name: string): string {
  return input.source.kind === "feed" ? (input.source.params.find((p) => p.name === name)?.value ?? "") : "";
}

function setFeedParam(input: Input, name: string, value: string) {
  if (input.source.kind !== "feed") return;
  const param = input.source.params.find((p) => p.name === name);
  if (param) param.value = value;
  else input.source.params.push({ name, value });
}

function pickAppsignalApp(input: Input, id: string) {
  const app = appsignalChoices(input).find((a) => a.id === id);
  if (!app) return;
  setFeedParam(input, "appId", app.id);
  setFeedParam(input, "orgSlug", app.orgSlug);
  if (!input.label.trim() || input.label === "AppSignal" || input.label.startsWith("AppSignal · ")) {
    input.label = `AppSignal · ${app.name} (${app.environment})`;
  }
}

function addParam(input: Input) {
  const name = newParam[input.id]?.trim().replace(/[{}\s]/g, "");
  if (!name || input.source.kind !== "feed" || input.source.params.some((p) => p.name === name)) return;
  input.source.params.push({ name, value: "" });
  newParam[input.id] = "";
}

// "appId" reads as "App ID", "orgSlug" as "Org slug".
function paramLabel(name: string) {
  const words = name.replace(/([a-z])([A-Z])/g, "$1 $2").replace(/[_-]+/g, " ").trim().split(" ");
  return words
    .map((w, i) => (/^id$/i.test(w) ? "ID" : i === 0 ? w.charAt(0).toUpperCase() + w.slice(1) : w.toLowerCase()))
    .join(" ");
}

const PARAM_HINTS: Record<string, string> = {
  appId: "The 24-character id after /sites/ in the app's URL",
  orgSlug: "The part before /sites/ in the app's URL",
};

function paramPlaceholder(name: string) {
  return PARAM_HINTS[name] ?? `Used wherever {${name}} appears`;
}

function addInput(key: string) {
  const preset = inputPresets.find((p) => p.key === key);
  if (!preset) return;
  const input = preset.make();
  draft.inputs.push(input);
  go(`input:${input.id}`);
}

function removeInput(index: number) {
  draft.inputs.splice(index, 1);
  go("general");
}

async function testInput(input: Input) {
  tests[input.id] = "Testing…";
  try {
    tests[input.id] = await api.testInput(JSON.parse(JSON.stringify(input)));
  } catch (e) {
    tests[input.id] = String(e);
  }
}

function testResult(id: string): TestResult | null {
  const t = tests[id];
  return t && typeof t !== "string" ? t : null;
}

const metas = reactive<Record<string, OwnerMeta | string>>({});

async function loadMeta(t: Target) {
  const owner = t.scope.split("/")[0];
  if (!owner) return;
  metas[t.id] = "Loading…";
  try {
    metas[t.id] = await api.ownerMeta(owner);
  } catch (e) {
    metas[t.id] = String(e);
  }
}

function meta(t: Target): OwnerMeta | null {
  const m = metas[t.id];
  return m && typeof m !== "string" ? m : null;
}

const selecting = reactive<Record<string, boolean>>({});

function selectRepos(t: Target) {
  selecting[t.id] = true;
  if (!meta(t)) loadMeta(t);
}

function clearRepos(t: Target) {
  selecting[t.id] = false;
  t.repos.splice(0);
}

function repoQualifierTooLong(t: Target) {
  return t.repos.map((r) => `repo:${r}`).join(" ").length > 120;
}

function projectStatuses(t: Target, v: IssueView): string[] {
  return meta(t)?.projects.find((p) => p.number === v.project)?.statuses ?? [];
}

function toggle(list: string[], value: string) {
  const i = list.indexOf(value);
  if (i >= 0) list.splice(i, 1);
  else list.push(value);
}

function setProject(v: IssueView, value: string) {
  v.project = value ? Number(value) : null;
  v.statuses = [];
}

const permissionModes = ["default", "acceptEdits", "plan", "auto", "bypassPermissions"];

function list(value: string): string[] {
  return value
    .split(/[\n,]/)
    .map((s) => s.trim())
    .filter(Boolean);
}

function lines(value: string): string[] {
  return value
    .split("\n")
    .map((s) => s.trim())
    .filter(Boolean);
}

function addTarget() {
  const t = newTarget();
  draft.targets.push(t);
  newRepo[t.id] = { repo: "", path: "" };
  go(`sector:${t.id}`);
}

function removeTarget(t: Target) {
  draft.targets.splice(draft.targets.indexOf(t), 1);
  go("general");
}

function repoDraft(t: Target) {
  return (newRepo[t.id] ??= { repo: "", path: "" });
}

function addRepoPath(t: Target) {
  const d = repoDraft(t);
  if (!d.repo.includes("/") || !d.path.trim()) return;
  t.repoPaths[d.repo.trim()] = { path: d.path.trim(), worktreeDir: "", setup: "", teardown: "" };
  newRepo[t.id] = { repo: "", path: "" };
}

async function checkAccount(t: Target) {
  accounts[t.id] = "Checking…";
  try {
    accounts[t.id] = await api.claudeAccount(t.claudeConfigDir);
  } catch (e) {
    accounts[t.id] = String(e);
  }
  if (t.claudeConfigDir) loginCmds[t.id] = await api.loginCommand(t.claudeConfigDir);
}

async function save() {
  for (const t of draft.targets) addRepoPath(t);
  saving.value = true;
  message.value = null;
  try {
    const saved = await api.saveConfig(JSON.parse(JSON.stringify(draft)));
    Object.assign(draft, saved);
    savedJson.value = JSON.stringify(draft);
    emit("saved", saved);
    message.value = { ok: true, text: "Saved." };
    checkGithub();
  } catch (e) {
    message.value = { ok: false, text: String(e) };
  } finally {
    saving.value = false;
  }
}
</script>

<template>
  <div class="settings">
    <aside class="side">
      <div class="hud-label side-label">// System</div>
      <button v-for="p in systemPages" :key="p.id" class="side-item" :class="{ on: page === p.id }" @click="go(p.id)">
        {{ p.label }}
      </button>

      <div class="hud-label side-label">// Sectors</div>
      <button
        v-for="t in draft.targets"
        :key="t.id"
        class="side-item"
        :class="{ on: page === `sector:${t.id}` }"
        @click="go(`sector:${t.id}`)"
      >
        {{ t.label || t.scope || "New sector" }}
      </button>
      <button class="side-add" @click="addTarget">+ Add sector</button>

      <div class="hud-label side-label">// Inputs</div>
      <button
        v-for="input in draft.inputs"
        :key="input.id"
        class="side-item"
        :class="{ on: page === `input:${input.id}`, off: !input.enabled }"
        @click="go(`input:${input.id}`)"
      >
        <span class="side-text">{{ input.label || input.source.kind }}</span>
        <span
          v-if="input.enabled && statuses[input.id]"
          class="side-dot"
          :class="{ bad: !statuses[input.id].ok }"
          :title="statuses[input.id].message"
        />
      </button>
      <select
        class="side-add"
        value=""
        @change="addInput(($event.target as HTMLSelectElement).value); ($event.target as HTMLSelectElement).value = ''"
      >
        <option value="" disabled>+ Add input…</option>
        <option v-for="p in inputPresets" :key="p.key" :value="p.key">{{ p.label }}</option>
      </select>
    </aside>

    <div class="page">
      <header class="row top">
        <h1>{{ pageTitle }}</h1>
        <span class="spacer" />
        <span v-if="message" :class="message.ok ? 'muted' : 'error'">{{ message.text }}</span>
        <span v-else-if="dirty" class="muted">Unsaved changes</span>
        <button class="primary" :disabled="saving" @click="save">{{ saving ? "Saving…" : "Save" }}</button>
      </header>

      <Transition name="view" mode="out-in">
      <div :key="`${page}:${sectorTab}`" class="page-body">
    <section v-if="page === 'theme'" class="card panel">
      <h2>Theme</h2>
      <div class="themes" role="radiogroup" aria-label="Theme">
        <button
          v-for="t in themes"
          :key="t.id"
          class="theme"
          :class="{ on: theme === t.id }"
          role="radio"
          :aria-checked="theme === t.id"
          @click="pickTheme(t.id)"
        >
          <span class="swatch">
            <span v-for="c in t.swatch" :key="c" :style="{ background: c }" />
          </span>
          <span class="theme-name">{{ t.name }}</span>
          <span class="theme-desc">{{ t.description }}</span>
        </button>
      </div>
      <label>
        Dashboard header image
        <div class="row">
          <input v-model="draft.headerImage" placeholder="~/Pictures/header.jpg" />
          <button @click="pickHeaderImage(draft)">Choose…</button>
          <button v-if="draft.headerImage" @click="draft.headerImage = ''">Clear</button>
        </div>
      </label>
      <p class="muted small">
        A picture on this Mac (JPEG, PNG, WebP, …) shown behind a sector dashboard's title, such as a game screenshot or
        wallpaper, for every sector without its own. Wide images work best. Leave empty for the built-in space scene. Save to
        apply.
      </p>
    </section>

    <section v-if="page === 'general'" class="card panel">
      <h2>General</h2>
      <label>
        GitHub token
        <input v-model="draft.githubToken" type="password" placeholder="Leave empty to use `gh auth token`" />
      </label>
      <div class="github">
        <div v-if="!github" class="status muted"><span class="dot" /> Checking GitHub…</div>
        <div v-else-if="github.error" class="status bad"><span class="dot" /> {{ github.error }}</div>
        <template v-else>
          <div class="status">
            <span class="dot" /> Signed in as {{ github.login }} via
            {{ github.source === "settings" ? "the token above" : "`gh auth token`" }}
          </div>
          <div v-if="github.missingScopes.length" class="status bad">
            <span class="dot" />
            <span>
              Missing scope{{ github.missingScopes.length > 1 ? "s" : "" }} {{ github.missingScopes.join(", ") }}:
              <code v-if="github.source === 'gh'">gh auth refresh -s {{ github.missingScopes.join(",") }}</code>
              <template v-else>add {{ github.missingScopes.length > 1 ? "them" : "it" }} to the token on GitHub</template>
            </span>
          </div>
          <div v-else-if="github.health?.scopes === null" class="status muted">
            <span class="dot" /> Fine-grained token: scopes can't be checked
          </div>
          <div v-if="githubRate" class="status" :class="{ bad: githubRate.low }"><span class="dot" /> {{ githubRate.text }}</div>
        </template>
        <button class="check-btn" :disabled="checkingGithub" @click="checkGithub">{{ checkingGithub ? "Checking…" : "Check" }}</button>
      </div>
      <div class="cols">
        <label>
          Claude CLI
          <input v-model="draft.claudeBin" placeholder="claude" />
        </label>
        <label>
          Poll interval (seconds)
          <input v-model.number="draft.pollIntervalSecs" type="number" min="15" />
        </label>
        <label>
          Signature on bot comments
          <input v-model="draft.commentSignature" />
        </label>
      </div>
      <div class="cols">
        <label>
          Open in terminal with
          <select :value="terminalMode" @change="pickTerminal(($event.target as HTMLSelectElement).value as TerminalMode)">
            <option value="system">System terminal</option>
            <option value="orca">Orca</option>
            <option value="warp">Warp</option>
            <option value="custom">Custom command</option>
          </select>
        </label>
        <label v-if="terminalMode === 'custom'" class="wide">
          Command
          <input v-model="draft.terminal" placeholder="e.g. open -na Ghostty --args --working-directory={dir} -e {command}" />
        </label>
      </div>
      <p class="muted small">
        "Open in terminal" continues a run's Claude session interactively in its worktree, where Claude can ask for permissions as
        usual. Warp opens through a launch configuration Sentinel rewrites each time (<code>sentinel.yaml</code>). A custom command gets
        <code>{dir}</code>, <code>{command}</code> and <code>{title}</code>, already quoted for the shell.
      </p>
      <label>
        Dependabot command
        <input v-model="draft.dependabotCommand" placeholder="/deps" />
      </label>
      <p class="muted small">
        What <em>Run /deps</em> on the Dependabot page sends Claude for a repo's update queue, e.g. a skill such as
        <code>/deps</code>.
      </p>
    </section>

    <section v-if="page === 'calendar'" class="card panel">
      <h2>Calendar</h2>
      <p class="muted small">
        The sector dashboard's <em>Today</em> card shows today's events, the next one, and your free time until the workday ends.
      </p>
      <label>
        Workday ends at
        <input v-model="draft.workdayEnd" type="time" />
      </label>
      <h3>Google Calendar</h3>
      <template v-if="googleEmail">
        <div class="row">
          <span>Connected as <strong>{{ googleEmail }}</strong></span>
          <span class="spacer" />
          <button :disabled="googleBusy" @click="disconnectGoogle">Disconnect</button>
        </div>
        <div v-if="googleCalendarList.length" class="field">
          <span class="field-label">Calendars to show (your primary one when none is ticked)</span>
          <label v-for="c in googleCalendarList" :key="c.id" class="check">
            <input
              type="checkbox"
              :checked="draft.googleCalendars.includes(c.id)"
              @change="toggleGoogleCalendar(c.id)"
            />
            {{ c.name }}<span v-if="c.primary" class="muted small"> · primary</span>
          </label>
          <p class="muted small">Save to apply.</p>
        </div>
      </template>
      <template v-else>
        <label>
          OAuth client ID
          <input v-model="draft.googleClientId" placeholder="….apps.googleusercontent.com" autocomplete="off" />
        </label>
        <label>
          OAuth client secret
          <input v-model="draft.googleClientSecret" type="password" autocomplete="off" />
        </label>
        <div class="row">
          <button class="primary" :disabled="googleBusy || !draft.googleClientId.trim()" @click="connectGoogle">
            {{ googleBusy ? "Waiting for Google…" : "Connect Google Calendar" }}
          </button>
        </div>
        <p class="muted small">
          One-time setup in the <a href="#" @click.prevent="openUrl('https://console.cloud.google.com/apis/credentials')">Google Cloud
          console</a>: enable the <em>Google Calendar API</em>, set up the OAuth consent screen (internal for a Workspace account,
          or external with yourself as a test user), then create an OAuth client ID of type <em>Desktop app</em> and paste its ID
          and secret here. Sentinel asks only for read-only calendar access; the sign-in token stays on this machine.
        </p>
      </template>
      <p v-if="googleError" class="error">{{ googleError }}</p>
      <h3>iCal calendars</h3>
      <p class="muted small">
        Any calendar's secret iCal (ICS) address. Their events show next to each other, along with Google Calendar's when it is
        connected. The name is optional.
      </p>
      <div v-for="(c, i) in draft.calendars" :key="i" class="row calendar-row">
        <input v-model="c.name" class="calendar-name" placeholder="Name" aria-label="Calendar name" />
        <input v-model="c.url" class="grow" type="password" placeholder="https://…/basic.ics" aria-label="iCal address" autocomplete="off" />
        <button @click="draft.calendars.splice(i, 1)">Remove</button>
      </div>
      <div class="row">
        <button @click="draft.calendars.push({ name: '', url: '' })">+ Add calendar</button>
      </div>
    </section>

    <section v-if="page === 'telegram'" class="card panel">
      <h2>Telegram</h2>
      <p class="muted">
        Create a bot with @BotFather and paste its token. Message the bot once: it answers with your chat id, which goes in the
        allow-list. Only allow-listed chats can start runs.
      </p>
      <label class="check"><input v-model="draft.telegram.enabled" type="checkbox" /> Enabled</label>
      <div class="cols">
        <label>
          Bot token
          <input v-model="draft.telegram.botToken" type="password" />
        </label>
        <label>
          Allowed chat ids
          <input
            :value="draft.telegram.allowedChatIds.join(', ')"
            placeholder="123456789"
            @change="draft.telegram.allowedChatIds = list(($event.target as HTMLInputElement).value).map(Number).filter((n) => !isNaN(n))"
          />
        </label>
      </div>
      <label class="idle">
        Away after (minutes without input)
        <input v-model.number="draft.telegram.idleMinutes" type="number" min="1" />
      </label>
      <p class="muted small">
        While Sentinel is in front you get no notifications. In the background you get desktop notifications as long as you
        are using the computer; after this many minutes without keyboard or mouse input, or with the screen locked, they go
        to Telegram instead. Replies to runs you started from Telegram always go there.
      </p>
      <div v-if="draft.telegram.enabled && statuses.telegram" class="status" :class="{ bad: !statuses.telegram.ok }">
        <span v-if="statuses.telegram.needsAuth" class="badge bad">paused</span>
        <span v-else class="dot" />
        <span>{{ statuses.telegram.message }} · {{ timeAgo(statuses.telegram.at) }} ago</span>
      </div>
    </section>

    <template v-for="(input, ii) in draft.inputs" :key="input.id">
    <section v-if="page === `input:${input.id}`" class="card panel">
      <div class="row">
        <span class="src-tag">{{ sourceTag[input.source.kind] }}</span>
        <input v-model="input.label" class="grow label-input" placeholder="Name" />
        <label class="check"><input v-model="input.enabled" type="checkbox" /> Enabled</label>
      </div>
      <div v-if="statuses[input.id]" class="status" :class="{ bad: !statuses[input.id].ok }">
        <span v-if="statuses[input.id].needsAuth" class="badge bad">paused</span>
        <span v-else class="dot" />
        <span>{{ statuses[input.id].message }} · {{ timeAgo(statuses[input.id].at) }} ago</span>
      </div>
      <p v-if="statuses[input.id]?.needsAuth" class="muted small">Polling is paused until you save Settings or toggle this input.</p>

      <template v-if="input.source.kind === 'slack'">
        <p class="muted small">
          Create a Slack app for your workspace, add the user scopes <code>search:read</code>, <code>channels:history</code>,
          <code>groups:history</code>, <code>channels:read</code>, <code>groups:read</code> and <code>users:read</code>, install it and
          paste the user token (<code>xoxp-…</code>). Mentions are found with search, so they cover every channel you can see.
        </p>
        <div class="cols">
          <label>
            User token
            <input v-model="input.source.token" type="password" placeholder="xoxp-…" />
          </label>
          <label>
            Channels
            <input
              :value="input.source.channels.join(', ')"
              placeholder="#general, C0123ABCD"
              @change="input.source.channels = list(($event.target as HTMLInputElement).value)"
            />
          </label>
        </div>
        <label class="check"><input v-model="input.source.mentions" type="checkbox" /> Messages that mention me</label>
      </template>

      <template v-else-if="input.source.kind === 'discord'">
        <p class="muted small">
          Create an application in the Discord developer portal, add a bot, turn on the <strong>Message Content</strong> intent and
          invite it to your servers with "Read Messages/View Channels" and "Read Message History". Your user id comes from
          Developer Mode → right-click yourself → Copy User ID. Messages arrive live over the Gateway.
        </p>
        <div class="cols">
          <label>
            Bot token
            <input v-model="input.source.botToken" type="password" />
          </label>
          <label>
            Your user id
            <input v-model="input.source.userId" placeholder="123456789012345678" />
          </label>
        </div>
        <label>
          Channel ids to watch
          <input
            :value="input.source.channelIds.join(', ')"
            placeholder="channel ids, comma separated"
            @change="input.source.channelIds = list(($event.target as HTMLInputElement).value)"
          />
        </label>
        <label class="check"><input v-model="input.source.mentions" type="checkbox" /> Messages that mention me, and DMs to the bot</label>
      </template>

      <template v-else>
        <template v-if="isAppsignal(input)">
          <p class="muted small">
            Paste your personal API token from
            <a href="https://appsignal.com/users/edit" @click.prevent="openUrl('https://appsignal.com/users/edit')">AppSignal → Personal settings</a>,
            load your apps and pick one. Open errors land in the Inbox, and a sector can show them on its dashboard.
          </p>
          <div class="cols">
            <label>
              Personal API token
              <input v-model="input.source.token" type="password" @change="loadAppsignalApps(input)" />
            </label>
            <label>
              App
              <span class="row">
                <select
                  class="grow"
                  :value="feedParam(input, 'appId')"
                  :disabled="!appsignalChoices(input).length"
                  @change="pickAppsignalApp(input, ($event.target as HTMLSelectElement).value)"
                >
                  <option v-if="!appsignalChoices(input).length" :value="feedParam(input, 'appId')">
                    {{ feedParam(input, "appId") ? `App ${feedParam(input, "appId")}` : "Load your apps first" }}
                  </option>
                  <option v-else value="" disabled>Pick an app</option>
                  <option v-for="a in appsignalChoices(input)" :key="a.id" :value="a.id">
                    {{ a.orgName }} / {{ a.name }} ({{ a.environment }})
                  </option>
                </select>
                <button :disabled="!input.source.token.trim()" @click.prevent="loadAppsignalApps(input)">Load apps</button>
              </span>
            </label>
          </div>
          <p v-if="typeof appsignalApps[input.id] === 'string'" class="small" :class="appsignalApps[input.id] === 'Loading…' ? 'muted' : 'error'">
            {{ appsignalApps[input.id] }}
          </p>
          <p v-else-if="appsignalApps[input.id] && !appsignalChoices(input).length" class="small error">
            That token sees no apps.
          </p>
          <div>
            <button class="link-btn" @click.prevent="showAdvanced[input.id] = !showAdvanced[input.id]">
              {{ showAdvanced[input.id] ? "Hide" : "Show" }} request and field mapping
            </button>
          </div>
        </template>
        <div v-show="!isAppsignal(input) || showAdvanced[input.id]" class="feed-fields">
          <p class="muted small">
            Polls any JSON or GraphQL endpoint that lists items. Map fields by dotted path (<code>user.name</code>,
            <code>data.0.id</code>) or by template (<code>{count}× in {namespace}</code>). When the revision field changes, an item
            comes back as unread, even after you marked it done. That suits error incidents that recur. When the done field
            matches one of the done values (or has any value, if none are given), the item is marked done; reopened at the
            source, it comes back.
          </p>
          <div class="cols">
            <label>
              Token
              <input v-model="input.source.token" type="password" placeholder="Used wherever {token} appears below" />
            </label>
            <label v-for="(p, pi) in input.source.params" :key="pi" class="param">
              <span class="row">
                {{ paramLabel(p.name) }}
                <span class="spacer" />
                <code class="muted">{{ "{" + p.name + "}" }}</code>
                <button class="link-btn" title="Remove parameter" @click.prevent="input.source.params.splice(pi, 1)">✕</button>
              </span>
              <input v-model="p.value" :placeholder="paramPlaceholder(p.name)" />
            </label>
          </div>
          <div class="row">
            <input v-model="newParam[input.id]" class="param-name" placeholder="parameter name, e.g. projectId" @keydown.enter.prevent="addParam(input)" />
            <button :disabled="!newParam[input.id]?.trim()" @click="addParam(input)">Add parameter</button>
          </div>
          <div class="cols">
            <label class="wide">
              URL
              <input v-model="input.source.url" placeholder="https://example.com/api/items?state=open" />
            </label>
            <label>
              Method
              <select v-model="input.source.method">
                <option value="GET">GET</option>
                <option value="POST">POST (JSON body)</option>
              </select>
            </label>
            <label>
              Every (seconds)
              <input v-model.number="input.source.intervalSecs" type="number" min="30" />
            </label>
          </div>
          <label v-if="input.source.method === 'POST'">
            Request body (JSON)
            <textarea v-model="input.source.body" rows="6" spellcheck="false" />
          </label>
          <div class="field">
            <span class="field-label">Headers</span>
            <div v-for="(h, hi) in input.source.headers" :key="hi" class="row">
              <input v-model="h.name" class="header-name" placeholder="Authorization" />
              <input v-model="h.value" class="grow" type="password" placeholder="Bearer …" />
              <button class="danger" @click="input.source.headers.splice(hi, 1)">Remove</button>
            </div>
            <div><button @click="input.source.headers.push({ name: '', value: '' })">Add header</button></div>
          </div>
          <div class="cols mapping">
            <label>Items path<input v-model="input.source.itemsPath" placeholder="(response root)" /></label>
            <label>Id<input v-model="input.source.idField" /></label>
            <label>Title<input v-model="input.source.titleField" /></label>
            <label>Body<input v-model="input.source.bodyField" /></label>
            <label>Author<input v-model="input.source.authorField" /></label>
            <label>Created at<input v-model="input.source.createdField" /></label>
            <label>Link field<input v-model="input.source.urlField" /></label>
            <label>Link template<input v-model="input.source.urlTemplate" placeholder="https://…/{id}" /></label>
            <label>Revision<input v-model="input.source.revisionField" placeholder="e.g. count" /></label>
            <label>Done field<input v-model="input.source.doneField" placeholder="e.g. state" /></label>
            <label>Done values<input v-model="input.source.doneValues" placeholder="e.g. resolved, closed" /></label>
            <label
              class="wide"
              title="Fetched with the same token when a Claude run starts from an item; the whole response, e.g. replies, goes into the run's context"
            >Detail URL<input v-model="input.source.detailUrl" placeholder="https://…/items/{id}" /></label>
          </div>
        </div>
      </template>

      <div class="cols">
        <label>
          Sector for Claude runs
          <select v-model="input.targetId">
            <option :value="null">First sector</option>
            <option v-for="t in draft.targets" :key="t.id" :value="t.id">{{ t.label || t.scope }}</option>
          </select>
        </label>
      </div>
      <div class="row toggles">
        <label class="check"><input v-model="input.notify" type="checkbox" /> Desktop notification</label>
        <label class="check"><input v-model="input.forwardTelegram" type="checkbox" /> Forward to Telegram</label>
        <label
          v-if="input.source.kind === 'feed' && input.source.revisionField.trim()"
          class="check"
          title="When the revision field changes (e.g. an error occurring again), the item comes back as unread either way"
        >
          <input v-model="input.notifyAgain" type="checkbox" /> Also when an item comes back
        </label>
      </div>

      <div v-if="tests[input.id]" class="test">
        <template v-if="typeof tests[input.id] === 'string'">
          <span :class="tests[input.id] === 'Testing…' ? 'muted' : 'error'">{{ tests[input.id] }}</span>
        </template>
        <template v-else>
          <div class="ok-line">{{ testResult(input.id)!.message }}</div>
          <div v-for="it in testResult(input.id)!.items" :key="it.id" class="preview">
            <span class="muted">{{ it.channel || "" }} {{ it.author || "" }}</span>
            <strong v-if="it.title"> {{ it.title }}</strong>
            <span> {{ it.body.slice(0, 140) }}</span>
          </div>
        </template>
      </div>

      <div class="row">
        <button @click="testInput(input)">Test</button>
        <span class="muted small">Tests use the values above, saved or not.</span>
        <span class="spacer" />
        <button class="danger" @click="removeInput(ii)">Remove input</button>
      </div>
    </section>
    </template>

    <template v-for="t in draft.targets" :key="t.id">
    <template v-if="page === `sector:${t.id}`">
    <nav class="tabs" role="tablist">
      <button
        v-for="tab in sectorTabs"
        :key="tab.id"
        role="tab"
        :aria-selected="sectorTab === tab.id"
        :class="{ on: sectorTab === tab.id }"
        @click="sectorTab = tab.id"
      >
        {{ tab.label }}
      </button>
    </nav>
    <section v-if="sectorTab === 'basics'" class="card panel">
      <div class="cols">
        <label>
          Scope
          <input v-model="t.scope" placeholder="org or owner/repo" />
        </label>
        <label>
          Label
          <input v-model="t.label" :placeholder="t.scope || 'Display name'" />
        </label>
      </div>

      <div class="field">
        <span class="field-label">Header image</span>
        <div class="row toggles">
          <label class="check">
            <input type="radio" :checked="!t.headerImage && !ownPicking[t.id]" @change="setHeader(t, '')" />
            {{ draft.headerImage.trim() ? `Same as Theme (${fileName(draft.headerImage)})` : "Built-in space scene (default)" }}
          </label>
          <label v-if="draft.headerImage.trim() || t.headerImage === BUILTIN_HEADER" class="check">
            <input type="radio" :checked="t.headerImage === BUILTIN_HEADER" @change="setHeader(t, BUILTIN_HEADER)" />
            Built-in space scene
          </label>
          <label class="check">
            <input type="radio" :checked="ownHeader(t) || ownPicking[t.id]" @change="chooseOwnHeader(t)" />
            Own picture
          </label>
        </div>
        <div v-if="ownHeader(t) || ownPicking[t.id]" class="row">
          <input v-model="t.headerImage" class="grow" placeholder="~/Pictures/sector.jpg" />
          <button @click="pickHeaderImage(t)">Choose…</button>
        </div>
      </div>

      <template v-if="t.scope && !t.scope.includes('/')">
        <h3>Repositories</h3>
        <div class="row toggles">
          <label class="check">
            <input type="radio" :checked="!t.repos.length && !selecting[t.id]" @change="clearRepos(t)" /> Every repo in {{ t.scope }}
          </label>
          <label class="check">
            <input type="radio" :checked="t.repos.length > 0 || !!selecting[t.id]" @change="selectRepos(t)" /> Only selected repos
          </label>
        </div>
        <template v-if="t.repos.length || selecting[t.id]">
          <div v-if="meta(t)?.repos.length" class="chips">
            <label v-for="r in meta(t)!.repos" :key="r" class="chip" :class="{ on: t.repos.includes(r) }">
              <input type="checkbox" :checked="t.repos.includes(r)" @change="toggle(t.repos, r)" />
              {{ r.split("/")[1] }}
            </label>
          </div>
          <template v-else>
            <input
              :value="t.repos.join(', ')"
              placeholder="owner/repo, owner/other"
              @change="t.repos = list(($event.target as HTMLInputElement).value)"
            />
            <div><button @click="loadMeta(t)">Load repos from GitHub</button></div>
          </template>
          <p v-if="repoQualifierTooLong(t)" class="muted small">
            That selection is too long for one GitHub search, so Sentinel searches the whole org and filters the results. A very
            busy org can push some matches past the result limit.
          </p>
        </template>
      </template>

      <div class="row">
        <span class="spacer" />
        <button class="danger" @click="removeTarget(t)">Remove sector</button>
      </div>
    </section>
    <section v-if="sectorTab === 'dashboard'" class="card panel">
      <h2>Errors</h2>
      <div class="cols">
        <label>
          Errors from
          <select v-model="t.appsignalInputId">
            <option :value="null">None</option>
            <option v-for="i in appsignalInputs" :key="i.id" :value="i.id">{{ i.label }}</option>
          </select>
        </label>
        <label>
          Show
          <select v-model="t.appsignalScope" :disabled="!t.appsignalInputId">
            <option value="deploy">Errors of the current deploy</option>
            <option value="open">All open errors</option>
          </select>
        </label>
      </div>
      <p class="muted small">
        Shows this sector's AppSignal errors on its dashboard, using that input's token and app. "Current deploy" needs the app to
        report deploys to AppSignal; without any it shows the open errors. Pick "All open errors" for projects that don't release.
        Add an "AppSignal errors" input under Inputs first.
      </p>

      <h3>Inbox cards</h3>
      <div v-if="draft.inputs.some((i) => !isAppsignal(i))" class="chips">
        <label
          v-for="i in draft.inputs.filter((i) => !isAppsignal(i))"
          :key="i.id"
          class="chip"
          :class="{ on: t.inboxInputIds.includes(i.id) }"
        >
          <input type="checkbox" :checked="t.inboxInputIds.includes(i.id)" @change="toggle(t.inboxInputIds, i.id)" />
          {{ i.label || i.source.kind }}
        </label>
      </div>
      <p class="muted small">
        Each picked input gets a card on this sector's dashboard with its open items, e.g. Fleetyards feedback.
        <template v-if="!draft.inputs.some((i) => !isAppsignal(i))">Add an input under Inputs first.</template>
      </p>

      <h3>Open issue views</h3>
      <p class="muted small">
        Sections for the open issues that matter here, e.g. Epics in a project's "Backlog" status. When a target has views,
        they replace "Unassigned issues".
      </p>
      <div class="row">
        <button @click="t.views.push(newView())">Add view</button>
        <button :disabled="!t.scope" @click="loadMeta(t)">Load types &amp; projects from GitHub</button>
        <span v-if="typeof metas[t.id] === 'string'" class="muted small">{{ metas[t.id] }}</span>
      </div>
      <div v-for="(v, vi) in t.views" :key="v.id" class="view">
        <div class="cols">
          <label>
            Title
            <input v-model="v.title" placeholder="Epics in Backlog" />
          </label>
          <label>
            Assignee
            <select v-model="v.assignee">
              <option value="any">Anyone or nobody</option>
              <option value="none">Unassigned</option>
              <option value="me">Assigned to me</option>
            </select>
          </label>
        </div>

        <div class="field">
          <span class="field-label">Issue types</span>
          <div v-if="meta(t)?.issueTypes.length" class="chips">
            <label v-for="ty in meta(t)!.issueTypes" :key="ty" class="chip" :class="{ on: v.issueTypes.includes(ty) }">
              <input type="checkbox" :checked="v.issueTypes.includes(ty)" @change="toggle(v.issueTypes, ty)" />
              {{ ty }}
            </label>
          </div>
          <input
            v-else
            :value="v.issueTypes.join(', ')"
            placeholder="Epic, Bug (any type when empty)"
            @change="v.issueTypes = list(($event.target as HTMLInputElement).value)"
          />
        </div>

        <div class="cols">
          <label>
            Project
            <select v-if="meta(t)" :value="v.project ?? ''" @change="setProject(v, ($event.target as HTMLSelectElement).value)">
              <option value="">Any (no project filter)</option>
              <option v-for="p in meta(t)!.projects" :key="p.number" :value="p.number">#{{ p.number }} {{ p.title }}</option>
            </select>
            <input v-else v-model.number="v.project" type="number" min="1" placeholder="Project number" />
          </label>
          <label>
            Extra search qualifiers
            <input v-model="v.extra" placeholder="label:backend -label:blocked" />
          </label>
        </div>

        <div v-if="v.project" class="field">
          <span class="field-label">Project status (any when none picked)</span>
          <div v-if="projectStatuses(t, v).length" class="chips">
            <label v-for="st in projectStatuses(t, v)" :key="st" class="chip" :class="{ on: v.statuses.includes(st) }">
              <input type="checkbox" :checked="v.statuses.includes(st)" @change="toggle(v.statuses, st)" />
              {{ st }}
            </label>
          </div>
          <input
            v-else
            :value="v.statuses.join(', ')"
            placeholder="Backlog, In Progress"
            @change="v.statuses = list(($event.target as HTMLInputElement).value)"
          />
        </div>

        <div class="row">
          <span class="spacer" />
          <button :disabled="vi === 0" title="Move up" @click="t.views.splice(vi - 1, 0, ...t.views.splice(vi, 1))">↑</button>
          <button class="danger" @click="t.views.splice(vi, 1)">Remove view</button>
        </div>
      </div>

    </section>
    <section v-if="sectorTab === 'claude'" class="card panel">
      <h2>Claude account</h2>
      <div class="row">
        <label class="grow">
          Config directory
          <input v-model="t.claudeConfigDir" placeholder="~/.claude-work (empty = default ~/.claude)" />
        </label>
        <button class="align-end" @click="checkAccount(t)">Check login</button>
      </div>
      <div v-if="accounts[t.id]" class="account">
        <template v-if="typeof accounts[t.id] === 'string'">{{ accounts[t.id] }}</template>
        <template v-else-if="(accounts[t.id] as ClaudeAccount).loggedIn">
          <span class="badge ok">logged in</span>
          {{ (accounts[t.id] as ClaudeAccount).email }} · {{ (accounts[t.id] as ClaudeAccount).planTier || (accounts[t.id] as ClaudeAccount).subscriptionType || (accounts[t.id] as ClaudeAccount).authMethod }}
        </template>
        <template v-else><span class="badge bad">not logged in</span></template>
        <div v-if="loginCmds[t.id]" class="muted login">
          To log this directory in, run in a terminal: <code>{{ loginCmds[t.id] }}</code>
        </div>
      </div>

      <h3>Local checkouts</h3>
      <p class="muted small">
        Each run gets a fresh worktree in the repo's worktree folder, detected from where its existing worktrees live. Repos
        without a checkout here are cloned into Sentinel's own data folder on first use.
      </p>
      <div v-for="(co, repo) in t.repoPaths" :key="repo" class="checkout">
        <div class="row">
          <code class="repo-name">{{ repo }}</code>
          <input v-model="co.path" class="grow" placeholder="~/dev/repo" />
          <button @click="pickFolder(co, 'path', `Choose the checkout of ${repo}`)">Choose…</button>
          <button class="danger" @click="delete t.repoPaths[repo]">Remove</button>
        </div>
        <div class="cols">
          <label>
            Worktree folder
            <span class="row">
              <input v-model="co.worktreeDir" class="grow" placeholder="auto: where its worktrees live, else .worktrees/" />
              <button @click.prevent="pickFolder(co, 'worktreeDir', `Choose where worktrees of ${repo} go`)">Choose…</button>
            </span>
          </label>
          <label>
            Setup command
            <input v-model="co.setup" placeholder="e.g. bin/setup" />
          </label>
          <label>
            Teardown command
            <input v-model="co.teardown" placeholder="e.g. bin/teardown" />
          </label>
        </div>
      </div>
      <div class="row">
        <input v-model="repoDraft(t).repo" placeholder="owner/repo" class="repo-name" />
        <input v-model="repoDraft(t).path" placeholder="~/dev/repo" class="grow" @keydown.enter="addRepoPath(t)" />
        <button @click="pickFolder(repoDraft(t), 'path', 'Choose a local checkout')">Choose…</button>
        <button @click="addRepoPath(t)">Add</button>
      </div>

      <h3>Remote control</h3>
      <div class="cols">
        <label>
          Comment trigger
          <input v-model="t.trigger" placeholder="/claude" />
        </label>
        <label>
          Allowed GitHub users
          <input
            :value="t.allowedUsers.join(', ')"
            placeholder="empty = only you"
            @change="t.allowedUsers = list(($event.target as HTMLInputElement).value)"
          />
        </label>
      </div>
      <div class="row toggles">
        <label class="check"><input v-model="t.watchComments" type="checkbox" /> Run on trigger comments</label>
        <label class="check"><input v-model="t.notifyNewItems" type="checkbox" /> Notify on new review requests, mentions and assignments</label>
      </div>

      <h3>Run permissions</h3>
      <div class="cols">
        <label>
          Permission mode
          <select v-model="t.permissionMode">
            <option v-for="m in permissionModes" :key="m" :value="m">{{ m }}</option>
          </select>
        </label>
        <label>
          Model
          <input v-model="t.model" placeholder="default" />
        </label>
      </div>
      <label>
        Allowed tools
        <textarea
          :value="t.allowedTools.join('\n')"
          rows="3"
          placeholder="Bash(gh *)&#10;Bash(git *)&#10;Bash(npm test *)"
          @change="t.allowedTools = lines(($event.target as HTMLTextAreaElement).value)"
        />
      </label>
      <p class="muted small">
        Headless runs cannot ask for approval: a tool call that is not allowed fails. Allow what the target's runs need (tests, gh,
        git push) rather than reaching for bypassPermissions.
      </p>

    </section>
    </template>
    </template>
      </div>
      </Transition>
    </div>
  </div>
</template>

<style scoped>
.settings {
  display: flex;
  align-items: flex-start;
  min-height: 100%;
}

.side {
  position: sticky;
  top: 0;
  flex: none;
  width: 210px;
  max-height: 100vh;
  overflow-y: auto;
  display: flex;
  flex-direction: column;
  gap: 2px;
  padding: 14px 10px 30px;
  border-right: 1px solid var(--border);
}

.side-label {
  padding: 14px 8px 6px;
}

.side-label:first-child {
  padding-top: 6px;
}

.side-item {
  display: flex;
  align-items: center;
  gap: 8px;
  text-align: left;
  padding: 6px 10px;
  border: 1px solid transparent;
  background: transparent;
  color: var(--text);
  font-size: 14px;
  letter-spacing: 0.04em;
}

.side-item:hover:not(:disabled) {
  box-shadow: none;
  border-color: var(--border);
}

.side-item.on {
  border-color: var(--accent-dim);
  background: linear-gradient(90deg, rgb(var(--accent-rgb) / 14%), rgb(var(--accent-rgb) / 3%));
  color: var(--accent);
}

.side-item.off {
  color: var(--muted);
}

.side-text {
  flex: 1;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}

.side-dot {
  flex: none;
  width: 6px;
  height: 6px;
  border-radius: 50%;
  background: var(--ok);
}

.side-dot.bad {
  background: var(--bad);
}

.side-add {
  margin-top: 4px;
  width: auto;
  font-size: 12.5px;
  padding: 4px 10px;
  color: var(--muted);
  background: transparent;
  border: 1px dashed var(--border);
  text-align: left;
}

.page {
  flex: 1;
  min-width: 0;
  padding: 0 24px 60px;
  display: flex;
  flex-direction: column;
  gap: 16px;
  max-width: 920px;
}

.idle {
  max-width: 280px;
}

.page-body {
  display: flex;
  flex-direction: column;
  gap: 16px;
}

.top {
  position: sticky;
  top: 0;
  z-index: 2;
  margin: 0 -24px;
  padding: 18px 24px 12px;
  background: var(--bg-raised);
  backdrop-filter: blur(10px);
  border-bottom: 1px solid var(--border);
}

.tabs {
  display: flex;
  gap: 4px;
  border-bottom: 1px solid var(--border);
}

.tabs button {
  border: none;
  border-bottom: 2px solid transparent;
  border-radius: 0;
  background: transparent;
  color: var(--muted);
  padding: 6px 14px;
  margin-bottom: -1px;
  font-size: 13px;
  letter-spacing: 0.06em;
}

.tabs button:hover:not(:disabled) {
  box-shadow: none;
  color: var(--text);
}

.tabs button.on {
  color: var(--accent);
  border-bottom-color: var(--accent);
}

h1 {
  margin: 0;
  font-size: 26px;
  color: var(--heading);
  text-shadow: var(--title-glow);
}

h2 {
  margin: 0;
  font-size: 15px;
  color: var(--accent);
}

h3 {
  margin: 10px 0 0;
  padding-top: 12px;
  border-top: 1px solid rgb(var(--accent-rgb) / 8%);
  font-family: var(--font-mono);
  font-size: 11px;
  font-weight: 600;
  color: var(--accent-dim);
  letter-spacing: 0.16em;
}

h3::before {
  content: "// ";
}

p {
  margin: 0;
}

.small {
  font-size: 12px;
}

.card {
  padding: 16px 18px;
  display: flex;
  flex-direction: column;
  gap: 10px;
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
}

label.check {
  flex-direction: row;
  align-items: center;
  gap: 6px;
  color: var(--text);
  font-size: 14px;
  text-transform: none;
  letter-spacing: 0.02em;
}

.cols {
  display: grid;
  grid-template-columns: repeat(auto-fit, minmax(200px, 1fr));
  gap: 10px;
}

.grow {
  flex: 1;
  min-width: 0;
}

.align-end {
  align-self: flex-end;
}

.toggles {
  gap: 20px;
  flex-wrap: wrap;
}

.account {
  font-size: 13px;
}

.login {
  margin-top: 6px;
}

.login code {
  user-select: all;
}

.calendar-row .calendar-name {
  flex: none;
  width: 180px;
}

.themes {
  display: grid;
  grid-template-columns: repeat(auto-fill, minmax(190px, 1fr));
  gap: 10px;
}

.theme {
  display: flex;
  flex-direction: column;
  align-items: flex-start;
  gap: 6px;
  padding: 10px;
  text-align: left;
  color: var(--text);
  border-color: var(--border);
  background: var(--inset-bg);
}

.theme.on {
  border-color: var(--accent);
  box-shadow: 0 0 0 1px var(--accent);
}

.swatch {
  display: flex;
  width: 100%;
  height: 26px;
  border-radius: 3px;
  overflow: hidden;
  border: 1px solid var(--border);
}

.swatch span {
  flex: 1;
}

.theme-name {
  font-weight: 700;
  text-transform: none;
  letter-spacing: 0;
  font-size: 14px;
}

.theme-desc {
  font-size: 12px;
  text-transform: none;
  letter-spacing: 0;
  font-weight: 500;
  color: var(--muted);
}

.param > .row {
  gap: 6px;
}

.param code {
  font-size: 11px;
  text-transform: none;
  letter-spacing: 0;
}

.link-btn {
  border: none;
  background: none;
  padding: 0 2px;
  font-size: 11px;
  color: var(--muted);
}

.param-name {
  max-width: 280px;
}

.src-tag {
  font-family: var(--font-mono);
  font-size: 10px;
  font-weight: 600;
  letter-spacing: 0.08em;
  color: var(--accent);
  border: 1px solid var(--accent-dim);
  padding: 2px 6px;
}

.label-input {
  font-family: var(--font-ui);
  font-size: 15px;
  font-weight: 600;
}

.status {
  display: flex;
  align-items: center;
  gap: 7px;
  font-family: var(--font-mono);
  font-size: 11px;
  color: var(--ok);
}

.status.bad {
  color: var(--bad);
}

.status.muted {
  color: var(--muted);
}

.github {
  display: flex;
  flex-direction: column;
  align-items: flex-start;
  gap: 5px;
}

.github code {
  font-size: inherit;
}

.check-btn {
  font-size: 10.5px;
  padding: 1px 8px;
}

.status .dot {
  width: 6px;
  height: 6px;
  border-radius: 50%;
  background: currentcolor;
  box-shadow: var(--dot-glow);
  flex: none;
}

.wide {
  grid-column: span 2;
}

.header-name {
  width: 180px;
  flex: none;
}

.mapping {
  grid-template-columns: repeat(4, 1fr);
}

.test {
  border: 1px dashed var(--border-strong);
  padding: 10px 12px;
  font-size: 13px;
  display: flex;
  flex-direction: column;
  gap: 4px;
}

.ok-line {
  color: var(--ok);
  font-family: var(--font-mono);
  font-size: 12px;
}

.preview {
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}

.view {
  border: 1px dashed var(--border-strong);
  padding: 12px 14px;
  display: flex;
  flex-direction: column;
  gap: 10px;
  background: var(--inset-bg);
}

.field {
  display: flex;
  flex-direction: column;
  gap: 4px;
}

.feed-fields {
  display: contents;
}

.field-label {
  font-size: 12px;
  font-weight: 600;
  text-transform: uppercase;
  letter-spacing: 0.1em;
  color: var(--muted);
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
  color: var(--text);
  border: 1px solid var(--border);
  padding: 2px 10px 2px 6px;
  cursor: pointer;
}

.chip.on {
  border-color: var(--accent);
  background: color-mix(in srgb, var(--accent) 12%, transparent);
}

.checkout {
  display: flex;
  flex-direction: column;
  gap: 8px;
  padding: 10px 12px;
  border: 1px dashed var(--border-strong);
  background: var(--inset-bg);
}

.repo-name {
  width: 220px;
  flex: none;
}

.repo code {
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}
</style>
