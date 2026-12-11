import { ref } from "vue";
import { api, terminalName, type Config, type Run, type Target, type TerminalSession } from "./api";

export const PROMPT = {
  review: "Review this pull request. Point out bugs and risky changes, with file:line references.",
  fixCi: "Fix the failing CI checks on this PR and push the fix to its branch.",
  address: "Address the unresolved review comments on this PR and push the changes.",
};

type ItemRef = { repo: string; number: number };

const sameRepo = (a: string, b: string) => a.toLowerCase() === b.toLowerCase();

/** A sector's Claude runs and terminal sessions, looked up by item. */
export function useClaudeItems(props: { target: Target; config: Config; runs: Run[] }) {
  const terminalSessions = ref<TerminalSession[]>([]);

  async function loadSessions() {
    terminalSessions.value = await api.terminalSessions(props.target.id).catch(() => []);
  }

  function sessionFor(repo: string, number: number | null) {
    return terminalSessions.value.find((s) => sameRepo(s.repo, repo) && s.number === number) ?? null;
  }

  // Runs on the item that can still be picked up: running, or with their worktree in place. Newest first.
  function openRunsFor(repo: string, number: number | null) {
    return props.runs.filter(
      (r) =>
        r.targetId === props.target.id &&
        sameRepo(r.repo, repo) &&
        r.number === number &&
        (r.worktree || r.status === "running" || r.status === "queued"),
    );
  }

  // What the Claude button picks up instead of a new prompt: a running run,
  // then a terminal session, then a finished run whose worktree is still there.
  function resumable(i: ItemRef): { kind: "run"; id: string } | { kind: "terminal" } | null {
    const runs = openRunsFor(i.repo, i.number);
    const active = runs.find((r) => r.status === "running" || r.status === "queued");
    if (active) return { kind: "run", id: active.id };
    if (sessionFor(i.repo, i.number)) return { kind: "terminal" };
    return runs[0] ? { kind: "run", id: runs[0].id } : null;
  }

  function claudeTitle(i: ItemRef) {
    const runs = openRunsFor(i.repo, i.number).length;
    const session = sessionFor(i.repo, i.number);
    const parts = [
      runs ? `${runs} open run${runs === 1 ? "" : "s"}` : "",
      session ? `a ${terminalName(props.config.terminal)} session` : "",
    ].filter(Boolean);
    const r = resumable(i);
    if (!r) return "Start a Claude run on this item";
    const action = r.kind === "run" ? "Opens the latest run" : `Reopens the session in ${terminalName(props.config.terminal)}`;
    return `Has ${parts.join(" and ")}. ${action}; + starts something new`;
  }

  return { loadSessions, sessionFor, openRunsFor, resumable, claudeTitle };
}

export type ClaudeItems = ReturnType<typeof useClaudeItems>;
