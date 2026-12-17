import { ChevronLeft, FileText, RefreshCw, Sun } from "lucide-react";
import { useEffect, useState } from "react";
import { type DayFacts, loadOutputs, readOutput } from "../companionProactive";
import { type CompanionOutput, groupOutputs } from "../companionTasks";
import { formatUiDateTime } from "../uiLocale";
import { CompanionAnswer } from "./CompanionAnswer";
import { Facts } from "./CompanionToday";
import "./CompanionTasks.css";

/** A brief's day file as the Today view shows facts; null when it is not one. */
export function dayFacts(text: string): DayFacts | null {
  try {
    const value = JSON.parse(text) as Partial<Record<keyof DayFacts, unknown>>;
    if (!value || typeof value !== "object") return null;
    const list = (key: keyof DayFacts) =>
      Array.isArray(value[key]) ? (value[key] as never[]) : [];
    return {
      calendar: list("calendar"),
      school: list("school"),
      mail: list("mail"),
      messages: list("messages"),
    };
  } catch {
    return null;
  }
}

function OutputPage({
  file,
  onBack,
}: {
  file: CompanionOutput;
  onBack: () => void;
}) {
  const [shown, setShown] = useState<{ text: string } | { error: string }>();
  useEffect(() => {
    let live = true;
    void readOutput(file.path).then((read) => {
      if (live) setShown(read);
    });
    return () => {
      live = false;
    };
  }, [file.path]);
  const facts =
    shown && "text" in shown && file.path.startsWith("day/")
      ? dayFacts(shown.text)
      : null;
  return (
    <section className="companion-task-page" aria-label={file.path}>
      <div className="companion-section-heading">
        <button
          type="button"
          className="ghost"
          data-companion-back
          onClick={onBack}
        >
          <ChevronLeft size={13} /> All outputs
        </button>
      </div>
      <h3>{file.path}</h3>
      {!shown ? (
        <p className="companion-hint">Loading...</p>
      ) : "error" in shown ? (
        <p className="companion-task-error" role="alert">
          {shown.error}
        </p>
      ) : facts ? (
        <div className="companion-make-facts">
          <Facts facts={facts} />
        </div>
      ) : /\.(md|markdown|txt)$/i.test(file.path) ? (
        <CompanionAnswer className="companion-task-report" text={shown.text} />
      ) : (
        <pre className="companion-make-text">{shown.text}</pre>
      )}
    </section>
  );
}

function OutputRow({
  file,
  name,
  icon,
  onOpen,
}: {
  file: CompanionOutput;
  name: string;
  icon: React.ReactNode;
  onOpen: () => void;
}) {
  return (
    <li>
      <button type="button" className="companion-task-card" onClick={onOpen}>
        <span className="companion-task-card-head">
          <strong>
            {icon} {name}
          </strong>
        </span>
        <small>
          {formatUiDateTime(new Date(file.at).toISOString())} ·{" "}
          {file.size < 1024
            ? `${file.size} B`
            : `${Math.round(file.size / 1024)} KiB`}
        </small>
      </button>
    </li>
  );
}

/**
 * What the companion made, as Duet's Make: the briefs' days and the files
 * its agent wrote in its home folder (drafts, notes), each read here. The
 * conversation gets only their summaries.
 */
export function CompanionMake({ active }: { active: boolean }) {
  const [files, setFiles] = useState<CompanionOutput[] | null>(null);
  const [home, setHome] = useState("");
  const [open, setOpen] = useState<CompanionOutput | null>(null);
  const load = () =>
    void loadOutputs().then((answer) => {
      setFiles(answer?.files ?? null);
      setHome(answer?.home ?? "");
    });
  useEffect(() => {
    if (active) load();
  }, [active]);
  if (!active) return null;
  if (open) return <OutputPage file={open} onBack={() => setOpen(null)} />;
  if (files === null)
    return (
      <div className="companion-empty">
        <strong>Nothing made yet</strong>
        <span>
          With the companion's agent on, its briefs and the files it writes come
          here.
        </span>
      </div>
    );
  const { days, others } = groupOutputs(files);
  return (
    <section className="companion-make" aria-label="What Companion made">
      <div className="companion-section-heading">
        <h3>Made by Companion</h3>
        <button type="button" className="ghost" onClick={load}>
          <RefreshCw size={13} /> Refresh
        </button>
      </div>
      {home ? <p className="companion-hint">In {home}</p> : null}
      {days.length ? (
        <>
          <h4 className="companion-tasks-section">Briefs</h4>
          <ul className="companion-task-list">
            {days.map((file) => (
              <OutputRow
                key={file.path}
                file={file}
                name={`The day of ${file.path.slice(4, 14)}`}
                icon={<Sun size={13} aria-hidden="true" />}
                onOpen={() => setOpen(file)}
              />
            ))}
          </ul>
        </>
      ) : null}
      {others.length ? (
        <>
          <h4 className="companion-tasks-section">Files</h4>
          <ul className="companion-task-list">
            {others.map((file) => (
              <OutputRow
                key={file.path}
                file={file}
                name={file.path}
                icon={<FileText size={13} aria-hidden="true" />}
                onOpen={() => setOpen(file)}
              />
            ))}
          </ul>
        </>
      ) : null}
      {!days.length && !others.length ? (
        <p className="companion-hint">
          Files Companion makes for you appear here.
        </p>
      ) : null}
    </section>
  );
}
