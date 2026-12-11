<script setup lang="ts">
import { onMounted, ref } from "vue";
import { openUrl } from "@tauri-apps/plugin-opener";
import { api } from "../api";

const props = defineProps<{ repo: string; repos: string[]; epic?: string }>();
const emit = defineEmits<{ close: []; created: [] }>();

const title = ref("");
const repo = ref(props.repo);
const busy = ref(false);
const error = ref<string | null>(null);
const field = ref<HTMLInputElement>();
onMounted(() => field.value?.focus({ preventScroll: true }));

async function create() {
  if (busy.value || !title.value.trim() || !repo.value.includes("/")) return;
  busy.value = true;
  error.value = null;
  try {
    const url = await api.createIssue(repo.value.trim(), title.value.trim(), props.epic ?? null);
    emit("created");
    emit("close");
    await openUrl(url);
  } catch (e) {
    error.value = String(e);
  } finally {
    busy.value = false;
  }
}
</script>

<template>
  <form class="new-issue" @submit.prevent="create" @keydown.esc="emit('close')">
    <input ref="field" v-model="title" :placeholder="epic ? 'Title of the sub-issue' : 'Title of the issue'" aria-label="Title" />
    <div class="row">
      <input v-model="repo" list="new-issue-repos" placeholder="owner/repo" aria-label="Repository" />
      <datalist id="new-issue-repos">
        <option v-for="r in repos" :key="r" :value="r" />
      </datalist>
      <button type="button" @click="emit('close')">Cancel</button>
      <button type="submit" class="primary" :disabled="busy || !title.trim() || !repo.includes('/')">{{ busy ? "Creating…" : "Create" }}</button>
    </div>
    <div v-if="error" class="error">{{ error }}</div>
  </form>
</template>

<style scoped>
.new-issue {
  display: flex;
  flex-direction: column;
  gap: 8px;
}

.row input {
  flex: 1;
  min-width: 0;
}

button {
  flex: none;
}
</style>
