import { expect, mock, test } from "bun:test";
import * as React from "react";
import { inIsolatedChild } from "../testIsolated";

if (
  inIsolatedChild(
    import.meta.path,
    "the round Send or call button while a phone keyboard composes, in an isolated DOM runtime",
    "ROAMGATE_COMPOSER_ROUND_SEND_DOM_TEST",
    30_000,
  )
) {
  test("text being composed makes the round button Send, and sending it never starts a call", async () => {
    const { Window } = await import("happy-dom");
    const browser = new Window({ url: "http://localhost/" });
    for (const [key, value] of Object.entries({
      window: browser,
      document: browser.document,
      navigator: browser.navigator,
      HTMLElement: browser.HTMLElement,
      Element: browser.Element,
      Node: browser.Node,
      Text: browser.Text,
      Event: browser.Event,
      KeyboardEvent: browser.KeyboardEvent,
      MutationObserver: browser.MutationObserver,
      getSelection: () => browser.getSelection(),
      requestAnimationFrame: (callback: FrameRequestCallback) =>
        setTimeout(() => callback(0), 0),
      cancelAnimationFrame: (id: number) => clearTimeout(id),
      IS_REACT_ACT_ENVIRONMENT: true,
      matchMedia: () => ({ matches: false }),
      localStorage: browser.localStorage,
      sessionStorage: browser.sessionStorage,
    }))
      Object.defineProperty(globalThis, key, {
        value,
        configurable: true,
        writable: true,
      });
    const { terminalComposerDraftKey } = await import("../terminalComposer");
    const { AgentHistoryComposer } = await import("./AgentHistoryComposer");
    const { createRoot } = await import("react-dom/client");
    const container = document.createElement("div");
    document.body.append(container);
    const root = createRoot(container);
    const onToggle = mock(() => {});
    const onSend = mock<(text: string) => Promise<void>>(async () => {});
    const draftKey = terminalComposerDraftKey("local", 1, "pane-round");
    await React.act(async () =>
      root.render(
        <AgentHistoryComposer
          draftKey={draftKey}
          agent="companion"
          status="idle"
          onSend={onSend}
          onError={() => {}}
          vimKeys={false}
          roundSend
          voice={{
            listen: true,
            state: "off",
            level: 0,
            muted: false,
            held: [],
            onSendHeld: () => {},
            onDropHeld: () => {},
            onToggle,
            onToggleMute: () => {},
          }}
        />,
      ),
    );
    const input = () => container.querySelector("textarea")!;
    const call = () =>
      container.querySelector<HTMLButtonElement>(
        ".agent-history-composer-call",
      );
    const sendButton = () =>
      container.querySelector<HTMLButtonElement>(
        ".agent-history-composer-send",
      );
    const fill = (text: string) =>
      React.act(async () => {
        Object.getOwnPropertyDescriptor(
          browser.HTMLTextAreaElement.prototype,
          "value",
        )!.set!.call(input(), text);
        input().dispatchEvent(new window.Event("input", { bubbles: true }));
      });
    const composition = (type: string) =>
      React.act(async () => {
        input().dispatchEvent(
          new browser.CompositionEvent(type, {
            bubbles: true,
          }) as unknown as Event,
        );
      });
    const settle = () =>
      React.act(async () => {
        await new Promise((resolve) => setTimeout(resolve, 20));
      });
    try {
      // An empty box: the round button is the call.
      expect(call()).not.toBeNull();
      expect(sendButton()).toBeNull();

      // Android's keyboard keeps the word in a composition while it is
      // typed: the round button is Send all along, never the call.
      await composition("compositionstart");
      await fill("bonj");
      expect(call()).toBeNull();
      expect(sendButton()).not.toBeNull();
      expect(sendButton()!.disabled).toBe(false);

      // Enter while composing commits the word, sends nothing yet.
      await React.act(async () => {
        input().dispatchEvent(
          new browser.KeyboardEvent("keydown", {
            key: "Enter",
            bubbles: true,
            isComposing: true,
          }) as unknown as Event,
        );
      });
      expect(onSend).not.toHaveBeenCalled();

      // Send pressed mid-word: no call; it waits for the composition's
      // end, then sends the committed text.
      await React.act(async () => {
        sendButton()!.click();
      });
      expect(onToggle).not.toHaveBeenCalled();
      expect(onSend).not.toHaveBeenCalled();
      await fill("bonjour");
      await composition("compositionend");
      await settle();
      expect(onToggle).not.toHaveBeenCalled();
      expect(onSend).toHaveBeenCalledTimes(1);
      expect(onSend.mock.calls[0]?.[0]).toBe("bonjour");

      // A keyboard that never ends its composition: the send still goes.
      await composition("compositionstart");
      await fill("salut");
      await React.act(async () => {
        sendButton()!.click();
      });
      await React.act(async () => {
        await new Promise((resolve) => setTimeout(resolve, 450));
      });
      await settle();
      expect(onSend).toHaveBeenCalledTimes(2);
      expect(onSend.mock.calls[1]?.[0]).toBe("salut");
      expect(onToggle).not.toHaveBeenCalled();
    } finally {
      await React.act(async () => root.unmount());
    }
  });
}
