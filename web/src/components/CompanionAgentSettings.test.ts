import { describe, expect, test } from "bun:test";
import {
  agentSettingsBody,
  type CompanionAgent,
  decisionLabel,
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
      ci: false,
    },
  },
};

describe("companion agent settings", () => {
  test("the defaults as they are keep nothing", () => {
    expect(agentSettingsBody(draftOf(defaults), defaults)).toBeNull();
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
      quietFrom: "",
      quietTo: "",
      sources: { ...defaults.proactive.sources, ci: true },
    };
    expect(agentSettingsBody(draft, defaults)).toEqual({
      board: "home",
      proactive: {
        brief: false,
        sweep_minutes: 30,
        quiet: false,
        sources: { ci: true },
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
