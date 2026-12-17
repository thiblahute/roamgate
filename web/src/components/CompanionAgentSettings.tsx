import { useCallback, useEffect, useRef, useState } from "react";
import { Bot, Info } from "lucide-react";
import { ThemedSelect } from "./ThemedSelect";
import { Popover, PopoverContent, PopoverTrigger } from "./ui/popover";
import "./CompanionAgentSettings.css";

const AGENT_DESCRIPTION =
  "With its tools set up (companion_mcp), each task the voice companion " +
  "hands off runs as a full agent: its harness (Claude Code, maki or AGY) " +
  "with a shell, files, the web and its own subagents, in its home folder. " +
  "Roamgate, not the model, decides each command and edit by the rules " +
  "below, whatever the harness: what asks is read back to you and runs " +
  "only after your yes. Your settings can add commands to ask about or " +
  "refuse, never loosen a rule.";

/** A harness the agent may run on, as the server lists it. */
export type AgentHarness = {
  id: string;
  label: string;
  acp: boolean;
  /** Whether it has efforts to choose (Claude Code's). */
  efforts: boolean;
  /** Why it is not offered. */
  refused?: string;
};

/** What a harness offers the agent (GET .../companion-agent/harness). */
export type HarnessOffer = {
  models: { id: string; label: string }[];
  profiles: string[];
  /** Why its models could not be listed. */
  error?: string;
  /** Why its own standing rules keep it from the agent. */
  standing?: string;
};

export const CLAUDE_CODE_HARNESS = "claude-code";

export const SOURCES = [
  { key: "mail", label: "Mail" },
  { key: "calendar", label: "Calendar" },
  { key: "messages", label: "Messages" },
  { key: "school", label: "School" },
  { key: "boards", label: "Personal boards" },
] as const;

export type SourceKey = (typeof SOURCES)[number]["key"];

/** `companion_agent.proactive`: what it does on its own. */
export type CompanionProactive = {
  enabled: boolean;
  /** "HH:MM", or false for no brief. */
  brief: string | false;
  sweep_minutes: number;
  /** At most how often items of the personal boards are looked at. */
  board_minutes?: number;
  quiet: { from: string; to: string } | false;
  sources: Record<SourceKey, boolean>;
  /** The user's other personal boards, besides its own; the rest are work. */
  personal_boards?: string[];
};

/** voice.json's `companion_agent`, as the server reads it. */
export type CompanionAgent = {
  enabled: boolean;
  home: string;
  scratch: string[];
  /** Absent on older servers: Claude Code. */
  harness?: string;
  model: string;
  effort: string;
  /** The settings.json profile the harness runs with. */
  profile?: string | null;
  minutes: number;
  ask: string[];
  never: string[];
  board: string;
  proactive: CompanionProactive;
  /** "follow" or a language everything it writes is in; absent on older servers. */
  language?: string;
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
  /** Absent on older servers. */
  harnesses?: AgentHarness[];
};

/** The form's text, one entry per line for the lists. */
export type AgentDraft = {
  enabled: boolean;
  home: string;
  scratch: string;
  harness: string;
  model: string;
  effort: string;
  /** "" for the harness as installed. */
  profile: string;
  minutes: string;
  ask: string;
  never: string;
  board: string;
  proactive: boolean;
  /** "" for no brief. */
  brief: string;
  sweep: string;
  /** Minutes between looks at the personal boards' new items. */
  boardEvery: string;
  /** Both "" for no quiet hours. */
  quietFrom: string;
  quietTo: string;
  sources: Record<SourceKey, boolean>;
  /** Its other personal boards, one per line. */
  personalBoards: string;
  /** "follow" or a language name. */
  language: string;
};

export const EFFORTS = ["low", "medium", "high", "max"] as const;

/** `companion_agent.language`'s value that follows what the user speaks. */
export const FOLLOW_LANGUAGE = "follow";

/** The languages the form offers (the server keeps any other name too). */
export const LANGUAGES = [
  "French",
  "English",
  "Spanish",
  "German",
  "Italian",
  "Portuguese",
] as const;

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
    harness: settings.harness ?? CLAUDE_CODE_HARNESS,
    model: settings.model,
    effort: settings.effort,
    profile: settings.profile ?? "",
    minutes: String(settings.minutes),
    ask: settings.ask.join("\n"),
    never: settings.never.join("\n"),
    board: settings.board,
    proactive: settings.proactive.enabled,
    brief: settings.proactive.brief || "",
    sweep: String(settings.proactive.sweep_minutes),
    boardEvery: String(settings.proactive.board_minutes ?? 60),
    quietFrom: settings.proactive.quiet ? settings.proactive.quiet.from : "",
    quietTo: settings.proactive.quiet ? settings.proactive.quiet.to : "",
    sources: { ...settings.proactive.sources },
    personalBoards: (settings.proactive.personal_boards ?? []).join("\n"),
    language: settings.language ?? FOLLOW_LANGUAGE,
  };
}

/** What differs from the defaults in what it does on its own; null when nothing. */
export function proactiveBody(
  draft: AgentDraft,
  defaults: CompanionProactive,
): Record<string, unknown> | null {
  const body: Record<string, unknown> = {};
  if (draft.proactive !== defaults.enabled) body.enabled = draft.proactive;
  const brief = draft.brief.trim() || false;
  if (brief !== defaults.brief) body.brief = brief;
  const sweep = Number(draft.sweep);
  if (Number.isInteger(sweep) && sweep !== defaults.sweep_minutes)
    body.sweep_minutes = sweep;
  const boardEvery = Number(draft.boardEvery);
  if (
    Number.isInteger(boardEvery) &&
    boardEvery !== (defaults.board_minutes ?? 60)
  )
    body.board_minutes = boardEvery;
  const quiet =
    draft.quietFrom.trim() && draft.quietTo.trim()
      ? { from: draft.quietFrom.trim(), to: draft.quietTo.trim() }
      : false;
  const sameQuiet =
    quiet === false
      ? defaults.quiet === false
      : defaults.quiet !== false &&
        quiet.from === defaults.quiet.from &&
        quiet.to === defaults.quiet.to;
  if (!sameQuiet) body.quiet = quiet;
  const sources: Record<string, boolean> = {};
  for (const { key } of SOURCES)
    if (draft.sources[key] !== defaults.sources[key])
      sources[key] = draft.sources[key];
  if (Object.keys(sources).length) body.sources = sources;
  const personal = lines(draft.personalBoards);
  if (personal.join("\n") !== (defaults.personal_boards ?? []).join("\n"))
    body.personal_boards = personal;
  return Object.keys(body).length ? body : null;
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
  const claude = draft.harness === CLAUDE_CODE_HARNESS;
  if (draft.harness !== (defaults.harness ?? CLAUDE_CODE_HARNESS))
    body.harness = draft.harness;
  // Another harness has its own models: the default is its own.
  const defaultModel = claude ? defaults.model : "";
  if (draft.model.trim() && draft.model.trim() !== defaultModel)
    body.model = draft.model.trim();
  if (claude && draft.effort && draft.effort !== defaults.effort)
    body.effort = draft.effort;
  if (draft.profile.trim()) body.profile = draft.profile.trim();
  if (Number.isInteger(minutes) && minutes !== defaults.minutes)
    body.minutes = minutes;
  if (ask.length) body.ask = ask;
  if (never.length) body.never = never;
  if (draft.board.trim() && draft.board.trim() !== defaults.board)
    body.board = draft.board.trim();
  const proactive = proactiveBody(draft, defaults.proactive);
  if (proactive) body.proactive = proactive;
  const language = draft.language.trim() || FOLLOW_LANGUAGE;
  if (language !== (defaults.language ?? FOLLOW_LANGUAGE))
    body.language = language;
  return Object.keys(body).length ? body : null;
}

function isAgent(value: unknown): value is CompanionAgent {
  const agent = value as CompanionAgent | null;
  return (
    !!agent &&
    typeof agent.enabled === "boolean" &&
    typeof agent.home === "string" &&
    Array.isArray(agent.scratch) &&
    (agent.harness === undefined || typeof agent.harness === "string") &&
    typeof agent.model === "string" &&
    typeof agent.effort === "string" &&
    (agent.profile === undefined ||
      agent.profile === null ||
      typeof agent.profile === "string") &&
    typeof agent.minutes === "number" &&
    Array.isArray(agent.ask) &&
    Array.isArray(agent.never) &&
    typeof agent.board === "string" &&
    !!agent.proactive &&
    typeof agent.proactive.enabled === "boolean" &&
    typeof agent.proactive.sweep_minutes === "number" &&
    !!agent.proactive.sources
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
    Array.isArray(answer.rules) &&
    (answer.harnesses === undefined || Array.isArray(answer.harnesses))
  );
}

/** What a harness offers the agent; its error in words when unreachable. */
export async function harnessOffer(
  harness: string,
  profile: string,
): Promise<HarnessOffer> {
  const query = new URLSearchParams({ harness });
  if (profile) query.set("profile", profile);
  const response = await fetch(
    `/api/voice/companion-agent/harness?${query.toString()}`,
  ).catch(() => null);
  const answer = response ? await response.json().catch(() => null) : null;
  if (!response?.ok || !answer || !Array.isArray(answer.models))
    return {
      models: [],
      profiles: [],
      error:
        typeof answer?.error === "string"
          ? answer.error
          : "Roamgate could not list this harness's models.",
    };
  return {
    models: answer.models,
    profiles: Array.isArray(answer.profiles) ? answer.profiles : [],
    ...(typeof answer.error === "string" ? { error: answer.error } : {}),
    ...(typeof answer.standing === "string"
      ? { standing: answer.standing }
      : {}),
  };
}

/** What the effort field says on a harness without efforts of its own. */
export function effortNote(harness: AgentHarness | undefined): string | null {
  if (!harness || harness.efforts) return null;
  return harness.id === "agy" ? "In AGY's model" : `Set by ${harness.label}`;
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

/** The companion agent's settings as the server reads them now. */
export function loadAgentSettings(): Promise<AgentSettingsAnswer> {
  return request();
}

/**
 * Starts a brief or a sweep now, whatever the schedule; why not, or null
 * once started (its result comes in the companion's conversation).
 */
export async function runProactive(
  kind: "brief" | "sweep",
): Promise<string | null> {
  const response = await fetch("/api/voice/companion/proactive/run", {
    method: "POST",
    headers: { "x-roamgate-voice": "1", "content-type": "application/json" },
    body: JSON.stringify({ kind }),
  }).catch(() => null);
  if (!response) return "Roamgate could not be reached.";
  if (response.ok) return null;
  const answer = await response.json().catch(() => null);
  return typeof answer?.error === "string" ? answer.error : response.statusText;
}

/** Preferences > Companion: the full agent and its standing permissions. */
export function CompanionAgentSettings() {
  const [answer, setAnswer] = useState<AgentSettingsAnswer | null>(null);
  const [draft, setDraft] = useState<AgentDraft | null>(null);
  const [saving, setSaving] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [saved, setSaved] = useState(false);
  const [ran, setRan] = useState<string | null>(null);
  const [offer, setOffer] = useState<HarnessOffer | null>(null);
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

  const harnessId = draft?.harness;
  const profileName = draft?.profile ?? "";
  useEffect(() => {
    if (!harnessId) return;
    let current = true;
    setOffer(null);
    void harnessOffer(harnessId, profileName).then(
      (next) => current && mounted.current && setOffer(next),
    );
    return () => {
      current = false;
    };
  }, [harnessId, profileName]);

  const edit = (patch: Partial<AgentDraft>) => {
    setSaved(false);
    setDraft((current) => (current ? { ...current, ...patch } : current));
  };

  const disabled = !draft || saving;
  const harnesses: AgentHarness[] = answer?.harnesses ?? [
    {
      id: CLAUDE_CODE_HARNESS,
      label: "Claude Code",
      acp: false,
      efforts: true,
    },
  ];
  const harness = harnesses.find((each) => each.id === draft?.harness);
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
                <span>Harness</span>
                <ThemedSelect
                  aria-label="Harness"
                  value={draft.harness}
                  options={harnesses.map((harness) => ({
                    value: harness.id,
                    label: harness.label,
                    ...(harness.refused
                      ? { detail: `Not offered: ${harness.refused}` }
                      : harness.id === CLAUDE_CODE_HARNESS
                        ? { detail: "Default" }
                        : {
                            detail: "Over ACP, its calls decided by Roamgate",
                          }),
                  }))}
                  disabled={disabled}
                  onChange={(value) => {
                    if (value === draft.harness) return;
                    const claude = value === CLAUDE_CODE_HARNESS;
                    edit({
                      harness: value,
                      model: claude ? answer.defaults.model : "",
                      effort: claude ? answer.defaults.effort : "",
                      profile: "",
                    });
                  }}
                />
              </label>
              <label className="form-field">
                <span>Model</span>
                <input
                  type="text"
                  list="companion-agent-models"
                  value={draft.model}
                  placeholder={
                    draft.harness === CLAUDE_CODE_HARNESS
                      ? answer.defaults.model
                      : `${harness?.label ?? draft.harness}'s default`
                  }
                  disabled={disabled}
                  onChange={(event) => edit({ model: event.target.value })}
                />
                <datalist id="companion-agent-models">
                  {(offer?.models ?? []).map((model) => (
                    <option key={model.id} value={model.id}>
                      {model.label}
                    </option>
                  ))}
                </datalist>
              </label>
              <label className="form-field">
                <span>Effort</span>
                <ThemedSelect
                  aria-label="Effort"
                  value={draft.effort}
                  placeholder={effortNote(harness) ?? undefined}
                  options={
                    harness && !harness.efforts
                      ? []
                      : EFFORTS.map((effort) => ({
                          value: effort,
                          label: effort,
                          ...(effort === answer.defaults.effort
                            ? { detail: "Default" }
                            : {}),
                        }))
                  }
                  disabled={disabled || (!!harness && !harness.efforts)}
                  onChange={(value) => edit({ effort: value })}
                />
              </label>
              {draft.harness !== CLAUDE_CODE_HARNESS ? (
                <label className="form-field">
                  <span>Profile</span>
                  <ThemedSelect
                    aria-label="Harness profile"
                    value={draft.profile}
                    options={[
                      {
                        value: "",
                        label: "As installed",
                        detail: "Its own sign-in and settings",
                      },
                      ...[
                        ...(offer?.profiles ?? []),
                        ...(draft.profile &&
                        !(offer?.profiles ?? []).includes(draft.profile)
                          ? [draft.profile]
                          : []),
                      ].map((name) => ({ value: name, label: name })),
                    ]}
                    disabled={disabled}
                    onChange={(value) => edit({ profile: value })}
                  />
                </label>
              ) : null}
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
            {draft.harness !== CLAUDE_CODE_HARNESS ? (
              <p className="companion-agent-harness-note" role="status">
                {offer?.standing ??
                  offer?.error ??
                  `On ${harness?.label ?? draft.harness}, Roamgate answers each call it asks about by the rules below and stops a task when it runs one alone that a rule would ask about. It has Roamgate's own tools (YouTube, the Work board) and its own MCP servers; Claude Code's servers and claude.ai connectors stay Claude Code's.`}
              </p>
            ) : null}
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
            <label className="form-field">
              <span>Language</span>
              <select
                value={draft.language}
                disabled={disabled}
                onChange={(event) => edit({ language: event.target.value })}
              >
                <option value={FOLLOW_LANGUAGE}>The language I speak</option>
                {LANGUAGES.map((language) => (
                  <option key={language} value={language}>
                    {language}
                  </option>
                ))}
                {draft.language !== FOLLOW_LANGUAGE &&
                !(LANGUAGES as readonly string[]).includes(draft.language) ? (
                  <option value={draft.language}>{draft.language}</option>
                ) : null}
              </select>
              <small>
                Briefs, task cards, replies and everything else it writes for
                you. Dictation keeps your words as you said them.
              </small>
            </label>
            <label className="form-field">
              <span>Its own Work board (project)</span>
              <input
                type="text"
                value={draft.board}
                placeholder={answer.defaults.board}
                disabled={disabled}
                onChange={(event) => edit({ board: event.target.value })}
              />
            </label>
            <fieldset className="companion-agent-proactive">
              <legend>
                <label>
                  <input
                    type="checkbox"
                    checked={draft.proactive}
                    disabled={disabled}
                    onChange={(event) =>
                      edit({ proactive: event.target.checked })
                    }
                  />{" "}
                  On its own: a morning brief, and a look around now and then
                </label>
              </legend>
              <div className="companion-agent-inline">
                <label className="form-field">
                  <span>Morning brief at</span>
                  <input
                    type="time"
                    value={draft.brief}
                    disabled={disabled || !draft.proactive}
                    onChange={(event) => edit({ brief: event.target.value })}
                  />
                </label>
                <label className="form-field">
                  <span>Look around every (minutes, 0 for never)</span>
                  <input
                    type="number"
                    min={0}
                    max={1440}
                    value={draft.sweep}
                    disabled={disabled || !draft.proactive}
                    onChange={(event) => edit({ sweep: event.target.value })}
                  />
                </label>
                <label className="form-field">
                  <span>Personal boards at most every (minutes)</span>
                  <input
                    type="number"
                    min={10}
                    max={1440}
                    value={draft.boardEvery}
                    disabled={
                      disabled || !draft.proactive || !draft.sources.boards
                    }
                    onChange={(event) =>
                      edit({ boardEvery: event.target.value })
                    }
                  />
                </label>
                <label className="form-field">
                  <span>Quiet from</span>
                  <input
                    type="time"
                    value={draft.quietFrom}
                    disabled={disabled || !draft.proactive}
                    onChange={(event) =>
                      edit({ quietFrom: event.target.value })
                    }
                  />
                </label>
                <label className="form-field">
                  <span>Quiet until</span>
                  <input
                    type="time"
                    value={draft.quietTo}
                    disabled={disabled || !draft.proactive}
                    onChange={(event) => edit({ quietTo: event.target.value })}
                  />
                </label>
              </div>
              <div
                className="companion-agent-sources"
                role="group"
                aria-label="What it looks at"
              >
                {SOURCES.map(({ key, label }) => (
                  <label key={key}>
                    <input
                      type="checkbox"
                      checked={draft.sources[key]}
                      disabled={disabled || !draft.proactive}
                      onChange={(event) =>
                        edit({
                          sources: {
                            ...draft.sources,
                            [key]: event.target.checked,
                          },
                        })
                      }
                    />{" "}
                    {label}
                  </label>
                ))}
              </div>
              <label className="form-field">
                <span>
                  Other personal boards, one per line (its own is personal;
                  every other board is work, which it leaves to your coding
                  sessions)
                </span>
                <textarea
                  rows={2}
                  value={draft.personalBoards}
                  disabled={
                    disabled || !draft.proactive || !draft.sources.boards
                  }
                  onChange={(event) =>
                    edit({ personalBoards: event.target.value })
                  }
                />
              </label>
              <div className="companion-agent-actions">
                {(["brief", "sweep"] as const).map((kind) => (
                  <button
                    key={kind}
                    type="button"
                    className="ghost"
                    disabled={disabled}
                    onClick={() => {
                      setRan(null);
                      void runProactive(kind).then(
                        (why) =>
                          mounted.current &&
                          setRan(
                            why ??
                              "Started: its result comes in the companion's conversation",
                          ),
                      );
                    }}
                  >
                    {kind === "brief" ? "Brief me now" : "Look around now"}
                  </button>
                ))}
                {ran ? <span role="status">{ran}</span> : null}
              </div>
            </fieldset>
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
