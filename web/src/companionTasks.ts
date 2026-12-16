import type { CompanionLogEntry } from "./companionCall";
import type { ConversationEntry } from "./companionConversation";
import type { ProactiveEntry, ProactiveState } from "./companionProactive";

/**
 * The companion's work as tasks, as Duet lists them: everything it runs in
 * the background, each with a status (Working on it, Needs input, Ready
 * for review, Done), a one-line summary and how many updates it gave.
 * Only the user marks a task complete: it then moves to Resolved. Its
 * runs on its own come from the server (companion/proactive.rs, kept
 * across pages and restarts); the work and the searches this page started
 * from its log (companionCall.ts).
 */

export type TaskStatus = "working" | "input" | "review" | "done";

export const TASK_STATUS_LABEL: Record<TaskStatus, string> = {
  working: "Working on it",
  input: "Needs input",
  review: "Ready for review",
  done: "Done",
};

export type CompanionTask = {
  /** `p:<proactive id>` or `log:<log id>`. */
  key: string;
  name: string;
  status: TaskStatus;
  /** One line of where it is or what came of it. */
  summary: string;
  updates: number;
  at: number;
  /** The tool or search job, while the server keeps it. */
  job?: string;
  /** What it holds for the user's yes. */
  held?: string;
  /** The whole report, Markdown. */
  report?: string;
  how?: string;
  /** What it did so far, newest last (a search's or a tool job's steps). */
  steps: readonly string[];
  source: "proactive" | "job" | "search";
  proactive?: ProactiveEntry;
};

/** A summary line: the first line of the first text, cut short. */
export function oneLine(...texts: (string | undefined)[]): string {
  for (const text of texts) {
    const line = text
      ?.split("\n")
      .map((part) => part.replace(/^[#>*\-\s]+/, "").trim())
      .find(Boolean);
    if (line) return line.length > 140 ? `${line.slice(0, 140)}...` : line;
  }
  return "";
}

/**
 * The tasks of its runs on its own: the work it took in (items of the
 * user's personal boards), any run that holds a call for the user's yes, and
 * any running now. The brief's and the sweeps' runs are their schedule's
 * history otherwise; a quiet one told nothing.
 */
export function proactiveTasks(
  state: ProactiveState | null,
  conversation: readonly ConversationEntry[],
  answered: ReadonlySet<string> = new Set(),
): CompanionTask[] {
  if (!state) return [];
  return state.entries
    .filter(
      (entry) =>
        entry.status !== "quiet" &&
        !entry.into &&
        (entry.kind === "board" ||
          entry.status === "running" ||
          (!!entry.held && !answered.has(entry.id))),
    )
    .map((entry) => {
      const told = conversation.filter((e) => e.ref === entry.id).length;
      const waiting =
        !!entry.held && entry.status === "done" && !answered.has(entry.id);
      const status: TaskStatus =
        entry.status === "running"
          ? "working"
          : entry.resolved
            ? "done"
            : waiting
              ? "input"
              : "review";
      const summary =
        entry.status === "running"
          ? "Working on it"
          : oneLine(entry.held, entry.spoken, entry.answer, entry.error);
      return {
        key: `p:${entry.id}`,
        name: entry.label,
        status,
        summary,
        updates: Math.max(
          told,
          entry.status === "running" ? 0 : 1 + (entry.updates ?? 0),
        ),
        at: entry.updated ?? entry.at,
        job: entry.job || undefined,
        held: waiting ? entry.held : undefined,
        report: entry.answer || entry.spoken || entry.error,
        how: entry.how,
        steps: [],
        source: "proactive",
        proactive: entry,
      } satisfies CompanionTask;
    });
}

/**
 * The tasks of what this page started: work given to a session and the
 * searches and tool jobs. A tool job that is a run on its own is the
 * server's task already (`known`: its jobs).
 */
export function logTasks(
  log: readonly CompanionLogEntry[],
  resolved: ReadonlySet<string>,
  known: ReadonlySet<string> = new Set(),
): CompanionTask[] {
  const tasks: CompanionTask[] = [];
  for (const entry of log) {
    const key = `log:${entry.id}`;
    if (entry.kind === "job") {
      const ended = entry.status !== "running";
      tasks.push({
        key,
        name: entry.label,
        status: !ended ? "working" : resolved.has(key) ? "done" : "review",
        summary: !ended
          ? oneLine(entry.said, entry.words) || "Working on it"
          : entry.status === "answered"
            ? oneLine(entry.answer) || "Answered"
            : entry.status === "no answer"
              ? "No answer came"
              : "Not started",
        updates: entry.answer ? 1 : 0,
        at: entry.at,
        report: entry.answer,
        how: entry.how,
        steps: [],
        source: "job",
      });
    } else if (entry.kind === "web") {
      if (known.has(entry.job)) continue;
      const waiting = !!entry.held && !entry.heldOutcome;
      const status: TaskStatus =
        entry.status === "searching"
          ? "working"
          : resolved.has(key)
            ? "done"
            : waiting
              ? "input"
              : "review";
      tasks.push({
        key,
        name: entry.question,
        status,
        summary:
          entry.status === "searching"
            ? (entry.steps[entry.steps.length - 1] ?? "Working on it")
            : oneLine(entry.spoken, entry.answer, entry.error) || entry.status,
        updates: entry.steps.length + (entry.answer || entry.spoken ? 1 : 0),
        at: entry.at,
        job: entry.job,
        held: waiting ? oneLine(entry.spoken) : undefined,
        report: entry.answer || entry.spoken || entry.error,
        how: entry.how,
        steps: entry.steps,
        source: entry.tool ? "job" : "search",
      });
    }
  }
  return tasks;
}

const ORDER: Record<TaskStatus, number> = {
  input: 0,
  working: 1,
  review: 2,
  done: 3,
};

/** The open tasks, Needs input first then newest, and the resolved ones. */
export function sortTasks(tasks: readonly CompanionTask[]): {
  open: CompanionTask[];
  resolved: CompanionTask[];
} {
  const byTime = (a: CompanionTask, b: CompanionTask) => b.at - a.at;
  return {
    open: tasks
      .filter((task) => task.status !== "done")
      .sort((a, b) => ORDER[a.status] - ORDER[b.status] || byTime(a, b)),
    resolved: tasks.filter((task) => task.status === "done").sort(byTime),
  };
}

/** A scheduled run of its own: the morning brief or the sweeps. */
export type ScheduledTask = {
  kind: "brief" | "sweep";
  name: string;
  /** When it runs, in words; null when it is off in the settings. */
  when: string | null;
  paused: boolean;
  /** It never ran yet. */
  fresh: boolean;
  /** Its runs, newest first. */
  history: ProactiveEntry[];
};

export function scheduledTasks(
  state: ProactiveState | null,
  settings: { brief: string | false; sweep_minutes: number } | null,
): ScheduledTask[] {
  if (!state) return [];
  const runs = (kind: "brief" | "sweep") =>
    state.entries.filter((entry) => entry.kind === kind).reverse();
  const brief = runs("brief");
  const sweep = runs("sweep");
  const every = settings?.sweep_minutes ?? 0;
  return [
    {
      kind: "brief",
      name: "Morning brief",
      when: settings?.brief ? `Every day at ${settings.brief}` : null,
      paused: !!state.paused?.brief,
      fresh: !brief.length && !state.brief,
      history: brief,
    },
    {
      kind: "sweep",
      name: "Look around",
      when: every
        ? every % 60 === 0
          ? `Every ${every === 60 ? "hour" : `${every / 60} hours`}, outside quiet hours`
          : `Every ${every} minutes, outside quiet hours`
        : null,
      paused: !!state.paused?.sweep,
      fresh: !sweep.length,
      history: sweep,
    },
  ];
}

/** An output of its agent, as `GET /api/voice/companion/outputs` lists it. */
export type CompanionOutput = { path: string; size: number; at: number };

/**
 * Whether a file is the companion's own working note (what its sweeps saw,
 * under proactive/) or hidden: not something it made for the user.
 */
export function isWorkingNote(path: string): boolean {
  return (
    path.startsWith("proactive/") ||
    path.split("/").some((part) => part.startsWith("."))
  );
}

/**
 * What it made for the user: the briefs' day files first (newest day
 * first), then the others; its working notes are left out.
 */
export function groupOutputs(files: readonly CompanionOutput[]): {
  days: CompanionOutput[];
  others: CompanionOutput[];
} {
  const made = files.filter((file) => !isWorkingNote(file.path));
  const day = (file: CompanionOutput) =>
    /^day\/\d{4}-\d{2}-\d{2}\.json$/.test(file.path);
  return {
    days: made.filter(day).sort((a, b) => b.path.localeCompare(a.path)),
    others: made.filter((file) => !day(file)),
  };
}
