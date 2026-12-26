import { useCallback, useEffect, useState } from "react";
import type { ConnectionClient } from "../api";
import { ThemedSelect } from "./ThemedSelect";
import "./EndpointSettings.css";

/** A field a profile's endpoint offers, as the server checked it. */
export type EndpointField =
  | { key: string; label: string; help?: string; type: "bool"; value: boolean }
  | {
      key: string;
      label: string;
      help?: string;
      type: "number";
      value: number;
      min?: number;
      max?: number;
      unit?: string;
    }
  | {
      key: string;
      label: string;
      help?: string;
      type: "choice";
      value: string;
      choices: { value: string; label: string }[];
    };

/** settings.profiles.endpoint_settings.get's answer. */
export type EndpointSettingsReply = {
  state: "ok" | "none" | "unreachable";
  fields: EndpointField[];
  error?: string;
};

/** What the server answered, read defensively: what is not a field the
 * server sends is left out. */
export function parseEndpointSettings(value: unknown): EndpointSettingsReply {
  const raw = (value ?? {}) as Record<string, unknown>;
  const state =
    raw.state === "ok" || raw.state === "unreachable" ? raw.state : "none";
  const fields = (Array.isArray(raw.fields) ? raw.fields : []).filter(
    (field): field is EndpointField => {
      const each = field as Record<string, unknown>;
      if (typeof each?.key !== "string" || typeof each.label !== "string")
        return false;
      if (each.type === "bool") return typeof each.value === "boolean";
      if (each.type === "number") return typeof each.value === "number";
      return (
        each.type === "choice" &&
        typeof each.value === "string" &&
        Array.isArray(each.choices)
      );
    },
  );
  return {
    state,
    fields: state === "ok" ? fields : [],
    ...(typeof raw.error === "string" ? { error: raw.error } : {}),
  };
}

/** The settings a Claude profile's endpoint offers, under that profile:
 * asked by Roamgate's server, nothing drawn when the endpoint has none. */
export function EndpointSettings({
  client,
  profile,
  endpoint,
}: {
  client: Pick<ConnectionClient, "call" | "isCurrent">;
  profile: string;
  /** Its ANTHROPIC_BASE_URL: asked again when it changes. */
  endpoint: string;
}) {
  const [reply, setReply] = useState<EndpointSettingsReply | null>(null);
  const [saving, setSaving] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);

  const load = useCallback(async () => {
    try {
      const answer = parseEndpointSettings(
        await client.call(
          "settings.profiles.endpoint_settings.get",
          { name: profile },
          undefined,
          { lane: "background" },
        ),
      );
      if (client.isCurrent()) setReply(answer);
    } catch {
      if (client.isCurrent()) setReply(null);
    }
  }, [client, profile]);

  useEffect(() => {
    void load();
  }, [load, endpoint]);

  const change = async (key: string, value: boolean | number | string) => {
    setSaving(key);
    setError(null);
    try {
      const answer = parseEndpointSettings(
        await client.call("settings.profiles.endpoint_settings.update", {
          name: profile,
          values: { [key]: value },
        }),
      );
      if (!client.isCurrent()) return;
      setReply(answer);
      if (answer.error) setError(answer.error);
    } catch (e) {
      if (client.isCurrent()) setError((e as Error).message);
    } finally {
      setSaving(null);
    }
  };

  if (!reply || reply.state === "none") return null;
  if (reply.state === "unreachable")
    return (
      <div className="endpoint-settings" aria-label={`${profile}'s endpoint`}>
        <small className="endpoint-settings-quiet" role="status">
          {error ?? "Endpoint unreachable"}
        </small>
      </div>
    );
  if (!reply.fields.length) return null;
  return (
    <div
      className="endpoint-settings"
      role="group"
      aria-label={`${profile}'s endpoint settings`}
    >
      {reply.fields.map((field) => (
        <EndpointFieldRow
          key={field.key}
          field={field}
          profile={profile}
          disabled={saving !== null}
          onChange={(value) => void change(field.key, value)}
        />
      ))}
      {error ? (
        <small className="endpoint-settings-error" role="alert">
          {error}
        </small>
      ) : null}
    </div>
  );
}

function EndpointFieldRow({
  field,
  profile,
  disabled,
  onChange,
}: {
  field: EndpointField;
  profile: string;
  disabled: boolean;
  onChange: (value: boolean | number | string) => void;
}) {
  const id = `endpoint-${profile}-${field.key}`.replace(/[^A-Za-z0-9_-]/g, "-");
  const copy = (
    <span className="endpoint-settings-copy">
      <strong id={`${id}-label`}>{field.label}</strong>
      {field.help ? <small>{field.help}</small> : null}
    </span>
  );
  if (field.type === "bool")
    return (
      <div className="endpoint-settings-row">
        {copy}
        <button
          type="button"
          role="switch"
          aria-labelledby={`${id}-label`}
          aria-checked={field.value}
          disabled={disabled}
          className={`settings-switch${field.value ? " is-on" : ""}`}
          onClick={() => onChange(!field.value)}
        >
          <span />
        </button>
      </div>
    );
  if (field.type === "number")
    return (
      <div className="endpoint-settings-row">
        {copy}
        <span className="endpoint-settings-number">
          <input
            // A new value from the endpoint resets what was typed.
            key={field.value}
            type="number"
            inputMode="decimal"
            aria-labelledby={`${id}-label`}
            min={field.min}
            max={field.max}
            defaultValue={field.value}
            disabled={disabled}
            onKeyDown={(event) => {
              if (event.key === "Enter") event.currentTarget.blur();
            }}
            onBlur={(event) => {
              const typed = event.target.value.trim();
              const value = Number(typed);
              if (typed === "" || !Number.isFinite(value)) {
                event.target.value = String(field.value);
                return;
              }
              if (value !== field.value) onChange(value);
            }}
          />
          {field.unit ? <small>{field.unit}</small> : null}
        </span>
      </div>
    );
  return (
    <div className="endpoint-settings-row">
      {copy}
      <ThemedSelect
        aria-label={field.label}
        value={field.value}
        disabled={disabled}
        options={field.choices.map((choice) => ({
          value: choice.value,
          label: choice.label,
        }))}
        onChange={(value) => {
          if (value !== field.value) onChange(value);
        }}
      />
    </div>
  );
}
