import type { ShortcutRow } from "./components/ShortcutHelp";

/**
 * The Companion window's keys, for its help (?) and the shortcut cheat
 * sheet: alone, so the cheat sheet does not load the window's code. They
 * work while the window has the focus and no field does (in its message
 * box, Esc leaves the box first).
 */
export const COMPANION_KEYS: readonly ShortcutRow[] = [
  [
    "] gt",
    "the next view: Chat, Tasks, Make, Everything, Boards, Routines",
    "]",
  ],
  ["[ gT", "the previous view", "["],
  ["j ↓", "the next message, task or file (a count repeats: 3j)", "j"],
  ["k ↑", "the previous one", "k"],
  ["gg Home", "the first", "gg"],
  ["G End", "the last", "End"],
  ["zz", "show the selected one in the middle"],
  ["zt", "show the selected one at the top"],
  ["zb", "show the selected one at the bottom"],
  [
    "Enter",
    "open the one selected: a task's page, a folded line, a file; on a button, press it",
  ],
  ["l", "into the chosen task's detail, beside the list (a wide window)"],
  ["h", "back to the chosen task in the list"],
  ["i a", "write in the message box, on the Chat tab (/ too)", "i"],
  ["m", "the menu: Today, Memories, Start over, Close (j k to move in it)"],
  ["?", "this list", false],
  [
    "Esc",
    "leave the message box, close the menu or a task's page, then close the window",
  ],
];

/** The cheat sheet's group of the Companion window's keys. */
export const COMPANION_KEYS_GROUP = "Companion (in its window)";
