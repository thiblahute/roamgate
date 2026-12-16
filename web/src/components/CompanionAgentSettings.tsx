import { useCallback, useEffect, useRef, useState } from "react";
import { Bot, Info } from "lucide-react";
import { ThemedSelect } from "./ThemedSelect";
import { Popover, PopoverContent, PopoverTrigger } from "./ui/popover";
import "./CompanionAgentSettings.css";

const AGENT_DESCRIPTION =
  "With its tools set up (companion_mcp), each task the voice companion " +
  "hands off runs as a full agent: Claude Code with a shell, files, the " +
  "web and its own subagents, in its home folder. Roamgate, not the " +
  "model, decides each command and edit by the rules below: what asks " +
  "is read back to you and runs only after your yes. Your settings can " +
  "add commands to ask about or refuse, never loosen a rule.";

/** voice.json's `companion_agent`, as the server reads it. */
export type CompanionAgent = {
  enabled: boolean;
  home: string;
  scratch: string[];
  model: string;
  effort: string;
  minutes: number;
  ask: string[];
  never: string[];
};

export type PolicyRule = {
  kind: string;
  decision: "allow" | "ask" | "never";
  examples: string;
};

export type AgentSettingsAnswer = {
  settings: CompanionAgent;
  defaults: CompanionAgent;
  rules: PolicyRule[];
};

/** The form's text, one entry per line for the lists. */
export type AgentDraft = {
  enabled: boolean;
  home: string;
  scratch: string;
  model: string;
  effort: string;
  minutes: string;
  ask: string;
  never: string;
};

export const EFFORTS = ["low", "medium", "high", "max"] as const;

const DECISIONS: Record<PolicyRule["decision"], string> = {
  allow: "Alone",
  ask: "Asks you",
  never: "Never",
};

/** How a rule's decision reads in the table. */
export function decisionLabel(decision: PolicyRule["decision"]): string {
  return DECISIONS[decision] ?? decision;
}

/** A text area's entries: one per line, blank lines dropped. */
export function lines(text: string): string[] {
  return text
    .split("\n")
    .map((line) => line.trim())
    .filter(Boolean);
}

export function draftOf(settings: CompanionAgent): AgentDraft {
  return {
    enabled: settings.enabled,
    home: settings.home,
    scratch: settings.scratch.join("\n"),
    model: settings.model,
    effort: settings.effort,
    minutes: String(settings.minutes),
    ask: settings.ask.join("\n"),
    never: settings.never.join("\n"),
  };
}

/**
 * What Save keeps in voice.json: only what differs from the defaults, so
 * a later change of a default reaches every setting left alone; null when
 * nothing differs.
 */
export function agentSettingsBody(
  draft: AgentDraft,
  defaults: CompanionAgent,
): Record<string, unknown> | null {
  const body: Record<string, unknown> = {};
  const scratch = lines(draft.scratch);
  const ask = lines(draft.ask);
  const never = lines(draft.never);
  const minutes = Number(draft.minutes);
  if (draft.enabled !== defaults.enabled) body.enabled = draft.enabled;
  if (draft.home.trim() && draft.home.trim() !== defaults.home)
    body.home = draft.home.trim();
  if (scratch.join("\n") !== defaults.scratch.join("\n"))
    body.scratch = scratch;
  if (draft.model.trim() && draft.model.trim() !== defaults.model)
    body.model = draft.model.trim();
  if (draft.effort !== defaults.effort) body.effort = draft.effort;
  if (Number.isInteger(minutes) && minutes !== defaults.minutes)
    body.minutes = minutes;
  if (ask.length) body.ask = ask;
  if (never.length) body.never = never;
  return Object.keys(body).length ? body : null;
}

function isAgent(value: unknown): value is CompanionAgent {
  const agent = value as CompanionAgent | null;
  return (
    !!agent &&
    typeof agent.enabled === "boolean" &&
    typeof agent.home === "string" &&
    Array.isArray(agent.scratch) &&
    typeof agent.model === "string" &&
    typeof agent.effort === "string" &&
    typeof agent.minutes === "number" &&
    Array.isArray(agent.ask) &&
    Array.isArray(agent.never)
  );
}

export function isAgentSettingsAnswer(
  value: unknown,
): value is AgentSettingsAnswer {
  const answer = value as AgentSettingsAnswer | null;
  return (
    !!answer &&
    isAgent(answer.settings) &&
    isAgent(answer.defaults) &&
    Array.isArray(answer.rules)
  );
}

async function request(body?: unknown): Promise<AgentSettingsAnswer> {
  const response = await fetch("/api/voice/companion-agent", {
    method: body === undefined ? "GET" : "POST",
    headers:
      body === undefined
        ? undefined
        : { "x-roamgate-voice": "1", "content-type": "application/json" },
    body: body === undefined ? undefined : JSON.stringify(body),
  });
  const answer = await response.json().catch(() => null);
  if (!response.ok)
    throw new Error(
      typeof answer?.error === "string" ? answer.error : response.statusText,
    );
  if (!isAgentSettingsAnswer(answer))
    throw new Error("Unexpected companion agent settings");
  return answer;
}

/** Preferences > Companion: the full agent and its standing permissions. */
export function CompanionAgentSettings() {
  const [answer, setAnswer] = useState<AgentSettingsAnswer | null>(null);
  const [draft, setDraft] = useState<AgentDraft | null>(null);
  const [saving, setSaving] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [saved, setSaved] = useState(false);
  const mounted = useRef(true);

  const take = useCallback((next: AgentSettingsAnswer) => {
    if (!mounted.current) return;
    setAnswer(next);
    setDraft(draftOf(next.settings));
    setError(null);
  }, []);

  useEffect(() => {
    mounted.current = true;
    request()
      .then(take)
      .catch((e: Error) => mounted.current && setError(e.message));
    return () => {
      mounted.current = false;
    };
  }, [take]);

  const save = async (body: Record<string, unknown> | null) => {
    setSaving(true);
    setSaved(false);
    setError(null);
    try {
      take(await request({ companion_agent: body }));
      if (mounted.current) setSaved(true);
    } catch (e) {
      if (mounted.current) setError((e as Error).message);
    } finally {
      if (mounted.current) setSaving(false);
    }
  };

  const edit = (patch: Partial<AgentDraft>) => {
    setSaved(false);
    setDraft((current) => (current ? { ...current, ...patch } : current));
  };

  const disabled = !draft || saving;
  return (
    <>
      <div className="config-preference-row">
        <span className="config-item-icon">
          <Bot size={15} />
        </span>
        <div className="config-item-copy">
          <div className="configuration-setting-label">
            <strong id="companion-agent-label">Full agent</strong>
            <Popover>
              <PopoverTrigger asChild>
                <button
                  type="button"
                  className="configuration-help"
                  aria-label="About the companion's full agent"
                  title={AGENT_DESCRIPTION}
                >
                  <Info size={14} aria-hidden="true" />
                </button>
              </PopoverTrigger>
              <PopoverContent
                className="configuration-help-content"
                aria-label="About the companion's full agent"
                collisionPadding={12}
              >
                {AGENT_DESCRIPTION}
              </PopoverContent>
            </Popover>
          </div>
          <span role="status" id="companion-agent-status">
            {!draft
              ? error
                ? "Unavailable"
                : "Loading..."
              : draft.enabled
                ? "Tasks run as a full agent in its home; what is public, sent as you or outside its home asks you first"
                : "Tasks only use the companion's MCP tools"}
          </span>
        </div>
        <button
          type="button"
          role="switch"
          aria-labelledby="companion-agent-label"
          aria-describedby="companion-agent-status"
          aria-checked={draft?.enabled === true}
          disabled={disabled}
          className={"settings-switch" + (draft?.enabled ? " is-on" : "")}
          onClick={() => draft && edit({ enabled: !draft.enabled })}
        >
          <span />
        </button>
      </div>
      {draft && answer ? (
        <div className="config-preference-row companion-agent-form">
          <span className="config-item-icon" />
          <div className="config-item-copy">
            <label className="form-field">
              <span>Home folder</span>
              <input
                type="text"
                value={draft.home}
                placeholder={answer.defaults.home}
                disabled={disabled}
                onChange={(event) => edit({ home: event.target.value })}
              />
            </label>
            <label className="form-field">
              <span>Scratch folders</span>
              <textarea
                rows={2}
                placeholder="Other folders it may change alone, one per line"
                value={draft.scratch}
                disabled={disabled}
                onChange={(event) => edit({ scratch: event.target.value })}
              />
            </label>
            <div className="companion-agent-inline">
              <label className="form-field">
                <span>Model</span>
                <input
                  type="text"
                  value={draft.model}
                  placeholder={answer.defaults.model}
                  disabled={disabled}
                  onChange={(event) => edit({ model: event.target.value })}
                />
              </label>
              <label className="form-field">
                <span>Effort</span>
                <ThemedSelect
                  aria-label="Effort"
                  value={draft.effort}
                  options={EFFORTS.map((effort) => ({
                    value: effort,
                    label: effort,
                    ...(effort === answer.defaults.effort
                      ? { detail: "Default" }
                      : {}),
                  }))}
                  disabled={disabled}
                  onChange={(value) => edit({ effort: value })}
                />
              </label>
              <label className="form-field">
                <span>Longest task (minutes)</span>
                <input
                  type="number"
                  min={1}
                  max={1440}
                  value={draft.minutes}
                  disabled={disabled}
                  onChange={(event) => edit({ minutes: event.target.value })}
                />
              </label>
            </div>
            <label className="form-field">
              <span>Also ask before</span>
              <textarea
                rows={2}
                placeholder="Commands to always ask about, * for any text, one per line (docker *)"
                value={draft.ask}
                disabled={disabled}
                onChange={(event) => edit({ ask: event.target.value })}
              />
            </label>
            <label className="form-field">
              <span>Never run</span>
              <textarea
                rows={2}
                placeholder="Commands to always refuse, one per line"
                value={draft.never}
                disabled={disabled}
                onChange={(event) => edit({ never: event.target.value })}
              />
            </label>
            <div className="companion-agent-actions">
              <button
                type="button"
                disabled={disabled}
                onClick={() =>
                  void save(agentSettingsBody(draft, answer.defaults))
                }
              >
                {saving ? "Saving..." : "Save"}
              </button>
              <button
                type="button"
                className="ghost"
                disabled={disabled}
                onClick={() => void save(null)}
              >
                Restore defaults
              </button>
              {saved ? <span role="status">Saved</span> : null}
            </div>
            <table className="companion-agent-rules">
              <caption>What it may do</caption>
              <thead>
                <tr>
                  <th scope="col">Action</th>
                  <th scope="col">Runs</th>
                  <th scope="col">For example</th>
                </tr>
              </thead>
              <tbody>
                {answer.rules.map((rule) => (
                  <tr key={rule.kind} data-decision={rule.decision}>
                    <th scope="row">{rule.kind}</th>
                    <td>{decisionLabel(rule.decision)}</td>
                    <td>{rule.examples}</td>
                  </tr>
                ))}
              </tbody>
            </table>
          </div>
        </div>
      ) : null}
      {error ? (
        <div className="configuration-error" role="alert">
          <span>{error}</span>
        </div>
      ) : null}
    </>
  );
}
