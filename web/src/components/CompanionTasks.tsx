import {
  CalendarDays,
  Check,
  ChevronLeft,
  ChevronRight,
  Circle,
  CircleDashed,
  ClipboardList,
  Clock,
  FileText,
  Globe,
  GraduationCap,
  Lightbulb,
  type LucideIcon,
  Mail,
  MessageCircle,
  Pause,
  Pencil,
  Play,
  Plus,
  RotateCcw,
  Search,
  Send,
  X,
} from "lucide-react";
import {
  useCallback,
  useEffect,
  useMemo,
  useState,
  useSyncExternalStore,
} from "react";
import { type WorkItem, workAskOf } from "../../../shared/work";
import { companionCallState, subscribeCompanionCall } from "../companionCall";
import {
  conversationState,
  subscribeConversation,
  watchConversation,
} from "../companionConversation";
import {
  type CompanionLabels,
  companionLabels,
  fill,
  shortAge,
} from "../companionLabels";
import {
  loadProactive,
  pauseProactive,
  type ProactiveState,
  resolveProactive,
} from "../companionProactive";
import { withQuote } from "../companionQuote";
import {
  type CompanionListTab,
  type CompanionRow,
  type CompanionScope,
  type CompanionTask,
  companionList,
  heldSends,
  logTasks,
  proactiveTasks,
  rowSource,
  rowTitle,
  rowWhy,
  type ScheduledTask,
  scheduledTasks,
  sortTasks,
} from "../companionTasks";
import { sendCompanionText } from "../companionText";
import { formatUiDateTime } from "../uiLocale";
import { answerHeldTool, toolState } from "../voiceRoute";
import { useWorkBoard, workCall } from "../work";
import { openWork } from "../workOpen";
import { CompanionAnswer } from "./CompanionAnswer";
import {
  type CompanionAgent,
  loadAgentSettings,
  runProactive,
} from "./CompanionAgentSettings";
import { WorkAsk, workDescriptionOf } from "./WorkBoard";
import {
  postWorkItemComment,
  useWorkItemThreads,
  WorkDescription,
  WorkThreadList,
} from "./WorkItemThreads";
import "./CompanionTasks.css";

/** How often the open task list looks at the server again. */
const TASKS_POLL_MS = 5_000;

/** Tasks of this page's log the user marked complete (this page only). */
const resolvedHere = new Set<string>();
/** Runs whose held call the user answered here. */
const answeredHere = new Set<string>();

/** Its settings, read once a window: its language, its boards. */
export function useCompanionSettings(): CompanionAgent | null {
  const [settings, setSettings] = useState<CompanionAgent | null>(null);
  useEffect(() => {
    let live = true;
    void loadAgentSettings()
      .then((answer) => {
        if (live) setSettings(answer.settings);
      })
      .catch(() => {});
    return () => {
      live = false;
    };
  }, []);
  return settings;
}

const SOURCE_ICON: Record<string, LucideIcon> = {
  mail: Mail,
  messages: MessageCircle,
  school: GraduationCap,
  calendar: CalendarDays,
  board: ClipboardList,
  web: Globe,
  files: FileText,
  suggested: Lightbulb,
};

function SourceIcon({
  source,
  words,
}: {
  source: string;
  words: CompanionLabels;
}) {
  const Icon = SOURCE_ICON[source] ?? Circle;
  return (
    <span
      className={`companion-row-source is-${source}`}
      title={words.source[source] ?? source}
    >
      <Icon size={15} aria-hidden="true" />
    </span>
  );
}

/** Its steps while it works: the tool job's, read as it goes. */
function useSteps(task: CompanionTask | null): readonly string[] {
  const [steps, setSteps] = useState<readonly string[]>(task?.steps ?? []);
  useEffect(() => {
    setSteps(task?.steps ?? []);
    if (!task || task.status !== "working" || !task.job) return;
    let live = true;
    const job = task.job;
    const read = () =>
      void toolState(job).then((state) => {
        if (live && state) setSteps(state.steps);
      });
    read();
    const timer = setInterval(read, 2_000);
    return () => {
      live = false;
      clearInterval(timer);
    };
  }, [task]);
  return steps;
}

/** The row's status, or the one action it waits for. */
function RowState({
  row,
  words,
  language,
}: {
  row: CompanionRow;
  words: CompanionLabels;
  language?: string;
}) {
  if (row.kind === "item")
    return workAskOf(row.item) ? (
      <span className="companion-row-action">{words.choose}</span>
    ) : null;
  const { task } = row;
  if (
    task.status === "input" ||
    (task.status !== "done" && !!task.card?.rules.includes("decision"))
  )
    return <span className="companion-row-action">{words.choose}</span>;
  if (task.card?.proposed && task.status !== "done")
    return <span className="companion-row-action">{words.start}</span>;
  if (task.status === "working")
    return (
      <span className="companion-row-status is-working">{words.working}</span>
    );
  if (task.proactive?.status === "failed")
    return (
      <span className="companion-row-status is-paused">{words.paused}</span>
    );
  return (
    <span className="companion-row-status is-ready">
      <span className="companion-row-age">
        {shortAge(task.at, Date.now(), language)}
      </span>
    </span>
  );
}

function Row({
  row,
  selected,
  words,
  language,
  onOpen,
}: {
  row: CompanionRow;
  selected: boolean;
  words: CompanionLabels;
  language?: string;
  onOpen: () => void;
}) {
  const why = rowWhy(row);
  // Ready to review: what it finished on its own, not what waits on you.
  const ready =
    row.kind === "task" &&
    row.task.status === "review" &&
    !row.task.important &&
    !row.task.card?.proposed;
  return (
    <li className={`companion-row-item${selected ? " is-selected" : ""}`}>
      <button
        type="button"
        className="companion-row"
        aria-current={selected || undefined}
        data-companion-row={row.key}
        onClick={onOpen}
      >
        <SourceIcon source={rowSource(row)} words={words} />
        <span className="companion-row-text">
          <strong>{rowTitle(row)}</strong>
          <span className="companion-row-why">
            {ready ? (
              <span className="companion-row-ready">
                {words.readyForReview}
              </span>
            ) : null}
            {ready && why ? " | " : null}
            {why}
          </span>
        </span>
        <RowState row={row} words={words} language={language} />
      </button>
    </li>
  );
}

/** A held call as a plain sentence, with its buttons. */
function HeldCall({
  task,
  words,
  onEdit,
  onChanged,
}: {
  task: CompanionTask;
  words: CompanionLabels;
  onEdit: () => void;
  onChanged: () => void;
}) {
  const [note, setNote] = useState<string | null>(null);
  if (!task.held) return null;
  const sends = heldSends(task.held);
  const answer = async (yes: boolean) => {
    if (!task.job) return;
    const done = await answerHeldTool(task.job, yes ? "yes" : "no");
    if (done !== null && task.proactive) answeredHere.add(task.proactive.id);
    setNote(
      done === null
        ? words.unreachable
        : done === "gone"
          ? words.gone
          : yes
            ? words.done
            : words.notDone,
    );
    onChanged();
  };
  return (
    <div
      className="companion-task-held"
      role="group"
      aria-label={words.waitsForYou}
    >
      {/* The job's own sentence of what it would do, never the tool's. */}
      <p>{task.proactive?.spoken || task.summary || task.held}</p>
      <div className="companion-task-held-actions">
        <button
          type="button"
          className="primary-btn"
          onClick={() => void answer(true)}
        >
          <Check size={14} aria-hidden="true" />{" "}
          {sends ? words.send : words.approve}
        </button>
        {sends ? (
          <button type="button" className="secondary-btn" onClick={onEdit}>
            <Pencil size={14} aria-hidden="true" /> {words.edit}
          </button>
        ) : null}
        <button
          type="button"
          className="secondary-btn"
          onClick={() => void answer(false)}
        >
          <X size={14} aria-hidden="true" />{" "}
          {sends ? words.dontSend : words.refuse}
        </button>
      </div>
      {note ? (
        <p className="companion-task-note" role="status">
          {note}
        </p>
      ) : null}
    </div>
  );
}

/** Who wants what and what it does: its card's why, then what it said. */
function doing(task: CompanionTask): string {
  const why = task.card?.why?.trim() ?? "";
  const said = task.held ? "" : task.summary.trim();
  if (!why) return said;
  if (
    !said ||
    said.toLowerCase().startsWith(why.toLowerCase().replace(/[.!?]$/, ""))
  )
    return said || why;
  return `${why}. ${said}`.replace(/\.\. /, ". ");
}

/**
 * The box at the bottom of a task's pane: the user's words to the
 * companion about this task, which it acts on.
 */
function ReplyBox({
  label,
  send,
  words,
  initial = "",
}: {
  label: string;
  /** Sends the words; false puts them back in the box. */
  send: (text: string) => Promise<boolean>;
  words: CompanionLabels;
  /** What it opens with (a held mail being changed); a key per task. */
  initial?: string;
}) {
  const [text, setText] = useState(initial);
  return (
    <form
      className="companion-task-steer"
      onSubmit={(event) => {
        event.preventDefault();
        const said = text.trim();
        if (!said) return;
        setText("");
        void send(said).then((ok) => {
          if (!ok) setText(said);
        });
      }}
    >
      <input
        type="text"
        value={text}
        placeholder={label}
        aria-label={label}
        onChange={(event) => setText(event.target.value)}
      />
      <button type="submit" className="ghost" disabled={!text.trim()}>
        <Send size={13} /> {words.send}
      </button>
    </form>
  );
}

/**
 * The buttons at the top of a pane when nothing is asked: Fait and
 * Ignorer, or Rouvrir once it is done.
 */
function DoneButtons({
  done,
  words,
  onDone,
  onIgnore,
  onReopen,
}: {
  done: boolean;
  words: CompanionLabels;
  onDone: () => void;
  onIgnore: () => void;
  onReopen: () => void;
}) {
  return (
    <div className="companion-task-held-actions">
      {done ? (
        <button type="button" className="secondary-btn" onClick={onReopen}>
          <RotateCcw size={14} aria-hidden="true" /> {words.reopen}
        </button>
      ) : (
        <>
          <button type="button" className="primary-btn" onClick={onDone}>
            <Check size={14} aria-hidden="true" /> {words.itemDone}
          </button>
          <button type="button" className="secondary-btn" onClick={onIgnore}>
            <X size={14} aria-hidden="true" /> {words.ignore}
          </button>
        </>
      )}
    </div>
  );
}

/**
 * What can be done on a board item, at the top of its pane, whatever its
 * state: its ask with its answers when it has one (For you, Verify), else
 * Fait and Ignorer, or Rouvrir once done.
 */
export function CompanionItemActions({
  item,
  words,
  onNote,
}: {
  item: WorkItem;
  words: CompanionLabels;
  onNote: (note: string | null) => void;
}) {
  const act = (method: "done" | "reopen") =>
    workCall(method, { item: item.id }).then(
      () => onNote(null),
      () => onNote(words.retry),
    );
  if (workAskOf(item)) return <WorkAsk item={item} words={words.ask} />;
  return (
    <DoneButtons
      done={item.state === "done"}
      words={words}
      onDone={() => void act("done")}
      // Its owner hears why it is closed: nothing to do, not done.
      onIgnore={() =>
        void postWorkItemComment(item.id, words.ignored).then(
          () => act("done"),
          () => onNote(words.retry),
        )
      }
      onReopen={() => void act("reopen")}
    />
  );
}

/**
 * A board item's thread with its owner, the companion: its description
 * (what it noticed and why), its comments, and the reply box at the
 * bottom; then the item on its Work board.
 */
export function CompanionItemThread({
  item,
  owner,
  words,
  onNote,
}: {
  item: WorkItem;
  owner: string;
  words: CompanionLabels;
  onNote: (note: string | null) => void;
}) {
  const api = useWorkItemThreads(item.id);
  const description = useMemo(
    () => workDescriptionOf(api.threads, item),
    [api.threads, item],
  );
  const leave = useCallback(() => {}, []);
  return (
    <>
      {description ? (
        <WorkDescription
          api={api}
          item={item.id}
          thread={description}
          onLeave={leave}
        />
      ) : null}
      <div className="work-threads chat-review companion-task-thread">
        <WorkThreadList
          api={api}
          item={item.id}
          description={description}
          onLeave={leave}
        />
      </div>
      <ReplyBox
        label={fill(words.comment, { owner })}
        words={words}
        send={(text) =>
          postWorkItemComment(item.id, text).then(
            () => {
              onNote(fill(words.commentSent, { owner }));
              return true;
            },
            () => {
              onNote(words.retry);
              return false;
            },
          )
        }
      />
      <button
        type="button"
        className="ghost companion-task-open"
        onClick={() => openWork(item.id)}
      >
        <ClipboardList size={13} />{" "}
        {fill(words.openOnBoard, { project: item.project })}
      </button>
    </>
  );
}

/**
 * A row's detail, as a task opens in Duet: what can be done at the top
 * (the held call, the ask's answers, Commencer, else Fait and Ignorer, or
 * Rouvrir), then its thread with the companion: what it noticed and why,
 * the plan as a checklist, what it did so far (its report, a board item's
 * comments), and a reply box at the bottom.
 */
function Detail({
  row,
  at,
  count,
  name,
  words,
  narrow,
  onBack,
  onStep,
  onChanged,
}: {
  row: CompanionRow;
  at: number;
  count: number;
  name: string;
  words: CompanionLabels;
  narrow: boolean;
  onBack: () => void;
  onStep: (by: number) => void;
  onChanged: () => void;
}) {
  const task = row.kind === "task" ? row.task : null;
  const steps = useSteps(task);
  const [note, setNote] = useState<string | null>(null);
  /** A held mail being changed: its words, put in the reply box. */
  const [edit, setEdit] = useState<{ text: string } | null>(null);
  // biome-ignore lint/correctness/useExhaustiveDependencies: on another row
  useEffect(() => {
    setNote(null);
    setEdit(null);
  }, [row.key]);
  const title = rowTitle(row);
  const steer = async (text: string) => {
    void sendCompanionText(withQuote(text, `${title}: ${rowWhy(row)}`));
    setNote(fill(words.steerSent, { name }));
    return true;
  };
  const resolve = async (resolved: boolean) => {
    if (!task) return;
    if (task.proactive) {
      if (!(await resolveProactive([task.proactive.id], resolved)))
        return setNote(words.retry);
    } else if (resolved) resolvedHere.add(task.key);
    else resolvedHere.delete(task.key);
    onChanged();
  };
  const plan = task?.card?.plan.length ? task.card.plan : steps;
  // Its steps are done once it finished and nothing waits on the user.
  const planDone =
    task?.status === "done" || (task?.status === "review" && !task.important);
  const noticedAt = task
    ? task.at
    : Date.parse(row.kind === "item" ? row.item.createdAt : "") || Date.now();
  const proposed = !!task?.card?.proposed && task.status !== "done";
  return (
    <section
      className={`companion-task-detail${narrow ? " companion-task-page" : ""}`}
      aria-label={title}
    >
      <div className="companion-section-heading">
        {narrow ? (
          <button
            type="button"
            className="ghost"
            data-companion-back
            onClick={onBack}
          >
            <ChevronLeft size={13} /> {words.back}
          </button>
        ) : (
          <span />
        )}
        <span className="companion-task-pager">
          {fill(words.of, { at: at + 1, count })}
          <button
            type="button"
            className="ghost"
            aria-label="Previous"
            disabled={at <= 0}
            onClick={() => onStep(-1)}
          >
            <ChevronLeft size={13} />
          </button>
          <button
            type="button"
            className="ghost"
            aria-label="Next"
            disabled={at >= count - 1}
            onClick={() => onStep(1)}
          >
            <ChevronRight size={13} />
          </button>
        </span>
      </div>
      <h3 className="companion-task-title">{title}</h3>
      <p className="companion-task-noticed">
        {fill(words.noticed, {
          when: formatUiDateTime(new Date(noticedAt).toISOString()),
        })}
        {" | "}
        {words.source[rowSource(row)] ?? rowSource(row)}
        {row.kind === "item" ? ` | ${row.item.project}` : ""}
      </p>
      {row.kind === "item" ? (
        <CompanionItemActions item={row.item} words={words} onNote={setNote} />
      ) : null}
      {task?.held ? (
        <HeldCall
          task={task}
          words={words}
          onEdit={() => setEdit({ text: task.held ?? "" })}
          onChanged={onChanged}
        />
      ) : null}
      {proposed ? (
        <button
          type="button"
          className="primary-btn companion-task-start"
          onClick={() => {
            void sendCompanionText(
              withQuote(words.start, `${title}: ${rowWhy(row)}`),
            );
            setNote(fill(words.started, { name }));
          }}
        >
          <Play size={14} aria-hidden="true" /> {words.start}
        </button>
      ) : null}
      {task && !task.held && !proposed && task.status !== "working" ? (
        <DoneButtons
          done={task.status === "done"}
          words={words}
          onDone={() => void resolve(true)}
          onIgnore={() => void resolve(true)}
          onReopen={() => void resolve(false)}
        />
      ) : null}
      {task ? <p className="companion-task-doing">{doing(task)}</p> : null}
      {plan.length ? (
        <>
          <h4>{fill(words.plan, { name })}</h4>
          <ol className="companion-task-plan">
            {plan.map((step, index) => (
              // biome-ignore lint/suspicious/noArrayIndexKey: steps repeat
              <li key={index} className={planDone ? "is-done" : ""}>
                {planDone ? (
                  <Check size={13} aria-hidden="true" />
                ) : (
                  <CircleDashed size={13} aria-hidden="true" />
                )}
                <span>{step}</span>
              </li>
            ))}
          </ol>
        </>
      ) : null}
      {task?.report && task.status !== "working" ? (
        <details className="companion-task-report-box">
          <summary>{words.report}</summary>
          <CompanionAnswer
            className="companion-task-report"
            text={task.report}
          />
        </details>
      ) : null}
      {row.kind === "item" ? (
        <CompanionItemThread
          key={row.item.id}
          item={row.item}
          owner={name}
          words={words}
          onNote={setNote}
        />
      ) : (
        <ReplyBox
          key={edit ? `edit:${edit.text}` : row.key}
          label={fill(words.steer, { name })}
          words={words}
          send={steer}
          initial={edit?.text}
        />
      )}
      {note ? (
        <p className="companion-task-note" role="status">
          {note}
        </p>
      ) : null}
    </section>
  );
}

/** The companion's tasks as its window reads them, kept fresh while open. */
export type CompanionTaskList = {
  state: ProactiveState | null;
  tasks: { open: CompanionTask[]; resolved: CompanionTask[] };
  reload: () => void;
};

/**
 * Its tasks: the runs on its own read from the server every few seconds
 * while `active`, and the work and searches of this page's log. One list
 * for the window: its Tasks view and its tab's count.
 */
export function useCompanionTaskList(active: boolean): CompanionTaskList {
  const [state, setState] = useState<ProactiveState | null>(null);
  const [tick, setTick] = useState(0);
  const call = useSyncExternalStore(subscribeCompanionCall, companionCallState);
  const conversation = useSyncExternalStore(
    subscribeConversation,
    conversationState,
  );
  const reload = useCallback(() => {
    void loadProactive().then(setState);
    setTick((n) => n + 1);
  }, []);
  useEffect(() => {
    if (!active) return;
    let live = true;
    const load = () =>
      void loadProactive().then((next) => {
        if (live) setState(next);
      });
    load();
    const timer = setInterval(load, TASKS_POLL_MS);
    const stop = watchConversation();
    return () => {
      live = false;
      clearInterval(timer);
      stop();
    };
  }, [active]);
  const tasks = useMemo(() => {
    void tick;
    const own = proactiveTasks(state, conversation.entries, answeredHere);
    const jobs = new Set(own.map((task) => task.job).filter(Boolean));
    for (const entry of state?.entries ?? [])
      if (entry.job) jobs.add(entry.job);
    return sortTasks([
      ...own,
      ...logTasks(call.log, resolvedHere, jobs as Set<string>),
    ]);
  }, [state, conversation.entries, call.log, tick]);
  return { state, tasks, reload };
}

/** How many of its open tasks are Important: the badge's count. */
export function needsInputCount(list: CompanionTaskList): number {
  return list.tasks.open.filter((task) => task.important).length;
}

/** The items of the boards it follows: its own, the personal ones. */
function useFollowedItems(
  state: ProactiveState | null,
  settings: CompanionAgent | null,
): WorkItem[] {
  const { board } = useWorkBoard();
  const personal = settings?.proactive.personal_boards;
  return useMemo(() => {
    if (!board) return [];
    const followed = new Set(
      [state?.board, ...(personal ?? [])].filter(
        (name): name is string => !!name,
      ),
    );
    return board.items.filter(
      (item) => item.state !== "done" && followed.has(item.project),
    );
  }, [board, state?.board, personal]);
}

function Group({
  title,
  rows,
  selected,
  words,
  language,
  onOpen,
  folded = false,
}: {
  title: string;
  rows: CompanionRow[];
  selected: string | null;
  words: CompanionLabels;
  language?: string;
  onOpen: (key: string) => void;
  folded?: boolean;
}) {
  if (!rows.length) return null;
  return (
    <details className="companion-row-group" open={!folded}>
      <summary>
        {title} ({rows.length})
      </summary>
      <ul className="companion-row-list">
        {rows.map((row) => (
          <Row
            key={row.key}
            row={row}
            selected={row.key === selected}
            words={words}
            language={language}
            onOpen={() => onOpen(row.key)}
          />
        ))}
      </ul>
    </details>
  );
}

/**
 * The companion's work as Duet lists tasks: the Tout / Suggérées /
 * Programmées tabs with a search, a line that starts a task, the
 * Important group first, then what runs, what is ready to review, the
 * suggestions and what was done; the chosen row's detail beside it on a
 * wide window, as its own page on a phone. Its boards' items are ordinary
 * rows. Every word is in the companion's language.
 */
export function CompanionTasks({
  list,
  name = "Companion",
  scope = "all",
  narrow = false,
  settings = null,
}: {
  list: CompanionTaskList;
  name?: string;
  scope?: CompanionScope;
  narrow?: boolean;
  settings?: CompanionAgent | null;
}) {
  const { state, tasks, reload } = list;
  const words = companionLabels(settings?.language);
  const [tab, setTab] = useState<CompanionListTab>("all");
  const [query, setQuery] = useState("");
  const [selected, setSelected] = useState<string | null>(null);
  const [adding, setAdding] = useState("");
  const [note, setNote] = useState<string | null>(null);
  const items = useFollowedItems(state, settings);
  const groups = useMemo(
    () => companionList(tasks, items, { scope, tab, query }),
    [tasks, items, scope, tab, query],
  );
  if (!state) return null;
  const ordered = [
    ...groups.important,
    ...groups.working,
    ...groups.ready,
    ...groups.todo,
    ...groups.suggested,
    ...groups.done,
  ];
  // On a wide window a row is always shown: the first one by default.
  const shown =
    ordered.find((row) => row.key === selected) ??
    (narrow ? undefined : ordered[0]);
  const at = shown ? ordered.indexOf(shown) : -1;
  const detail = shown ? (
    <Detail
      row={shown}
      at={at}
      count={ordered.length}
      name={name}
      words={words}
      narrow={narrow}
      onBack={() => setSelected(null)}
      onStep={(by) => {
        const next = ordered[at + by];
        if (next) setSelected(next.key);
      }}
      onChanged={reload}
    />
  ) : null;
  if (narrow && detail) return detail;
  const tabs: [CompanionListTab, string][] = [
    ["all", words.tabAll],
    ["suggested", words.tabSuggested],
    ["scheduled", words.tabScheduled],
  ];
  const groupProps = {
    selected: shown?.key ?? null,
    words,
    language: settings?.language,
    onOpen: setSelected,
  };
  return (
    <section
      className={`companion-tasks${narrow ? "" : " is-split"}`}
      aria-label={words.tasks}
    >
      <div className="companion-tasks-list">
        <div className="companion-tasks-bar">
          <div className="companion-tasks-tabs" role="tablist">
            {tabs.map(([key, label]) => (
              <button
                key={key}
                type="button"
                role="tab"
                aria-selected={tab === key}
                className={tab === key ? "is-on" : ""}
                onClick={() => setTab(key)}
              >
                {label}
              </button>
            ))}
          </div>
          <label className="companion-tasks-search">
            <Search size={13} aria-hidden="true" />
            <input
              type="search"
              value={query}
              placeholder={words.search}
              aria-label={words.search}
              onChange={(event) => setQuery(event.target.value)}
            />
          </label>
        </div>
        <form
          className="companion-tasks-add"
          onSubmit={(event) => {
            event.preventDefault();
            const text = adding.trim();
            if (!text) return;
            setAdding("");
            void sendCompanionText(text);
            setNote(fill(words.addTaskSent, { name }));
          }}
        >
          <Plus size={14} aria-hidden="true" />
          <input
            type="text"
            value={adding}
            placeholder={fill(words.addTask, { name })}
            aria-label={fill(words.addTask, { name })}
            onChange={(event) => setAdding(event.target.value)}
          />
        </form>
        {note ? (
          <p className="companion-task-note" role="status">
            {note}
          </p>
        ) : null}
        {ordered.length ? null : (
          <p className="companion-hint">
            {query.trim() ? words.nothingFound : words.nothing}
          </p>
        )}
        <Group
          title={words.important}
          rows={groups.important}
          {...groupProps}
        />
        <Group title={words.inProgress} rows={groups.working} {...groupProps} />
        <Group title={words.ready} rows={groups.ready} {...groupProps} />
        <Group title={words.todo} rows={groups.todo} {...groupProps} />
        <Group
          title={words.suggested}
          rows={groups.suggested}
          {...groupProps}
        />
        <Group
          title={words.doneRecently}
          rows={groups.done}
          {...groupProps}
          folded
        />
      </div>
      {narrow ? null : (
        <div className="companion-tasks-detail-pane">
          {detail ?? <p className="companion-hint">{words.pickOne}</p>}
        </div>
      )}
    </section>
  );
}

function RoutineCard({
  task,
  words,
  onChanged,
}: {
  task: ScheduledTask;
  words: CompanionLabels;
  onChanged: () => void;
}) {
  const [history, setHistory] = useState(false);
  const [note, setNote] = useState<string | null>(null);
  const name = task.kind === "brief" ? words.morningBrief : words.lookAround;
  return (
    <li className={`companion-scheduled${task.paused ? " is-paused" : ""}`}>
      <div className="companion-task-card-head">
        <strong>
          <Clock size={13} aria-hidden="true" /> {name}
        </strong>
        {task.paused ? (
          <span className="companion-task-status is-paused">
            {words.paused}
          </span>
        ) : null}
      </div>
      <span className="companion-task-summary">
        {task.when ?? words.off}
        {task.history[0]
          ? ` | ${words.last(formatUiDateTime(new Date(task.history[0].at).toISOString()))}`
          : ""}
      </span>
      <div className="companion-scheduled-actions">
        <button
          type="button"
          className="ghost"
          onClick={() =>
            void pauseProactive(task.kind, !task.paused).then((paused) => {
              if (!paused) setNote(words.retry);
              onChanged();
            })
          }
        >
          {task.paused ? (
            <>
              <Play size={13} /> {words.resume}
            </>
          ) : (
            <>
              <Pause size={13} /> {words.pause}
            </>
          )}
        </button>
        <button
          type="button"
          className="ghost"
          onClick={() =>
            void runProactive(task.kind).then((why) => {
              setNote(why ?? words.startedRun);
              onChanged();
            })
          }
        >
          <Play size={13} /> {words.runNow}
        </button>
        <button
          type="button"
          className="ghost"
          aria-expanded={history}
          disabled={!task.history.length}
          onClick={() => setHistory((open) => !open)}
        >
          {words.history}
        </button>
      </div>
      {note ? (
        <p className="companion-task-note" role="status">
          {note}
        </p>
      ) : null}
      {history ? (
        <ul className="companion-scheduled-history">
          {task.history.map((run) => (
            <li key={run.id}>
              <small>{formatUiDateTime(new Date(run.at).toISOString())}</small>{" "}
              <span>
                {run.status === "quiet"
                  ? words.nothingNew
                  : run.status === "running"
                    ? words.working
                    : (run.spoken ?? run.status)}
              </span>
            </li>
          ))}
        </ul>
      ) : null}
    </li>
  );
}

/** When a routine runs, in the companion's language. */
function routineWhen(
  task: ScheduledTask,
  settings: CompanionAgent | null,
  words: CompanionLabels,
): string | null {
  if (!task.when || !settings) return task.when;
  if (task.kind === "brief")
    return settings.proactive.brief
      ? words.everyDayAt(settings.proactive.brief)
      : null;
  const every = settings.proactive.sweep_minutes;
  if (!every) return null;
  return every === 60
    ? words.everyHour
    : every % 60 === 0
      ? words.everyHours(every / 60)
      : words.everyMinutes(every);
}

/** Its routines: the morning brief and the looks around, in its language. */
export function CompanionRoutines({
  list,
  settings,
}: {
  list: CompanionTaskList;
  settings: CompanionAgent | null;
}) {
  const words = companionLabels(settings?.language);
  if (!list.state) return null;
  const routines = scheduledTasks(
    list.state,
    settings ? settings.proactive : null,
  ).map((task) => ({ ...task, when: routineWhen(task, settings, words) }));
  return (
    <section className="companion-routines" aria-label={words.routines}>
      <ul className="companion-task-list">
        {routines.map((each) => (
          <RoutineCard
            key={each.kind}
            task={each}
            words={words}
            onChanged={list.reload}
          />
        ))}
      </ul>
    </section>
  );
}
