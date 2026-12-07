import { ref } from "vue";
import { api, on, type Item } from "./api";

/** URLs of the PRs that notify once their checks finish green. */
export const watchedGreen = ref(new Set<string>());

let started = false;

export function trackWatchedGreen() {
  if (started) return;
  started = true;
  void api.watchedGreen().then((urls) => (watchedGreen.value = new Set(urls)));
  void on<string[]>("watch-green-changed", (urls) => (watchedGreen.value = new Set(urls)));
}

/** Offered while checks are still running or failing, and to undo a watch. */
export function canWatchGreen(i: Item) {
  return i.kind === "pr" && (watchedGreen.value.has(i.url) || (i.checks !== null && i.checks !== "SUCCESS"));
}

export async function toggleWatchGreen(i: Item) {
  const on = !watchedGreen.value.has(i.url);
  await api.setWatchGreen(i, on);
}
