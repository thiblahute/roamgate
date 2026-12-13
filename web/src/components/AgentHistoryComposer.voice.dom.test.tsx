import { inIsolatedChild } from "../testIsolated";
import { expect, mock, test } from "bun:test";
import * as React from "react";

if (
  inIsolatedChild(
    import.meta.path,
    "the message box's Dictate and call buttons in an isolated DOM runtime",
    "ROAMGATE_COMPOSER_VOICE_DOM_TEST",
    30_000,
  )
) {
  test("the microphone on the box dictates, the call button beside it calls, neither during a call", async () => {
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
    // The voice socket is not there: Dictate's start and finish are stubs.
    let finished: Promise<{ text: string; cleaned: boolean }> = Promise.resolve(
      { text: "hello there", cleaned: true },
    );
    const finish = mock(() => finished);
    const cancelled = mock(() => {});
    const startDictation = mock(
      async (_target: unknown, onHeard: (text: string) => void) => {
        onHeard("hello there um");
        return { finish, cancel: cancelled };
      },
    );
    const real = await import("../dictation");
    mock.module("../dictation", () => ({ ...real, startDictation }));
    const { readTerminalComposerDraft, terminalComposerDraftKey } =
      await import("../terminalComposer");
    const { AgentHistoryComposer } = await import("./AgentHistoryComposer");
    const { createRoot } = await import("react-dom/client");
    const container = document.createElement("div");
    document.body.append(container);
    const root = createRoot(container);
    const onToggle = mock(() => {});
    const onSend = mock<(text: string) => Promise<void>>(async () => {});
    const draftKey = terminalComposerDraftKey("local", 1, "pane-voice");
    const render = (state: "off" | "listening", listen = true) =>
      React.act(async () =>
        root.render(
          <AgentHistoryComposer
            draftKey={draftKey}
            agent="claude"
            status="idle"
            onSend={onSend}
            onUploadImage={async () => ""}
            onError={() => {}}
            vimKeys={false}
            voice={{
              listen,
              state,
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
    const click = (button: HTMLButtonElement) =>
      React.act(async () => {
        button.click();
      });
    const dictate = () =>
      container.querySelector<HTMLButtonElement>(
        ".agent-history-composer-inline .agent-history-composer-dictate",
      );
    const call = () =>
      container.querySelector<HTMLButtonElement>(
        ".agent-history-composer-inline .agent-history-composer-call",
      );
    try {
      await render("off");
      // On the box: Dictate, a microphone; beside it: the call.
      expect(dictate()?.title).toBe("Dictate");
      expect(dictate()?.querySelector(".lucide-mic")).not.toBeNull();
      expect(call()?.getAttribute("aria-label")).toBe(
        "Start a voice call with the agent",
      );
      expect(call()?.querySelector(".lucide-phone-call")).not.toBeNull();
      // On the box, just before the microphone, not ahead of the box: the
      // box keeps its width, and the call is where the voice controls are.
      expect(
        container.querySelector(
          ".agent-history-composer-row > .agent-history-composer-voice",
        ),
      ).toBeNull();
      expect(call()?.nextElementSibling).toBe(dictate());
      const field = container.querySelector<HTMLElement>(
        ".agent-history-composer-field",
      )!;
      expect(field.classList.contains("has-call")).toBe(true);
      // The text keeps clear of both buttons.
      expect(field.style.getPropertyValue("--composer-inline-buttons")).toBe(
        "2",
      );
      // Nothing else listens: no second dictate or call button.
      expect(
        container.querySelectorAll(".agent-history-composer-dictate").length,
      ).toBe(1);
      expect(
        container.querySelectorAll(".agent-history-composer-voice").length,
      ).toBe(2);

      // The microphone dictates: the words as heard, then the cleaned text
      // in the box, never a call.
      await click(dictate()!);
      expect(startDictation).toHaveBeenCalledTimes(1);
      expect(
        container.querySelector(".agent-history-composer-dictation")
          ?.textContent,
      ).toContain("hello there um");
      expect(dictate()?.getAttribute("aria-pressed")).toBe("true");
      await click(dictate()!);
      expect(finish).toHaveBeenCalledTimes(1);
      expect(readTerminalComposerDraft(draftKey)).toBe("hello there");
      expect(onToggle).not.toHaveBeenCalled();

      // The text in, the microphone is Send: tapped, the message goes, as
      // with the box's Send, and the microphone is back.
      expect(dictate()?.getAttribute("aria-label")).toBe("Send");
      expect(dictate()?.querySelector(".lucide-send")).not.toBeNull();
      expect(dictate()?.querySelector(".lucide-mic")).toBeNull();
      expect(onSend).not.toHaveBeenCalled();
      await click(dictate()!);
      expect(onSend).toHaveBeenCalledTimes(1);
      expect(onSend.mock.calls[0]?.[0]).toBe("hello there");
      expect(readTerminalComposerDraft(draftKey)).toBe("");
      expect(dictate()?.title).toBe("Dictate");
      expect(dictate()?.querySelector(".lucide-mic")).not.toBeNull();

      // Typed over, the dictated text is no longer as it was put: the
      // microphone stays a microphone.
      await click(dictate()!);
      await click(dictate()!);
      expect(dictate()?.getAttribute("aria-label")).toBe("Send");
      const textarea = container.querySelector<HTMLTextAreaElement>(
        ".agent-history-composer-field textarea",
      )!;
      await React.act(async () => {
        Object.getOwnPropertyDescriptor(
          Object.getPrototypeOf(textarea),
          "value",
        )?.set?.call(textarea, "hello there, and more");
        textarea.dispatchEvent(new Event("input", { bubbles: true }));
      });
      expect(readTerminalComposerDraft(draftKey)).toBe("hello there, and more");
      expect(dictate()?.title).toBe("Dictate");
      expect(onSend).toHaveBeenCalledTimes(1);
      await React.act(async () => {
        Object.getOwnPropertyDescriptor(
          Object.getPrototypeOf(textarea),
          "value",
        )?.set?.call(textarea, "");
        textarea.dispatchEvent(new Event("input", { bubbles: true }));
      });

      // In the Android app: it is told while the page dictates, and its
      // back gesture cancels the dictation, nothing typed.
      const dictating = mock<(on: boolean) => void>(() => {});
      (window as unknown as { RoamgateApp: unknown }).RoamgateApp = {
        dictating,
      };
      const back = () => {
        const event = new Event("roamgate:cancel-dictation", {
          cancelable: true,
        });
        window.dispatchEvent(event);
        return event.defaultPrevented;
      };
      await click(dictate()!);
      expect(dictating.mock.calls).toEqual([[true]]);
      let handled = false;
      await React.act(async () => {
        handled = back();
      });
      expect(handled).toBe(true);
      expect(cancelled).toHaveBeenCalledTimes(1);
      expect(dictating.mock.calls).toEqual([[true], [false]]);
      expect(
        container.querySelector(".agent-history-composer-dictation"),
      ).toBeNull();
      expect(dictate()?.title).toBe("Dictate");
      expect(readTerminalComposerDraft(draftKey)).toBe("");
      // Not dictating: back is the app's (it goes back).
      expect(back()).toBe(false);

      // Cancelled while it is cleaned: its text never comes in.
      let clean: (said: { text: string; cleaned: boolean }) => void = () => {};
      finished = new Promise((resolve) => {
        clean = resolve;
      });
      await click(dictate()!);
      await click(dictate()!);
      expect(dictate()?.disabled).toBe(true);
      await React.act(async () => {
        handled = back();
      });
      expect(handled).toBe(true);
      await React.act(async () => {
        clean({ text: "too late", cleaned: true });
      });
      expect(readTerminalComposerDraft(draftKey)).toBe("");
      expect(dictate()?.title).toBe("Dictate");
      expect(dictating.mock.calls).toEqual([[true], [false], [true], [false]]);
      delete (window as unknown as { RoamgateApp?: unknown }).RoamgateApp;
      finished = Promise.resolve({ text: "hello there", cleaned: true });

      // The call button starts the call.
      const dictations = startDictation.mock.calls.length;
      await click(call()!);
      expect(onToggle).toHaveBeenCalledTimes(1);
      expect(startDictation).toHaveBeenCalledTimes(dictations);

      // During a call: neither; the call is controlled from over the chat.
      await render("listening");
      expect(dictate()).toBeNull();
      expect(call()).toBeNull();

      // Without a voice engine: no Dictate, and the call says why not.
      await render("off", false);
      expect(dictate()).toBeNull();
      expect(call()?.classList.contains("is-unavailable")).toBe(true);
      expect(call()?.title).toBe(
        "Voice calls cannot listen: the server has no voice engine",
      );
    } finally {
      await React.act(async () => root.unmount());
      container.remove();
    }
  });
}
