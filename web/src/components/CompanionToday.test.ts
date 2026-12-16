import { describe, expect, test } from "bun:test";
import type { WorkItem } from "../../../shared/work";
import { localDay, todayItems } from "./CompanionToday";

const item = (id: string, project: string, state: WorkItem["state"]) =>
  ({ id, project, state, title: id }) as WorkItem;

describe("the companion's day view", () => {
  test("its board's live items, For you first, and what waits elsewhere", () => {
    const { mine, forYou } = todayItems(
      [
        item("a", "life", "open"),
        item("b", "life", "you"),
        item("c", "life", "done"),
        item("d", "roamgate", "you"),
        item("e", "roamgate", "doing"),
      ],
      "life",
    );
    expect(mine.map((i) => i.id)).toEqual(["b", "a"]);
    expect(forYou.map((i) => i.id)).toEqual(["d"]);
  });

  test("without its board, only what waits", () => {
    expect(todayItems([item("d", "roamgate", "you")], null).mine).toEqual([]);
  });

  test("the day is local", () => {
    expect(localDay(new Date(2026, 11, 6, 23, 30))).toBe("2026-12-06");
  });
});
