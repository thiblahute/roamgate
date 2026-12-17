import { afterEach, expect, test } from "bun:test";
import { Window } from "happy-dom";
import { observeClampedPopover } from "./contextMenuPosition";

// The attach menu over a round box's + button: laid out by CSS beside
// the button, it is moved back inside the viewport where it would cross
// an edge (the phone's left edge, the keyboard's top).
const saved = {
  window: globalThis.window,
  document: globalThis.document,
};

afterEach(() => {
  globalThis.window = saved.window;
  globalThis.document = saved.document;
});

function popoverAt(rect: {
  left: number;
  top: number;
  width: number;
  height: number;
}) {
  const window = new Window({ width: 390, height: 844 });
  globalThis.window = window as unknown as typeof globalThis.window;
  globalThis.document = window.document as unknown as Document;
  const created = window.document.createElement("div");
  window.document.body.appendChild(created);
  const popover = created as unknown as HTMLElement;
  popover.getBoundingClientRect = () =>
    ({
      ...rect,
      right: rect.left + rect.width,
      bottom: rect.top + rect.height,
      x: rect.left,
      y: rect.top,
      toJSON: () => ({}),
    }) as DOMRect;
  return { window, popover };
}

test("a menu opening leftward off the phone's left edge is moved back in", () => {
  // The + at x=18 with the menu right-aligned to it: 160px wide, from -126.
  const { popover } = popoverAt({
    left: -126,
    top: 690,
    width: 160,
    height: 130,
  });
  const stop = observeClampedPopover(popover);
  expect(popover.style.transform).toBe("translate(134px, 0px)");
  stop();
});

test("a menu that fits is left where CSS put it", () => {
  const { popover } = popoverAt({
    left: 18,
    top: 690,
    width: 160,
    height: 130,
  });
  const stop = observeClampedPopover(popover);
  expect(popover.style.transform).toBe("");
  stop();
});

test("a menu under a shrunk visual viewport (the keyboard) is moved up", () => {
  const { window, popover } = popoverAt({
    left: 18,
    top: 430,
    width: 160,
    height: 130,
  });
  Object.defineProperty(window, "visualViewport", {
    value: Object.assign(new window.EventTarget(), { width: 390, height: 500 }),
    configurable: true,
  });
  const stop = observeClampedPopover(popover);
  expect(popover.style.transform).toBe("translate(0px, -68px)");
  stop();
});
