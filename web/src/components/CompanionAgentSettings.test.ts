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
