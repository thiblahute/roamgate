import type { CompanionLogEntry } from "./companionCall";

/**
 * The assistant's one conversation, as the server keeps it whole
 * (companion/conversation.rs): every turn from every page, device, call
 * and channel, the work and searches it started, the agents' answers and what it
 * did on its own, across restarts. The panel shows it behind what this
 * page logged itself (companionCall.ts's log, which has the live state of
 * its jobs), loading older parts as the reader scrolls back.
 */

export type ConversationEntry = {
  seq: number;
  at: number;
  kind: "heard" | "said" | "work" | "lookup" | "answer" | "proactive";
  /** Who said it: the user, the assistant, or the agent that answered. */
  speaker: string;
  text: string;
  /** Where it was taken; none from before channels were kept. */
  channel?: "voice" | "typed" | "chat" | "app" | "job";
  /** The session given work, who answered, or a job's label. */
  who?: string;
  /** The page that took the turn. */
  page?: string;
  /** The proactive entry it tells. */
  ref?: string;
  /** How it was done, one written line folded under it. */
  how?: string;
  /** The user's reactions on it. */
  reactions?: string[];
};

export type ConversationPage = {
  entries: ConversationEntry[];
  more: boolean;
  last: number;
  /** Reactions put or taken back so far, on any page. */
  reacted?: number;
};

const KINDS = new Set<ConversationEntry["kind"]>([
  "heard",
  "said",
  "work",
  "lookup",
  "answer",
  "proactive",
]);

export function isConversationPage(value: unknown): value is ConversationPage {
  const page = value as ConversationPage | null;
  return (
    !!page &&
    Array.isArray(page.entries) &&
    typeof page.more === "boolean" &&
    typeof page.last === "number"
  );
}

function isEntry(value: unknown): value is ConversationEntry {
  const entry = value as ConversationEntry | null;
  return (
    !!entry &&
    typeof entry.seq === "number" &&
    typeof entry.at === "number" &&
    typeof entry.text === "string" &&
    KINDS.has(entry.kind)
  );
}

function randomId(): string {
  const crypto = globalThis.crypto;
  if (crypto?.randomUUID) return crypto.randomUUID();
  return `${Date.now().toString(36)}-${Math.random().toString(36).slice(2)}`;
}

/**
 * This page load's name, sent with each turn it takes: the server keeps
 * it on the turn's entries, so the page tells its own (already in its log)
 * from the other devices'.
 */
export const PAGE_ID = randomId();

/** Entries asked at once. */
export const CONVERSATION_PAGE = 100;
/** How often an open conversation looks for turns taken elsewhere. */
export const CONVERSATION_POLL_MS = 5_000;
/**
 * How much earlier than this page's first own entry one of its turns may
 * be stamped by the server (the device's clock and the server's apart).
 */
const CLOCK_SLACK_MS = 60_000;

type State = {
  entries: readonly ConversationEntry[];
  /** Older entries are kept before the first one. */
  more: boolean;
  loaded: boolean;
  loadingOlder: boolean;
  /** The server's reaction count at the last look. */
  reacted?: number;
};

const EMPTY: State = {
  entries: [],
  more: false,
  loaded: false,
  loadingOlder: false,
};
let state: State = EMPTY;
const listeners = new Set<() => void>();

function publish(next: Partial<State>) {
  state = { ...state, ...next };
  for (const listener of [...listeners]) listener();
}

export function conversationState(): State {
  return state;
}

export function subscribeConversation(listener: () => void): () => void {
  listeners.add(listener);
  return () => {
    listeners.delete(listener);
  };
}

/** The server's side, replaceable in tests. */
export type ConversationFetch = (query: {
  before?: number;
  after?: number;
  limit: number;
}) => Promise<ConversationPage | null>;

export const fetchConversation: ConversationFetch = async (query) => {
  const params = new URLSearchParams({ limit: String(query.limit) });
  if (query.before !== undefined) params.set("before", String(query.before));
  if (query.after !== undefined) params.set("after", String(query.after));
  const response = await fetch(`/api/voice/conversation?${params}`).catch(
    () => null,
  );
  if (!response?.ok) return null;
  const page = await response.json().catch(() => null);
  return isConversationPage(page) ? page : null;
};

/** `known` and `added` as one list by seq, each entry once. */
export function mergeEntries(
  known: readonly ConversationEntry[],
  added: readonly unknown[],
): ConversationEntry[] {
  const bySeq = new Map<number, ConversationEntry>();
  for (const entry of known) bySeq.set(entry.seq, entry);
  for (const entry of added) if (isEntry(entry)) bySeq.set(entry.seq, entry);
  return [...bySeq.values()].sort((a, b) => a.seq - b.seq);
}

/**
 * Loads what is new: the newest page the first time, then what came
 * after the newest entry known.
 */
export async function refreshConversation(
  fetcher: ConversationFetch = fetchConversation,
): Promise<void> {
  const last = state.entries[state.entries.length - 1]?.seq;
  if (!state.loaded || last === undefined) {
    const page = await fetcher({ limit: CONVERSATION_PAGE });
    if (!page) return;
    publish({
      entries: mergeEntries(state.entries, page.entries),
      more: state.loaded ? state.more : page.more,
      loaded: true,
      reacted: page.reacted,
    });
    return;
  }
  // Many came at once: pages until the newest.
  let reacted: number | undefined;
  for (let after = last; ; ) {
    const page = await fetcher({ after, limit: CONVERSATION_PAGE });
    if (!page) return;
    reacted = page.reacted;
    if (page.entries.length)
      publish({ entries: mergeEntries(state.entries, page.entries) });
    if (!page.entries.length) break;
    after = page.entries[page.entries.length - 1]!.seq;
    if (after >= page.last) break;
  }
  // A reaction changed elsewhere: what is shown is read again.
  if (reacted === undefined || reacted === state.reacted) return;
  if (state.reacted === undefined) {
    publish({ reacted });
    return;
  }
  const newest = state.entries[state.entries.length - 1]!.seq;
  const again = await fetcher({
    before: newest + 1,
    limit: Math.min(state.entries.length, 500),
  });
  if (!again) return;
  publish({
    entries: mergeEntries(state.entries, again.entries),
    reacted: again.reacted ?? reacted,
  });
}

/** Loads the part before the oldest entry known, once at a time. */
export async function loadOlderConversation(
  fetcher: ConversationFetch = fetchConversation,
): Promise<void> {
  const first = state.entries[0]?.seq;
  if (!state.more || state.loadingOlder || first === undefined) return;
  publish({ loadingOlder: true });
  const page = await fetcher({ before: first, limit: CONVERSATION_PAGE });
  publish(
    page
      ? {
          entries: mergeEntries(state.entries, page.entries),
          more: page.more,
          loadingOlder: false,
        }
      : { loadingOlder: false },
  );
}

/** Looks now and every CONVERSATION_POLL_MS until the returned stop. */
export function watchConversation(
  fetcher: ConversationFetch = fetchConversation,
): () => void {
  void refreshConversation(fetcher);
  const timer = setInterval(
    () => void refreshConversation(fetcher),
    CONVERSATION_POLL_MS,
  );
  const onVisible = () => {
    if (document.visibilityState === "visible")
      void refreshConversation(fetcher);
  };
  if (typeof document !== "undefined")
    document.addEventListener("visibilitychange", onVisible);
  return () => {
    clearInterval(timer);
    if (typeof document !== "undefined")
      document.removeEventListener("visibilitychange", onVisible);
  };
}

/**
 * The server's entries the panel shows beside the page's own log: all but
 * the turns this page logged itself (its page id, from its log's first
 * entry on) and what it did on its own that the page shows as a job.
 */
export function pastEntries(
  entries: readonly ConversationEntry[],
  log: readonly Pick<CompanionLogEntry, "at">[],
  shown: (ref: string) => boolean,
  page = PAGE_ID,
): ConversationEntry[] {
  const first = log[0]?.at;
  return entries.filter((entry) => {
    if (entry.ref && shown(entry.ref)) return false;
    if (entry.page !== page || first === undefined) return true;
    return entry.at < first - CLOCK_SLACK_MS;
  });
}

/**
 * The server's entry for one of this page's own lines (same page, kind
 * and words), for a reaction on it; the newest such.
 */
export function ownEntry(
  entries: readonly ConversationEntry[],
  line: { kind: string; text: string },
  page = PAGE_ID,
): ConversationEntry | undefined {
  const text = line.text.trim();
  for (let at = entries.length - 1; at >= 0; at--) {
    const entry = entries[at]!;
    if (entry.page === page && entry.kind === line.kind && entry.text === text)
      return entry;
  }
  return undefined;
}

/** The server's side of a reaction, replaceable in tests. */
export type ReactPost = (
  seq: number,
  emoji: string,
  on: boolean,
) => Promise<string[] | null>;

export const postReaction: ReactPost = async (seq, emoji, on) => {
  const response = await fetch("/api/voice/conversation/react", {
    method: "POST",
    headers: { "content-type": "application/json", "x-roamgate-voice": "1" },
    body: JSON.stringify({ seq, emoji, on }),
  }).catch(() => null);
  if (!response?.ok) return null;
  const body = (await response.json().catch(() => null)) as {
    reactions?: unknown;
  } | null;
  return Array.isArray(body?.reactions)
    ? body.reactions.filter((r): r is string => typeof r === "string")
    : null;
};

/**
 * Puts the user's `emoji` on entry `seq`, or takes it back: shown at once,
 * then as the server keeps it (every page sees it on its next look).
 */
export async function reactInConversation(
  seq: number,
  emoji: string,
  on: boolean,
  post: ReactPost = postReaction,
): Promise<void> {
  const set = (reactions: string[]) =>
    publish({
      entries: state.entries.map((entry) =>
        entry.seq === seq ? { ...entry, reactions } : entry,
      ),
    });
  const before =
    state.entries.find((entry) => entry.seq === seq)?.reactions ?? [];
  const without = before.filter((r) => r !== emoji);
  set(on ? [...without, emoji] : without);
  const kept = await post(seq, emoji, on);
  set(kept ?? before);
}

export function __resetConversationForTests() {
  state = EMPTY;
  listeners.clear();
}
