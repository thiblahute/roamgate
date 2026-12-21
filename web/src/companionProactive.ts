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
  /** comment: the user's comments on an item of its boards. */
  kind: "brief" | "sweep" | "board" | "comment";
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
  /** How it came (what started it), folded under its report. */
  how?: string;
  seen: boolean;
  /** The user marked it complete. */
  resolved?: boolean;
  /** What it is about, as a stable key: one card per subject. */
  subject?: string;
  /** The updates its card had since: later runs that changed something. */
  updates?: number;
  /** When its card was last updated. */
  updated?: number;
  /** A later run about a card's subject: the card it went into. */
  into?: string;
  /** What its task card says of itself (companion/rules.rs Card). */
  card?: ProactiveCard;
  /** Its card meets one of the rules: it goes in Important. */
  important?: boolean;
  /** It was spoken or notified. */
  told?: boolean;
};

/** Why a card matters: the five rules of Important. */
export type CardRule =
  | "decision"
  | "deadline"
  | "close"
  | "obligation"
  | "action";

/** What a task card says of itself, as its job gave it. */
export type ProactiveCard = {
  source: string;
  why: string;
  plan: string[];
  rules: CardRule[];
  /** Its deadline's day, YYYY-MM-DD. */
  due?: string;
  /** It waits for the user's "Commencer". */
  proposed?: boolean;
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
  /** The brief and the sweeps the user paused. */
  paused?: { brief: boolean; sweep: boolean };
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

async function postVoice(path: string, body: unknown): Promise<unknown> {
  const response = await fetch(path, {
    method: "POST",
    headers: { ...VOICE_HEADERS, "content-type": "application/json" },
    body: JSON.stringify(body),
  }).catch(() => null);
  if (!response?.ok) return null;
  return response.json().catch(() => null);
}

/** Marks runs complete (only the user does), or takes that back. */
export async function resolveProactive(
  ids: readonly string[],
  resolved = true,
): Promise<boolean> {
  const body = (await postVoice("/api/voice/companion/proactive/resolve", {
    ids,
    resolved,
  })) as { changed?: unknown } | null;
  return Array.isArray(body?.changed);
}

/** Pauses or resumes the brief or the sweeps; both pauses after. */
export async function pauseProactive(
  kind: "brief" | "sweep",
  paused: boolean,
): Promise<{ brief: boolean; sweep: boolean } | null> {
  const body = (await postVoice("/api/voice/companion/proactive/pause", {
    kind,
    paused,
  })) as { paused?: { brief: boolean; sweep: boolean } } | null;
  return body?.paused ?? null;
}

/** What its agent made in its home folder; null when it does not run. */
export async function loadOutputs(): Promise<{
  home: string;
  files: { path: string; size: number; at: number }[];
} | null> {
  const response = await fetch("/api/voice/companion/outputs").catch(
    () => null,
  );
  if (!response?.ok) return null;
  const body = await response.json().catch(() => null);
  return body && Array.isArray(body.files) ? body : null;
}

/** A text file of its home; why not, as the server says it. */
export async function readOutput(
  path: string,
): Promise<{ text: string } | { error: string }> {
  const response = await fetch(
    `/api/voice/companion/outputs/file?path=${encodeURIComponent(path)}`,
    { headers: VOICE_HEADERS },
  ).catch(() => null);
  if (!response) return { error: "Roamgate could not be reached." };
  const body = (await response.json().catch(() => null)) as {
    text?: string;
    error?: string;
  } | null;
  if (response.ok && typeof body?.text === "string") return { text: body.text };
  return { error: body?.error ?? `It could not be read (${response.status}).` };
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
    ...(entry.how ? { how: entry.how } : {}),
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

/** A view of the companion's window a link may open. */
export type CompanionLinkView = "today" | "conversation" | "tasks" | "make";

/**
 * The view a page's hash opens the companion's window on (`today`,
 * `tasks`, `make`; anything else, `chat` among them, its conversation),
 * or null.
 */
export function companionViewInHash(
  hash = window.location.hash,
): CompanionLinkView | null {
  if (!hash.startsWith(COMPANION_HASH)) return null;
  const view = decodeURIComponent(hash.slice(COMPANION_HASH.length)).trim();
  return view === "today" || view === "tasks" || view === "make"
    ? view
    : "conversation";
}

/**
 * A link (`/#roamgate-companion=today`, a notification's, or
 * `/#roamgate-companion=chat`, the phone app's shortcut) opens the
 * companion's window on that view, on load and when the hash changes; the
 * hash is then taken off the address.
 */
export function watchCompanionHash(open: (view: CompanionLinkView) => void) {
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
