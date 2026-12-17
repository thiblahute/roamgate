import { describe, expect, test } from "bun:test";
import {
  agentSettingsBody,
  type CompanionAgent,
  decisionLabel,
  effortNote,
  draftOf,
  isAgentSettingsAnswer,
  lines,
} from "./CompanionAgentSettings";

const defaults: CompanionAgent = {
  enabled: true,
  home: "/data/companion-home",
  scratch: ["/tmp"],
  model: "opus",
  effort: "medium",
  minutes: 30,
  ask: [],
  never: [],
  board: "life",
  proactive: {
    enabled: true,
    brief: "07:30",
    sweep_minutes: 60,
    quiet: { from: "22:00", to: "07:00" },
    sources: {
      mail: true,
      calendar: true,
      messages: true,
      school: true,
      boards: true,
    },
    personal_boards: [],
  },
};

describe("companion agent settings", () => {
  test("the defaults as they are keep nothing", () => {
    expect(agentSettingsBody(draftOf(defaults), defaults)).toBeNull();
  });

  test("a fixed language is kept, following the user is the default", () => {
    expect(draftOf(defaults).language).toBe("follow");
    const french = { ...draftOf(defaults), language: "French" };
    expect(agentSettingsBody(french, defaults)).toEqual({ language: "French" });
    const back = { ...defaults, language: "French" };
    expect(draftOf(back).language).toBe("French");
    expect(
      agentSettingsBody(
        { ...draftOf(back), language: "follow" },
        {
          ...defaults,
          language: "follow",
        },
      ),
    ).toBeNull();
  });

  test("only what differs is kept", () => {
    const draft = {
      ...draftOf(defaults),
      effort: "high",
      minutes: "45",
      ask: "docker *\n\n  podman *  ",
      enabled: false,
    };
    expect(agentSettingsBody(draft, defaults)).toEqual({
      enabled: false,
      effort: "high",
      minutes: 45,
      ask: ["docker *", "podman *"],
    });
  });

  test("what it does on its own keeps only what differs", () => {
    const draft = {
      ...draftOf(defaults),
      board: "home",
      brief: "",
      sweep: "30",
      boardEvery: "120",
      quietFrom: "",
      quietTo: "",
      sources: { ...defaults.proactive.sources, mail: false },
      personalBoards: " family \n\nhome",
    };
    expect(agentSettingsBody(draft, defaults)).toEqual({
      board: "home",
      proactive: {
        brief: false,
        sweep_minutes: 30,
        board_minutes: 120,
        quiet: false,
        sources: { mail: false },
        personal_boards: ["family", "home"],
      },
    });
    expect(
      agentSettingsBody({ ...draftOf(defaults), proactive: false }, defaults),
    ).toEqual({ proactive: { enabled: false } });
  });

  test("lists are one entry per line", () => {
    expect(lines(" a \n\nb\n")).toEqual(["a", "b"]);
  });

  test("decisions read as the table says them", () => {
    expect(decisionLabel("allow")).toBe("Alone");
    expect(decisionLabel("ask")).toBe("Asks you");
    expect(decisionLabel("never")).toBe("Never");
  });

  test("answers are checked", () => {
    expect(
      isAgentSettingsAnswer({ settings: defaults, defaults, rules: [] }),
    ).toBe(true);
    expect(isAgentSettingsAnswer({ settings: {}, defaults, rules: [] })).toBe(
      false,
    );
  });
});

describe("the agent's harness", () => {
  test("Claude Code is kept as the default, another harness takes its own models", () => {
    const draft = {
      ...draftOf(defaults),
      harness: "maki",
      model: "",
      effort: "",
    };
    expect(agentSettingsBody(draft, defaults)).toEqual({ harness: "maki" });
    expect(
      agentSettingsBody(
        { ...draft, model: "proxy/claude-opus-5-5", profile: " work " },
        defaults,
      ),
    ).toEqual({
      harness: "maki",
      model: "proxy/claude-opus-5-5",
      profile: "work",
    });
    expect(draftOf(defaults).harness).toBe("claude-code");
    expect(
      draftOf({ ...defaults, harness: "agy", profile: null }).profile,
    ).toBe("");
  });

  test("a harness without efforts says why", () => {
    expect(
      effortNote({ id: "agy", label: "AGY", acp: true, efforts: false }),
    ).toBe("In AGY's model");
    expect(
      effortNote({ id: "maki", label: "maki", acp: true, efforts: false }),
    ).toBe("Set by maki");
    expect(
      effortNote({
        id: "claude-code",
        label: "Claude Code",
        acp: false,
        efforts: true,
      }),
    ).toBeNull();
  });
});
