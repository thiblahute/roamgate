/*
 * Placing a stop in its scroller, as Vim's zz / zt / zb do: the threads'
 * keys (useThreadKeys) and the companion's window (companionPanelKeys).
 */

/** Whether `element` scrolls vertically (overflow auto or scroll). */
export const scrolls = (element: HTMLElement) => {
  const overflow = getComputedStyle(element).overflowY;
  return overflow === "auto" || overflow === "scroll";
};

/**
 * The scroller `stop` is placed in: the outermost one from it up to the
 * list (the list itself in a chat, the Markdown's in the Files preview,
 * not a code block's), or the list when none scrolls.
 */
export function scrollerOf(stop: HTMLElement, list: HTMLElement): HTMLElement {
  let found: HTMLElement | null = null;
  for (
    let element: HTMLElement | null = stop.parentElement;
    element;
    element = element === list ? null : element.parentElement
  )
    if (scrolls(element)) found = element;
  return found ?? list;
}

/** The nearest scroller around `list`, out of it. */
export function outerScrollerOf(list: HTMLElement): HTMLElement | null {
  for (
    let element = list.parentElement;
    element;
    element = element.parentElement
  )
    if (scrolls(element)) return element;
  return null;
}

/** How far `scroller` scrolls to put `stop` at its top, middle or bottom. */
export function placeOffset(
  stop: HTMLElement,
  scroller: HTMLElement,
  block: "start" | "center" | "end",
): number {
  const box = stop.getBoundingClientRect();
  const view = scroller.getBoundingClientRect();
  const top = box.top - view.top - scroller.clientTop;
  const room = scroller.clientHeight - box.height;
  return block === "start"
    ? top
    : block === "center"
      ? top - room / 2
      : top - room;
}
