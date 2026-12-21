import { createKeyMachine, type KeyMachine } from "../keyMachine";
import { vimKeys } from "../vimKeys";
import { placeOffset, scrollerOf } from "../scrollPlace";

/*
 * The Companion window's keys (companionKeys.ts lists them). The window is a
 * dialog over the app, whose own key handler steps aside for any dialog: so
 * the window runs its keys itself, ahead of its message box, with the one
 * key machine the app's other views use (counts, gg, gt).
 *
 * The cursor is the focus: a stop (a message, a task, a file, an item) is
 * focused, its ring shown by :focus-visible, so Enter, Tab and a screen
 * reader all start from it.
 */

/** The views ] and [ go through, in the nav's order (the phone's tab
 * bar shows the first three of them). */
export const COMPANION_TAB_ORDER = [
  "chat",
  "tasks",
  "make",
  "all",
  "boards",
  "routines",
] as const;
export type CompanionTab = (typeof COMPANION_TAB_ORDER)[number];

/** A field typed in: its keys are its own (Esc aside). */
export function isTypingTarget(target: EventTarget | null): boolean {
  if (!(target instanceof HTMLElement)) return false;
  return (
    target.closest(
      "input, textarea, select, [contenteditable='true'], .cm-editor",
    ) !== null
  );
}

/** The shown view's body: the conversation, or another view's pane. */
export function shownBody(dialog: HTMLElement): HTMLElement | null {
  return dialog.querySelector<HTMLElement>(
    ".companion-panel-body:not([hidden])",
  );
}

/** Hidden by a closed <details> it is folded into (not its summary). */
function folded(element: HTMLElement, body: HTMLElement): boolean {
  let details = element.parentElement?.closest("details") ?? null;
  while (details && body.contains(details)) {
    if (!details.open) {
      const summary = details.querySelector(":scope > summary");
      if (!summary?.contains(element)) return true;
    }
    details = details.parentElement?.closest("details") ?? null;
  }
  return false;
}

const SKIPPED = new Set([
  "companion-panel-older",
  "companion-panel-empty",
  "companion-panel-thinking",
]);

/**
 * The stops of the shown view, top to bottom: its list rows (messages,
 * tasks, files, items), not the rows of a list inside one (a task's
 * steps); on a page of one task or file, its controls.
 */
export function companionStops(dialog: HTMLElement): HTMLElement[] {
  const body = shownBody(dialog);
  if (!body) return [];
  const page = body.querySelector<HTMLElement>(".companion-task-page");
  if (page)
    return [
      ...page.querySelectorAll<HTMLElement>(
        "button:not([disabled]), summary, a[href]",
      ),
    ].filter((each) => !folded(each, body));
  return [...body.querySelectorAll<HTMLElement>("li")].filter((li) => {
    if ([...li.classList].some((name) => SKIPPED.has(name))) return false;
    // A wide window's detail pane is beside the list, not in it: l goes
    // there, h comes back.
    if (li.closest(".companion-task-detail")) return false;
    const outer = li.parentElement?.closest("li");
    if (outer && body.contains(outer)) return false;
    return !folded(li, body);
  });
}

/** The stop holding `element`, as companionStops lists it. */
function stopOf(stops: HTMLElement[], element: Element | null) {
  if (!element) return -1;
  return stops.findIndex((stop) => stop === element || stop.contains(element));
}

/** Puts the cursor on a stop: focused, in view. */
export function focusStop(stop: HTMLElement) {
  if (!stop.hasAttribute("tabindex") && !stop.matches("button, a, summary"))
    stop.tabIndex = -1;
  stop.focus({ preventScroll: true });
  stop.scrollIntoView?.({ block: "nearest" });
}

/** What Enter does on a row: its own button, its fold, its link. */
export function primaryOf(stop: HTMLElement): HTMLElement | null {
  if (stop.matches("button, summary, a[href]")) return stop;
  return stop.querySelector<HTMLElement>(
    ":scope > button, :scope > details > summary, .companion-panel-more, :scope > a[href]",
  );
}

export type CompanionKeyHost = {
  dialog: HTMLElement;
  view: string;
  setView: (view: CompanionTab) => void;
  /** Focuses the message box (the Chat tab shown first); false: none. */
  focusComposer: () => boolean;
  /** The ? list, shown or not. */
  toggleHelp: () => void;
  onClose: () => void;
};

/** The machine's two-key commands of the window's own. */
export function companionKeyMachine(): KeyMachine {
  return createKeyMachine(["gt", "gT"]);
}

function menuButton(dialog: HTMLElement) {
  return dialog.querySelector<HTMLButtonElement>(
    ".companion-panel-menu-button",
  );
}

function menuItems(dialog: HTMLElement): HTMLElement[] {
  const menu = dialog.querySelector<HTMLElement>("#companion-panel-menu");
  if (!menu || menu.hidden) return [];
  return [...menu.querySelectorAll<HTMLElement>("button:not([disabled])")];
}

function menuOpen(dialog: HTMLElement) {
  return menuButton(dialog)?.getAttribute("aria-expanded") === "true";
}

/** Opens the menu (or closes it), the focus on its first item. */
function toggleMenu(dialog: HTMLElement) {
  const button = menuButton(dialog);
  if (!button) return;
  const open = menuOpen(dialog);
  button.click();
  if (open) button.focus({ preventScroll: true });
  // Its items show once React drew the open menu.
  else queueMicrotask(() => menuItems(dialog)[0]?.focus());
}

/**
 * Esc, from the innermost: the message box is left (its Vim insert mode
 * takes the first), the menu or a task's page closes, the window last.
 * True when it was taken.
 */
export function companionEscape(
  event: KeyboardEvent,
  host: CompanionKeyHost,
): boolean {
  const { dialog } = host;
  const target = event.target instanceof HTMLElement ? event.target : null;
  const editor = target?.closest(".cm-editor") ?? null;
  // Vim's insert mode: its first Esc goes to normal mode.
  if (vimKeys() && editor && !editor.querySelector(".cm-scroller.cm-vimMode"))
    return false;
  if (target && dialog.contains(target) && isTypingTarget(target)) {
    // Out of the box, to the conversation's last line.
    const stops = companionStops(dialog);
    const last = stops[stops.length - 1];
    if (last) focusStop(last);
    else dialog.focus({ preventScroll: true });
    return true;
  }
  if (menuOpen(dialog)) {
    toggleMenu(dialog);
    return true;
  }
  const back = shownBody(dialog)?.querySelector<HTMLElement>(
    "[data-companion-back]",
  );
  if (back) {
    back.click();
    queueMicrotask(() => companionStops(dialog)[0]?.focus());
    return true;
  }
  host.onClose();
  return true;
}

/**
 * A key in the window, no field typed in, no modifier: true when the
 * window took it. Esc is companionEscape's.
 */
export function companionKey(
  event: KeyboardEvent,
  host: CompanionKeyHost,
  machine: KeyMachine,
): boolean {
  const { dialog } = host;
  if (event.ctrlKey || event.metaKey || event.altKey) return false;
  if (isTypingTarget(event.target)) return false;
  const key =
    event.key === "ArrowDown"
      ? "j"
      : event.key === "ArrowUp"
        ? "k"
        : event.key === "Home"
          ? "gg"
          : event.key === "End"
            ? "G"
            : event.key;
  // Enter on a control presses it, as the browser does.
  if (key === "Enter") {
    const target = event.target instanceof HTMLElement ? event.target : null;
    if (target?.matches("button, summary, a[href], input")) return false;
    const stops = companionStops(dialog);
    const stop = stops[stopOf(stops, target)];
    const primary = stop ? primaryOf(stop) : null;
    if (!primary) return false;
    primary.click();
    // A page opened: the cursor on its first control.
    queueMicrotask(() => {
      if (shownBody(dialog)?.querySelector(".companion-task-page"))
        companionStops(dialog)[0]?.focus();
    });
    return true;
  }
  // In the menu, j / k move through its items.
  const items = menuItems(dialog);
  const inMenu =
    event.target instanceof Element &&
    event.target.closest("#companion-panel-menu") !== null;
  if (inMenu && (key === "j" || key === "k")) {
    const at = items.indexOf(event.target as HTMLElement);
    const next =
      items[
        (at + (key === "j" ? 1 : -1) + items.length) % Math.max(items.length, 1)
      ];
    next?.focus();
    return true;
  }
  if (key === "gg" || key === "G") {
    const stops = companionStops(dialog);
    const stop = key === "gg" ? stops[0] : stops[stops.length - 1];
    if (stop) focusStop(stop);
    machine.reset();
    return true;
  }
  const result = machine.feed(key);
  if (result.type === "wait") return /^[0-9gzd]$/.test(key);
  const count = result.count ?? 1;
  switch (result.key) {
    case "j":
    case "k": {
      const stops = companionStops(dialog);
      if (!stops.length) return true;
      const at = stopOf(stops, document.activeElement);
      const step = result.key === "j" ? count : -count;
      // From nowhere: j the first, k the last.
      const next =
        at < 0
          ? result.key === "j"
            ? 0
            : stops.length - 1
          : Math.min(stops.length - 1, Math.max(0, at + step));
      focusStop(stops[next]);
      return true;
    }
    case "gg":
    case "G": {
      const stops = companionStops(dialog);
      const stop = result.key === "gg" ? stops[0] : stops[stops.length - 1];
      if (stop) focusStop(stop);
      return true;
    }
    case "zz":
    case "zt":
    case "zb": {
      // The selected one in the middle, at the top or the bottom.
      const stops = companionStops(dialog);
      const stop = stops[stopOf(stops, document.activeElement)];
      const body = shownBody(dialog);
      if (!stop || !body) return true;
      const scroller = scrollerOf(stop, body);
      const block =
        result.key === "zz" ? "center" : result.key === "zt" ? "start" : "end";
      scroller.scrollTop += placeOffset(stop, scroller, block);
      return true;
    }
    case "]":
    case "gt":
    case "[":
    case "gT": {
      const forward = result.key === "]" || result.key === "gt";
      const at = COMPANION_TAB_ORDER.indexOf(host.view as CompanionTab);
      const size = COMPANION_TAB_ORDER.length;
      const next =
        at < 0
          ? forward
            ? 0
            : size - 1
          : (at + (forward ? count : size - (count % size))) % size;
      host.setView(COMPANION_TAB_ORDER[next]);
      dialog.focus({ preventScroll: true });
      return true;
    }
    case "l": {
      // Into the chosen task's detail, beside the list.
      const detail = shownBody(dialog)?.querySelector<HTMLElement>(
        ".companion-task-detail:not(.companion-task-page)",
      );
      const first = detail?.querySelector<HTMLElement>(
        "button:not([disabled]), summary, input, a[href]",
      );
      if (!first) return false;
      first.focus();
      return true;
    }
    case "h": {
      // Back to the chosen row of the list.
      const row = shownBody(dialog)?.querySelector<HTMLElement>(
        ".companion-row-item.is-selected .companion-row",
      );
      if (!row) return false;
      row.focus();
      return true;
    }
    case "i":
    case "a":
    case "/":
      return host.focusComposer();
    case "m":
      toggleMenu(dialog);
      return true;
    case "?":
      host.toggleHelp();
      return true;
    default:
      return false;
  }
}
