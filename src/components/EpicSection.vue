<script setup lang="ts">
import { computed, ref, watch } from "vue";
import type { Config, Run } from "../api";
import { epicProgress, epicState, loadEpic, topics } from "../topics";
import EpicBody from "./EpicBody.vue";
import TopicBar from "./TopicBar.vue";

defineProps<{ config: Config; runs: Run[] }>();
const emit = defineEmits<{ "run-started": [run: Run]; "open-run": [id: string] }>();

const current = computed(() => topics.value.current);
const loading = computed(() => !!current.value && !!epicState(current.value.url)?.loading);

const progress = computed(() => (current.value ? epicProgress(current.value.url) : { done: 0, total: 0 }));
const onGithub = computed(() => !!current.value && !!epicState(current.value.url)?.tree?.epic.subIssues?.total);
// Past this many the segments get too thin to count.
const MAX_SEGMENTS = 30;

const COLLAPSED = "epic-collapsed";
const collapsed = ref(localStorage.getItem(COLLAPSED) === "1");
watch(collapsed, (c) => localStorage.setItem(COLLAPSED, c ? "1" : "0"));
</script>

<template>
  <section class="epic panel" aria-label="Working on">
    <TopicBar :config="config" embedded @open-epic="collapsed = false">
      <template v-if="current">
        <button :disabled="loading" @click="loadEpic(current, true)">{{ loading ? "Loading…" : "Refresh" }}</button>
        <button :aria-expanded="!collapsed" @click="collapsed = !collapsed">{{ collapsed ? "Show more" : "Show less" }}</button>
      </template>
    </TopicBar>
    <div v-if="current && progress.total" class="progress">
      <div class="segments" aria-hidden="true">
        <template v-if="progress.total <= MAX_SEGMENTS">
          <span v-for="n in progress.total" :key="n" :class="{ done: n <= progress.done, next: n === progress.done + 1 }" />
        </template>
        <span v-else class="whole" :style="{ '--done': `${(progress.done / progress.total) * 100}%` }" />
      </div>
      <strong>{{ progress.done }}/{{ progress.total }}</strong> <span class="muted">{{ onGithub ? "done on GitHub" : "done" }}</span>
    </div>
    <EpicBody
      v-if="current && !collapsed"
      :key="current.url"
      :topic="current"
      :config="config"
      :runs="runs"
      @run-started="(run) => emit('run-started', run)"
      @open-run="(id) => emit('open-run', id)"
    />
  </section>
</template>

<style scoped>
.epic {
  border-color: var(--border-strong);
}

.progress {
  padding: 12px 14px 0;
}

.segments {
  display: flex;
  gap: 3px;
  margin-bottom: 6px;
}

.segments > span {
  flex: 1;
  height: 8px;
  border-radius: 2px;
  background: color-mix(in srgb, var(--accent) 15%, transparent);
}

.segments > .done {
  background: var(--accent);
}

.segments > .next {
  box-shadow: inset 0 0 0 1.5px var(--accent);
}

.segments > .whole {
  background: linear-gradient(90deg, var(--accent) var(--done), color-mix(in srgb, var(--accent) 15%, transparent) var(--done));
}
</style>
