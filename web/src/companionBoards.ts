import { useEffect, useState } from "react";

/**
 * The boards the voice companion answers for (its own and the personal
 * boards it follows), from its settings: their items' comments go to it
 * when nobody else runs for them, so the Work board names it as their
 * handler. Read once per page and shared.
 */

export type CompanionBoards = {
  /** Its own board, the project of the user's private life. */
  board: string;
  /** The personal boards it follows. */
  personal: readonly string[];
};

let loading: Promise<CompanionBoards | null> | null = null;

/** The boards from the settings' answer; null when the agent is off. */
export function companionBoardsOf(answer: unknown): CompanionBoards | null {
  const settings = (answer as { settings?: unknown } | null)?.settings as
    | {
        enabled?: unknown;
        board?: unknown;
        proactive?: { personal_boards?: unknown };
      }
    | undefined;
  if (!settings || settings.enabled !== true) return null;
  if (typeof settings.board !== "string" || !settings.board) return null;
  const personal = settings.proactive?.personal_boards;
  return {
    board: settings.board,
    personal: Array.isArray(personal)
      ? personal.filter((each): each is string => typeof each === "string")
      : [],
  };
}

/** Whether the companion answers for `project`'s items. */
export function companionTakes(
  boards: CompanionBoards | null,
  project: string,
): boolean {
  return (
    !!boards && (boards.board === project || boards.personal.includes(project))
  );
}

function load(): Promise<CompanionBoards | null> {
  loading ??= fetch("/api/voice/companion-agent")
    .then((response) => (response.ok ? response.json() : null))
    .then(companionBoardsOf)
    .catch(() => null);
  return loading;
}

/** The companion's boards, once known (null before, or when it is off). */
export function useCompanionBoards(): CompanionBoards | null {
  const [boards, setBoards] = useState<CompanionBoards | null>(null);
  useEffect(() => {
    let live = true;
    void load().then((found) => {
      if (live) setBoards(found);
    });
    return () => {
      live = false;
    };
  }, []);
  return boards;
}
