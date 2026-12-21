import {
  ArrowDown,
  AudioLines,
  Brain,
  CalendarDays,
  Check,
  ClipboardList,
  Clock,
  FolderOpen,
  Layers,
  Globe,
  ListChecks,
  type LucideIcon,
  Menu,
  MessageCircle,
  Mic,
  MicOff,
  Reply,
  RotateCcw,
  SendHorizontal,
  SmilePlus,
  PhoneOff,
  Wrench,
  X,
} from "lucide-react";
import {
  type CSSProperties,
  type ReactNode,
  type RefObject,
  useCallback,
  useEffect,
  useLayoutEffect,
  useMemo,
  useRef,
  useState,
  useSyncExternalStore,
} from "react";
import { resetCompanion } from "../companionMemory";
import type { CompanionLinkView } from "../companionProactive";
import {
  type CompanionLogEntry,
  companionCallState,
  companionName,
  endCompanionCall,
  startCompanionCall,
  subscribeCompanionCall,
  sendCompanionHeard,
  toggleCompanionMute,
} from "../companionCall";
import { useFollowScroll } from "../followScroll";
import { store } from "../store";
import { useAllServerAgentSessions } from "../useAllServerAgentSessions";
import { setPaneView } from "../paneView";
import {
  cancelResearch,
  cancelTool,
  parseVoiceSessionId,
  plainText,
  RANGER_VOICE_SESSION,
  REVIEWS_VOICE_SESSION,
} from "../voiceRoute";
import { openAssistant } from "../assistant";
import { openMrReviews } from "../mrReviewsOpen";
import { sendCompanionText } from "../companionText";
import { uploadCompanionImage } from "../companionImages";
import { mentionWaitingInConversation } from "../voiceWaiting";
import { CompanionLineText } from "./CompanionLineText";
import { AgentHistoryComposer } from "./AgentHistoryComposer";
import { answerCompanionTool } from "../companionWeb";
import { subscribeVoiceFronting, voiceFronting } from "../voiceFrontFlag";
import { companionChipText, hearingNow } from "./CompanionChip";
import { useCompanionReading } from "./CompanionReading";
import { type CompanionReading, isBeingSaid } from "../companionReading";
import { CompanionAnswer } from "./CompanionAnswer";
import { CompanionMemories } from "./CompanionMemories";
import { CompanionMake } from "./CompanionMake";
import {
  CompanionRoutines,
  CompanionTasks,
  needsInputCount,
  useCompanionSettings,
  useCompanionTaskList,
} from "./CompanionTasks";
import { type CompanionLabels, companionLabels } from "../companionLabels";
import { CompanionToday } from "./CompanionToday";
import { ShortcutHelp } from "./ShortcutHelp";
import { COMPANION_KEYS } from "../companionKeys";
import { shortcutMatches } from "../shortcutPreferences";
import {
  type CompanionTab,
  companionEscape,
  companionKey,
  companionKeyMachine,
} from "./companionPanelKeys";
import { shownHere, watchProactive } from "../companionProactive";
import {
  type ConversationEntry,
  conversationState,
  loadOlderConversation,
  ownEntry,
  pastEntries,
  reactInConversation,
  subscribeConversation,
  watchConversation,
} from "../companionConversation";
import {
  CallAppButton,
  CallOutputButton,
  useMicrophoneNotice,
} from "./CallOutputButton";
import { CloseButton } from "./CloseButton";
import { MessageReactions, ReactionPicker } from "./ChatReactions";
import { focusDialogElement } from "./dialogFocus";
import { quotedPart, withQuote } from "../companionQuote";
import "./CompanionPanel.css";

const SEND_NOW_KEY =
  typeof navigator !== "undefined" && /Mac|iP/.test(navigator.platform)
    ? "Cmd+Enter"
    : "Ctrl+Enter";

const clock = (at: number) =>
  new Date(at).toLocaleTimeString([], { hour: "2-digit", minute: "2-digit" });

const JOB_STATUS: Record<
  Extract<CompanionLogEntry, { kind: "job" }>["status"],
  string
> = {
  running: "Working",
  answered: "Answered",
  "no answer": "No answer",
  "not started": "Not started",
};

const WEB_STATUS: Record<
  Extract<CompanionLogEntry, { kind: "web" }>["status"],
  string
> = {
  searching: "Searching the web",
  done: "Found",
  failed: "Not found",
  cancelled: "Cancelled",
};

const TOOL_STATUS: typeof WEB_STATUS = {
  searching: "Working",
  done: "Done",
  failed: "Failed",
  cancelled: "Cancelled",
};

/** A held call's status: waiting for the user, then how it ended. */
const HELD_STATUS: Record<
  NonNullable<Extract<CompanionLogEntry, { kind: "web" }>["heldOutcome"]>,
  string
> = {
  confirmed: "Confirmed",
  declined: "Declined",
  expired: "No longer waiting",
};

function webStatus(entry: Extract<CompanionLogEntry, { kind: "web" }>) {
  if (entry.held)
    return entry.heldOutcome
      ? HELD_STATUS[entry.heldOutcome]
      : "Waiting for your OK";
  return (entry.tool ? TOOL_STATUS : WEB_STATUS)[entry.status];
}

const LINK = /\[([^\]\n]+)\]\((https?:\/\/[^\s)]+)\)|(https?:\/\/[^\s)\]>]+)/g;

/**
 * A web search's answer as text, its links clickable: what it says is
 * web data, shown as such (no HTML), links opening apart.
 */
export function linkedText(text: string): ReactNode[] {
  const parts: ReactNode[] = [];
  let last = 0;
  for (const match of text.matchAll(LINK)) {
    const at = match.index ?? 0;
    if (at > last) parts.push(text.slice(last, at));
    const url = match[2] ?? match[3]!;
    parts.push(
      <a key={at} href={url} target="_blank" rel="noopener noreferrer">
        {match[1] ?? url}
      </a>,
    );
    last = at + match[0].length;
  }
  if (last < text.length) parts.push(text.slice(last));
  return parts;
}

function WebEntry({
  entry,
}: {
  entry: Extract<CompanionLogEntry, { kind: "web" }>;
}) {
  const waiting = entry.held && !entry.heldOutcome;
  return (
    <li
      className={`companion-panel-job companion-panel-web is-${entry.status}${waiting ? " is-held" : ""}`}
    >
      {/* One line, what it does and on what, unfolded on a tap; open while
          it waits for the user's OK, which it reads back. */}
      <details className="companion-panel-job-fold" open={waiting || undefined}>
        <summary className="companion-panel-job-head">
          <span className="companion-panel-time">{clock(entry.at)}</span>
          {entry.tool ? (
            <Wrench size={13} aria-label="Tools" />
          ) : (
            <Globe size={13} aria-label="Web" />
          )}
          <span className="companion-panel-job-line">
            {webStatus(entry)}: {entry.question}
            {entry.status === "searching" && entry.steps.length
              ? ` (${entry.steps[entry.steps.length - 1]})`
              : ""}
          </span>
          {entry.status === "searching" ? (
            <button
              type="button"
              className="companion-panel-cancel"
              onClick={(event) => {
                // Not the fold's toggle.
                event.preventDefault();
                void (entry.tool ? cancelTool : cancelResearch)(entry.job);
              }}
            >
              Cancel
            </button>
          ) : null}
        </summary>
        <p className="companion-panel-words">{entry.question}</p>
        {entry.answer ? (
          <p className="companion-panel-answer">
            {linkedText(plainText(entry.answer))}
          </p>
        ) : entry.spoken ? (
          <p className="companion-panel-answer">{entry.spoken}</p>
        ) : entry.error ? (
          <p className="companion-panel-said">{entry.error}</p>
        ) : null}
        <HowLine how={entry.how} />
        {entry.sources?.length ? (
          <ul className="companion-panel-sources" aria-label="Sources">
            {entry.sources.map((source) => (
              <li key={source.url}>
                <a href={source.url} target="_blank" rel="noopener noreferrer">
                  {source.title}
                </a>
              </li>
            ))}
          </ul>
        ) : null}
      </details>
      {waiting ? (
        // The call read back above is made only on the user's yes: said,
        // typed, or here.
        <div
          className="companion-panel-held"
          role="group"
          aria-label="Do what it read back?"
        >
          <button
            type="button"
            className="primary-btn"
            onClick={() => void answerCompanionTool(entry.id, "yes")}
          >
            <Check size={14} aria-hidden="true" /> Yes, do it
          </button>
          <button
            type="button"
            className="secondary-btn"
            onClick={() => void answerCompanionTool(entry.id, "no")}
          >
            <X size={14} aria-hidden="true" /> No
          </button>
        </div>
      ) : null}
    </li>
  );
}

/**
 * A line the companion says now: the sentence it is at marked, as its
 * strip shows it (CompanionReading.tsx).
 */
function SayingText({ reading }: { reading: CompanionReading }) {
  return (
    <p>
      {reading.sentences.map((sentence, at) => (
        <span
          // Sentences repeat ("Ok."): their place is their key.
          key={at}
          className={at === reading.index ? "companion-panel-now" : undefined}
          aria-current={at === reading.index ? "true" : undefined}
        >
          {sentence}{" "}
        </span>
      ))}
    </p>
  );
}

/**
 * A turn of the conversation as the server keeps it: taken on another
 * page or device, or before this page loaded.
 */
function PastEntry({
  entry,
  name,
  onReply,
}: {
  entry: ConversationEntry;
  name: string;
  onReply: (quote: string) => void;
}) {
  const time = <span className="companion-panel-time">{clock(entry.at)}</span>;
  switch (entry.kind) {
    case "heard":
    case "said":
      return (
        <li className={`companion-panel-line is-${entry.kind} is-past`}>
          {time}
          <VoiceMark spoken={entry.channel === "voice"} />
          <span className="companion-panel-who">
            {entry.kind === "heard" ? "You" : name}
          </span>
          <Folded>
            <CompanionLineText text={entry.text} />
          </Folded>
          <HowLine how={entry.how} />
          <LineActions served={entry} text={entry.text} onReply={onReply} />
        </li>
      );
    case "answer":
      return (
        <li className="companion-panel-line is-answer is-past">
          {time}
          <span className="companion-panel-who">{name}</span>
          <p className="companion-panel-reading-head">
            {entry.who ?? "An agent"}'s answer, whole:
          </p>
          <CompanionAnswer text={entry.text} />
        </li>
      );
    case "work":
      return (
        <li className="companion-panel-job is-past">
          <div className="companion-panel-job-head">
            {time}
            <span className="companion-panel-session">
              {entry.who ?? "A session"}
            </span>
            <span className="companion-panel-status">Given</span>
          </div>
          <CompanionLineText
            className="companion-panel-words"
            text={entry.text}
          />
        </li>
      );
    case "proactive":
      // What it did on its own: its words, as any of its lines, with what
      // it was about.
      return (
        <li className="companion-panel-line is-said is-proactive is-past">
          {time}
          <span className="companion-panel-who">{name}</span>
          <span className="companion-panel-about">
            <Wrench size={11} aria-hidden="true" /> {entry.who ?? "On its own"}
          </span>
          <CompanionAnswer text={entry.text} />
          <HowLine how={entry.how} />
          <LineActions served={entry} text={entry.text} onReply={onReply} />
        </li>
      );
    case "lookup": {
      const tools = entry.who === "tools";
      return (
        <li className="companion-panel-job companion-panel-web is-past">
          <details className="companion-panel-job-fold">
            <summary className="companion-panel-job-head">
              {time}
              {tools ? (
                <Wrench size={13} aria-hidden="true" />
              ) : (
                <Globe size={13} aria-hidden="true" />
              )}
              <span className="companion-panel-job-line">
                {tools ? "Used its tools" : "Looked up on the web"}:{" "}
                {entry.text}
              </span>
            </summary>
            <p className="companion-panel-words">{entry.text}</p>
            <HowLine how={entry.how} />
          </details>
        </li>
      );
    }
  }
}

/** A spoken turn's mark: said or heard on a call. */
function VoiceMark({ spoken }: { spoken: boolean }) {
  if (!spoken) return null;
  return (
    <AudioLines
      size={12}
      className="companion-panel-voice-mark"
      aria-label="Spoken"
    />
  );
}

/** Lines shown of a long message before Show more. */
const FOLDED_LINES = 8;

/**
 * A long message folded after FOLDED_LINES lines, with Show more; a short
 * one as it is.
 */
function Folded({ children }: { children: ReactNode }) {
  const ref = useRef<HTMLDivElement | null>(null);
  const [long, setLong] = useState(false);
  const [open, setOpen] = useState(false);
  useLayoutEffect(() => {
    const box = ref.current;
    if (!box || open) return;
    const measure = () => setLong(box.scrollHeight > box.clientHeight + 2);
    measure();
    if (typeof ResizeObserver === "undefined") return;
    const watch = new ResizeObserver(measure);
    watch.observe(box);
    return () => watch.disconnect();
  }, [open]);
  return (
    <>
      <div
        ref={ref}
        className={`companion-panel-fold${open ? " is-open" : ""}`}
        style={{ "--fold-lines": FOLDED_LINES } as CSSProperties}
      >
        {children}
      </div>
      {long || open ? (
        <button
          type="button"
          className="companion-panel-more"
          aria-expanded={open}
          onClick={() => setOpen(!open)}
        >
          {open ? "Show less" : "Show more"}
        </button>
      ) : null}
    </>
  );
}

/** How near the top of the conversation its older part is loaded, in px. */
const OLDER_AT_PX = 200;

/** The companion's message box keeps its draft under this key. */
const COMPANION_DRAFT_KEY = "companion";

/**
 * How a line came (where its words went, whose answer it tells), folded:
 * one tap away, never in the way of what was said.
 */
function HowLine({ how }: { how?: string }) {
  if (!how) return null;
  return (
    <details className="companion-panel-how">
      <summary>How</summary>
      <span>{how}</span>
    </details>
  );
}

/**
 * A line's reactions and its two actions: react (also a long press) and
 * answer a part of it (the part selected, else the line), quoted in the
 * message box.
 */
function LineActions({
  served,
  text,
  onReply,
}: {
  /** The line as the server keeps it; none yet: no reaction to put. */
  served?: ConversationEntry;
  text: string;
  onReply: (quote: string) => void;
}) {
  const [reacting, setReacting] = useState(false);
  const chosen = served?.reactions ?? [];
  const react = (emoji: string, on: boolean) => {
    if (served) void reactInConversation(served.seq, emoji, on);
  };
  return (
    <>
      <MessageReactions
        emojis={chosen}
        onRemove={(emoji) => react(emoji, false)}
      />
      <span className="companion-panel-line-actions">
        {served ? (
          <button
            type="button"
            className="companion-panel-line-action"
            aria-label="React"
            title="React"
            onClick={() => setReacting(true)}
          >
            <SmilePlus size={12} aria-hidden="true" />
          </button>
        ) : null}
        <button
          type="button"
          className="companion-panel-line-action"
          aria-label="Answer this"
          title="Answer this part: select words first to quote only them"
          onMouseDown={(event) => event.preventDefault()}
          onClick={() =>
            onReply(quotedPart(text, window.getSelection?.()?.toString() ?? ""))
          }
        >
          <Reply size={12} aria-hidden="true" />
        </button>
      </span>
      {reacting ? (
        <ReactionPicker
          chosen={chosen}
          onPick={react}
          onClose={() => setReacting(false)}
        />
      ) : null}
    </>
  );
}

/**
 * Typing to the companion, as one talks to it on a call, or instead of a
 * call: Enter sends, the answer is written above. It is the agent chats'
 * message box, Vim keys included with the one Vim keys setting.
 */
function CompanionComposer({
  name,
  onSent,
  boxRef,
  quote,
  onQuoteDone,
  inCall,
}: {
  name: string;
  /** In a call: its controls are at the window's top, not on the box. */
  inCall: boolean;
  onSent: () => void;
  boxRef: RefObject<HTMLDivElement | null>;
  /** The part of the conversation the next message answers. */
  quote: string | null;
  onQuoteDone: () => void;
}) {
  return (
    <div ref={boxRef} className="companion-panel-composer">
      {quote ? (
        <div className="companion-panel-quote" aria-label="Answering">
          <Reply size={12} aria-hidden="true" />
          <span>{quote}</span>
          <button
            type="button"
            aria-label="Answer without quoting"
            title="Answer without quoting"
            onClick={onQuoteDone}
          >
            <X size={12} aria-hidden="true" />
          </button>
        </div>
      ) : null}
      <AgentHistoryComposer
        draftKey={COMPANION_DRAFT_KEY}
        // It always takes text: nothing to warn about before sending.
        status="idle"
        label={`Write to ${name}`}
        placeholder={`Ask ${name} anything`}
        sendTo={name}
        enterSends
        roundSend
        // Pasted, dropped or picked (a phone's camera too): the model sees it.
        onUploadImage={uploadCompanionImage}
        onSend={async (text) => {
          const typed = text.trim();
          if (!typed) return;
          // What one writes is read with its answer: back to the newest.
          onSent();
          void sendCompanionText(withQuote(typed, quote));
          onQuoteDone();
        }}
        onError={(message) => store.notify({ kind: "error", message })}
        // One rounded box: attach, dictate and the call on it.
        voice={inCall ? undefined : COMPOSER_CALL}
      />
    </div>
  );
}

/** The box's call button and its dictation, outside a call. */
const COMPOSER_CALL = {
  listen: true,
  state: "off" as const,
  level: 0,
  muted: false,
  held: [],
  onSendHeld: () => {},
  onDropHeld: () => {},
  onToggle: () => startCompanionCall(),
  onToggleMute: () => {},
};

/**
 * The companion's own conversation, apart from any workspace: what it
 * heard and said on its calls, and the work it started on which session
 * and how it went. A session's name opens that session's chat. It takes
 * text too, in a call or without one; each new `ask` (its shortcut, the
 * menus, its chip outside a call) focuses its message box.
 */
/**
 * The window's menu, a round button at its top left: Today, the
 * memories, starting over and, in a call, where it plays and the app it
 * runs in. Nothing of it takes a row of the window.
 */
function CompanionMenu({
  view,
  onView,
  inCall,
  onClose,
  words,
}: {
  view: CompanionView;
  onView: (view: CompanionView) => void;
  inCall: boolean;
  onClose: () => void;
  words: CompanionLabels;
}) {
  const [open, setOpen] = useState(false);
  const boxRef = useRef<HTMLDivElement | null>(null);
  useEffect(() => {
    if (!open) return;
    // A tap elsewhere puts it away.
    const away = (event: PointerEvent) => {
      if (!boxRef.current?.contains(event.target as Node)) setOpen(false);
    };
    document.addEventListener("pointerdown", away);
    return () => document.removeEventListener("pointerdown", away);
  }, [open]);
  const pick = (next: CompanionView) => {
    setOpen(false);
    onView(view === next ? "chat" : next);
  };
  return (
    <div ref={boxRef} className="companion-panel-menu-box">
      <button
        type="button"
        className="companion-panel-round companion-panel-menu-button"
        aria-label="Menu"
        aria-expanded={open}
        aria-controls="companion-panel-menu"
        title="Today, memories, start over"
        onClick={() => setOpen(!open)}
      >
        <Menu size={17} aria-hidden="true" />
      </button>
      <div
        id="companion-panel-menu"
        className="companion-panel-menu"
        role="group"
        aria-label="Menu"
        hidden={!open}
      >
        <button
          type="button"
          aria-pressed={view === "today"}
          onClick={() => pick("today")}
        >
          <CalendarDays size={15} aria-hidden="true" /> Today
        </button>
        <button
          type="button"
          aria-pressed={view === "memories"}
          onClick={() => pick("memories")}
        >
          <Brain size={15} aria-hidden="true" /> Memories
        </button>
        <button
          type="button"
          aria-pressed={view === "boards"}
          onClick={() => pick("boards")}
        >
          <ClipboardList size={15} aria-hidden="true" /> {words.boards}
        </button>
        <button
          type="button"
          aria-pressed={view === "routines"}
          onClick={() => pick("routines")}
        >
          <Clock size={15} aria-hidden="true" /> {words.routines}
        </button>
        {inCall ? (
          <CallAppButton className="companion-panel-menu-item" withLabel />
        ) : null}
        {inCall ? (
          <CallOutputButton className="companion-panel-menu-item" withLabel />
        ) : null}
        <StartOverButton />
        <button
          type="button"
          onClick={() => {
            setOpen(false);
            onClose();
          }}
        >
          <X size={15} aria-hidden="true" /> Close
        </button>
      </div>
    </div>
  );
}

/** How long the second click may come after the first. */
const START_OVER_CONFIRM_MS = 5000;

/**
 * Clears the companion's memory across calls and its running sessions
 * (voice-memory.ts), after a second click.
 */
function StartOverButton() {
  const [confirming, setConfirming] = useState(false);
  const [busy, setBusy] = useState(false);
  useEffect(() => {
    if (!confirming) return;
    const timer = setTimeout(() => setConfirming(false), START_OVER_CONFIRM_MS);
    return () => clearTimeout(timer);
  }, [confirming]);
  return (
    <button
      type="button"
      className="companion-panel-start-over"
      disabled={busy}
      title="Start over: the companion forgets this conversation; its memories stay"
      aria-label="Start over: forget this conversation, the memories stay"
      onClick={() => {
        if (!confirming) return setConfirming(true);
        setConfirming(false);
        setBusy(true);
        void resetCompanion().then((done) => {
          setBusy(false);
          if (!done)
            store.notify({
              kind: "error",
              message: "The companion could not start over",
            });
        });
      }}
    >
      <RotateCcw size={15} aria-hidden="true" />
      {confirming ? (
        "Forget this conversation?"
      ) : (
        <span className="companion-panel-start-over-label">Start over</span>
      )}
    </button>
  );
}

/**
 * The companion's window, laid out as Duet's app: the conversation first,
 * what it runs in the background, and what it made; its day one tap away.
 */
type CompanionView =
  | "chat"
  | "all"
  | "tasks"
  | "make"
  | "boards"
  | "routines"
  | "today"
  | "memories";

/** The views a list of tasks shows, and what it lists. */
const TASK_SCOPES = { all: "all", tasks: "tasks", boards: "boards" } as const;

/** The phone's tab bar: the conversation, the tasks, what it made. */
const COMPANION_TABS: ReadonlyArray<{
  view: CompanionView;
  label: (words: CompanionLabels) => string;
  Icon: LucideIcon;
}> = [
  { view: "chat", label: (w) => w.chat, Icon: MessageCircle },
  { view: "tasks", label: (w) => w.tasks, Icon: ListChecks },
  { view: "make", label: (w) => w.make, Icon: FolderOpen },
];

/** The wide window's nav, as Duet's: everything, the tasks, what it made,
 * the conversation, then its boards and its routines. */
const COMPANION_NAV: ReadonlyArray<{
  view: CompanionView;
  label: (words: CompanionLabels) => string;
  Icon: LucideIcon;
  /** A space before it: its boards and routines, apart from the views. */
  gap?: boolean;
}> = [
  { view: "all", label: (w) => w.all, Icon: Layers },
  { view: "tasks", label: (w) => w.tasks, Icon: ListChecks },
  { view: "make", label: (w) => w.make, Icon: FolderOpen },
  { view: "chat", label: (w) => w.chat, Icon: MessageCircle },
  { view: "boards", label: (w) => w.boards, Icon: ClipboardList, gap: true },
  { view: "routines", label: (w) => w.routines, Icon: Clock },
];

function CompanionNav({
  name,
  view,
  important,
  words,
  onView,
}: {
  name: string;
  view: CompanionView;
  important: number;
  words: CompanionLabels;
  onView: (view: CompanionView) => void;
}) {
  return (
    <nav className="companion-panel-nav" aria-label={`${name}'s views`}>
      {COMPANION_NAV.map(({ view: each, label, Icon, gap }) => (
        <div
          key={each}
          className={`companion-panel-nav-entry${gap ? " is-apart" : ""}`}
        >
          <button
            type="button"
            aria-pressed={view === each}
            onClick={() => onView(each)}
          >
            <Icon size={15} aria-hidden="true" />
            <span>{label(words)}</span>
            {each === "tasks" && important > 0 ? (
              <span className="companion-panel-nav-count">{important}</span>
            ) : null}
          </button>
        </div>
      ))}
    </nav>
  );
}

/** The window is wide enough for Duet's three panes. */
function useWideCompanion(): boolean {
  const read = () =>
    typeof window !== "undefined" &&
    document.documentElement.dataset.layout !== "mobile" &&
    window.innerWidth >= 900;
  const [wide, setWide] = useState(read);
  useEffect(() => {
    const update = () => setWide(read());
    window.addEventListener("resize", update);
    const observer = new MutationObserver(update);
    observer.observe(document.documentElement, {
      attributes: true,
      attributeFilter: ["data-layout"],
    });
    return () => {
      window.removeEventListener("resize", update);
      observer.disconnect();
    };
  }, []);
  return wide;
}

/**
 * The window's views as a phone app's tab bar, at its foot: an icon each,
 * the one shown lit, and how many tasks wait on the user on Tasks.
 */
function CompanionTabBar({
  name,
  view,
  needsInput,
  words,
  onView,
}: {
  name: string;
  view: CompanionView;
  needsInput: number;
  words: CompanionLabels;
  onView: (view: CompanionView) => void;
}) {
  return (
    <nav className="companion-panel-tabs" aria-label={`${name}'s views`}>
      {COMPANION_TABS.map(({ view: tab, label: labelOf, Icon }) => {
        const label = labelOf(words);
        const title = label;
        const badge = tab === "tasks" && needsInput > 0 ? needsInput : 0;
        return (
          <button
            type="button"
            key={tab}
            aria-pressed={
              view === tab || (tab === "tasks" && view in TASK_SCOPES)
            }
            aria-label={
              badge
                ? `${label}, ${badge} need${badge === 1 ? "s" : ""} input`
                : label
            }
            title={title}
            onClick={() => onView(tab)}
          >
            <span className="companion-panel-tab-icon">
              <Icon size={20} aria-hidden="true" />
              {badge ? (
                <span className="companion-panel-tab-badge" aria-hidden="true">
                  {badge > 99 ? "99+" : badge}
                </span>
              ) : null}
            </span>
            <span className="companion-panel-tab-label" aria-hidden="true">
              {label}
            </span>
          </button>
        );
      })}
    </nav>
  );
}

/** The view asked from outside ("conversation" is the chat). */
function shownView(asked?: CompanionLinkView): CompanionView {
  return asked === undefined || asked === "conversation" ? "chat" : asked;
}

export function CompanionPanel({
  onClose,
  ask = 0,
  view: askedView,
  viewAsk = 0,
}: {
  onClose: () => void;
  ask?: number;
  /** The view to show, asked anew each time `viewAsk` changes. */
  view?: CompanionLinkView;
  viewAsk?: number;
}) {
  const [view, setView] = useState<CompanionView>(shownView(askedView));
  // One list for the Tasks view and its tab's count, read while open.
  const taskList = useCompanionTaskList(true);
  const settings = useCompanionSettings();
  const words = companionLabels(settings?.language);
  const wide = useWideCompanion();
  // The part of the conversation the next typed message answers.
  const [quote, setQuote] = useState<string | null>(null);
  const answerPart = (part: string) => {
    setQuote(part);
    composerRef.current
      ?.querySelector<HTMLElement>("textarea, [contenteditable='true']")
      ?.focus();
  };
  useEffect(() => {
    if (viewAsk && askedView) setView(shownView(askedView));
  }, [viewAsk, askedView]);
  // What it did on its own while the user was away comes in the
  // conversation, and while it is open.
  useEffect(() => watchProactive(), []);
  // The whole conversation, from every page and before this one loaded.
  useEffect(() => watchConversation(), []);
  const call = useSyncExternalStore(subscribeCompanionCall, companionCallState);
  const conversation = useSyncExternalStore(
    subscribeConversation,
    conversationState,
  );
  // Every connection's sessions, for typed turns to name (voiceSessions).
  useAllServerAgentSessions(true);
  const fronting = useSyncExternalStore(subscribeVoiceFronting, voiceFronting);
  const reading = useCompanionReading();
  const microphoneNotice = useMicrophoneNotice();
  const dialogRef = useRef<HTMLDivElement | null>(null);
  const composerRef = useRef<HTMLDivElement | null>(null);
  // Opened without a call: the answers that came while the user was away
  // are mentioned here, in writing, once (a call mentions them itself).
  useEffect(() => {
    if (!companionCallState().open) void mentionWaitingInConversation();
  }, []);
  useEffect(() => {
    if (!ask || !composerRef.current)
      return focusDialogElement(dialogRef.current);
    // The box takes the focus once drawn: the Vim one comes with its
    // editor, loaded on first use; the dialog has the keys meanwhile.
    const field = () =>
      composerRef.current?.querySelector<HTMLElement>(
        "textarea, [contenteditable='true']",
      ) ?? null;
    let stop = () => {};
    let timer: ReturnType<typeof setTimeout> | undefined;
    let tries = 0;
    const take = () => {
      const box = field();
      if (box) stop = focusDialogElement(box);
      else {
        if (tries === 0) dialogRef.current?.focus({ preventScroll: true });
        if (++tries < 80) timer = setTimeout(take, 25);
      }
    };
    take();
    return () => {
      clearTimeout(timer);
      stop();
    };
  }, [ask]);
  // The newest at the bottom, in view as it comes (lines, streamed words,
  // a search's steps), unless the reader scrolled up to read.
  const follow = useFollowScroll<HTMLOListElement>();
  const logRef = useRef<HTMLOListElement | null>(null);
  const followRef = follow.ref;
  const setLogRef = useCallback(
    (element: HTMLOListElement | null) => {
      logRef.current = element;
      followRef(element);
    },
    [followRef],
  );
  // Scrolled back to the top: the part before is loaded, the reader kept
  // where they were as it comes in above.
  const heightBefore = useRef<number | null>(null);
  const loadOlder = () => {
    if (!conversation.more || conversation.loadingOlder) return;
    heightBefore.current = logRef.current?.scrollHeight ?? null;
    void loadOlderConversation();
  };
  const firstSeq = conversation.entries[0]?.seq;
  useLayoutEffect(() => {
    const list = logRef.current;
    const before = heightBefore.current;
    heightBefore.current = null;
    if (list && before !== null) list.scrollTop += list.scrollHeight - before;
  }, [firstSeq]);
  const past = pastEntries(conversation.entries, call.log, shownHere);
  const shown: (
    | { at: number; past: ConversationEntry }
    | { at: number; own: CompanionLogEntry }
  )[] = [
    ...past.map((entry) => ({ at: entry.at, past: entry })),
    ...call.log.map((entry) => ({ at: entry.at, own: entry })),
  ].sort((a, b) => a.at - b.at);
  const hearingRef = useRef(false);
  const [helpOpen, setHelpOpen] = useState(false);
  const machine = useMemo(companionKeyMachine, []);
  // The keys' view of the window, current at each key.
  const keyHost = useRef({ view, helpOpen });
  keyHost.current = { view, helpOpen };
  /** The message box focused, the Chat tab shown first; false: none. */
  const focusComposer = useCallback(() => {
    if (!voiceFronting()) return false;
    setView("chat");
    let tries = 0;
    const take = () => {
      const box = composerRef.current?.querySelector<HTMLElement>(
        "textarea, [contenteditable='true']",
      );
      if (box) box.focus({ preventScroll: true });
      else if (++tries < 40) setTimeout(take, 25);
    };
    take();
    return true;
  }, []);
  useEffect(() => {
    // Ahead of the message box, whose Vim editor keeps its keys; the app's
    // own handler steps aside for a dialog, so the window runs its keys.
    const onKey = (event: KeyboardEvent) => {
      if (event.isComposing) return;
      const dialog = dialogRef.current;
      // The help takes its own keys (ShortcutHelp).
      if (!dialog || keyHost.current.helpOpen) return;
      // A dialog over this one (the image viewer, a confirmation).
      if (
        event.target instanceof Element &&
        !dialog.contains(event.target) &&
        event.target !== document.body
      )
        return;
      const host = {
        dialog,
        view: keyHost.current.view,
        setView: (next: CompanionTab) => setView(next),
        focusComposer,
        toggleHelp: () => setHelpOpen((open) => !open),
        onClose,
      };
      const take = () => {
        event.preventDefault();
        event.stopPropagation();
      };
      // Its own shortcuts from the app: open/close it, ask it in writing.
      if (shortcutMatches(event, "companion.open")) {
        take();
        if (!event.repeat) onClose();
        return;
      }
      if (shortcutMatches(event, "companion.ask")) {
        take();
        if (!event.repeat) focusComposer();
        return;
      }
      if (event.key === "Escape") {
        if (companionEscape(event, host)) take();
        return;
      }
      // Mod+Enter: what is being said goes now, not the box's draft.
      if (
        event.key === "Enter" &&
        (event.metaKey || event.ctrlKey) &&
        hearingRef.current
      ) {
        take();
        sendCompanionHeard();
        return;
      }
      if (companionKey(event, host, machine)) take();
    };
    window.addEventListener("keydown", onKey, { capture: true });
    return () =>
      window.removeEventListener("keydown", onKey, { capture: true });
  }, [onClose, focusComposer, machine]);
  const name = companionName();
  const status = call.open
    ? `${microphoneNotice ? "microphone off, " : call.muted ? "muted, " : ""}${companionChipText(call.presence, 0)}`
    : companionChipText(call.presence, 0);
  // What the user says now, written as the transcriber hears it; once the
  // utterance ends it is logged as their line and this goes.
  const hearing = call.open ? hearingNow(call) : null;
  hearingRef.current = hearing !== null;
  const open = (session: string) => {
    // Ranger's or the reviews agent's chat: a question the companion gave.
    if (session === RANGER_VOICE_SESSION) {
      onClose();
      openAssistant();
      return;
    }
    if (session === REVIEWS_VOICE_SESSION) {
      onClose();
      openMrReviews(undefined, "chat");
      return;
    }
    const target = parseVoiceSessionId(session);
    if (!target) return;
    onClose();
    setPaneView(target.connectionId, target.paneId, "chat");
    void store.jumpToConnectionPane(target.connectionId, target.paneId);
  };
  return (
    <div
      className="modal-backdrop companion-panel-backdrop"
      onMouseDown={(event) => {
        if (event.target === event.currentTarget) onClose();
      }}
    >
      <div
        ref={dialogRef}
        className={`modal companion-panel${wide ? " is-wide" : ""}`}
        tabIndex={-1}
        role="dialog"
        aria-modal="true"
        aria-label={`${name}'s conversation`}
      >
        <div className="companion-panel-top">
          <CompanionMenu
            view={view}
            onView={setView}
            inCall={call.open}
            onClose={onClose}
            words={words}
          />
          <div
            className={`companion-panel-mark is-${call.presence}${call.open ? " is-call" : ""}`}
            role="group"
            aria-label={call.open ? `Call with ${name}` : name}
          >
            <button
              type="button"
              className="companion-panel-mark-main"
              title={
                call.open
                  ? (microphoneNotice ?? `In a call with ${name}`)
                  : `Call ${name}`
              }
              aria-label={
                call.open ? `${name}: ${status}` : `Call ${name}: ${status}`
              }
              onClick={call.open ? undefined : () => startCompanionCall()}
            >
              <span className="companion-panel-mark-dot" aria-hidden="true" />
              <span className="companion-panel-mark-name">{name}</span>
              <span className="companion-panel-mark-state">{status}</span>
            </button>
            {call.open ? (
              <>
                <button
                  type="button"
                  className={`companion-panel-round companion-panel-mute${call.muted ? " is-muted" : ""}`}
                  aria-pressed={call.muted}
                  aria-label={call.muted ? "Unmute" : "Mute"}
                  title={
                    call.muted
                      ? "Unmute: listen again"
                      : "Mute: it still speaks, nothing is listened to"
                  }
                  onClick={toggleCompanionMute}
                >
                  {call.muted ? (
                    <MicOff size={15} aria-hidden="true" />
                  ) : (
                    <Mic size={15} aria-hidden="true" />
                  )}
                </button>
                <button
                  type="button"
                  className="companion-panel-round companion-panel-hang-up"
                  aria-label="Hang up"
                  title="Hang up"
                  onClick={() => endCompanionCall()}
                >
                  <PhoneOff size={15} aria-hidden="true" />
                </button>
              </>
            ) : null}
          </div>
          <CloseButton onClick={onClose} />
        </div>
        {wide ? (
          <CompanionNav
            name={name}
            view={view}
            important={needsInputCount(taskList)}
            words={words}
            onView={setView}
          />
        ) : null}
        {view === "today" ? (
          <div className="companion-panel-body companion-panel-pane">
            <CompanionToday />
          </div>
        ) : view === "memories" ? (
          <div className="companion-panel-body companion-panel-pane">
            <CompanionMemories />
          </div>
        ) : view === "all" || view === "tasks" || view === "boards" ? (
          <div className="companion-panel-body companion-panel-pane">
            <CompanionTasks
              key={view}
              list={taskList}
              name={name}
              scope={TASK_SCOPES[view]}
              narrow={!wide}
              settings={settings}
            />
          </div>
        ) : view === "routines" ? (
          <div className="companion-panel-body companion-panel-pane">
            <CompanionRoutines list={taskList} settings={settings} />
          </div>
        ) : view === "make" ? (
          <div className="companion-panel-body companion-panel-pane">
            <CompanionMake active />
          </div>
        ) : null}
        <div className="companion-panel-body" hidden={view !== "chat"}>
          <ol
            ref={setLogRef}
            className="companion-panel-log"
            aria-label="Conversation"
            onScroll={(event) => {
              if (event.currentTarget.scrollTop < OLDER_AT_PX) loadOlder();
            }}
          >
            {conversation.more ? (
              <li className="companion-panel-older">
                <button
                  type="button"
                  className="secondary-btn"
                  disabled={conversation.loadingOlder}
                  onClick={loadOlder}
                >
                  {conversation.loadingOlder ? "Loading..." : "Earlier"}
                </button>
              </li>
            ) : null}
            {shown.length ? null : (
              <li className="companion-panel-empty">
                Nothing said yet. Call {name} and talk, or write below: it
                answers, looks things up on the web, and takes care of what you
                ask.
              </li>
            )}
            {shown.map((item) => {
              if ("past" in item)
                return (
                  <PastEntry
                    key={`past-${item.past.seq}`}
                    entry={item.past}
                    name={name}
                    onReply={answerPart}
                  />
                );
              const entry = item.own;
              return entry.kind === "web" ? (
                <WebEntry key={entry.id} entry={entry} />
              ) : entry.kind === "job" ? (
                // How work went to a session, folded: what was done is
                // said in the conversation; this is the routing.
                <li
                  key={entry.id}
                  className={`companion-panel-job is-folded is-${entry.status.replace(" ", "-")}`}
                >
                  <details className="companion-panel-job-fold">
                    <summary className="companion-panel-job-head">
                      <span className="companion-panel-time">
                        {clock(entry.at)}
                      </span>
                      <span className="companion-panel-how-label">How:</span>
                      <span className="companion-panel-session-name">
                        {entry.label}
                      </span>
                      <span className="companion-panel-status">
                        {JOB_STATUS[entry.status]}
                      </span>
                    </summary>
                    <div className="companion-panel-job-head">
                      <button
                        type="button"
                        className="companion-panel-session"
                        title={
                          entry.session === RANGER_VOICE_SESSION
                            ? "Open Ranger's chat"
                            : entry.session === REVIEWS_VOICE_SESSION
                              ? "Open the reviews agent's chat"
                              : "Open this session's chat"
                        }
                        onClick={() => open(entry.session)}
                      >
                        {entry.label}
                      </button>
                    </div>
                    <CompanionLineText
                      className="companion-panel-words"
                      text={entry.words}
                    />
                    {entry.said ? (
                      <p className="companion-panel-said">
                        <span>You said:</span> {entry.said}
                      </p>
                    ) : null}
                    {entry.context ? (
                      <p className="companion-panel-said">
                        <span>With context:</span> {entry.context}
                      </p>
                    ) : null}
                    {entry.answer ? (
                      <CompanionAnswer
                        className="companion-panel-answer"
                        text={entry.answer}
                      />
                    ) : null}
                  </details>
                </li>
              ) : entry.kind === "answer" ? (
                <li key={entry.id} className="companion-panel-line is-answer">
                  <span className="companion-panel-time">
                    {clock(entry.at)}
                  </span>
                  <span className="companion-panel-who">{name}</span>
                  <p className="companion-panel-reading-head">
                    {entry.agent}'s answer, whole:
                  </p>
                  <CompanionAnswer text={entry.text} />
                </li>
              ) : (
                <li
                  key={entry.id}
                  className={`companion-panel-line is-${entry.kind}${isBeingSaid(reading, entry.id) ? " is-saying" : ""}`}
                  aria-current={
                    isBeingSaid(reading, entry.id) ? "true" : undefined
                  }
                >
                  <span className="companion-panel-time">
                    {clock(entry.at)}
                  </span>
                  <VoiceMark
                    spoken={
                      ownEntry(conversation.entries, entry)?.channel === "voice"
                    }
                  />
                  <span className="companion-panel-who">
                    {entry.kind === "heard" ? "You" : name}
                  </span>
                  {reading && isBeingSaid(reading, entry.id) ? (
                    <SayingText reading={reading} />
                  ) : (
                    <Folded>
                      <CompanionLineText text={entry.text} />
                    </Folded>
                  )}
                  <HowLine
                    how={
                      entry.how ?? ownEntry(conversation.entries, entry)?.how
                    }
                  />
                  <LineActions
                    served={ownEntry(conversation.entries, entry)}
                    text={entry.text}
                    onReply={answerPart}
                  />
                </li>
              );
            })}
            {!call.open && call.presence === "thinking" ? (
              // Something typed, the front deciding what to do with it.
              <li className="companion-panel-thinking" aria-live="polite">
                {name} is thinking...
              </li>
            ) : null}
            {hearing ? (
              <li className="companion-panel-hearing" aria-live="polite">
                <Mic size={12} aria-label="Hearing you" />
                <span>{hearing}</span>
                <button
                  type="button"
                  className="companion-panel-send-now"
                  aria-label="Send what you said now"
                  title={`Send now, without waiting for the pause (${SEND_NOW_KEY})`}
                  onClick={sendCompanionHeard}
                >
                  <SendHorizontal size={14} aria-hidden="true" />
                </button>
              </li>
            ) : null}
          </ol>
          {follow.following ? null : (
            <button
              type="button"
              className="companion-panel-latest"
              onClick={follow.jump}
            >
              <ArrowDown size={14} aria-hidden="true" /> Jump to latest
            </button>
          )}
        </div>
        {fronting && view === "chat" ? (
          <CompanionComposer
            name={name}
            inCall={call.open}
            onSent={follow.jump}
            boxRef={composerRef}
            quote={quote}
            onQuoteDone={() => setQuote(null)}
          />
        ) : null}
        {wide ? null : (
          <CompanionTabBar
            name={name}
            view={view}
            needsInput={needsInputCount(taskList)}
            words={words}
            onView={setView}
          />
        )}
        {helpOpen ? (
          <ShortcutHelp
            title={`${name}'s keys`}
            rows={COMPANION_KEYS}
            target={() => dialogRef.current}
            onClose={() => {
              setHelpOpen(false);
              dialogRef.current?.focus({ preventScroll: true });
            }}
          />
        ) : null}
      </div>
    </div>
  );
}
