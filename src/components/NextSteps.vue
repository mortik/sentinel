<script lang="ts">
export interface Step {
  key: string;
  label: string;
  cls: "bad" | "warn" | "ok" | "info";
  /** e.g. `#123`, or empty. */
  ref: string;
  title: string;
  why: string;
  estimate?: { minutes: number; lines: number };
  open: () => void;
  action?: { label: string; title: string; busy?: boolean; run: () => void };
}
</script>

<script setup lang="ts">
import { computed, ref } from "vue";
import NewIssue from "./NewIssue.vue";

const props = defineProps<{ steps: Step[]; repo: string; repos: string[] }>();

const VISIBLE = 3;
const showAll = ref(false);
const creating = ref(false);
const shown = computed(() => (showAll.value ? props.steps : props.steps.slice(0, VISIBLE)));
const later = computed(() => props.steps.slice(VISIBLE));
</script>

<template>
  <section id="card-next" class="panel next">
    <header class="row card-head">
      <h2>Next steps</h2>
      <span class="count" :class="{ zero: !steps.length }">{{ steps.length }}</span>
      <span class="spacer" />
      <span class="muted">by urgency</span>
      <button @click="creating = !creating">New issue</button>
    </header>
    <NewIssue v-if="creating" class="create" :repo="repo" :repos="repos" @close="creating = false" />
    <p v-if="!steps.length" class="none muted">Nothing needs you right now</p>
    <ol>
      <li v-for="(s, n) in shown" :key="s.key" :class="{ first: n === 0 }">
        <span class="rank mono" aria-hidden="true">{{ n + 1 }}</span>
        <div class="main" role="link" tabindex="0" @click="s.open()" @keydown.enter="s.open()">
          <span class="badge" :class="s.cls">{{ n === 0 ? `First · ${s.label}` : s.label }}</span>
          <div class="title"><span v-if="s.ref" class="muted">{{ s.ref }}</span> {{ s.title }}</div>
          <div class="muted">{{ s.why }}</div>
        </div>
        <span v-if="s.estimate" class="estimate mono" :title="`Estimated from ${s.estimate.lines} changed lines`">~{{ s.estimate.minutes }} min</span>
        <button v-if="s.action" :class="{ primary: n === 0 }" :title="s.action.title" :disabled="s.action.busy" @click="s.action.run()">
          {{ s.action.busy ? "Starting…" : s.action.label }}
        </button>
      </li>
    </ol>
    <footer v-if="later.length" class="row">
      <template v-if="!showAll">
        <span>Then</span>
        <span class="muted later">{{ later.slice(0, 3).map((s) => `${s.label} ${s.ref || s.title}`).join(" · ") }}</span>
      </template>
      <span class="spacer" />
      <button @click="showAll = !showAll">{{ showAll ? "Show fewer" : `Show all ${steps.length}` }}</button>
    </footer>
  </section>
</template>

<style scoped>
.card-head {
  padding: 8px 14px;
  border-bottom: var(--head-rule-w) solid color-mix(in srgb, var(--accent) var(--head-rule-mix), var(--border));
  background: linear-gradient(90deg, color-mix(in srgb, var(--accent) var(--head-tint), transparent), transparent 75%);
}

h2 {
  margin: 0;
  font-size: 14px;
  color: var(--accent);
}

.mono,
.count {
  font-family: var(--font-mono);
  font-size: 13px;
}

.count {
  font-weight: 600;
  color: var(--accent);
}

.count.zero {
  color: var(--muted);
}

.create {
  margin: 12px 14px;
}

.none {
  margin: 0;
  padding: 14px;
}

ol {
  list-style: none;
  margin: 0;
  padding: 0;
}

li {
  display: flex;
  align-items: center;
  gap: 14px;
  padding: 11px 16px;
  border-bottom: 1px solid rgb(var(--accent-rgb) / 7%);
}

li:hover {
  background: var(--bg-hover);
}

li.first {
  padding-block: 18px;
  background: rgb(var(--accent-rgb) / 9%);
}

.rank {
  flex: none;
  display: grid;
  place-items: center;
  width: 28px;
  height: 28px;
  border-radius: 50%;
  border: 1px solid var(--border-strong);
  font-weight: 600;
}

.first .rank {
  width: 36px;
  height: 36px;
  font-size: 15px;
  color: var(--on-accent);
  background: var(--accent);
  border-color: var(--accent);
}

.main {
  flex: 1;
  min-width: 0;
  cursor: pointer;
}

.title {
  margin: 3px 0 1px;
  font-size: 16px;
  font-weight: 600;
  line-height: 1.3;
  overflow-wrap: anywhere;
}

.first .title {
  font-size: 20px;
  color: var(--heading);
}

.estimate {
  flex: none;
  padding: 2px 8px;
  border-radius: 4px;
  color: var(--text-soft);
  background: var(--inset-bg);
}

li button {
  flex: none;
}

footer {
  padding: 8px 14px 8px 16px;
}

.later {
  min-width: 0;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}

footer button {
  flex: none;
}
</style>
