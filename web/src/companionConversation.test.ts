import { afterEach, describe, expect, test } from "bun:test";
import {
  __resetConversationForTests,
  CONVERSATION_PAGE,
  type ConversationEntry,
  type ConversationFetch,
  conversationState,
  loadOlderConversation,
  mergeEntries,
  ownEntry,
  pastEntries,
  reactInConversation,
  refreshConversation,
} from "./companionConversation";
import {
  __resetCompanionCallForTests,
  companionCallState,
  logCompanion,
  setCompanionHow,
} from "./companionCall";
import { quotedPart, withQuote } from "./companionQuote";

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
  const kept = { reacted: 0 };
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
      reacted: kept.reacted,
    };
  };
  return { all, asked, fetcher, kept };
}

afterEach(() => {
  __resetConversationForTests();
  __resetCompanionCallForTests();
});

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

describe("reactions, how and answering a part", () => {
  test("a reaction shows at once, then as the server keeps it", async () => {
    const { fetcher } = server(3);
    await refreshConversation(fetcher);
    const posted: [number, string, boolean][] = [];
    let answer: (reactions: string[] | null) => void = () => {};
    const going = reactInConversation(2, "👍", true, (seq, emoji, on) => {
      posted.push([seq, emoji, on]);
      return new Promise((resolve) => {
        answer = resolve;
      });
    });
    expect(conversationState().entries[1]!.reactions).toEqual(["👍"]);
    answer(["🎉", "👍"]);
    await going;
    expect(posted).toEqual([[2, "👍", true]]);
    expect(conversationState().entries[1]!.reactions).toEqual(["🎉", "👍"]);
    // Refused: back to what it was.
    await reactInConversation(2, "❤️", true, async () => null);
    expect(conversationState().entries[1]!.reactions).toEqual(["🎉", "👍"]);
  });

  test("a reaction put on another page is read again on the next look", async () => {
    const { all, asked, fetcher, kept } = server(3);
    await refreshConversation(fetcher);
    await refreshConversation(fetcher);
    expect(asked.length).toBe(2);
    all[0] = { ...all[0]!, reactions: ["👀"] };
    kept.reacted = 1;
    await refreshConversation(fetcher);
    expect(asked[asked.length - 1]).toEqual({ before: 4, limit: 3 });
    expect(conversationState().entries[0]!.reactions).toEqual(["👀"]);
    // Nothing changed since: no reading again.
    await refreshConversation(fetcher);
    expect(asked[asked.length - 1]).toEqual({
      after: 3,
      limit: CONVERSATION_PAGE,
    });
  });

  test("a line of this page finds its server entry by page, kind and words", () => {
    const entries = [
      entry(1, { kind: "said", text: "Les tests passent.", page: "other" }),
      entry(2, { kind: "said", text: "Les tests passent.", page: "me" }),
      entry(3, { kind: "heard", text: "Les tests passent.", page: "me" }),
    ];
    expect(
      ownEntry(entries, { kind: "said", text: " Les tests passent. " }, "me")
        ?.seq,
    ).toBe(2);
    expect(ownEntry(entries, { kind: "said", text: "Non." }, "me")).toBe(
      undefined,
    );
  });

  test("the front's how goes on the last line said", () => {
    logCompanion({ kind: "said", text: "Je lance les tests." });
    logCompanion({ kind: "heard", text: "merci" });
    setCompanionHow("  Sent to roamgate ");
    setCompanionHow(undefined);
    const log = companionCallState().log;
    expect(log[0]!.how).toBe("Sent to roamgate");
    expect(log[1]!.how).toBe(undefined);
  });

  test("answering a part quotes the words selected in the line, else the line", () => {
    expect(quotedPart("Les tests passent. Deploy?", "  tests  passent ")).toBe(
      "tests passent",
    );
    expect(quotedPart("Les tests passent.", "elsewhere")).toBe(
      "Les tests passent.",
    );
    expect(quotedPart("x".repeat(400), "")).toBe(`${"x".repeat(300)}...`);
    expect(withQuote("oui", "Deploy?")).toBe("> Deploy?\n\noui");
    expect(withQuote("oui", null)).toBe("oui");
  });
});
