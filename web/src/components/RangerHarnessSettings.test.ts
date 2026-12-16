import { describe, expect, test } from "bun:test";
import { credentialStatus } from "./AssistantModelSettings";
import { parseRangerSettings } from "./RangerClaudeSettings";
import { harnessProfileOptions } from "./RangerHarnessSettings";

describe("Ranger on a harness", () => {
  test("the harnesses' profiles are read, older bridges have none", () => {
    const settings = parseRangerSettings({
      account: null,
      remote_control: false,
      accounts: [],
      harnesses: { maki: { profile: "work", profiles: ["perso"] } },
    });
    expect(settings.harnesses?.maki?.profile).toBe("work");
    expect(
      parseRangerSettings({
        account: null,
        remote_control: false,
        accounts: [],
      }).harnesses,
    ).toBeUndefined();
    expect(() =>
      parseRangerSettings({
        account: null,
        remote_control: false,
        accounts: [],
        harnesses: { maki: { profile: 3, profiles: [] } },
      }),
    ).toThrow("Invalid Ranger settings");
    expect(
      harnessProfileOptions(settings, "maki").map((option) => option.value),
    ).toEqual(["", "perso", "work"]);
  });

  test("a harness says why it cannot be used, or that Roamgate decides its calls", () => {
    expect(
      credentialStatus({
        id: "agy",
        label: "AGY",
        methods: [],
        configured: false,
        detail: "Not offered for Ranger: its tools cannot be turned off.",
      }),
    ).toBe("Not offered for Ranger: its tools cannot be turned off.");
    expect(
      credentialStatus({
        id: "maki",
        label: "maki",
        methods: [],
        configured: true,
      }),
    ).toBe("Harness: maki on the bridge, its calls decided by Roamgate");
    expect(
      credentialStatus({
        id: "claude-code",
        label: "Claude Code",
        methods: [],
        configured: true,
      }),
    ).toBe("Harness: Claude Code, with the sign-in of claude on the bridge");
  });
});
