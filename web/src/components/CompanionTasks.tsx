import {
  Check,
  ChevronLeft,
  Clock,
  Pause,
  Play,
  RotateCcw,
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
import { companionCallState, subscribeCompanionCall } from "../companionCall";
import {
  conversationState,
  subscribeConversation,
  watchConversation,
} from "../companionConversation";
import {
  loadProactive,
  pauseProactive,
  type ProactiveState,
  resolveProactive,
} from "../companionProactive";
import {
  type CompanionTask,
  logTasks,
  proactiveTasks,
  type ScheduledTask,
  scheduledTasks,
  sortTasks,
  TASK_STATUS_LABEL,
} from "../companionTasks";
import { withQuote } from "../companionQuote";
import { sendCompanionText } from "../companionText";
import { answerHeldTool, toolState } from "../voiceRoute";
import { useWorkBoard } from "../work";
import { formatUiDateTime } from "../uiLocale";
import { CompanionAnswer } from "./CompanionAnswer";
import { loadAgentSettings, runProactive } from "./CompanionAgentSettings";
import { ItemRow, todayItems } from "./CompanionToday";
import "./CompanionTasks.css";

/** How often the open task list looks at the server again. */
const TASKS_POLL_MS = 5_000;

/** Tasks of this page's log the user marked complete (this page only). */
const resolvedHere = new Set<string>();
/** Runs whose held call the user answered here. */
const answeredHere = new Set<string>();

function StatusChip({ task }: { task: CompanionTask }) {
  return (
    <span className={`companion-task-status is-${task.status}`}>
      {TASK_STATUS_LABEL[task.status]}
    </span>
  );
}

function TaskCard({
  task,
  onOpen,
}: {
  task: CompanionTask;
  onOpen: () => void;
}) {
  return (
    <li>
      <button
        type="button"
        className={`companion-task-card is-${task.status}`}
        onClick={onOpen}
      >
        <span className="companion-task-card-head">
          <strong>{task.name}</strong>
          <StatusChip task={task} />
        </span>
        {task.summary ? (
          <span className="companion-task-summary">{task.summary}</span>
        ) : null}
        <small>
          {formatUiDateTime(new Date(task.at).toISOString())}
          {task.updates
            ? ` · ${task.updates} update${task.updates === 1 ? "" : "s"}`
            : ""}
        </small>
      </button>
    </li>
  );
}

/** Its steps while it works: the tool job's, read as it goes. */
function useSteps(task: CompanionTask): readonly string[] {
  const [steps, setSteps] = useState<readonly string[]>(task.steps);
  useEffect(() => {
    setSteps(task.steps);
    if (task.status !== "working" || !task.job) return;
    let live = true;
    const read = () =>
      void toolState(task.job!).then((state) => {
        if (live && state) setSteps(state.steps);
      });
    read();
    const timer = setInterval(read, 2_000);
    return () => {
      live = false;
      clearInterval(timer);
    };
  }, [task.job, task.status, task.steps]);
  return steps;
}

/**
 * A task's page: what the companion is doing, its steps, its report, the
 * held call answered in one tap, and a way to steer it (a message to the
 * companion about this task, answered in its conversation).
 */
function TaskPage({
  task,
  onBack,
  onChanged,
}: {
  task: CompanionTask;
  onBack: () => void;
  onChanged: () => void;
}) {
  const steps = useSteps(task);
  const [steer, setSteer] = useState("");
  const [note, setNote] = useState<string | null>(null);
  const resolve = async (resolved: boolean) => {
    if (task.proactive) {
      if (!(await resolveProactive([task.proactive.id], resolved)))
        return setNote("Roamgate did not take it: try again.");
    } else if (resolved) resolvedHere.add(task.key);
    else resolvedHere.delete(task.key);
    onChanged();
    if (resolved) onBack();
  };
  const answer = async (yes: boolean) => {
    if (!task.job) return;
    const done = await answerHeldTool(task.job, yes ? "yes" : "no");
    if (done !== null && task.proactive) answeredHere.add(task.proactive.id);
    setNote(
      done === null
        ? "Roamgate could not be reached."
        : done === "gone"
          ? "It no longer waits: answered elsewhere, or forgotten."
          : yes
            ? "Done as read back."
            : "Not done.",
    );
    onChanged();
  };
  const send = () => {
    const text = steer.trim();
    if (!text) return;
    setSteer("");
    void sendCompanionText(withQuote(text, `${task.name}: ${task.summary}`));
    setNote("Sent to Companion: its answer comes in its conversation.");
  };
  return (
    <section className="companion-task-page" aria-label={task.name}>
      <div className="companion-section-heading">
        <button
          type="button"
          className="ghost"
          data-companion-back
          onClick={onBack}
        >
          <ChevronLeft size={13} /> All tasks
        </button>
        {task.status === "done" ? (
          <button
            type="button"
            className="ghost"
            onClick={() => void resolve(false)}
          >
            <RotateCcw size={13} /> Reopen
          </button>
        ) : task.status !== "working" ? (
          <button
            type="button"
            className="ghost"
            onClick={() => void resolve(true)}
          >
            <Check size={13} /> Mark complete
          </button>
        ) : null}
      </div>
      <div className="companion-task-heading">
        <h3>{task.name}</h3>
        <StatusChip task={task} />
      </div>
      <h4>What Companion is doing</h4>
      <p className="companion-task-doing">
        {task.held
          ? "It waits for your yes on what it read back below."
          : task.summary || TASK_STATUS_LABEL[task.status]}
      </p>
      {task.how ? <p className="companion-task-how">How: {task.how}</p> : null}
      {task.held ? (
        <div
          className="companion-task-held"
          role="group"
          aria-label="Do what it read back?"
        >
          <p>{task.held}</p>
          <button
            type="button"
            className="primary-btn"
            onClick={() => void answer(true)}
          >
            <Check size={14} aria-hidden="true" /> Yes, do it
          </button>
          <button
            type="button"
            className="secondary-btn"
            onClick={() => void answer(false)}
          >
            <X size={14} aria-hidden="true" /> No
          </button>
        </div>
      ) : null}
      {steps.length ? (
        <>
          <h4>Steps</h4>
          <ol className="companion-task-steps">
            {steps.map((step, index) => (
              <li key={index}>{step}</li>
            ))}
          </ol>
        </>
      ) : null}
      {task.report && task.status !== "working" ? (
        <>
          <h4>What came of it</h4>
          <CompanionAnswer
            className="companion-task-report"
            text={task.report}
          />
        </>
      ) : null}
      <form
        className="companion-task-steer"
        onSubmit={(event) => {
          event.preventDefault();
          send();
        }}
      >
        <input
          type="text"
          value={steer}
          placeholder="Steer it: tell Companion what to do about this"
          aria-label="Steer this task"
          onChange={(event) => setSteer(event.target.value)}
        />
        <button type="submit" className="ghost" disabled={!steer.trim()}>
          <Send size={13} /> Send
        </button>
      </form>
      {note ? (
        <p className="companion-task-note" role="status">
          {note}
        </p>
      ) : null}
    </section>
  );
}

function ScheduledCard({
  task,
  onChanged,
}: {
  task: ScheduledTask;
  onChanged: () => void;
}) {
  const [history, setHistory] = useState(false);
  const [note, setNote] = useState<string | null>(null);
  return (
    <li className={`companion-scheduled${task.paused ? " is-paused" : ""}`}>
      <div className="companion-task-card-head">
        <strong>
          <Clock size={13} aria-hidden="true" /> {task.name}
        </strong>
        {task.fresh ? (
          <span className="companion-task-status is-new">New</span>
        ) : task.paused ? (
          <span className="companion-task-status is-paused">Paused</span>
        ) : null}
      </div>
      <span className="companion-task-summary">
        {task.when ?? "Off in Preferences > Companion"}
        {task.history[0]
          ? ` · last ${formatUiDateTime(new Date(task.history[0].at).toISOString())}`
          : ""}
      </span>
      <div className="companion-scheduled-actions">
        <button
          type="button"
          className="ghost"
          onClick={() =>
            void pauseProactive(task.kind, !task.paused).then((paused) => {
              if (!paused) setNote("Roamgate did not take it: try again.");
              onChanged();
            })
          }
        >
          {task.paused ? (
            <>
              <Play size={13} /> Resume
            </>
          ) : (
            <>
              <Pause size={13} /> Pause
            </>
          )}
        </button>
        <button
          type="button"
          className="ghost"
          onClick={() =>
            void runProactive(task.kind).then((why) => {
              setNote(why ?? "Started: it comes in the task list.");
              onChanged();
            })
          }
        >
          <Play size={13} /> Run now
        </button>
        <button
          type="button"
          className="ghost"
          aria-expanded={history}
          disabled={!task.history.length}
          onClick={() => setHistory((open) => !open)}
        >
          View history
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
                  ? "Nothing new"
                  : run.status === "running"
                    ? "Working on it"
                    : (run.spoken ?? run.error ?? run.status)}
              </span>
            </li>
          ))}
        </ul>
      ) : null}
    </li>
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
 * for the window: its Tasks view and its tab's Needs input count.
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

/** How many of its tasks wait on the user (Needs input). */
export function needsInputCount(list: CompanionTaskList): number {
  return list.tasks.open.filter((task) => task.status === "input").length;
}

/**
 * The companion's work as Duet shows tasks: one list of what runs in the
 * background (its runs on its own, the work and searches it started),
 * Needs input first and answered in one tap, a page per task, the
 * scheduled brief and sweeps, its own board, and the tasks the user
 * marked complete under Resolved. Nothing when the companion's agent does
 * not run here.
 */
export function CompanionTasks({ list }: { list: CompanionTaskList }) {
  const { state, tasks, reload } = list;
  const [settings, setSettings] = useState<{
    brief: string | false;
    sweep_minutes: number;
  } | null>(null);
  const [selected, setSelected] = useState<string | null>(null);
  const { board } = useWorkBoard();
  useEffect(() => {
    let live = true;
    void loadAgentSettings()
      .then((answer) => {
        if (live) setSettings(answer.settings.proactive);
      })
      .catch(() => {});
    return () => {
      live = false;
    };
  }, []);
  if (!state) return null;
  const all = [...tasks.open, ...tasks.resolved];
  const task = all.find((each) => each.key === selected);
  if (task)
    return (
      <TaskPage
        task={task}
        onBack={() => setSelected(null)}
        onChanged={reload}
      />
    );
  const mine = board ? todayItems(board.items, state.board).mine : [];
  return (
    <section className="companion-tasks" aria-label="Companion's tasks">
      {tasks.open.length ? (
        <ul className="companion-task-list">
          {tasks.open.map((each) => (
            <TaskCard
              key={each.key}
              task={each}
              onOpen={() => setSelected(each.key)}
            />
          ))}
        </ul>
      ) : (
        <p className="companion-hint">
          Nothing runs in the background now. What it does on its own and the
          work you give it come here.
        </p>
      )}
      <h4 className="companion-tasks-section">Scheduled</h4>
      <ul className="companion-task-list">
        {scheduledTasks(state, settings).map((each) => (
          <ScheduledCard key={each.kind} task={each} onChanged={reload} />
        ))}
      </ul>
      {mine.length ? (
        <>
          <h4 className="companion-tasks-section">
            Its board{state.board ? ` (${state.board})` : ""}
          </h4>
          <ul className="companion-today-items">
            {mine.map((item) => (
              <ItemRow key={item.id} item={item} />
            ))}
          </ul>
        </>
      ) : null}
      {tasks.resolved.length ? (
        <details className="companion-tasks-resolved">
          <summary>Resolved ({tasks.resolved.length})</summary>
          <ul className="companion-task-list">
            {tasks.resolved.map((each) => (
              <TaskCard
                key={each.key}
                task={each}
                onOpen={() => setSelected(each.key)}
              />
            ))}
          </ul>
        </details>
      ) : null}
    </section>
  );
}
