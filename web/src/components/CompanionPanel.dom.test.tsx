import { inIsolatedChild } from "../testIsolated";
import { expect, spyOn, test } from "bun:test";

if (
  inIsolatedChild(
    import.meta.path,
    "the companion's conversation in an isolated browser runtime",
    "ROAMGATE_COMPANION_PANEL_DOM_TEST",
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
    }))
      Object.defineProperty(globalThis, key, {
        value,
        configurable: true,
        writable: true,
      });
    return browser;
  }

  test("a call's conversation mutes, and follows the newest unless scrolled up", async () => {
    const browser = await installBrowser();
    // No layout here: each row is 50 px in a list 100 px tall.
    const tops = new WeakMap<object, number>();
    const list = browser.HTMLOListElement.prototype;
    Object.defineProperties(list, {
      scrollHeight: {
        configurable: true,
        get(this: HTMLOListElement) {
          return this.children.length * 50;
        },
      },
      clientHeight: { configurable: true, get: () => 100 },
      scrollTop: {
        configurable: true,
        get(this: HTMLOListElement) {
          return tops.get(this) ?? 0;
        },
        set(this: HTMLOListElement, top: number) {
          tops.set(this, top);
        },
      },
    });
    const React = await import("react");
    const { act } = React;
    const { createRoot } = await import("react-dom/client");
    const companion = await import("../companionCall");
    const { setVoiceFronting } = await import("../voiceFrontFlag");
    const { CompanionPanel } = await import("./CompanionPanel");
    const settle = () => new Promise((resolve) => setTimeout(resolve, 0));

    setVoiceFronting(true);
    // The call's host, as CompanionCall.tsx reports its voice chat.
    let mutes = 0;
    let sent = 0;
    companion.setCompanionControls({
      toggleMute: () => {
        mutes += 1;
        companion.setCompanionVoice({
          heard: "",
          muted: !companion.companionCallState().muted,
          since: null,
        });
      },
      tap: () => {},
      sendNow: () => {
        sent += 1;
      },
    });
    const host = document.createElement("div");
    document.body.append(host);
    const root = createRoot(host);
    await act(async () => {
      companion.startCompanionCall();
      for (const text of ["Un.", "Deux.", "Trois.", "Quatre."])
        companion.logCompanion({ kind: "heard", text });
      root.render(<CompanionPanel onClose={() => {}} />);
    });
    const panel = document.querySelector(".companion-panel")!;
    const log = panel.querySelector<HTMLOListElement>(".companion-panel-log")!;
    const mute = () =>
      panel.querySelector<HTMLButtonElement>(".companion-panel-mute")!;
    const latest = () => panel.querySelector(".companion-panel-latest");

    // Mute, next to Hang up: the microphone off, said so, and back.
    expect(panel.querySelector(".companion-panel-hang-up")).not.toBeNull();
    expect(mute().getAttribute("aria-label")).toBe("Mute");
    expect(mute().getAttribute("aria-pressed")).toBe("false");
    await act(async () => mute().click());
    expect(mutes).toBe(1);
    expect(mute().getAttribute("aria-label")).toBe("Unmute");
    expect(mute().getAttribute("aria-pressed")).toBe("true");
    expect(mute().classList.contains("is-muted")).toBe(true);
    // Its state is on its mark, at the window's top: no header bar.
    expect(
      panel.querySelector(".companion-panel-mark-state")?.textContent,
    ).toContain("muted");
    await act(async () => mute().click());
    expect(mute().getAttribute("aria-label")).toBe("Mute");
    expect(mute().getAttribute("aria-pressed")).toBe("false");

    // Opened at the newest; what comes is followed.
    expect(log.scrollTop).toBe(100);
    expect(latest()).toBeNull();
    await act(async () => {
      companion.logCompanion({ kind: "said", text: "Cinq." });
      await settle();
    });
    expect(log.scrollTop).toBe(150);

    // Scrolled up to read: it stays, and offers the way back.
    await act(async () => {
      log.scrollTop = 0;
      log.dispatchEvent(new Event("scroll"));
    });
    expect(latest()?.textContent).toBe(" Jump to latest");
    await act(async () => {
      companion.logCompanion({ kind: "said", text: "Six." });
      await settle();
    });
    expect(log.scrollTop).toBe(0);

    // Back to the newest, and following again.
    await act(async () => (latest() as HTMLButtonElement).click());
    expect(log.scrollTop).toBe(200);
    expect(latest()).toBeNull();
    await act(async () => {
      companion.logCompanion({ kind: "said", text: "Sept." });
      await settle();
    });
    expect(log.scrollTop).toBe(250);

    // What the user says is written as it is heard, a caption under the
    // last line, followed like the rest; once said, it is their line.
    const hearing = () => panel.querySelector(".companion-panel-hearing");
    expect(hearing()).toBeNull();
    const hear = async (heard: string, muted = false) =>
      act(async () => {
        companion.setCompanionVoice({ heard, muted, since: null });
        await settle();
      });
    await hear("Quel temps");
    expect(hearing()?.textContent).toBe("Quel temps");
    expect(log.lastElementChild).toBe(hearing());
    expect(log.scrollTop).toBe(300);
    const caption = hearing();
    await hear("Quel temps fait-il");
    expect(hearing()).toBe(caption);
    expect(hearing()?.textContent).toBe("Quel temps fait-il");
    // Sent now, by its button or Mod+Enter, without waiting for the pause.
    await act(async () =>
      hearing()
        ?.querySelector<HTMLButtonElement>(".companion-panel-send-now")
        ?.click(),
    );
    expect(sent).toBe(1);
    await act(async () => {
      window.dispatchEvent(
        new KeyboardEvent("keydown", { key: "Enter", ctrlKey: true }),
      );
    });
    expect(sent).toBe(2);
    // Muted, or the companion speaking: nothing of it is shown.
    await hear("Quel temps fait-il", true);
    expect(hearing()).toBeNull();
    await hear("Quel temps fait-il");
    await act(async () => companion.setCompanionPresence("speaking"));
    expect(hearing()).toBeNull();
    await act(async () => companion.setCompanionPresence("listening"));
    expect(hearing()).not.toBeNull();
    // Its own words heard back are not the user's.
    await act(async () => companion.setCompanionLine("Il fait beau."));
    await hear("il fait beau");
    expect(hearing()).toBeNull();
    await act(async () => companion.setCompanionLine(null));
    // The utterance ends: the caption becomes the user's line.
    await act(async () => {
      companion.logCompanion({ kind: "heard", text: "Quel temps fait-il ?" });
      companion.setCompanionVoice({ heard: "", muted: false, since: null });
      await settle();
    });
    expect(hearing()).toBeNull();
    // Nothing being said: Mod+Enter does nothing.
    await act(async () => {
      window.dispatchEvent(
        new KeyboardEvent("keydown", { key: "Enter", ctrlKey: true }),
      );
    });
    expect(sent).toBe(2);
    const lines = panel.querySelectorAll(".companion-panel-line p");
    expect(lines[lines.length - 1]?.textContent).toBe("Quel temps fait-il ?");
    expect(log.scrollTop).toBe(300);

    // Hung up: no Mute left.
    await act(async () => companion.endCompanionCall());
    expect(panel.querySelector(".companion-panel-mute")).toBeNull();
    await act(async () => root.unmount());
  });

  test("a question given to Ranger shows as asked, then answered, and opens Ranger's chat", async () => {
    await installBrowser();
    const React = await import("react");
    const { act } = React;
    const { createRoot } = await import("react-dom/client");
    const companion = await import("../companionCall");
    const assistant = await import("../assistant");
    const { askCompanionAgent } = await import("../voiceCompanion");
    const { setVoiceFronting } = await import("../voiceFrontFlag");
    const { CompanionPanel } = await import("./CompanionPanel");
    companion.__resetCompanionCallForTests();
    setVoiceFronting(true);
    const opened = spyOn(assistant, "openAssistant").mockImplementation(
      () => {},
    );
    let closed = 0;
    const host = document.createElement("div");
    document.body.append(host);
    const root = createRoot(host);
    try {
      await act(async () => {
        root.render(<CompanionPanel onClose={() => closed++} />);
      });
      const answers: ((answer: string) => void)[] = [];
      const ask = () => new Promise<string>((resolve) => answers.push(resolve));
      let first: Promise<string> = Promise.resolve("");
      let second: Promise<string> = Promise.resolve("");
      await act(async () => {
        first = askCompanionAgent(
          "ranger",
          "Où en est roamgate-dictation ?",
          ask,
          "Answer in French.",
        );
        // Asked again before the first answer: shown too.
        second = askCompanionAgent("ranger", "Tu l'as reçu ?", ask);
      });
      const jobs = () => [
        ...document.querySelectorAll<HTMLElement>(".companion-panel-job"),
      ];
      const shown = () =>
        jobs().map((job) =>
          [
            job.querySelector(".companion-panel-session")?.textContent,
            job.querySelector(".companion-panel-status")?.textContent,
            job.querySelector(".companion-panel-words")?.textContent,
            (
              job.querySelector(".companion-panel-answer")?.textContent ?? ""
            ).trim(),
          ].join(" | "),
        );
      expect(shown()).toEqual([
        "Ranger | Working | Où en est roamgate-dictation ? | ",
        "Ranger | Working | Tu l'as reçu ? | ",
      ]);
      expect(jobs()[0]!.textContent).toContain(
        "With context: Answer in French.",
      );
      await act(async () => {
        answers[0]!("Elle attend ton OK pour le plan.");
        answers[1]!("Oui.");
        await Promise.all([first, second]);
      });
      expect(shown()).toEqual([
        "Ranger | Answered | Où en est roamgate-dictation ? | Elle attend ton OK pour le plan.",
        "Ranger | Answered | Tu l'as reçu ? | Oui.",
      ]);
      const name = jobs()[0]!.querySelector<HTMLButtonElement>(
        ".companion-panel-session",
      )!;
      expect(name.title).toBe("Open Ranger's chat");
      await act(async () => name.click());
      expect(opened).toHaveBeenCalledTimes(1);
      expect(closed).toBe(1);
    } finally {
      opened.mockRestore();
      await act(async () => root.unmount());
      host.remove();
      companion.__resetCompanionCallForTests();
    }
  });

  test("asked without a call: its box takes the focus, a held call its buttons", async () => {
    await installBrowser();
    const React = await import("react");
    const { act } = React;
    const { createRoot } = await import("react-dom/client");
    const companion = await import("../companionCall");
    const { setVoiceFronting } = await import("../voiceFrontFlag");
    const { CompanionPanel } = await import("./CompanionPanel");
    const settle = () => new Promise((resolve) => setTimeout(resolve, 0));
    companion.__resetCompanionCallForTests();
    setVoiceFronting(true);
    // The plain box (Vim keys off); the Vim one's focus is tested below.
    localStorage.setItem("roamgate:vimKeys", "false");
    const host = document.createElement("div");
    document.body.append(host);
    const root = createRoot(host);
    await act(async () => {
      root.render(<CompanionPanel onClose={() => {}} ask={1} />);
    });
    const panel = document.querySelector<HTMLElement>(".companion-panel")!;
    const input = panel.querySelector<HTMLTextAreaElement>(
      ".companion-panel-composer textarea",
    )!;
    expect(document.activeElement).toBe(input);
    expect(input.getAttribute("placeholder")).toBe("Ask Companion anything");
    // No call: nothing to mute or hang up, a call to start if wanted.
    expect(panel.querySelector(".companion-panel-hang-up")).toBeNull();
    expect(panel.querySelector(".companion-panel-mute")).toBeNull();

    // Something typed: thinking until the front decides.
    const thinking = () => panel.querySelector(".companion-panel-thinking");
    let back = () => {};
    await act(async () => {
      back = companion.companionTypedTurn();
    });
    expect(thinking()?.textContent).toBe("Companion is thinking...");
    expect(
      panel.querySelector(".companion-panel-mark-state")?.textContent,
    ).toBe("thinking");
    await act(async () => back());
    expect(thinking()).toBeNull();
    expect(
      panel.querySelector(".companion-panel-mark-state")?.textContent,
    ).toBe("idle");

    // A call its tools hold: what it would do, and its buttons.
    const posted: unknown[] = [];
    const originalFetch = globalThis.fetch;
    globalThis.fetch = (async (url: string, init?: RequestInit) => {
      posted.push([String(url), JSON.parse(String(init?.body))]);
      return Response.json({ declined: "t1" });
    }) as unknown as typeof fetch;
    try {
      await act(async () => {
        companion.logCompanion({
          kind: "web",
          job: "t1",
          tool: true,
          question: "Tell Marie I'm on my way",
          status: "done",
          steps: [],
          spoken: 'I would send Marie "On my way". Shall I?',
          held: true,
        });
      });
      const entry = () => panel.querySelector(".companion-panel-web")!;
      // One line: what it does, on what.
      const status = () =>
        entry()
          .querySelector(".companion-panel-job-line")
          ?.textContent?.split(":")[0];
      const buttons = () => [
        ...entry().querySelectorAll<HTMLButtonElement>(
          ".companion-panel-held button",
        ),
      ];
      expect(entry().classList.contains("is-held")).toBe(true);
      expect(status()).toBe("Waiting for your OK");
      expect(buttons().map((button) => button.textContent)).toEqual([
        " Yes, do it",
        " No",
      ]);
      await act(async () => {
        buttons()[1]!.click();
        await settle();
      });
      expect(posted).toEqual([
        ["/api/voice/tools/answer", { job: "t1", answer: "no" }],
      ]);
      expect(buttons()).toEqual([]);
      expect(status()).toBe("Declined");
      expect(entry().classList.contains("is-held")).toBe(false);
      const said = [...panel.querySelectorAll(".companion-panel-line p")].map(
        (line) => line.textContent,
      );
      expect(said.slice(-2)).toEqual([
        "No, don't.",
        "OK, I won't send anything.",
      ]);
    } finally {
      globalThis.fetch = originalFetch;
    }

    // Start over: asks once, then forgets.
    {
      const originalFetch = globalThis.fetch;
      const asked: string[] = [];
      globalThis.fetch = (async (url: string) => {
        asked.push(String(url));
        return new Response(JSON.stringify({ epoch: 7 }), { status: 200 });
      }) as typeof fetch;
      try {
        // In the window's menu, not a row of its own.
        await act(async () =>
          panel
            .querySelector<HTMLButtonElement>(".companion-panel-menu-button")!
            .click(),
        );
        const startOver = () =>
          document.querySelector<HTMLButtonElement>(
            ".companion-panel-start-over",
          )!;
        await act(async () => startOver().click());
        expect(startOver().textContent).toContain("Forget this conversation?");
        expect(asked).toEqual([]);
        await act(async () => {
          startOver().click();
          await Promise.resolve();
          await Promise.resolve();
          await Promise.resolve();
        });
        expect(asked).toEqual(["/api/voice/companion/reset"]);
        expect(panel.querySelectorAll(".companion-panel-line")).toHaveLength(0);
        expect(startOver().textContent).toContain("Start over");
      } finally {
        globalThis.fetch = originalFetch;
      }
    }

    // Asked again while open: the box takes the focus back.
    panel.focus();
    expect(document.activeElement).toBe(panel);
    await act(async () => {
      root.render(<CompanionPanel onClose={() => {}} ask={2} />);
    });
    expect(document.activeElement).toBe(input);
    await act(async () => root.unmount());
  });

  /** The dialog asked open, its box with Vim keys or not. */
  async function openAsked(vim: boolean) {
    const browser = await installBrowser();
    const React = await import("react");
    const { act } = React;
    const { createRoot } = await import("react-dom/client");
    const companion = await import("../companionCall");
    const { setVoiceFronting } = await import("../voiceFrontFlag");
    const drafts = await import("../terminalComposer");
    const { CompanionPanel } = await import("./CompanionPanel");
    const { EditorView } = await import("@codemirror/view");
    const { getCM } = await import("@replit/codemirror-vim");
    companion.__resetCompanionCallForTests();
    setVoiceFronting(true);
    drafts.clearTerminalComposerDraft("companion");
    localStorage.setItem("roamgate:vimKeys", String(vim));
    const sent: string[] = [];
    let closed = 0;
    const host = document.createElement("div");
    document.body.append(host);
    const root = createRoot(host);
    const settle = () =>
      act(async () => {
        for (let tick = 0; tick < 8; tick++)
          await new Promise((done) => setTimeout(done, 10));
      });
    await act(async () => {
      root.render(
        <CompanionPanel
          onClose={() => {
            closed += 1;
          }}
          ask={1}
        />,
      );
    });
    await settle();
    const panel = document.querySelector<HTMLElement>(".companion-panel")!;
    const view = () => {
      const editor = panel.querySelector<HTMLElement>(".cm-editor");
      return editor ? EditorView.findFromDOM(editor) : null;
    };
    // The Vim box is lazy: shown once loaded, however long it takes.
    if (vim) while (!view()) await settle();
    const field = () =>
      panel.querySelector<HTMLElement>(
        ".companion-panel-composer :is(textarea, [contenteditable='true'])",
      )!;
    return {
      act,
      browser,
      panel,
      sent,
      closed: () => closed,
      drafts,
      view,
      field,
      settle,
      insertMode: () => !!getCM(view()!)?.state.vim?.insertMode,
      press: (name: string, init: KeyboardEventInit = {}) =>
        act(async () => {
          field().dispatchEvent(
            new browser.KeyboardEvent("keydown", {
              key: name,
              bubbles: true,
              cancelable: true,
              ...(init as object),
            }) as unknown as Event,
          );
        }),
      unmount: () => act(async () => root.unmount()),
    };
  }

  test("an agent's whole answer is rendered as written and folded, never pasted as a flat line", async () => {
    await installBrowser();
    const React = await import("react");
    const { act } = React;
    const { createRoot } = await import("react-dom/client");
    const companion = await import("../companionCall");
    const { setVoiceFronting } = await import("../voiceFrontFlag");
    const { CompanionPanel } = await import("./CompanionPanel");
    companion.__resetCompanionCallForTests();
    setVoiceFronting(true);
    const host = document.createElement("div");
    document.body.append(host);
    const root = createRoot(host);
    try {
      await act(async () => {
        root.render(<CompanionPanel onClose={() => {}} />);
      });
      const long = [
        "**Why it bothers him**",
        "",
        ...Array.from({ length: 12 }, (_, at) => `- point ${at + 1}`),
      ].join("\n");
      await act(async () => {
        companion.logCompanion({ kind: "answer", agent: "misc", text: long });
        companion.logCompanion({ kind: "said", text: "Short." });
      });
      const card = host.querySelector(".companion-panel-line.is-answer")!;
      expect(
        card.querySelector(".companion-panel-reading-head")?.textContent,
      ).toBe("misc's answer, whole:");
      // Its list stays a list, its bold stays bold.
      expect(card.querySelectorAll("li")).toHaveLength(12);
      expect(card.querySelector("strong")?.textContent).toBe(
        "Why it bothers him",
      );
      const body = card.querySelector(".companion-answer-body")!;
      expect(body.classList.contains("is-folded")).toBe(true);
      const toggle = card.querySelector(
        ".companion-answer-toggle",
      ) as HTMLButtonElement;
      expect(toggle.textContent).toBe("Show the whole answer");
      await act(async () => toggle.click());
      expect(body.classList.contains("is-folded")).toBe(false);
      expect(toggle.getAttribute("aria-expanded")).toBe("true");
      // A short one is not folded.
      await act(async () => {
        companion.logCompanion({ kind: "answer", agent: "gst", text: "Oui." });
      });
      const cards = host.querySelectorAll(".companion-panel-line.is-answer");
      expect(cards[1]!.querySelector(".companion-answer-toggle")).toBeNull();
    } finally {
      await act(async () => root.unmount());
      host.remove();
    }
  });

  test("asked with Vim keys: the companion's box is the agent chats' Vim box, focused in insert mode, and Enter sends", async () => {
    const text = await import("../companionText");
    const typed: string[] = [];
    const spy = spyOn(text, "sendCompanionText").mockImplementation(
      async (value: string) => {
        typed.push(value);
        return null;
      },
    );
    try {
      const box = await openAsked(true);
      expect(
        box.panel.querySelector(".companion-panel-composer textarea"),
      ).toBeNull();
      const content = box.view()!.contentDOM;
      expect(document.activeElement).toBe(content);
      expect(content.getAttribute("aria-label")).toBe("Write to Companion");
      expect(box.panel.querySelector(".cm-placeholder")?.textContent).toBe(
        "Ask Companion anything",
      );
      expect(box.insertMode()).toBe(true);
      await box.act(async () => {
        box.view()!.dispatch({
          changes: { from: 0, insert: "  what time is it " },
          selection: { anchor: 18 },
          userEvent: "input.type",
        });
      });
      await box.press("Enter");
      await box.settle();
      expect(typed).toEqual(["what time is it"]);
      expect(box.view()!.state.doc.toString()).toBe("");
      expect(box.closed()).toBe(0);
      await box.unmount();
    } finally {
      spy.mockRestore();
    }
  });

  /** Esc where the focus is now, out of the message box. */
  async function escapeHere(box: Awaited<ReturnType<typeof openAsked>>) {
    await box.act(async () => {
      (document.activeElement ?? document.body).dispatchEvent(
        new KeyboardEvent("keydown", {
          key: "Escape",
          bubbles: true,
          cancelable: true,
        }),
      );
    });
  }

  test("Esc in the companion's dialog: with Vim keys it first leaves insert mode, then the box, then closes the dialog", async () => {
    const box = await openAsked(true);
    expect(box.insertMode()).toBe(true);
    await box.press("Escape");
    expect(box.closed()).toBe(0);
    expect(box.insertMode()).toBe(false);
    await box.press("Escape");
    expect(box.closed()).toBe(0);
    expect(box.panel.contains(document.activeElement)).toBe(true);
    expect(box.field()?.contains(document.activeElement)).toBe(false);
    await escapeHere(box);
    expect(box.closed()).toBe(1);
    await box.unmount();
  });

  test("without Vim keys the companion's box is plain: Enter sends, even on a touch keyboard, and Esc leaves the box, then closes the dialog", async () => {
    const text = await import("../companionText");
    const typed: string[] = [];
    const spy = spyOn(text, "sendCompanionText").mockImplementation(
      async (value: string) => {
        typed.push(value);
        return null;
      },
    );
    const coarse = Object.getOwnPropertyDescriptor(globalThis, "matchMedia");
    Object.defineProperty(globalThis, "matchMedia", {
      configurable: true,
      writable: true,
      value: (query: string) => ({ matches: query.includes("coarse") }),
    });
    try {
      const box = await openAsked(false);
      const textarea = box.field() as HTMLTextAreaElement;
      expect(textarea.tagName).toBe("TEXTAREA");
      expect(document.activeElement).toBe(textarea);
      expect(textarea.getAttribute("aria-label")).toBe("Write to Companion");
      expect(textarea.getAttribute("enterkeyhint")).toBe("send");
      await box.act(async () => {
        box.drafts.writeTerminalComposerDraft("companion", "hello");
      });
      await box.press("Enter");
      await box.settle();
      expect(typed).toEqual(["hello"]);
      expect(box.closed()).toBe(0);
      await box.press("Escape");
      expect(box.closed()).toBe(0);
      expect(document.activeElement).not.toBe(textarea);
      await escapeHere(box);
      expect(box.closed()).toBe(1);
      await box.unmount();
    } finally {
      spy.mockRestore();
      if (coarse) Object.defineProperty(globalThis, "matchMedia", coarse);
      else Reflect.deleteProperty(globalThis, "matchMedia");
    }
  });

  test("the whole conversation shows, from other pages and before this one, older parts as asked", async () => {
    await installBrowser();
    const React = await import("react");
    const { act } = React;
    const { createRoot } = await import("react-dom/client");
    const companion = await import("../companionCall");
    const conversation = await import("../companionConversation");
    const { CompanionPanel } = await import("./CompanionPanel");
    companion.__resetCompanionCallForTests();
    conversation.__resetConversationForTests();
    const entry = (seq: number, kind: string, text: string, more = {}) => ({
      seq,
      at: Date.UTC(2026, 11, 16, 12, seq),
      kind,
      speaker: kind === "heard" ? "user" : "assistant",
      text,
      ...more,
    });
    const asked: string[] = [];
    const originalFetch = globalThis.fetch;
    globalThis.fetch = (async (url: string) => {
      if (!String(url).startsWith("/api/voice/conversation"))
        return new Response("{}", { status: 404 });
      asked.push(String(url));
      const query = new URL(String(url), "http://localhost").searchParams;
      const page = query.has("before")
        ? { entries: [entry(1, "heard", "Earlier words")], more: false }
        : query.has("after")
          ? { entries: [], more: false }
          : {
              entries: [
                entry(2, "said", "Jahuel is lovely", { channel: "voice" }),
                entry(3, "work", "fix the build", {
                  who: "the current session",
                }),
                entry(4, "proactive", "A dentist at nine.", {
                  who: "Morning brief",
                  ref: "p1",
                  channel: "job",
                }),
              ],
              more: true,
            };
      return new Response(JSON.stringify({ ...page, last: 4 }), {
        status: 200,
      });
    }) as typeof fetch;
    const host = document.createElement("div");
    document.body.append(host);
    const root = createRoot(host);
    try {
      await act(async () => {
        root.render(<CompanionPanel onClose={() => {}} />);
      });
      await act(async () => {
        for (let tick = 0; tick < 5; tick++)
          await new Promise((done) => setTimeout(done, 5));
      });
      const panel = document.querySelector<HTMLElement>(".companion-panel")!;
      const text = () =>
        panel.querySelector(".companion-panel-log")!.textContent ?? "";
      expect(asked[0]).toBe("/api/voice/conversation?limit=100");
      expect(text()).toContain("Jahuel is lovely");
      expect(text()).toContain("the current session");
      expect(text()).toContain("A dentist at nine.");
      expect(text()).not.toContain("Nothing said yet");
      expect(text()).not.toContain("Earlier words");
      const earlier = panel.querySelector<HTMLButtonElement>(
        ".companion-panel-older button",
      )!;
      expect(earlier.textContent).toBe("Earlier");
      await act(async () => {
        earlier.click();
        for (let tick = 0; tick < 5; tick++)
          await new Promise((done) => setTimeout(done, 5));
      });
      expect(asked).toContain("/api/voice/conversation?limit=100&before=2");
      expect(text()).toContain("Earlier words");
      expect(text().indexOf("Earlier words")).toBeLessThan(
        text().indexOf("Jahuel is lovely"),
      );
      expect(panel.querySelector(".companion-panel-older")).toBeNull();
      await act(async () => root.unmount());
    } finally {
      globalThis.fetch = originalFetch;
      conversation.__resetConversationForTests();
    }
  });

  test("its window is laid out as Duet's: no header bar, icon tabs at its foot with Tasks' Needs input count, Today and Memories in its menu", async () => {
    await installBrowser();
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
    const originalFetch = globalThis.fetch;
    const held = {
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
    globalThis.fetch = (async (url: string) =>
      String(url).startsWith("/api/voice/conversation")
        ? new Response(JSON.stringify({ entries: [], more: false, last: 0 }))
        : String(url) === "/api/voice/companion/proactive"
          ? new Response(JSON.stringify(held))
          : new Response("{}", { status: 404 })) as typeof fetch;
    const host = document.createElement("div");
    document.body.append(host);
    const root = createRoot(host);
    try {
      await act(async () => {
        root.render(<CompanionPanel onClose={() => {}} />);
      });
      const panel = document.querySelector<HTMLElement>(".companion-panel")!;
      const tabs = () =>
        [
          ...panel.querySelectorAll<HTMLButtonElement>(
            ".companion-panel-tabs button",
          ),
        ].map((tab) => [
          tab.getAttribute("aria-label"),
          tab.getAttribute("aria-pressed"),
        ]);
      const tab = (label: string) =>
        [
          ...panel.querySelectorAll<HTMLButtonElement>(
            ".companion-panel-tabs button",
          ),
        ].find((each) => each.getAttribute("aria-label")?.startsWith(label))!;
      const log = () =>
        panel
          .querySelector<HTMLElement>(".companion-panel-log")!
          .closest(".companion-panel-body") as HTMLElement;
      await act(async () => {
        await new Promise((resolve) => setTimeout(resolve, 10));
      });
      // No header bar: a menu, its mark, close; the tabs last, at its foot.
      expect(panel.querySelector(".modal-head")).toBeNull();
      expect(
        panel.querySelector(".companion-panel-mark-name")?.textContent,
      ).toBe("Companion");
      expect(
        panel.lastElementChild?.classList.contains("companion-panel-tabs"),
      ).toBe(true);
      expect(tabs()).toEqual([
        ["Chat", "true"],
        ["Tasks, 1 needs input", "false"],
        ["Make", "false"],
      ]);
      for (const each of ["Chat", "Tasks", "Make"]) {
        expect(tab(each).querySelector("svg")).not.toBeNull();
        expect(tab(each).title).toContain(each);
      }
      expect(
        tab("Tasks").querySelector(".companion-panel-tab-badge")?.textContent,
      ).toBe("1");
      // Today and the memories are in its menu, not rows of the window.
      expect(panel.querySelector(".companion-panel-memories")).toBeNull();
      const menu = panel.querySelector<HTMLElement>(".companion-panel-menu")!;
      expect(menu.hidden).toBe(true);
      await act(async () =>
        panel
          .querySelector<HTMLButtonElement>(".companion-panel-menu-button")!
          .click(),
      );
      expect(menu.hidden).toBe(false);
      expect(
        [...menu.querySelectorAll("button")].map((b) => b.textContent?.trim()),
      ).toEqual([
        "Today",
        "Memories",
        "Boards",
        "Routines",
        "Start over",
        "Close",
      ]);
      expect(log().hidden).toBe(false);
      expect(panel.querySelector(".companion-panel-composer")).not.toBeNull();
      await act(async () => tab("Tasks").click());
      expect(tab("Tasks").getAttribute("aria-pressed")).toBe("true");
      expect(log().hidden).toBe(true);
      // The message box belongs to the chat: a task's page has its own.
      expect(panel.querySelector(".companion-panel-composer")).toBeNull();
      expect(panel.querySelector(".companion-panel-pane")).not.toBeNull();
      expect(
        panel.querySelectorAll(".companion-panel-body:not([hidden])").length,
      ).toBe(1);
      await act(async () => tab("Make").click());
      expect(tab("Make").getAttribute("aria-pressed")).toBe("true");
      expect(log().hidden).toBe(true);
      await act(async () => tab("Chat").click());
      expect(log().hidden).toBe(false);
      expect(panel.querySelector(".companion-panel-composer")).not.toBeNull();
      await act(async () => root.unmount());
    } finally {
      globalThis.fetch = originalFetch;
      conversation.__resetConversationForTests();
    }
  });
}
