import { ref, watch, type Ref } from "vue";

const store = new Map<string, unknown>();

/**
 * A ref that starts from the last value stored under its key and stores every
 * new value, so a page remounted on a tab switch shows its last result while
 * it reloads. Lives in memory only; a restart starts empty.
 */
export function cached<T>(key: () => string | null, empty: T): Ref<T> {
  const k = key();
  const value = ref((k && store.has(k) ? store.get(k) : empty) as T) as Ref<T>;
  watch(value, (v) => {
    const current = key();
    if (current) store.set(current, v);
  });
  watch(key, (next) => {
    value.value = (next && store.has(next) ? store.get(next) : empty) as T;
  });
  return value;
}
