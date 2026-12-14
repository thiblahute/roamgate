import { useState } from "react";
import { MarkdownPreview } from "./markdown";

/** Past this many characters or lines, an answer starts folded. */
const FOLD_CHARS = 480;
const FOLD_LINES = 6;

export function foldsAnswer(text: string): boolean {
  return text.length > FOLD_CHARS || text.split("\n").length > FOLD_LINES;
}

/**
 * An agent's whole answer in the companion's conversation: rendered as it
 * was written, folded to its first lines when long, opened on demand. The
 * companion says what it means in its own words beside it, never by
 * pasting it.
 */
export function CompanionAnswer({
  text,
  className,
}: {
  text: string;
  className?: string;
}) {
  const folds = foldsAnswer(text);
  const [open, setOpen] = useState(false);
  return (
    <div className={className}>
      <div
        className={`companion-answer-body${folds && !open ? " is-folded" : ""}`}
      >
        <MarkdownPreview text={text} />
      </div>
      {folds ? (
        <button
          type="button"
          className="companion-answer-toggle"
          aria-expanded={open}
          onClick={() => setOpen((was) => !was)}
        >
          {open ? "Show less" : "Show the whole answer"}
        </button>
      ) : null}
    </div>
  );
}
