import { inIsolatedChild } from "../testIsolated";
import { expect, test } from "bun:test";

if (
  inIsolatedChild(
    import.meta.path,
    "the companion's tasks as Duet's three panes in an isolated browser runtime",
    "ROAMGATE_COMPANION_TASKS_DOM_TEST",
    30_000,
  )
) {
  /** A browser `width` wide for React to render in, as the page's globals. */
  async function installBrowser(width: number) {
    const { Window } = await import("happy-dom");
    const browser = new Window({ url: "http://localhost/", width });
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
    }))
      Object.defineProperty(globalThis, key, {
        value,
        configurable: true,
        writable: true,
      });
    return browser;
  }

  const card = (rules: string[], more: Record<string, unknown> = {}) => ({
    source: "mail",
    why: "Le cabinet dentaire n'a rien mercredi 23 au matin",
    plan: ["Préparer la réponse", "Te la montrer", "L'envoyer"],
    rules,
    ...more,
  });
  const proactive = {
    enabled: true,
    board: "life",
    brief: null,
    entries: [
      {
        id: "p1",
        kind: "sweep",
        job: "t1",
        label: "Proposer une autre heure chez le dentiste",
        at: 3,
        status: "done",
        spoken: "Quelle heure leur proposer ?",
        seen: true,
        card: card(["decision"]),
        important: true,
      },
      {
        id: "p2",
        kind: "sweep",
        job: "t2",
        label: "Répondre à Florencia",
        at: 2,
        status: "done",
        held: "Send a mail to Florencia",
        spoken:
          "J'envoie à Florencia : « Mercredi après-midi ? ». Je confirme ?",
        seen: true,
        card: card(["decision"], { source: "mail" }),
        important: true,
      },
      {
        id: "p3",
        kind: "sweep",
        job: "t3",
        label: "Comparer les dentistes pour Eloïse",
        at: 1,
        status: "done",
        spoken: "3 cabinets comparés.",
        seen: true,
        card: card([], {
          source: "web",
          why: "3 cabinets, créneaux en janvier",
        }),
      },
    ],
  };
  const settings = {
    settings: {
      enabled: true,
      home: "/h",
      scratch: [],
      model: "opus",
      effort: "high",
      minutes: 10,
      ask: [],
      never: [],
      board: "life",
      language: "French",
      proactive: {
        enabled: true,
        brief: "07:30",
        sweep_minutes: 60,
        board_minutes: 60,
        quiet: null,
        sources: {},
        personal_boards: [],
      },
    },
    defaults: {} as Record<string, unknown>,
    rules: [],
  };

  settings.defaults = settings.settings;

  async function render(width: number) {
    await installBrowser(width);
    const React = await import("react");
    const { act } = React;
    const { createRoot } = await import("react-dom/client");
    const companion = await import("../companionCall");
    const conversation = await import("../companionConversation");
    const { setVoiceFronting } = await import("../voiceFrontFlag");
    const { CompanionPanel } = await import("./CompanionPanel");
    companion.__resetCompanionCallForTests();
    conversation.__resetConversationForTests();
    setVoiceFronting(true);
    globalThis.fetch = (async (url: string) =>
      String(url).startsWith("/api/voice/conversation")
        ? new Response(JSON.stringify({ entries: [], more: false, last: 0 }))
        : String(url) === "/api/voice/companion/proactive"
          ? new Response(JSON.stringify(proactive))
          : String(url) === "/api/voice/companion-agent"
            ? new Response(JSON.stringify(settings))
            : new Response("{}", { status: 404 })) as typeof fetch;
    const host = document.createElement("div");
    document.body.append(host);
    const root = createRoot(host);
    await act(async () => {
      root.render(<CompanionPanel onClose={() => {}} view="tasks" />);
    });
    await act(async () => {
      await new Promise((resolve) => setTimeout(resolve, 20));
    });
    const panel = document.querySelector<HTMLElement>(".companion-panel")!;
    const button = (text: string) =>
      [...panel.querySelectorAll<HTMLButtonElement>("button")].find(
        (each) => each.textContent?.trim() === text,
      );
    return { act, root, panel, button, conversation };
  }

  test("a wide window: the nav, the tabs and the Important group, the chosen task beside, all in French", async () => {
    const originalFetch = globalThis.fetch;
    const { act, root, panel, button, conversation } = await render(1280);
    try {
      expect(panel.classList.contains("is-wide")).toBe(true);
      expect(panel.querySelector(".companion-panel-tabs")).toBeNull();
      const nav = [
        ...panel.querySelectorAll(".companion-panel-nav button"),
      ].map((each) => each.textContent?.replace(/\d+$/, "").trim());
      expect(nav).toEqual([
        "Tout",
        "Tâches",
        "Créations",
        "Discussion",
        "Tableaux",
        "Routines",
      ]);
      // No Sessions, no Ranger in its window.
      expect(panel.textContent).not.toContain("Ranger");
      const tabs = [
        ...panel.querySelectorAll(".companion-tasks-tabs button"),
      ].map((each) => each.textContent);
      expect(tabs).toEqual(["Tout", "Suggérées", "Programmées"]);
      const groups = [
        ...panel.querySelectorAll(".companion-row-group > summary"),
      ].map((each) => each.textContent);
      expect(groups).toEqual(["Important (2)", "Suggérées (1)"]);
      expect(
        panel.querySelector(
          '[placeholder="Ajoute une tâche, Companion s\'y met"]',
        ),
      ).not.toBeNull();
      // The first row shown beside the list, with its plan and pager.
      const detail = () =>
        panel.querySelector<HTMLElement>(".companion-tasks-detail-pane")!;
      expect(detail().querySelector("h3")?.textContent).toBe(
        "Proposer une autre heure chez le dentiste",
      );
      expect(detail().textContent).toContain("1 sur 3");
      expect(detail().textContent).toContain("Repéré");
      expect(
        [...detail().querySelectorAll(".companion-task-plan li")].map(
          (each) => each.textContent,
        ),
      ).toEqual(["Préparer la réponse", "Te la montrer", "L'envoyer"]);
      // A held call is a sentence with its buttons: a message is sent,
      // edited or not sent.
      const row = panel.querySelector<HTMLButtonElement>(
        '[data-companion-row="p:p2"]',
      )!;
      expect(row.textContent).toContain("Choisir");
      await act(async () => row.click());
      expect(detail().textContent).toContain(
        "J'envoie à Florencia : « Mercredi après-midi ? ». Je confirme ?",
      );
      expect(detail().textContent).not.toContain("Send a mail");
      expect(button("Envoyer")).toBeDefined();
      expect(button("Modifier")).toBeDefined();
      expect(button("Ne pas envoyer")).toBeDefined();
      // Suggérées shows only what nobody waits on.
      await act(async () => button("Suggérées")!.click());
      expect(
        [...panel.querySelectorAll("[data-companion-row]")].map((each) =>
          each.getAttribute("data-companion-row"),
        ),
      ).toEqual(["p:p3"]);
      // Routines are in the nav, in French.
      await act(async () => button("Routines")!.click());
      expect(panel.textContent).toContain("Brief du matin");
      expect(panel.textContent).toContain("Tous les jours à 07:30");
      expect(panel.textContent).toContain(
        "Toutes les heures, hors heures calmes",
      );
      await act(async () => root.unmount());
    } finally {
      globalThis.fetch = originalFetch;
      conversation.__resetConversationForTests();
    }
  });

  test("a phone: the list, then a task as its own page with ‹ Tâches", async () => {
    const originalFetch = globalThis.fetch;
    const { act, root, panel, button, conversation } = await render(600);
    try {
      expect(panel.classList.contains("is-wide")).toBe(false);
      expect(panel.querySelector(".companion-panel-tabs")).not.toBeNull();
      expect(panel.querySelector(".companion-task-detail")).toBeNull();
      await act(async () =>
        panel
          .querySelector<HTMLButtonElement>('[data-companion-row="p:p1"]')!
          .click(),
      );
      const page = panel.querySelector<HTMLElement>(".companion-task-page")!;
      expect(page).not.toBeNull();
      expect(page.querySelector("h3")?.textContent).toBe(
        "Proposer une autre heure chez le dentiste",
      );
      expect(panel.querySelector(".companion-tasks-list")).toBeNull();
      await act(async () =>
        page.querySelector<HTMLButtonElement>("[data-companion-back]")!.click(),
      );
      expect(panel.querySelector(".companion-task-page")).toBeNull();
      expect(panel.querySelector(".companion-tasks-list")).not.toBeNull();
      expect(button("Suggérées")).toBeDefined();
      await act(async () => root.unmount());
    } finally {
      globalThis.fetch = originalFetch;
      conversation.__resetConversationForTests();
    }
  });
}
