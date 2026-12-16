import { inIsolatedChild } from "../testIsolated";
import { expect, test } from "bun:test";
import * as React from "react";

if (
  inIsolatedChild(
    import.meta.path,
    "the voice model setting in an isolated browser runtime",
    "ROAMGATE_VOICE_MODEL_DOM_TEST",
    20_000,
  )
) {
  test("the voice model is chosen among Claude Code's, Opus by default", async () => {
    const { Window } = await import("happy-dom");
    const browser = new Window({ url: "http://localhost/" });
    for (const [key, value] of Object.entries({
      window: browser,
      document: browser.document,
      navigator: browser.navigator,
      HTMLElement: browser.HTMLElement,
      Element: browser.Element,
      Node: browser.Node,
      localStorage: browser.localStorage,
      Event: browser.Event,
      MouseEvent: browser.MouseEvent,
      IS_REACT_ACT_ENVIRONMENT: true,
    }))
      Object.defineProperty(globalThis, key, {
        value,
        configurable: true,
        writable: true,
      });
    const synthesis = new browser.EventTarget();
    Object.assign(synthesis, { getVoices: () => [], cancel() {}, speak() {} });
    Object.defineProperty(browser, "speechSynthesis", {
      value: synthesis,
      configurable: true,
    });
    Object.defineProperty(browser, "SpeechSynthesisUtterance", {
      value: class {},
      configurable: true,
    });
    const library = {
      voices: [],
      kokoro: true,
      surprise: false,
      assignments: { all: "kokoro", languages: {} },
      can_clone: false,
    };
    const models = [
      { id: "opus", label: "Opus" },
      { id: "sonnet", label: "Sonnet" },
      { id: "haiku", label: "Haiku" },
    ];
    const posted: unknown[] = [];
    globalThis.fetch = (async (
      input: RequestInfo | URL,
      init?: RequestInit,
    ) => {
      const url = String(input);
      if (url === "/api/voice")
        return Response.json({
          available: true,
          speech_rate: 1,
          route: true,
          front: true,
          front_mode: "companion",
          front_model: "opus",
          front_models: models,
        });
      if (url === "/api/voice/voices") return Response.json(library);
      if (url === "/api/voice/settings") {
        const body = JSON.parse(String(init?.body)) as { front_model: string };
        posted.push(body);
        return Response.json({ front_model: body.front_model });
      }
      return new Response(null, { status: 404 });
    }) as typeof fetch;
    const { fetchVoiceAvailability } = await import("../voiceChat");
    await fetchVoiceAvailability();
    const { VoiceSettings } = await import("./VoiceSettings");
    const { createRoot } = await import("react-dom/client");
    const container = document.createElement("div");
    document.body.append(container);
    const root = createRoot(container);
    await React.act(async () => root.render(<VoiceSettings />));
    const select = () =>
      container.querySelector<HTMLSelectElement>("#voice-settings-voice-model");
    try {
      await React.act(async () => {
        for (let i = 0; i < 20 && !select(); i++)
          await new Promise((resolve) => setTimeout(resolve, 10));
      });
      expect(container.textContent).toContain("Voice model");
      expect(container.textContent).toContain(
        "The model that answers on calls; Opus by default.",
      );
      expect(select()?.value).toBe("opus");
      expect(
        [...(select()?.options ?? [])].map((option) => option.textContent),
      ).toEqual(["Opus (default)", "Sonnet", "Haiku"]);
      await React.act(async () => {
        const element = select();
        if (!element) return;
        element.value = "haiku";
        element.dispatchEvent(new Event("change", { bubbles: true }));
        for (let i = 0; i < 20 && posted.length === 0; i++)
          await new Promise((resolve) => setTimeout(resolve, 10));
      });
      expect(posted).toEqual([{ front_model: "haiku" }]);
      expect(select()?.value).toBe("haiku");
    } finally {
      await React.act(async () => root.unmount());
      await browser.happyDOM.close();
    }
  });
}
