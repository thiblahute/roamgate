import { useEffect, useState } from "react";
import { RefreshCw } from "lucide-react";
import type { WorkItem } from "../../../shared/work";
import {
  type DayFacts,
  loadProactive,
  type ProactiveState,
} from "../companionProactive";
import { runProactive } from "./CompanionAgentSettings";
import { CompanionAnswer } from "./CompanionAnswer";
import { useWorkBoard } from "../work";
import { openWork } from "../workOpen";
import { WorkAsk } from "./WorkBoard";
import "./CompanionToday.css";

/** Today's date as the brief names it (local, YYYY-MM-DD). */
export function localDay(now = new Date()): string {
  const pad = (n: number) => String(n).padStart(2, "0");
  return `${now.getFullYear()}-${pad(now.getMonth() + 1)}-${pad(now.getDate())}`;
}

/**
 * What the day view lists of the boards: the companion's own board's live
 * items (For you first), and what waits on the user on the other boards.
 */
export function todayItems(
  items: readonly WorkItem[],
  board: string | null,
): { mine: WorkItem[]; forYou: WorkItem[] } {
  const live = items.filter((item) => item.state !== "done");
  const rank = (item: WorkItem) => (item.state === "you" ? 0 : 1);
  const mine = board
    ? live
        .filter((item) => item.project === board)
        .sort((a, b) => rank(a) - rank(b))
    : [];
  const forYou = live.filter(
    (item) => item.state === "you" && item.project !== board,
  );
  return { mine, forYou };
}

export function ItemRow({ item }: { item: WorkItem }) {
  return (
    <li className="companion-today-item">
      <button
        type="button"
        className="companion-today-item-title"
        title="Open it on the Work board"
        onClick={() => openWork(item.id)}
      >
        {item.title}
      </button>
      <span className="companion-today-item-project">{item.project}</span>
      {item.state === "you" ? <WorkAsk item={item} /> : null}
    </li>
  );
}

export function Facts({ facts }: { facts: DayFacts }) {
  const sections: [string, string[]][] = [
    [
      "Calendar",
      facts.calendar.map((event) =>
        [event.time, event.title, event.where && `(${event.where})`]
          .filter(Boolean)
          .join(" "),
      ),
    ],
    [
      "School",
      facts.school.map((each) =>
        [each.who && `${each.who}:`, each.what, each.when && `(${each.when})`]
          .filter(Boolean)
          .join(" "),
      ),
    ],
    [
      "Mail to answer",
      facts.mail.map((each) =>
        [
          each.from && `${each.from}:`,
          each.subject,
          each.why && `(${each.why})`,
        ]
          .filter(Boolean)
          .join(" "),
      ),
    ],
    [
      "Messages",
      facts.messages.map((each) =>
        [each.from && `${each.from}:`, each.text, each.why && `(${each.why})`]
          .filter(Boolean)
          .join(" "),
      ),
    ],
  ];
  return (
    <>
      {sections
        .filter(([, lines]) => lines.length)
        .map(([title, lines]) => (
          <section key={title} className="companion-today-section">
            <h3>{title}</h3>
            <ul>
              {lines.map((line, index) => (
                <li key={index}>{line}</li>
              ))}
            </ul>
          </section>
        ))}
    </>
  );
}

/**
 * The companion's day view: today's brief and the facts it gathered
 * (calendar, school, mail and messages that need an answer), its own
 * board, and what waits on the user on every board.
 */
export function CompanionToday() {
  const [state, setState] = useState<ProactiveState | null>(null);
  const [loaded, setLoaded] = useState(false);
  const [note, setNote] = useState<string | null>(null);
  const { board } = useWorkBoard();
  useEffect(() => {
    let live = true;
    const load = () =>
      void loadProactive().then((next) => {
        if (!live) return;
        setState(next);
        setLoaded(true);
      });
    load();
    const timer = setInterval(load, 30_000);
    return () => {
      live = false;
      clearInterval(timer);
    };
  }, []);
  const today = localDay();
  const brief = state?.brief?.day === today ? state.brief : null;
  const { mine, forYou } = todayItems(board?.items ?? [], state?.board ?? null);
  const briefNow = () => {
    setNote(null);
    void runProactive("brief").then((why) =>
      setNote(why ?? "Started: the brief comes here and in the conversation."),
    );
  };
  return (
    <div className="companion-today" aria-label="Today">
      <section className="companion-today-section">
        <div className="companion-today-head">
          <h3>Brief</h3>
          <button type="button" className="ghost" onClick={briefNow}>
            <RefreshCw size={13} aria-hidden="true" />{" "}
            {brief ? "Brief me again" : "Brief me now"}
          </button>
        </div>
        {note ? <p role="status">{note}</p> : null}
        {brief ? (
          <CompanionAnswer text={brief.answer || brief.spoken} />
        ) : (
          <p className="companion-today-empty">
            {!loaded
              ? "Loading..."
              : state?.enabled
                ? "No brief yet today."
                : "The companion does nothing on its own: turn it on in Preferences > Companion."}
          </p>
        )}
      </section>
      {brief?.facts ? <Facts facts={brief.facts} /> : null}
      <section className="companion-today-section">
        <h3>Its board{state?.board ? ` (${state.board})` : ""}</h3>
        {mine.length ? (
          <ul>
            {mine.map((item) => (
              <ItemRow key={item.id} item={item} />
            ))}
          </ul>
        ) : (
          <p className="companion-today-empty">Nothing on it.</p>
        )}
      </section>
      <section className="companion-today-section">
        <h3>Waiting on you</h3>
        {forYou.length ? (
          <ul>
            {forYou.map((item) => (
              <ItemRow key={item.id} item={item} />
            ))}
          </ul>
        ) : (
          <p className="companion-today-empty">Nothing waits on you.</p>
        )}
      </section>
    </div>
  );
}
