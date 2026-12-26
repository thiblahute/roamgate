import { inIsolatedChild } from "../testIsolated";
import { expect, test } from "bun:test";
import * as React from "react";
import type { EndpointField } from "./EndpointSettings";

if (
  inIsolatedChild(
    import.meta.path,
    "endpoint settings in an isolated browser runtime",
    "ROAMGATE_ENDPOINT_SETTINGS_DOM_TEST",
    20_000,
  )
) {
  const { Window } = await import("happy-dom");
  const browser = new Window({ url: "http://localhost/" });
  for (const [key, value] of Object.entries({
    window: browser,
    document: browser.document,
    navigator: browser.navigator,
    HTMLElement: browser.HTMLElement,
    HTMLInputElement: browser.HTMLInputElement,
    Element: browser.Element,
    Node: browser.Node,
    Event: browser.Event,
    FocusEvent: browser.FocusEvent,
    MouseEvent: browser.MouseEvent,
    KeyboardEvent: browser.KeyboardEvent,
    IS_REACT_ACT_ENVIRONMENT: true,
  }))
    Object.defineProperty(globalThis, key, {
      value,
      configurable: true,
      writable: true,
    });
  const { EndpointSettings, parseEndpointSettings } = await import(
    "./EndpointSettings"
  );
  const { createRoot } = await import("react-dom/client");

  const FIELDS: EndpointField[] = [
    {
      key: "cache.enabled",
      label: "Cache answers",
      type: "bool",
      value: true,
      help: "Off: every request is sent upstream.",
    },
    {
      key: "retry.wait_minutes",
      label: "Wait before a retry",
      type: "number",
      value: 30,
      min: 0,
      max: 600,
      unit: "min",
    },
  ];

  /** A client whose endpoint answers `answer` and records each change. */
  function fakeClient(answer: () => unknown) {
    const calls: { method: string; params: unknown }[] = [];
    let fields = FIELDS.map((field) => ({ ...field })) as EndpointField[];
    return {
      calls,
      client: {
        isCurrent: () => true,
        call: async (method: string, params?: Record<string, unknown>) => {
          calls.push({ method, params });
          if (method === "settings.profiles.endpoint_settings.get")
            return answer() ?? { state: "ok", fields };
          const values = (params?.values ?? {}) as Record<string, unknown>;
          if ("refused" in values)
            return { state: "ok", fields, error: "Not now" };
          fields = fields.map((field) =>
            field.key in values
              ? ({ ...field, value: values[field.key] } as EndpointField)
              : field,
          );
          return { state: "ok", fields };
        },
      },
    };
  }

  async function mount(element: React.ReactElement) {
    const container = document.createElement("div");
    document.body.append(container);
    const root = createRoot(container);
    await React.act(async () => root.render(element));
    await React.act(async () => {
      for (let i = 0; i < 50; i++)
        await new Promise((resolve) => setTimeout(resolve, 5));
    });
    return { container, root };
  }

  test("draws the endpoint's fields and sends a change as {key: value}", async () => {
    const { client, calls } = fakeClient(() => undefined);
    const { container, root } = await mount(
      <EndpointSettings
        client={client}
        profile="Gateway"
        endpoint="http://127.0.0.1:1"
      />,
    );
    try {
      const text = container.textContent ?? "";
      expect(text).toContain("Cache answers");
      expect(text).toContain("Off: every request is sent");
      expect(text).toContain("Wait before a retry");
      expect(text).toContain("min");
      expect(calls[0]).toEqual({
        method: "settings.profiles.endpoint_settings.get",
        params: { name: "Gateway" },
      });
      const toggle = container.querySelector<HTMLButtonElement>(
        "button[role=switch]",
      )!;
      expect(toggle.getAttribute("aria-checked")).toBe("true");
      await React.act(async () => toggle.click());
      expect(calls[1]).toEqual({
        method: "settings.profiles.endpoint_settings.update",
        params: { name: "Gateway", values: { "cache.enabled": false } },
      });
      expect(
        container
          .querySelector("button[role=switch]")!
          .getAttribute("aria-checked"),
      ).toBe("false");
      const input =
        container.querySelector<HTMLInputElement>("input[type=number]")!;
      expect(input.value).toBe("30");
      expect(input.max).toBe("600");
      await React.act(async () => {
        input.value = "45";
        input.dispatchEvent(new browser.FocusEvent("blur") as never);
        input.dispatchEvent(
          new browser.FocusEvent("focusout", { bubbles: true }) as never,
        );
      });
      expect(calls[2]).toEqual({
        method: "settings.profiles.endpoint_settings.update",
        params: {
          name: "Gateway",
          values: { "retry.wait_minutes": 45 },
        },
      });
      expect(calls).toHaveLength(3);
    } finally {
      await React.act(async () => root.unmount());
    }
  });

  test("shows the endpoint's refusal of a change", async () => {
    const { client } = fakeClient(() => ({
      state: "ok",
      fields: [{ key: "refused", label: "Refused", type: "bool", value: true }],
    }));
    const { container, root } = await mount(
      <EndpointSettings client={client} profile="Gw" endpoint="http://x" />,
    );
    try {
      await React.act(async () =>
        container
          .querySelector<HTMLButtonElement>("button[role=switch]")!
          .click(),
      );
      expect(container.querySelector("[role=alert]")?.textContent).toBe(
        "Not now",
      );
    } finally {
      await React.act(async () => root.unmount());
    }
  });

  test("draws nothing without settings, a quiet line once unreachable", async () => {
    const none = await mount(
      <EndpointSettings
        client={fakeClient(() => ({ state: "none" })).client}
        profile="Plain"
        endpoint="http://x"
      />,
    );
    expect(none.container.innerHTML).toBe("");
    await React.act(async () => none.root.unmount());
    const silent = await mount(
      <EndpointSettings
        client={fakeClient(() => ({ state: "unreachable" })).client}
        profile="Gw"
        endpoint="http://x"
      />,
    );
    expect(silent.container.textContent).toBe("Endpoint unreachable");
    await React.act(async () => silent.root.unmount());
  });

  test("reads only the fields the server sends", () => {
    expect(
      parseEndpointSettings({
        state: "ok",
        fields: [
          { key: "a", label: "A", type: "bool", value: true },
          { key: "b", label: "B", type: "bool", value: "yes" },
          { key: "c", label: "C", type: "color", value: "#fff" },
        ],
      }),
    ).toEqual({
      state: "ok",
      fields: [{ key: "a", label: "A", type: "bool", value: true }],
    });
    expect(parseEndpointSettings({ state: "odd", fields: [] })).toEqual({
      state: "none",
      fields: [],
    });
  });
}
