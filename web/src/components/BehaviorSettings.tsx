import {
  Bell,
  Download,
  Keyboard,
  LayoutDashboard,
  MessageSquare,
  Option,
} from "lucide-react";
import { setPaneJumpScope, usePaneJumpScope } from "../paneJumpScope";
import { setDefaultPaneView, useDefaultPaneView } from "../paneView";
import { setVimKeys, useVimKeys } from "../vimKeys";
import { detectShortcutPlatform } from "../shortcutBindings";
import { shortcutLabel } from "../shortcutPreferences";
import { shallowEqual, store, useStoreSelector } from "../store";
import {
  setTerminalOptionAsMeta,
  useTerminalOptionAsMeta,
} from "../terminalOptionKey";

export function BehaviorSettings() {
  const s = useStoreSelector(
    (state) => ({
      taskNotificationPermission: state.taskNotificationPermission,
      taskNotificationsEnabled: state.taskNotificationsEnabled,
      taskNotificationPreferences: state.taskNotificationPreferences,
      taskNotificationTransport: state.taskNotificationTransport,
      taskNotificationBusy: state.taskNotificationBusy,
      automaticUpdateChecksEnabled: state.automaticUpdateChecksEnabled,
    }),
    shallowEqual,
  );
  const optionAsMeta = useTerminalOptionAsMeta();
  const applePlatform = detectShortcutPlatform() === "mac";
  const paneJumpScope = usePaneJumpScope();
  const defaultPaneView = useDefaultPaneView();
  const vim = useVimKeys();
  const notificationStatus = s.taskNotificationBusy
    ? "Saving..."
    : s.taskNotificationPermission === "unsupported"
      ? "Unsupported"
      : s.taskNotificationPermission === "denied"
        ? "Blocked by browser permissions"
        : s.taskNotificationsEnabled
          ? s.taskNotificationTransport === "push"
            ? "On · Background push"
            : "On · Active page only"
          : "Off";

  return (
    <>
      <div className="config-preference-row">
        <span className="config-item-icon">
          <Download size={15} />
        </span>
        <div className="config-item-copy">
          <strong>Automatic update checks</strong>
          <span>{s.automaticUpdateChecksEnabled ? "Enabled" : "Disabled"}</span>
        </div>
        <button
          type="button"
          role="switch"
          aria-label="Automatic update checks"
          aria-checked={s.automaticUpdateChecksEnabled}
          className={
            "settings-switch" + (s.automaticUpdateChecksEnabled ? " is-on" : "")
          }
          onClick={() =>
            store.setAutomaticUpdateChecksEnabled(
              !s.automaticUpdateChecksEnabled,
            )
          }
        >
          <span />
        </button>
      </div>
      <div className="config-preference-row">
        <span className="config-item-icon">
          <LayoutDashboard size={15} />
        </span>
        <div className="config-item-copy">
          <strong>Switch between workspaces</strong>
          <span>
            {`${shortcutLabel("panes.recent")} lists ${
              paneJumpScope === "workspaces"
                ? "one entry per workspace"
                : "recent panes"
            }`}
          </span>
        </div>
        <button
          type="button"
          role="switch"
          aria-label="Switch between workspaces"
          aria-checked={paneJumpScope === "workspaces"}
          className={
            "settings-switch" + (paneJumpScope === "workspaces" ? " is-on" : "")
          }
          onClick={() =>
            setPaneJumpScope(
              paneJumpScope === "workspaces" ? "panes" : "workspaces",
            )
          }
        >
          <span />
        </button>
      </div>
      <div className="config-preference-row">
        <span className="config-item-icon">
          <MessageSquare size={15} />
        </span>
        <div className="config-item-copy">
          <strong>Open agents as a chat</strong>
          <span>
            {defaultPaneView === "chat"
              ? "An agent pane shows its chat once the agent starts; Claude shows its mode's view"
              : "An agent pane shows its terminal; Claude shows its mode's view"}
          </span>
        </div>
        <button
          type="button"
          role="switch"
          aria-label="Open agents as a chat"
          aria-checked={defaultPaneView === "chat"}
          className={
            "settings-switch" + (defaultPaneView === "chat" ? " is-on" : "")
          }
          onClick={() =>
            setDefaultPaneView(defaultPaneView === "chat" ? "terminal" : "chat")
          }
        >
          <span />
        </button>
      </div>
      <div className="config-preference-row">
        <span className="config-item-icon">
          <Keyboard size={15} />
        </span>
        <div className="config-item-copy">
          <strong>Vim keys</strong>
          <span>
            {vim
              ? "In the review, comments, previews and message boxes, on every device"
              : "Plain text boxes and the arrows, on every device"}
          </span>
        </div>
        <button
          type="button"
          role="switch"
          aria-label="Vim keys"
          aria-checked={vim}
          className={"settings-switch" + (vim ? " is-on" : "")}
          onClick={() => setVimKeys(!vim)}
        >
          <span />
        </button>
      </div>
      <div className="config-preference-row">
        <span className="config-item-icon">
          <Bell size={15} />
        </span>
        <div className="config-item-copy">
          <strong>Task notifications</strong>
          <span className="config-notification-status">
            {notificationStatus}
          </span>
        </div>
        <button
          type="button"
          role="switch"
          aria-label="Task notifications"
          aria-disabled={s.taskNotificationBusy}
          aria-checked={s.taskNotificationsEnabled}
          className={
            "settings-switch" + (s.taskNotificationsEnabled ? " is-on" : "")
          }
          onClick={() => {
            if (!s.taskNotificationBusy)
              void store.setTaskNotificationsEnabled(
                !s.taskNotificationsEnabled,
              );
          }}
        >
          <span />
        </button>
      </div>
      {s.taskNotificationsEnabled &&
        (
          [
            [
              "blocked",
              "Task needs attention",
              "An agent waits for you or a review asks for you",
            ],
            [
              "completed",
              "Task completed",
              "Off by default: only what needs you notifies",
            ],
            [
              "quietWithAndroidApp",
              "Don't send Web Push while the Android app is connected",
              null,
            ],
          ] as const
        ).map(([kind, label, help]) => (
          <div className="config-preference-row" key={kind}>
            <div className="config-item-copy">
              <strong>{label}</strong>
              {help ? <span>{help}</span> : null}
            </div>
            <button
              type="button"
              role="switch"
              aria-label={label}
              aria-checked={!!s.taskNotificationPreferences[kind]}
              aria-disabled={s.taskNotificationBusy}
              className={
                "settings-switch" +
                (s.taskNotificationPreferences[kind] ? " is-on" : "")
              }
              onClick={() => {
                if (!s.taskNotificationBusy)
                  void store.setTaskNotificationPreference(
                    kind,
                    !s.taskNotificationPreferences[kind],
                  );
              }}
            >
              <span />
            </button>
          </div>
        ))}
      {applePlatform ? (
        <div className="config-preference-row">
          <span className="config-item-icon">
            <Option size={15} />
          </span>
          <div className="config-item-copy">
            <strong>Option key as Alt in terminals</strong>
            <span>
              {optionAsMeta
                ? "Option sends Alt-modified keys"
                : "Option types characters such as @, [ and ~"}
            </span>
          </div>
          <button
            type="button"
            role="switch"
            aria-label="Option key as Alt in terminals"
            aria-checked={optionAsMeta}
            className={"settings-switch" + (optionAsMeta ? " is-on" : "")}
            onClick={() => setTerminalOptionAsMeta(!optionAsMeta)}
          >
            <span />
          </button>
        </div>
      ) : null}
    </>
  );
}
