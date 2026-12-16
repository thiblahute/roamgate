import { expect, spyOn, test } from "bun:test";

/**
 * The companion on a phone, at the app level: More options' grid has it
 * where Ranger was (Workspaces, Task inbox, the companion), wearing how
 * many of its tasks need input, and it opens the companion's window; Ranger
 * is in the list below, after Reviews. Zen mode keeps that way in.
 */
if (process.env.ROAMGATE_APP_COMPANION_PHONE_TEST !== "1") {
  test("the companion on a phone, in an isolated DOM runtime", async () => {
    const child = Bun.spawn([process.execPath, "test", import.meta.path], {
      env: { ...process.env, ROAMGATE_APP_COMPANION_PHONE_TEST: "1" },
      stdout: "pipe",
      stderr: "pipe",
    });
    const [stdout, stderr, code] = await Promise.all([
      new Response(child.stdout).text(),
      new Response(child.stderr).text(),
      child.exited,
    ]);
    if (code !== 0) throw new Error(`${stdout}\n${stderr}`);
    expect(code).toBe(0);
  }, 30_000);
} else {
  const { installAppReviewDom, mountAppWithReviews } = await import(
    "./App.review.testkit"
  );
  await installAppReviewDom("http://localhost/?layout=mobile");
  const { bridge } = await import("./api");
  spyOn(bridge, "call").mockImplementation(async (method: string) =>
    method === "bridge.work.board" ? { projects: [], items: [] } : {},
  );
  spyOn(bridge, "onWork").mockImplementation(() => () => {});
  spyOn(bridge, "onStatus").mockImplementation(() => () => {});
  const { setVoiceFronting } = await import("./voiceFrontFlag");
  const opened: string[] = [];
  const lazy = await import("./lazyWithReload");
  const importReal = lazy.importWithReload;
  spyOn(lazy, "importWithReload").mockImplementation(((
    name: string,
    load: () => Promise<unknown>,
  ) =>
    name === "companion-call"
      ? Promise.resolve({ showCompanionPanel: () => opened.push(name) })
      : importReal(name, load as never)) as never);
  const proactive = {
    enabled: true,
    board: "life",
    brief: null,
    entries: [
      {
        id: "p1",
        kind: "sweep",
        job: "t1",
        label: "Answer Alex",
        at: 1,
        status: "done",
        held: "Send a message to Alex",
        seen: true,
      },
    ],
  };
  const originalFetch = globalThis.fetch;
  globalThis.fetch = (async (url: string, init?: RequestInit) =>
    String(url).startsWith("/api/voice/companion/proactive")
      ? new Response(JSON.stringify(proactive))
      : originalFetch(url, init)) as typeof fetch;

  test("More options' grid has the companion where Ranger was, with its Needs input count; Ranger is in the list", async () => {
    setVoiceFronting(true);
    const app = await mountAppWithReviews({ reviews: [] });
    try {
      await app.settle(50);
      await app.click(
        app.container.querySelector<HTMLButtonElement>(
          'button[aria-label="More options"][aria-controls="mobile-more-options"]',
        )!,
      );
      await app.settle(50);
      const grid = [
        ...app.container.querySelectorAll<HTMLElement>(
          '[aria-label="Workspace tools"] button .mobile-nav-label',
        ),
      ].map((label) => label.textContent);
      expect(grid).toEqual(["Workspaces", "Task inbox", "Companion"]);
      const entry = app.container.querySelector<HTMLButtonElement>(
        '[aria-label="Workspace tools"] .companion-entry',
      )!;
      expect(entry.querySelector("svg")).not.toBeNull();
      expect(entry.querySelector(".task-inbox-badge")?.textContent).toBe("1");
      expect(entry.getAttribute("aria-label")).toBe(
        "Open Companion, 1 needs input",
      );
      const list = [
        ...app.container.querySelectorAll<HTMLElement>(
          '[aria-label="Workspace view switcher"] button .mobile-nav-label',
        ),
      ].map((label) => label.textContent);
      expect(list.indexOf("Ranger")).toBe(list.indexOf("Reviews") + 1);
      await app.click(entry);
      await app.settle(50);
      expect(opened).toEqual(["companion-call"]);
    } finally {
      await app.unmount();
      setVoiceFronting(false);
    }
  });
}
