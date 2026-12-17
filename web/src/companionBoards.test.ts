import { expect, test } from "bun:test";
import { companionBoardsOf, companionTakes } from "./companionBoards";

test("the companion answers for its own board and the personal ones", () => {
  const boards = companionBoardsOf({
    settings: {
      enabled: true,
      board: "life",
      proactive: { personal_boards: ["home", 3] },
    },
  });
  expect(boards).toEqual({ board: "life", personal: ["home"] });
  expect(companionTakes(boards, "life")).toBe(true);
  expect(companionTakes(boards, "home")).toBe(true);
  expect(companionTakes(boards, "roamgate")).toBe(false);
});

test("an agent turned off answers for no board", () => {
  const boards = companionBoardsOf({
    settings: { enabled: false, board: "life", proactive: {} },
  });
  expect(boards).toBeNull();
  expect(companionTakes(boards, "life")).toBe(false);
  expect(companionBoardsOf(null)).toBeNull();
});
