import { computed, reactive, ref, watch } from "vue";
import { api, on, type Config, type EpicTree, type Item, type Target, type Topic, type Todo, type Topics } from "./api";

/** The epic you are working on, and the parked ones. */
export const topics = ref<Topics>({ current: null, parked: [] });

const COLLAPSED = "epic-collapsed";
export const focusCollapsed = ref(localStorage.getItem(COLLAPSED) === "1");
watch(focusCollapsed, (c) => localStorage.setItem(COLLAPSED, c ? "1" : "0"));

const todos = ref<Todo[]>([]);

async function loadTodos() {
  todos.value = await api.listTodos(true);
}

let started = false;

export function trackTopics() {
  if (started) return;
  started = true;
  void api.getTopics().then((t) => (topics.value = t));
  void loadTodos();
  void on("todos-changed", loadTodos);
  void on<Topics>("topics-changed", (t) => (topics.value = t));
}

/** The current topic first, then the parked ones. */
export const allTopics = computed(() => [topics.value.current, ...topics.value.parked].filter((t) => t !== null));

interface TopicChoice {
  url: string;
  title: string;
  targetId: string | null;
  epic: boolean;
}

const openEpics = ref<TopicChoice[]>([]);
let epicsAt = 0;

const EPICS_MAX_AGE = 10 * 60_000;

/** Reads the sectors' open epics for `topicChoices`. */
export async function loadChoices() {
  if (Date.now() - epicsAt < EPICS_MAX_AGE) return;
  epicsAt = Date.now();
  try {
    openEpics.value = (await api.listEpics()).flatMap(([targetId, items]) =>
      items.map((e) => ({ url: e.url, title: e.title, targetId, epic: true })),
    );
  } catch {
    epicsAt = 0;
  }
}

/** What a todo can belong to: your topics, then the other open epics. */
export const topicChoices = computed<TopicChoice[]>(() => {
  const mine = allTopics.value.map((t) => ({ url: t.url, title: t.title, targetId: t.targetId, epic: false }));
  return [...mine, ...openEpics.value.filter((e) => !mine.some((t) => t.url === e.url))];
});

async function save(next: Topics) {
  await api.setTopics(next);
  topics.value = next;
}

const others = (url: string) => topics.value.parked.filter((t) => t.url !== url);

/** Makes it the current topic; the one before is parked. */
export async function workOn(topic: Topic) {
  const { current, parked } = topics.value;
  if (current?.url === topic.url) return;
  const note = parked.find((t) => t.url === topic.url)?.note ?? topic.note;
  await save({ current: { ...topic, note }, parked: [...(current ? [current] : []), ...others(topic.url)] });
}

export async function park() {
  const { current, parked } = topics.value;
  if (current) await save({ current: null, parked: [current, ...parked] });
}

/** Takes it off the list; the epic on GitHub and its todos stay as they are. */
export async function drop(url: string) {
  const { current } = topics.value;
  await save({ current: current?.url === url ? null : current, parked: others(url) });
}

export async function setNote(url: string, note: string) {
  const apply = (t: Topic) => (t.url === url ? { ...t, note } : t);
  const { current, parked } = topics.value;
  await save({ current: current && apply(current), parked: parked.map(apply) });
}

export function targetOfRepo(config: Config, repo: string): Target | undefined {
  const same = (a: string, b: string) => a.toLowerCase() === b.toLowerCase();
  const covers = (t: Target) =>
    same(t.scope, repo) || (same(t.scope, repo.split("/")[0]) && (!t.repos?.length || t.repos.some((r) => same(r, repo))));
  return config.targets.find(covers);
}

interface EpicState {
  tree: EpicTree | null;
  error: string | null;
  loading: boolean;
  at: number;
}

const epics = reactive(new Map<string, EpicState>());

// Reading a whole epic costs far more of the GitHub rate limit than a poll does.
const EPIC_MAX_AGE = 3 * 60_000;

export const epicState = (url: string) => epics.get(url) ?? null;

export interface Tally {
  label: string;
  done: number;
  total: number;
}

/** Finished against all, per kind of work in the epic; kinds it doesn't have are left out. */
export function epicTally(url: string): Tally[] {
  const tree = epics.get(url)?.tree;
  if (!tree) return [];
  const tally = (label: string, states: boolean[]) => ({ label, done: states.filter(Boolean).length, total: states.length });
  return [
    tally("Issues", tree.children.map((c) => c.closed)),
    tally("Tasks", tree.tasks.map((t) => t.done)),
    tally("Todos", todos.value.filter((t) => t.epic === url).map((t) => t.done)),
  ].filter((t) => t.total);
}

/** GitHub's own count of the epic's sub-issues; without any, everything else in it. */
export function epicProgress(url: string) {
  const github = epics.get(url)?.tree?.epic.subIssues;
  if (github?.total) return { done: github.completed, total: github.total };
  const tallies = epicTally(url);
  const sum = (key: "done" | "total") => tallies.reduce((n, t) => n + t[key], 0);
  return { done: sum("done"), total: sum("total") };
}

/** The issues and pull requests left in an epic that you could pick up, best first. */
export function epicNext(url: string, me: string): Item[] {
  const tree = epics.get(url)?.tree;
  if (!tree) return [];
  const { children, tasks } = tree;
  // An issue with open work below it is not itself the next thing to do.
  const leaf = (n: number) => {
    for (let k = n + 1; k < children.length && children[k].depth > children[n].depth; k++) if (!children[k].closed) return false;
    return true;
  };
  const open = children.filter((c, n) => !c.closed && leaf(n));
  const free = (i: Item) => i.assignees.length === 0 || i.assignees.includes(me);
  const rank = (i: Item & { prs?: Item[] }) => (i.prs?.length ? 2 : 0) + (i.assignees.includes(me) ? 0 : 1);
  return [...open, ...tasks.flatMap((t) => (!t.done && t.item ? [t.item] : []))].filter(free).sort((a, b) => rank(a) - rank(b));
}

export async function loadEpic(t: { url: string; repo: string; number: number }, force = false) {
  if (!epics.has(t.url)) epics.set(t.url, { tree: null, error: null, loading: false, at: 0 });
  const state = epics.get(t.url)!;
  if (state.loading || (!force && Date.now() - state.at < EPIC_MAX_AGE)) return;
  state.loading = true;
  try {
    state.tree = await api.getEpic(t.repo, t.number);
    state.error = null;
  } catch (e) {
    state.error = String(e);
  } finally {
    state.at = Date.now();
    state.loading = false;
  }
}

export function topicOf(item: { url: string; repo: string; number: number; title: string }, targetId: string | null): Topic {
  return { url: item.url, repo: item.repo, number: item.number, title: item.title, targetId, note: "" };
}
