import { describe, expect, test } from "bun:test";
import type { CompanionLogEntry } from "./companionCall";
import type { ProactiveEntry, ProactiveState } from "./companionProactive";
import type { WorkItem } from "../../shared/work";
import {
  companionList,
  groupOutputs,
  heldSends,
  logTasks,
  oneLine,
  proactiveTasks,
  scheduledTasks,
  sortTasks,
} from "./companionTasks";

const run = (more: Partial<ProactiveEntry>): ProactiveEntry => ({
  id: "p1",
  kind: "board",
  job: "t1",
  label: "Answer Alex",
  at: 1000,
  status: "done",
  seen: true,
  ...more,
});

const state = (entries: ProactiveEntry[], more: Partial<ProactiveState> = {}) =>
  ({
    enabled: true,
    board: "life",
    entries,
    brief: null,
    ...more,
  }) as ProactiveState;

describe("the companion's tasks", () => {
  test("its runs on its own are tasks with Duet's statuses, held ones needing input", () => {
    const tasks = proactiveTasks(
      state([
        run({ id: "a", spoken: "The rebase is done.\nMore after." }),
        run({
          id: "b",
          kind: "board",
          held: "Send the reply to the school",
          at: 2000,
        }),
        run({ id: "c", kind: "sweep", status: "running", at: 3000 }),
        run({ id: "d", kind: "sweep", spoken: "Nothing new" }),
        run({ id: "e", kind: "board", status: "quiet" }),
        run({ id: "f", resolved: true }),
      ]),
      [
        {
          seq: 1,
          at: 1,
          kind: "proactive",
          speaker: "assistant",
          text: "x",
          ref: "a",
        },
        {
          seq: 2,
          at: 2,
          kind: "proactive",
          speaker: "assistant",
          text: "y",
          ref: "a",
        },
      ],
    );
    expect(tasks.map((t) => [t.key, t.status, t.summary, t.updates])).toEqual([
      ["p:a", "review", "The rebase is done.", 2],
      ["p:b", "input", "Send the reply to the school", 1],
      ["p:c", "working", "Working on it", 0],
      ["p:f", "done", "", 1],
    ]);
    // One card per subject: its updates count, a run merged into it is no card.
    const merged = proactiveTasks(
      state([
        run({
          id: "g",
          kind: "board",
          subject: "item 7",
          updates: 2,
          updated: 9000,
        }),
        run({ id: "h", kind: "board", status: "quiet", into: "g" }),
        run({ id: "i", kind: "board", subject: "item 7", into: "g" }),
      ]),
      [],
    );
    expect(merged.map((t) => [t.key, t.updates, t.at])).toEqual([
      ["p:g", 3, 9000],
    ]);
    // Answered here: no longer waiting on the user.
    const answered = proactiveTasks(
      state([run({ id: "b", kind: "board", held: "Send it" })]),
      [],
      new Set(["b"]),
    );
    expect(answered[0]!.status).toBe("review");
    expect(answered[0]!.held).toBe(undefined);
  });

  test("the work and searches this page started are tasks, not the runs it shows", () => {
    const log = [
      {
        id: 1,
        at: 10,
        kind: "job",
        session: "local/w1:p1",
        label: "roamgate",
        words: "run the tests",
        status: "running",
      },
      {
        id: 2,
        at: 20,
        kind: "job",
        session: "local/w1:p1",
        label: "gst2",
        words: "rebase",
        status: "answered",
        answer: "## Rebased\nall green",
      },
      {
        id: 3,
        at: 30,
        kind: "web",
        job: "t9",
        tool: true,
        question: "Reply to the school",
        status: "done",
        steps: ["Reading mail"],
        spoken: "I can send it now.",
        held: true,
      },
      {
        id: 4,
        at: 40,
        kind: "web",
        job: "t1",
        question: "Brief",
        status: "done",
        steps: [],
      },
      { id: 5, at: 50, kind: "heard", text: "hello" },
    ] as CompanionLogEntry[];
    const tasks = logTasks(log, new Set(["log:2"]), new Set(["t1"]));
    expect(tasks.map((t) => [t.key, t.status, t.summary, t.source])).toEqual([
      ["log:1", "working", "run the tests", "job"],
      ["log:2", "done", "Rebased", "job"],
      ["log:3", "input", "I can send it now.", "job"],
    ]);
  });

  test("Needs input first, then the newest; done ones are resolved", () => {
    const task = (
      key: string,
      status: "working" | "input" | "review" | "done",
      at: number,
    ) => ({
      key,
      name: key,
      status,
      summary: "",
      updates: 0,
      at,
      steps: [],
      source: "job" as const,
      important: false,
    });
    const { open, resolved } = sortTasks([
      task("a", "review", 1),
      task("b", "working", 5),
      task("c", "input", 2),
      task("d", "done", 3),
      task("e", "review", 4),
    ]);
    expect(open.map((t) => t.key)).toEqual(["c", "b", "e", "a"]);
    expect(resolved.map((t) => t.key)).toEqual(["d"]);
  });

  test("the brief and the sweeps are scheduled, new before their first run, paused as set", () => {
    const [brief, sweep] = scheduledTasks(
      state(
        [
          run({ id: "s1", kind: "sweep", at: 1 }),
          run({ id: "s2", kind: "sweep", at: 2 }),
        ],
        {
          paused: { brief: true, sweep: false },
        },
      ),
      { brief: "07:30", sweep_minutes: 120 },
    );
    expect(brief).toMatchObject({
      name: "Morning brief",
      when: "Every day at 07:30",
      paused: true,
      fresh: true,
    });
    expect(sweep!.when).toBe("Every 2 hours, outside quiet hours");
    expect(sweep!.fresh).toBe(false);
    expect(sweep!.history.map((r) => r.id)).toEqual(["s2", "s1"]);
    expect(
      scheduledTasks(state([]), { brief: false, sweep_minutes: 0 })[0]!.when,
    ).toBe(null);
  });

  test("its outputs: the briefs' days first, newest day first", () => {
    const { days, others } = groupOutputs([
      { path: "drafts/a.md", size: 1, at: 3 },
      { path: "day/2026-12-15.json", size: 1, at: 9 },
      { path: "day/2026-12-16.json", size: 1, at: 1 },
      { path: "day/notes.md", size: 1, at: 2 },
      { path: "proactive/seen.md", size: 1, at: 4 },
      { path: ".claude/settings.json", size: 1, at: 5 },
    ]);
    expect(days.map((f) => f.path)).toEqual([
      "day/2026-12-16.json",
      "day/2026-12-15.json",
    ]);
    expect(others.map((f) => f.path)).toEqual(["drafts/a.md", "day/notes.md"]);
  });

  test("a summary is the first line of the first text, without Markdown marks", () => {
    expect(oneLine(undefined, "", "## Rebased\nok")).toBe("Rebased");
    expect(oneLine("x".repeat(200))).toBe(`${"x".repeat(140)}...`);
  });
});

describe("the companion's list", () => {
  const card = (rules: string[], more: Record<string, unknown> = {}) => ({
    source: "mail",
    why: "Le cabinet dentaire n'a rien mercredi",
    plan: ["Préparer la réponse"],
    rules,
    ...more,
  });
  const item = (id: string, more: Partial<WorkItem> = {}): WorkItem =>
    ({
      id,
      project: "life",
      title: `Item ${id}`,
      state: "open",
      tags: [],
      links: [],
      createdAt: "2026-12-20T10:00:00Z",
      updatedAt: "2026-12-20T10:00:00Z",
      by: "agent",
      ...more,
    }) as WorkItem;
  const tasks = () =>
    sortTasks(
      proactiveTasks(
        state([
          run({
            id: "dec",
            kind: "sweep",
            at: 5,
            card: card(["decision"]) as never,
            important: true,
          }),
          run({ id: "sug", kind: "sweep", at: 4, card: card([]) as never }),
          run({
            id: "due",
            kind: "sweep",
            at: 3,
            card: card([], { due: "2026-12-23" }) as never,
          }),
          run({
            id: "prop",
            kind: "sweep",
            at: 2,
            card: card(["obligation"], { proposed: true }) as never,
            important: true,
          }),
          run({
            id: "bye",
            kind: "sweep",
            at: 1,
            resolved: true,
            card: card(["decision"]) as never,
          }),
        ]),
        [],
      ),
    );
  const keys = (rows: { key: string }[]) => rows.map((row) => row.key);

  test("Important takes the cards that meet a rule and the items waiting on the user", () => {
    const list = companionList(
      tasks(),
      [item("1", { state: "you", ask: "Quelle heure ?" }), item("2")],
      {
        scope: "all",
        tab: "all",
        query: "",
      },
    );
    // Newest first: the item was updated after the runs.
    expect(keys(list.important)).toEqual(["w:1", "p:dec", "p:prop"]);
    expect(keys(list.suggested)).toEqual(["p:sug", "p:due"]);
    // An open item is still to do, not ready for review.
    expect(keys(list.ready)).toEqual([]);
    expect(keys(list.todo)).toEqual(["w:2"]);
    expect(keys(list.done)).toEqual(["p:bye"]);
  });

  test("a board item goes by its state: doing in progress, verify to review, open to do", () => {
    const list = companionList(
      { open: [], resolved: [] },
      [
        item("doing", { state: "doing" }),
        item("verify", { state: "verify", ask: "Ça marche ?" }),
        item("open"),
      ],
      { scope: "boards", tab: "all", query: "" },
    );
    expect(keys(list.important)).toEqual([]);
    expect(keys(list.working)).toEqual(["w:doing"]);
    expect(keys(list.ready)).toEqual(["w:verify"]);
    expect(keys(list.todo)).toEqual(["w:open"]);
  });

  test("the tabs and the scope narrow it, and the search matches title and why", () => {
    const all = { scope: "all" as const, query: "" };
    expect(
      keys(companionList(tasks(), [], { ...all, tab: "scheduled" }).suggested),
    ).toEqual(["p:due"]);
    expect(
      keys(companionList(tasks(), [], { ...all, tab: "suggested" }).important),
    ).toEqual(["p:prop"]);
    const boards = companionList(tasks(), [item("1", { state: "you" })], {
      scope: "boards",
      tab: "all",
      query: "",
    });
    expect(keys(boards.important)).toEqual(["w:1"]);
    expect(boards.done).toEqual([]);
    const found = companionList(tasks(), [], {
      scope: "tasks",
      tab: "all",
      query: "dentaire mercredi",
    });
    expect(found.important.length + found.suggested.length).toBe(4);
    expect(
      companionList(tasks(), [], {
        scope: "tasks",
        tab: "all",
        query: "dentiste",
      }).important,
    ).toEqual([]);
  });

  test("a held call that sends a message gets Envoyer, Modifier, Ne pas envoyer", () => {
    expect(heldSends("Send a mail to Florencia")).toBe(true);
    expect(heldSends("Envoyer le message à Alex")).toBe(true);
    expect(heldSends("Pay the water bill")).toBe(false);
  });
});
