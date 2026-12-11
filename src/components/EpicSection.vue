<script setup lang="ts">
import { computed, ref, watch } from "vue";
import { openUrl } from "@tauri-apps/plugin-opener";
import type { Config, Run } from "../api";
import { epicState, loadEpic, topics } from "../topics";
import EpicBody from "./EpicBody.vue";
import TopicBar from "./TopicBar.vue";

defineProps<{ config: Config; runs: Run[] }>();
const emit = defineEmits<{ "run-started": [run: Run]; "open-run": [id: string] }>();

const current = computed(() => topics.value.current);
const loading = computed(() => !!current.value && !!epicState(current.value.url)?.loading);

const COLLAPSED = "epic-collapsed";
const collapsed = ref(localStorage.getItem(COLLAPSED) === "1");
watch(collapsed, (c) => localStorage.setItem(COLLAPSED, c ? "1" : "0"));
</script>

<template>
  <section class="epic panel" aria-label="Working on">
    <TopicBar :config="config" embedded @open-epic="collapsed = false">
      <template v-if="current">
        <button @click="openUrl(current.url)">Open in GitHub</button>
        <button :disabled="loading" @click="loadEpic(current, true)">{{ loading ? "Loading…" : "Refresh" }}</button>
        <button :aria-expanded="!collapsed" @click="collapsed = !collapsed">{{ collapsed ? "Show" : "Hide" }}</button>
      </template>
    </TopicBar>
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
/* Above the cards, so the picker opens over them. */
.epic {
  z-index: 5;
}
</style>
