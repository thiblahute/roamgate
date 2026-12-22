import type { CompanionLogEntry } from "./companionCall";
import type { ConversationEntry } from "./companionConversation";
import type {
  ProactiveCard,
  ProactiveEntry,
  ProactiveState,
} from "./companionProactive";
import type { WorkItem } from "../../shared/work";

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
  /** What its card says of itself: source, why, plan, rules, due day. */
  card?: ProactiveCard;
  /** It goes in Important: its card meets a rule, or it waits on the user. */
  important: boolean;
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
          (!!entry.card && entry.status === "done") ||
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
          : oneLine(entry.spoken, entry.held, entry.answer, entry.error);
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
        card: entry.card,
        important:
          status === "input" ||
          (status !== "done" &&
            (entry.important ?? !!entry.card?.rules.length)),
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
        important: false,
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
        important: status === "input",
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

/**
 * A row of the companion's list: one of its tasks, or an item of a board
 * it follows (its own, the personal ones), shown as an ordinary row.
 */
export type CompanionRow =
  | { kind: "task"; key: string; task: CompanionTask }
  | { kind: "item"; key: string; item: WorkItem };

/** Which rows a list tab shows: all, the suggestions, or the dated ones. */
export type CompanionListTab = "all" | "suggested" | "scheduled";

/** What the nav shows: everything, the tasks only, or the boards' items. */
export type CompanionScope = "all" | "tasks" | "boards";

/** A row's title, for search and the detail pane. */
export function rowTitle(row: CompanionRow): string {
  return row.kind === "task" ? row.task.name : row.item.title;
}

/** Its why line: the card's, else the summary, else the item's ask. */
export function rowWhy(row: CompanionRow): string {
  if (row.kind === "item") return row.item.ask ?? row.item.project;
  return row.task.card?.why || row.task.summary;
}

/** Its source, for its icon: the card's, a board's, or the web's. */
export function rowSource(row: CompanionRow): string {
  if (row.kind === "item") return "board";
  if (row.task.card?.source) return row.task.card.source;
  return row.task.source === "search" ? "web" : "other";
}

/** It goes in Important: a decision, a deadline, someone close... */
export function rowImportant(row: CompanionRow): boolean {
  return row.kind === "item" ? row.item.state === "you" : row.task.important;
}

/** A suggestion: nothing makes it important, nobody waits on it yet. */
function rowSuggested(row: CompanionRow): boolean {
  if (row.kind === "item") return false;
  const { task } = row;
  return (
    !task.important &&
    task.status !== "working" &&
    (task.card ? !task.card.rules.length || !!task.card.proposed : false)
  );
}

function rowDue(row: CompanionRow): string | undefined {
  return row.kind === "task" ? row.task.card?.due : undefined;
}

function rowAt(row: CompanionRow): number {
  return row.kind === "task"
    ? row.task.at
    : Date.parse(row.item.updatedAt) || 0;
}

/**
 * The rows the list shows, for its scope, its tab and what is searched:
 * Important first (newest first), then in progress, ready to review, the
 * board's items still to do and the rest; done ones under Fait récemment.
 */
export function companionList(
  tasks: { open: CompanionTask[]; resolved: CompanionTask[] },
  items: readonly WorkItem[],
  {
    scope,
    tab,
    query,
  }: { scope: CompanionScope; tab: CompanionListTab; query: string },
): {
  important: CompanionRow[];
  working: CompanionRow[];
  ready: CompanionRow[];
  todo: CompanionRow[];
  suggested: CompanionRow[];
  done: CompanionRow[];
} {
  const taskRows = (list: CompanionTask[]): CompanionRow[] =>
    scope === "boards"
      ? []
      : list.map((task) => ({ kind: "task", key: task.key, task }));
  const itemRows: CompanionRow[] =
    scope === "tasks"
      ? []
      : items.map((item) => ({ kind: "item", key: `w:${item.id}`, item }));
  const words = query.trim().toLowerCase().split(/\s+/).filter(Boolean);
  const matches = (row: CompanionRow) => {
    if (!words.length) return true;
    const text = `${rowTitle(row)} ${rowWhy(row)}`.toLowerCase();
    return words.every((word) => text.includes(word));
  };
  const proposed = (row: CompanionRow) =>
    row.kind === "task" && !!row.task.card?.proposed;
  const inTab = (row: CompanionRow) =>
    tab === "all"
      ? true
      : tab === "suggested"
        ? rowSuggested(row) || proposed(row)
        : !!rowDue(row);
  const newest = (a: CompanionRow, b: CompanionRow) => rowAt(b) - rowAt(a);
  const open = [...taskRows(tasks.open), ...itemRows]
    .filter(matches)
    .filter(inTab)
    .sort(newest);
  // A board item by its state: doing is in progress, verify is to review,
  // open is still to do; you is Important.
  const status = (row: CompanionRow) =>
    row.kind === "task"
      ? row.task.status
      : row.item.state === "doing"
        ? "working"
        : row.item.state === "verify"
          ? "review"
          : "todo";
  const important = open.filter(rowImportant);
  const rest = open.filter((row) => !rowImportant(row));
  return {
    important,
    working: rest.filter((row) => status(row) === "working"),
    ready: rest.filter((row) => status(row) === "review" && !rowSuggested(row)),
    todo: rest.filter((row) => status(row) === "todo"),
    suggested: rest.filter(rowSuggested),
    done: taskRows(tasks.resolved).filter(matches).filter(inTab).sort(newest),
  };
}

/** Whether a held call sends a message: Envoyer, Modifier, Ne pas envoyer. */
export function heldSends(held: string): boolean {
  return /\b(send|sends|envoy|mail|message|r[ée]pon|reply|whatsapp|matrix)/i.test(
    held,
  );
}
