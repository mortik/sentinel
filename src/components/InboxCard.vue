<script setup lang="ts">
import { onMounted, onUnmounted, ref } from "vue";
import type { UnlistenFn } from "@tauri-apps/api/event";
import { openUrl } from "@tauri-apps/plugin-opener";
import { api, on, sourceTag, timeAgo, type InboxItem, type Input } from "../api";

const props = defineProps<{ input: Input; icon?: string }>();
const emit = defineEmits<{ count: [n: number]; ask: [item: InboxItem] }>();

const items = ref<InboxItem[]>([]);
const error = ref<string | null>(null);
let unlisten: UnlistenFn | undefined;

async function load() {
  try {
    items.value = (await api.listInbox(false)).filter((i) => i.inputId === props.input.id);
    error.value = null;
  } catch (e) {
    error.value = String(e);
  }
  emit("count", items.value.length);
}

async function open(item: InboxItem) {
  if (item.url) await openUrl(item.url);
  if (!item.read) await api.setInboxState([item.id], { read: true });
}

function headline(item: InboxItem) {
  return (item.title && item.title !== "Mention" ? item.title : item.body).split("\n")[0];
}

function detail(item: InboxItem) {
  return item.title && item.title !== "Mention" ? item.body : null;
}

onMounted(async () => {
  await load();
  unlisten = await on("inbox-changed", load);
});
onUnmounted(() => unlisten?.());
</script>

<template>
  <section class="card panel">
    <header class="row card-head">
      <h2><span v-if="icon" class="ico" aria-hidden="true">{{ icon }}</span>{{ input.label }}</h2>
      <span class="count" :class="{ zero: !items.length }">[{{ String(items.length).padStart(2, "0") }}]</span>
      <span class="spacer" />
      <span class="muted small hint">open items from this input</span>
    </header>
    <p v-if="error" class="error view-error">{{ error }}</p>
    <p v-else-if="!items.length" class="none hud-label">// All clear</p>
    <ul v-else>
      <li v-for="i in items" :key="i.id" class="item">
        <div class="item-main" role="link" tabindex="0" @click="open(i)" @keydown.enter="open(i)">
          <div class="title">
            <span class="kind">{{ sourceTag[i.kind] }}</span>
            {{ headline(i) }}
          </div>
          <div v-if="detail(i)" class="muted detail" :title="i.body">{{ detail(i) }}</div>
          <div class="meta muted">
            <template v-if="i.author">{{ i.author }} · </template>
            <span class="mono">T-{{ timeAgo(i.createdAt) }}</span>
            <span v-if="i.sourceState" class="badge" :class="i.sourceDone ? 'ok' : 'info'">{{
              i.sourceState.toLowerCase().replace(/_/g, " ")
            }}</span>
            <span v-if="!i.read" class="badge warn">new</span>
          </div>
        </div>
        <button class="done-btn" title="Start a Claude run on this item, with its whole discussion" @click="emit('ask', i)">
          Claude
        </button>
        <button class="done-btn" title="Mark done" @click="api.setInboxState([i.id], { done: true, read: true })">Done</button>
      </li>
    </ul>
  </section>
</template>

<style scoped>
.card-head {
  padding: 10px 14px;
  border-bottom: var(--head-rule-w) solid color-mix(in srgb, var(--tone, var(--accent)) var(--head-rule-mix), var(--border));
  background: linear-gradient(90deg, color-mix(in srgb, var(--tone, var(--accent)) var(--head-tint), transparent), transparent 75%);
}

h2 {
  margin: 0;
  font-size: 14px;
  color: var(--tone, var(--accent));
}

.count {
  font-family: var(--font-mono);
  font-size: 13px;
  font-weight: 600;
  color: var(--tone, var(--accent));
  text-shadow: var(--glow);
}

.count.zero {
  color: var(--muted);
  text-shadow: none;
}

.hint {
  font-family: var(--font-mono);
  font-size: 10.5px;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
  max-width: 55%;
}

.small {
  font-size: 12px;
}

.mono {
  font-family: var(--font-mono);
  font-size: 11.5px;
}

.none {
  margin: 0;
  padding: 14px;
}

.view-error {
  margin: 10px 14px;
}

ul {
  list-style: none;
  margin: 0;
  padding: 0;
  max-height: var(--list-h, 400px);
  overflow-y: auto;
}

.item {
  display: flex;
  align-items: center;
  gap: 8px;
  padding: 9px 14px;
  border-bottom: 1px solid rgb(var(--accent-rgb) / 7%);
  transition: background 0.12s;
}

.item:last-child {
  border-bottom: none;
}

.item:hover {
  background: var(--bg-hover);
}

.item-main {
  flex: 1;
  min-width: 0;
  cursor: pointer;
}

.title {
  font-weight: 600;
  font-size: 15px;
  line-height: 1.3;
  overflow-wrap: anywhere;
}

.item:hover .title {
  color: var(--heading);
}

.kind {
  font-family: var(--font-mono);
  font-size: 9.5px;
  font-weight: 600;
  letter-spacing: 0.08em;
  padding: 1px 5px;
  margin-right: 6px;
  vertical-align: 2px;
  border: 1px solid currentcolor;
  color: var(--accent);
}

.detail {
  display: -webkit-box;
  -webkit-box-orient: vertical;
  -webkit-line-clamp: 2;
  overflow: hidden;
  overflow-wrap: anywhere;
  font-size: 13px;
  line-height: 1.35;
  margin-top: 2px;
}

.meta {
  font-size: 13px;
  display: flex;
  flex-wrap: wrap;
  gap: 4px 6px;
  align-items: center;
  margin-top: 3px;
}

.done-btn {
  font-size: 11px;
  padding: 3px 10px;
  opacity: 0;
}

.item:hover .done-btn,
.done-btn:focus-visible {
  opacity: 1;
}
</style>
