import { afterEach, describe, expect, test } from "bun:test";
import {
  __resetConversationForTests,
  CONVERSATION_PAGE,
  type ConversationEntry,
  type ConversationFetch,
  conversationState,
  loadOlderConversation,
  mergeEntries,
  pastEntries,
  refreshConversation,
} from "./companionConversation";

const entry = (
  seq: number,
  more: Partial<ConversationEntry> = {},
): ConversationEntry => ({
  seq,
  at: seq * 1000,
  kind: "heard",
  speaker: "user",
  text: `t${seq}`,
  ...more,
});

/** A server keeping `count` entries, answering as the route does. */
function server(count: number) {
  const all = Array.from({ length: count }, (_, at) => entry(at + 1));
  const asked: Parameters<ConversationFetch>[0][] = [];
  const fetcher: ConversationFetch = async (query) => {
    asked.push(query);
    let from: number;
    let to: number;
    if (query.after !== undefined) {
      from = all.findIndex((e) => e.seq > query.after!);
      if (from < 0) from = all.length;
      to = Math.min(from + query.limit, all.length);
    } else {
      to =
        query.before === undefined
          ? all.length
          : all.findIndex((e) => e.seq >= query.before!);
      if (to < 0) to = all.length;
      from = Math.max(0, to - query.limit);
    }
    return {
      entries: all.slice(from, to),
      more: from > 0,
      last: all[all.length - 1]?.seq ?? 0,
    };
  };
  return { all, asked, fetcher };
}

afterEach(() => __resetConversationForTests());

describe("the conversation", () => {
  test("loads its newest part, then older parts as asked, each once", async () => {
    const { fetcher } = server(CONVERSATION_PAGE + 30);
    await refreshConversation(fetcher);
    let state = conversationState();
    expect(state.entries.length).toBe(CONVERSATION_PAGE);
    expect(state.entries[0]!.seq).toBe(31);
    expect(state.more).toBe(true);
    await loadOlderConversation(fetcher);
    state = conversationState();
    expect(state.entries.length).toBe(CONVERSATION_PAGE + 30);
    expect(state.entries[0]!.seq).toBe(1);
    expect(state.more).toBe(false);
    // Nothing more before: no ask.
    await loadOlderConversation(fetcher);
    expect(conversationState().entries.length).toBe(CONVERSATION_PAGE + 30);
  });

  test("picks up what came since, from every page, in order", async () => {
    const backend = server(3);
    await refreshConversation(backend.fetcher);
    for (let seq = 4; seq <= 4 + CONVERSATION_PAGE; seq++)
      backend.all.push(entry(seq, { kind: "said", speaker: "assistant" }));
    await refreshConversation(backend.fetcher);
    const seqs = conversationState().entries.map((e) => e.seq);
    expect(seqs.length).toBe(4 + CONVERSATION_PAGE);
    expect(seqs).toEqual([...seqs].sort((a, b) => a - b));
    expect(backend.asked[backend.asked.length - 1]).toEqual({
      after: 3 + CONVERSATION_PAGE,
      limit: CONVERSATION_PAGE,
    });
  });

  test("merges by seq and drops what is not an entry", () => {
    expect(
      mergeEntries(
        [entry(2), entry(1)],
        [entry(3), { seq: 4 }, entry(2, { text: "again" })],
      ).map((e) => [e.seq, e.text]),
    ).toEqual([
      [1, "t1"],
      [2, "again"],
      [3, "t3"],
    ]);
  });

  test("leaves out this page's own turns and the jobs it shows itself", () => {
    const entries = [
      entry(1, { page: "me", at: 1_000 }),
      entry(2, { page: "other", at: 200_000 }),
      entry(3, { page: "me", at: 200_000 }),
      entry(4, { kind: "proactive", ref: "p1", at: 210_000 }),
      entry(5, { kind: "proactive", ref: "p2", at: 220_000 }),
    ];
    const log = [{ at: 190_000 }];
    const shown = (ref: string) => ref === "p1";
    expect(pastEntries(entries, log, shown, "me").map((e) => e.seq)).toEqual([
      1, 2, 5,
    ]);
    // Its log cleared (it started over): its turns come from the server.
    expect(pastEntries(entries, [], shown, "me").map((e) => e.seq)).toEqual([
      1, 2, 3, 5,
    ]);
  });
});
