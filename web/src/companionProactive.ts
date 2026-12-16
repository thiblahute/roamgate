import { logCompanion } from "./companionCall";
import { followCompanionWeb } from "./companionWeb";
import { toolState } from "./voiceRoute";

/**
 * What the companion did on its own (server companion/proactive.rs): its
 * morning brief, its looks around and what it did about the boards. The
 * page shows each finished one not seen yet in the companion's
 * conversation, as a tool job it followed (its held call with its
 * buttons, its result said on a call, else written), then marks it seen.
 * The brief and the day's facts also make the conversation's Today view.
 */

export type ProactiveEntry = {
  id: string;
  kind: "brief" | "sweep" | "board";
  /** The tool job, while the server keeps it. */
  job: string;
  label: string;
  at: number;
  status: "running" | "done" | "failed" | "quiet";
  spoken?: string;
  answer?: string;
  error?: string;
  /** What it holds for the user's yes, in one line. */
  held?: string;
  seen: boolean;
};

export type DayFacts = {
  calendar: { time?: string; title?: string; where?: string }[];
  school: { who?: string; what?: string; when?: string }[];
  mail: { from?: string; subject?: string; why?: string }[];
  messages: { from?: string; text?: string; why?: string }[];
};

export type ProactiveBrief = {
  day: string;
  at: number;
  spoken: string;
  answer: string;
  facts: DayFacts | null;
};

export type ProactiveState = {
  enabled: boolean;
  /** Its own Work board's project. */
  board: string | null;
  entries: ProactiveEntry[];
  brief: ProactiveBrief | null;
};

const VOICE_HEADERS = { "x-roamgate-voice": "1" };

export function isProactiveState(value: unknown): value is ProactiveState {
  const state = value as ProactiveState | null;
  return (
    !!state &&
    typeof state.enabled === "boolean" &&
    Array.isArray(state.entries) &&
    (state.brief === null || typeof state.brief === "object")
  );
}

/** The server's side, replaceable in tests. */
export type ProactiveDeps = {
  load: () => Promise<ProactiveState | null>;
  seen: (ids: readonly string[]) => Promise<void>;
  /** Whether the server still has the tool job. */
  alive: (job: string) => Promise<boolean>;
  /** Follows a job still kept, as one the page started. */
  follow: (job: string, label: string) => Promise<unknown>;
  /** Shows an ended one the server no longer keeps. */
  show: (entry: ProactiveEntry) => void;
};

export async function loadProactive(): Promise<ProactiveState | null> {
  const response = await fetch("/api/voice/companion/proactive").catch(
    () => null,
  );
  if (!response?.ok) return null;
  const state = await response.json().catch(() => null);
  return isProactiveState(state) ? state : null;
}

/** Shows an ended entry as a tool job's, from what the server kept of it. */
export function showProactiveEntry(entry: ProactiveEntry) {
  logCompanion({
    kind: "web",
    job: entry.job,
    tool: true,
    question: entry.label,
    status: entry.status === "failed" ? "failed" : "done",
    steps: [],
    ...(entry.spoken ? { spoken: entry.spoken } : {}),
    ...(entry.answer ? { answer: entry.answer } : {}),
    ...(entry.error ? { error: entry.error } : {}),
  });
}

export const proactiveDeps: ProactiveDeps = {
  load: loadProactive,
  seen: async (ids) => {
    await fetch("/api/voice/companion/proactive/seen", {
      method: "POST",
      headers: { ...VOICE_HEADERS, "content-type": "application/json" },
      body: JSON.stringify({ ids }),
    }).catch(() => {});
  },
  alive: async (job) => (job ? (await toolState(job)) !== null : false),
  follow: (job, label) => followCompanionWeb(job, label, { tool: true }),
  show: showProactiveEntry,
};

/** Those to show: ended, with something to tell, not seen yet. */
export function freshEntries(
  entries: readonly ProactiveEntry[],
  taken: ReadonlySet<string>,
): ProactiveEntry[] {
  return entries.filter(
    (entry) =>
      !entry.seen &&
      !taken.has(entry.id) &&
      (entry.status === "done" || entry.status === "failed"),
  );
}

/** The ones taken by this page, so two looks never show one twice. */
const taken = new Set<string>();

/**
 * Whether this page shows that entry in its conversation itself (as a job
 * it follows): the server's copy of what it told is then left out.
 */
export function shownHere(id: string): boolean {
  return taken.has(id);
}

/**
 * Shows in the conversation what the companion did on its own that was
 * not seen yet, and marks it seen. The entries shown.
 */
export async function pickUpProactive(
  deps: ProactiveDeps = proactiveDeps,
): Promise<ProactiveEntry[]> {
  const state = await deps.load();
  if (!state) return [];
  const fresh = freshEntries(state.entries, taken);
  if (!fresh.length) return [];
  for (const entry of fresh) taken.add(entry.id);
  await deps.seen(fresh.map((entry) => entry.id));
  for (const entry of fresh) {
    // Kept by the server: followed, its held call answerable.
    if (await deps.alive(entry.job)) void deps.follow(entry.job, entry.label);
    else deps.show(entry);
  }
  return fresh;
}

/** How often an open conversation or a call looks for news. */
export const PROACTIVE_POLL_MS = 60_000;

/** Looks now and every PROACTIVE_POLL_MS until the returned stop. */
export function watchProactive(deps: ProactiveDeps = proactiveDeps) {
  void pickUpProactive(deps);
  const timer = setInterval(
    () => void pickUpProactive(deps),
    PROACTIVE_POLL_MS,
  );
  return () => clearInterval(timer);
}

const COMPANION_HASH = "#roamgate-companion=";

/** The view a page's hash opens the conversation on (`today`), or null. */
export function companionViewInHash(
  hash = window.location.hash,
): "today" | "conversation" | null {
  if (!hash.startsWith(COMPANION_HASH)) return null;
  const view = decodeURIComponent(hash.slice(COMPANION_HASH.length)).trim();
  return view === "today" ? "today" : "conversation";
}

/**
 * A notification's link (`/#roamgate-companion=today`) opens the
 * companion's conversation on its Today view, on load and when the hash
 * changes; the hash is then taken off the address.
 */
export function watchCompanionHash(
  open: (view: "today" | "conversation") => void,
) {
  const check = () => {
    const view = companionViewInHash();
    if (!view) return;
    window.history.replaceState(
      null,
      "",
      window.location.pathname + window.location.search,
    );
    open(view);
  };
  check();
  window.addEventListener("hashchange", check);
  return () => window.removeEventListener("hashchange", check);
}
