import { inIsolatedChild } from "../testIsolated";
import { expect, test } from "bun:test";

if (
  inIsolatedChild(
    import.meta.path,
    "the companion window's keys in an isolated browser runtime",
    "ROAMGATE_COMPANION_PANEL_KEYS_DOM_TEST",
    30_000,
  )
) {
  /** A browser for React to render in, as the page's globals. */
  async function installBrowser() {
    const { Window } = await import("happy-dom");
    // A phone-sized window: the tab bar at its foot (a wide one shows the
    // nav and the three panes, CompanionTasks.dom.test.tsx).
    const browser = new Window({ url: "http://localhost/", width: 600 });
    for (const [key, value] of Object.entries({
      window: browser,
      document: browser.document,
      navigator: browser.navigator,
      HTMLElement: browser.HTMLElement,
      Element: browser.Element,
      Node: browser.Node,
      NodeFilter: browser.NodeFilter,
      localStorage: browser.localStorage,
      sessionStorage: browser.sessionStorage,
      MutationObserver: browser.MutationObserver,
      Event: browser.Event,
      KeyboardEvent: browser.KeyboardEvent,
      Text: browser.Text,
      DOMParser: browser.DOMParser,
      getSelection: () => browser.getSelection(),
      getComputedStyle: browser.getComputedStyle.bind(browser),
      IS_REACT_ACT_ENVIRONMENT: true,
      requestAnimationFrame: browser.requestAnimationFrame.bind(browser),
      cancelAnimationFrame: browser.cancelAnimationFrame.bind(browser),
      // The ? list's search (cmdk) watches its size.
      ResizeObserver: class {
        observe() {}
        unobserve() {}
        disconnect() {}
      },
    }))
      Object.defineProperty(globalThis, key, {
        value,
        configurable: true,
        writable: true,
      });
    return browser;
  }

  test("the window moves, opens, switches tabs and leaves the box by key", async () => {
    await installBrowser();
    const React = await import("react");
    const { act } = React;
    const { createRoot } = await import("react-dom/client");
    const companion = await import("../companionCall");
    const { setVoiceFronting } = await import("../voiceFrontFlag");
    const { CompanionPanel } = await import("./CompanionPanel");
    const { setVimKeys } = await import("../vimKeys");
    const settle = () => new Promise((resolve) => setTimeout(resolve, 30));
    // A plain message box: with Vim keys, its insert mode takes the first
    // Esc and normal mode's leaves the box, as this one does.
    setVimKeys(false);

    setVoiceFronting(true);
    companion.setCompanionControls({
      toggleMute: () => {},
      tap: () => {},
      sendNow: () => {},
    });
    const host = document.createElement("div");
    document.body.append(host);
    const root = createRoot(host);
    let closed = 0;
    await act(async () => {
      companion.startCompanionCall();
      companion.logCompanion({ kind: "heard", text: "Un." });
      companion.logCompanion({ kind: "said", text: "Deux." });
      companion.logCompanion({
        kind: "job",
        session: "local/p1",
        label: "roamgate",
        words: "Trois.",
        status: "answered",
      });
      root.render(
        <CompanionPanel
          onClose={() => {
            closed += 1;
          }}
        />,
      );
    });
    // The window takes the focus for a moment as it opens (dialogFocus.ts).
    await act(() => new Promise((resolve) => setTimeout(resolve, 250)));
    const panel = document.querySelector<HTMLElement>(".companion-panel")!;
    const press = async (
      key: string,
      init: Partial<KeyboardEventInit> = {},
    ) => {
      const target =
        (document.activeElement as HTMLElement | null) ?? document.body;
      await act(async () => {
        target.dispatchEvent(
          new KeyboardEvent("keydown", {
            key,
            bubbles: true,
            cancelable: true,
            ...init,
          }),
        );
        await settle();
      });
    };
    const lines = () => [
      ...panel.querySelectorAll<HTMLElement>(".companion-panel-log > li"),
    ];
    const tab = (label: string) =>
      panel.querySelector<HTMLButtonElement>(
        `.companion-panel-tabs button[aria-label^="${label}"]`,
      )!;

    // j / k go line to line, G to the last; the cursor is the focus.
    (panel as HTMLElement).focus();
    await press("j");
    expect(document.activeElement).toBe(lines()[0]);
    await press("j");
    expect(document.activeElement).toBe(lines()[1]);
    await press("ArrowUp");
    expect(document.activeElement).toBe(lines()[0]);
    await press("G", { shiftKey: true });
    const job = lines()[lines().length - 1]!;
    expect(document.activeElement).toBe(job);
    expect(job.classList.contains("companion-panel-job")).toBe(true);

    // zz / zt / zb place the selected line in the middle, top, bottom
    // (scrollPlace.ts): no layout here, so the boxes are given.
    const body = panel.querySelector<HTMLElement>(
      ".companion-panel-body:not([hidden])",
    )!;
    let scrolled = 0;
    Object.defineProperties(body, {
      clientHeight: { configurable: true, get: () => 200 },
      clientTop: { configurable: true, get: () => 0 },
      scrollTop: {
        configurable: true,
        get: () => scrolled,
        set: (top: number) => {
          scrolled = top;
        },
      },
    });
    const rect = (top: number, height: number) => () =>
      ({ top, height, bottom: top + height }) as DOMRect;
    body.getBoundingClientRect = rect(100, 200);
    job.getBoundingClientRect = rect(500, 50);
    for (const [keys, expected] of [
      ["zz", 325],
      ["zt", 400],
      ["zb", 250],
    ] as const) {
      scrolled = 0;
      for (const key of keys) await press(key);
      expect(scrolled).toBe(expected);
      expect(document.activeElement).toBe(job);
    }

    // Enter opens what the line folds.
    const fold = job.querySelector("details")!;
    expect(fold.open).toBe(false);
    await press("Enter");
    expect(fold.open).toBe(true);

    // ] and [ switch the tabs.
    expect(tab("Chat").getAttribute("aria-pressed")).toBe("true");
    await press("]");
    expect(tab("Tasks").getAttribute("aria-pressed")).toBe("true");
    await press("]");
    expect(tab("Make").getAttribute("aria-pressed")).toBe("true");
    await press("[");
    await press("[");
    expect(tab("Chat").getAttribute("aria-pressed")).toBe("true");

    // i writes in the box; Esc leaves it, the window stays.
    await press("i");
    await act(settle);
    const box = panel.querySelector(
      ".companion-panel-composer textarea, .companion-panel-composer [contenteditable='true']",
    );
    expect(box).not.toBeNull();
    expect(document.activeElement).toBe(box);
    // In the box, j is a letter.
    await press("j");
    expect(document.activeElement).toBe(box);
    await press("Escape");
    expect(closed).toBe(0);
    expect(lines()).toContain(document.activeElement as HTMLElement);

    // m opens the menu on its first item; j moves; Esc closes it.
    await press("m");
    const menu = panel.querySelector<HTMLElement>("#companion-panel-menu")!;
    expect(menu.hidden).toBe(false);
    const items = [...menu.querySelectorAll("button")];
    expect(document.activeElement).toBe(items[0]);
    await press("j");
    expect(document.activeElement).toBe(items[1]);
    await press("Escape");
    expect(menu.hidden).toBe(true);
    expect(closed).toBe(0);

    // ? lists the keys.
    await press("?", { shiftKey: true });
    expect(document.body.textContent).toContain("the next view");

    root.unmount();
  });

  test("Esc with nothing selected and the window's shortcut close it", async () => {
    await installBrowser();
    const React = await import("react");
    const { act } = React;
    const { createRoot } = await import("react-dom/client");
    const { setVoiceFronting } = await import("../voiceFrontFlag");
    const { CompanionPanel } = await import("./CompanionPanel");
    setVoiceFronting(true);
    const host = document.createElement("div");
    document.body.append(host);
    const root = createRoot(host);
    let closed = 0;
    await act(async () => {
      root.render(
        <CompanionPanel
          onClose={() => {
            closed += 1;
          }}
        />,
      );
    });
    const panel = document.querySelector<HTMLElement>(".companion-panel")!;
    panel.focus();
    const fire = async (init: KeyboardEventInit) =>
      act(async () => {
        panel.dispatchEvent(
          new KeyboardEvent("keydown", {
            bubbles: true,
            cancelable: true,
            ...init,
          }),
        );
      });
    await fire({ key: "Escape" });
    expect(closed).toBe(1);
    // Alt+C, the shortcut that opened it, closes it too.
    await fire({ key: "c", code: "KeyC", altKey: true });
    expect(closed).toBe(2);
    root.unmount();
  });
}
