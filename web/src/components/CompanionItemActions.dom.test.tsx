import { inIsolatedChild } from "../testIsolated";
import { expect, mock, test } from "bun:test";

if (
  inIsolatedChild(
    import.meta.path,
    "a board item opens in the Companion as a task: its actions on top, its thread, a reply box",
    "ROAMGATE_COMPANION_ITEM_ACTIONS_DOM_TEST",
    30_000,
  )
) {
  test("an item with no ask: Fait, Ignorer, Rouvrir; one with an ask: its answers; its comments and a reply box to the companion", async () => {
    const { installTestDom } = await import("../testDom");
    installTestDom();
    const calls: [string, Record<string, unknown>][] = [];
    const posted: [string, string][] = [];
    const work = await import("../work");
    mock.module("../work", () => ({
      ...work,
      workCall: async (method: string, params: Record<string, unknown>) => {
        calls.push([method, params]);
        return {};
      },
    }));
    const threads = await import("./WorkItemThreads");
    mock.module("./WorkItemThreads", () => ({
      ...threads,
      postWorkItemComment: async (item: string, text: string) => {
        posted.push([item, text]);
      },
      useWorkItemThreads: () => ({ threads: [] }),
      // The item's comments as its Work detail draws them.
      WorkThreadList: (props: { item: string }) => (
        <p data-thread-of={props.item}>Le centre a confirmé 10 h.</p>
      ),
      WorkDescription: () => null,
    }));
    const React = await import("react");
    const { act } = React;
    const { createRoot } = await import("react-dom/client");
    const { companionLabels } = await import("../companionLabels");
    const { CompanionItemActions, CompanionItemThread } = await import(
      "./CompanionTasks"
    );
    const words = companionLabels("French");
    const item = {
      id: "fe5c73652dba623a",
      project: "life",
      title: "Psy de Simon mardi 22 déc. à 10 h au centre USS",
      state: "open",
      tags: [],
      links: [],
      createdAt: "2026-12-16T13:49:00Z",
      updatedAt: "2026-12-16T13:49:00Z",
      by: "agent",
    } as never;
    const host = document.createElement("div");
    document.body.append(host);
    const root = createRoot(host);
    const notes: (string | null)[] = [];
    const show = (shown: unknown) =>
      act(async () => {
        root.render(
          <>
            <CompanionItemActions
              item={shown as never}
              words={words}
              onNote={(note) => notes.push(note)}
            />
            <CompanionItemThread
              item={shown as never}
              owner="Compagnon"
              words={words}
              onNote={(note) => notes.push(note)}
            />
          </>,
        );
      });
    const button = (text: string) =>
      [...host.querySelectorAll<HTMLButtonElement>("button")].find(
        (each) => each.textContent?.trim() === text,
      );
    const settle = () =>
      act(async () => {
        await new Promise((resolve) => setTimeout(resolve, 0));
      });
    try {
      await show(item);
      expect(button("Ouvrir dans le tableau life")).toBeDefined();
      expect(
        host.querySelector('[data-thread-of="fe5c73652dba623a"]')?.textContent,
      ).toBe("Le centre a confirmé 10 h.");
      await act(async () => button("Fait")!.click());
      expect(calls).toEqual([["done", { item: "fe5c73652dba623a" }]]);

      // Ignorer tells the owner why, then closes it.
      await act(async () => button("Ignorer")!.click());
      await settle();
      expect(posted).toEqual([["fe5c73652dba623a", "Ignoré : rien à faire."]]);
      expect(calls[calls.length - 1]).toEqual([
        "done",
        { item: "fe5c73652dba623a" },
      ]);

      // The reply box at the bottom reaches the companion.
      const input = host.querySelector<HTMLInputElement>(
        ".companion-task-steer input",
      )!;
      expect(input.placeholder).toBe("Un mot pour Compagnon sur cette tâche");
      await act(async () => {
        const set = Object.getOwnPropertyDescriptor(
          window.HTMLInputElement.prototype,
          "value",
        )!.set!;
        set.call(input, "C'est fait, mais à 11 h");
        input.dispatchEvent(new window.Event("input", { bubbles: true }));
      });
      await act(async () =>
        host
          .querySelector<HTMLFormElement>(".companion-task-steer")!
          .requestSubmit(),
      );
      await settle();
      expect(posted[posted.length - 1]).toEqual([
        "fe5c73652dba623a",
        "C'est fait, mais à 11 h",
      ]);
      expect(notes[notes.length - 1]).toBe("Envoyé à Compagnon.");

      await show({ ...(item as object), state: "done" });
      expect(button("Fait")).toBeUndefined();
      await act(async () => button("Rouvrir")!.click());
      expect(calls[calls.length - 1]).toEqual([
        "reopen",
        { item: "fe5c73652dba623a" },
      ]);

      // Waiting on the user: its ask and answers, not Fait nor Ignorer.
      await show({
        ...(item as object),
        state: "you",
        ask: "C'était fait ?",
        answers: ["Fait", "Reporté"],
      });
      expect(host.textContent).toContain("C'était fait ?");
      expect(button("Reporté")).toBeDefined();
      expect(button("Ignorer")).toBeUndefined();
      expect(host.querySelector(".companion-task-steer")).not.toBeNull();
      await act(async () => root.unmount());
    } finally {
      host.remove();
    }
  });
}
