import { useCallback, useEffect, useRef, useState } from "react";
import { bridge } from "../api";
import {
  parseRangerSettings,
  type RangerSettings,
} from "./RangerClaudeSettings";
import { ThemedSelect } from "./ThemedSelect";

const AS_INSTALLED = "";

/** Why the Claude app switch is Claude Code's only. */
export const REMOTE_CONTROL_CLAUDE_ONLY =
  "Reachable from the Claude app is Claude Code's only: it keeps a Claude Code session open through Remote Control, which other harnesses do not have.";

/** The profile options of a harness: as installed, then each profile. */
export function harnessProfileOptions(
  settings: RangerSettings | null,
  harness: string,
) {
  const entry = settings?.harnesses?.[harness];
  const names = [...(entry?.profiles ?? [])];
  if (entry?.profile && !names.includes(entry.profile))
    names.push(entry.profile);
  return [
    {
      value: AS_INSTALLED,
      label: "As installed",
      detail: "Its own sign-in and settings",
    },
    ...names.map((name) => ({ value: name, label: name })),
  ];
}

/** Ranger on an ACP harness (maki): its profile, and how calls are decided. */
export function RangerHarnessSettings({
  harness,
  label,
}: {
  harness: string;
  label: string;
}) {
  const [settings, setSettings] = useState<RangerSettings | null>(null);
  const [saving, setSaving] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const mounted = useRef(true);
  const sequence = useRef(0);

  const load = useCallback(async () => {
    const request = ++sequence.current;
    try {
      const value = parseRangerSettings(
        await bridge.call("settings.ranger.get", {}),
      );
      if (!mounted.current || request !== sequence.current) return;
      setSettings(value);
      setError(null);
    } catch (e) {
      if (!mounted.current || request !== sequence.current) return;
      setError((e as Error).message);
    }
  }, []);

  useEffect(() => {
    mounted.current = true;
    void load();
    return () => {
      mounted.current = false;
      sequence.current += 1;
    };
  }, [load]);

  const save = async (profile: string | null) => {
    if (saving) return;
    setSaving(true);
    setError(null);
    const request = ++sequence.current;
    try {
      const value = parseRangerSettings(
        await bridge.call("settings.ranger.update", {
          harness_profile: { harness, profile },
        }),
      );
      if (!mounted.current || request !== sequence.current) return;
      setSettings(value);
    } catch (e) {
      if (!mounted.current || request !== sequence.current) return;
      setError((e as Error).message);
    } finally {
      if (mounted.current) setSaving(false);
    }
  };

  const current = settings?.harnesses?.[harness]?.profile ?? AS_INSTALLED;
  return (
    <section
      className="assistant-settings-section"
      aria-label={`Ranger on ${label}`}
    >
      <h4>{label} profile and permissions</h4>
      <div className="form-field">
        <span>Profile</span>
        <ThemedSelect
          value={current}
          options={harnessProfileOptions(settings, harness)}
          aria-label={`Ranger's ${label} profile`}
          placeholder={settings ? "As installed" : "Loading..."}
          contentClassName="assistant-settings-select"
          disabled={!settings || saving}
          onChange={(value) => {
            if (!settings || value === current) return;
            void save(value === AS_INSTALLED ? null : value);
          }}
        />
        <p className="assistant-hint">
          {current
            ? `Ranger runs ${label} with the profile ${current}: its program, environment and account.`
            : `Ranger runs ${label} as installed, with its own sign-in.`}
        </p>
      </div>
      <p className="assistant-hint">
        Each turn runs {label} with none of its own tools but its task list:
        only Ranger&apos;s tools, which Roamgate answers through Ranger&apos;s
        approval mode as on Claude Code. Every other call {label} asks about is
        refused, and a standing rule of {label}&apos;s own that would let one
        run unasked keeps Ranger from starting until it is removed.
      </p>
      <p className="assistant-hint">{REMOTE_CONTROL_CLAUDE_ONLY}</p>
      {error ? (
        <p className="assistant-hint" role="alert">
          {error}
        </p>
      ) : null}
    </section>
  );
}
