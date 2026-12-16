import { describe, expect, test } from "bun:test";
import {
  companionViewInHash,
  freshEntries,
  type ProactiveDeps,
  type ProactiveEntry,
  pickUpProactive,
} from "./companionProactive";

const entry = (id: string, more: Partial<ProactiveEntry> = {}) =>
  ({
    id,
    kind: "sweep",
    job: `t-${id}`,
    label: "Looked around",
    at: 1,
    status: "done",
    seen: false,
    ...more,
  }) as ProactiveEntry;

describe("what the companion did on its own", () => {
  test("only ended entries not seen nor taken are shown", () => {
    const entries = [
      entry("a"),
      entry("b", { seen: true }),
      entry("c", { status: "running" }),
      entry("d", { status: "quiet" }),
      entry("e", { status: "failed" }),
      entry("f"),
    ];
    expect(freshEntries(entries, new Set(["f"])).map((e) => e.id)).toEqual([
      "a",
      "e",
    ]);
  });

  test("a job still kept is followed, one gone is shown, each once", async () => {
    const calls: string[] = [];
    const deps: ProactiveDeps = {
      load: async () => ({
        enabled: true,
        board: "life",
        brief: null,
        entries: [entry("p1"), entry("p2", { job: "" })],
      }),
      seen: async (ids) => {
        calls.push(`seen ${ids.join(",")}`);
      },
      alive: async (job) => job === "t-p1",
      follow: async (job, label) => {
        calls.push(`follow ${job} ${label}`);
      },
      show: (shown) => calls.push(`show ${shown.id}`),
    };
    const shown = await pickUpProactive(deps);
    expect(shown.map((e) => e.id)).toEqual(["p1", "p2"]);
    expect(calls).toEqual([
      "seen p1,p2",
      "follow t-p1 Looked around",
      "show p2",
    ]);
    // A second look, before the server says they were seen: none again.
    expect(await pickUpProactive(deps)).toEqual([]);
  });

  test("its notification's link names the view", () => {
    expect(companionViewInHash("#roamgate-companion=today")).toBe("today");
    expect(companionViewInHash("#roamgate-companion=x")).toBe("conversation");
    expect(companionViewInHash("#roamgate-companion=chat")).toBe(
      "conversation",
    );
    expect(companionViewInHash("#roamgate-companion=tasks")).toBe("tasks");
    expect(companionViewInHash("#roamgate-companion=make")).toBe("make");
    expect(companionViewInHash("#roamgate-work=abc")).toBeNull();
  });
});
