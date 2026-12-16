/**
 * Answering a part of the companion's conversation: the words quoted
 * before what is typed, as a chat's reply to a message part.
 */

/** What to quote of a line: the part selected in it, else all of it. */
export function quotedPart(text: string, selected: string): string {
  const part = selected.replace(/\s+/g, " ").trim();
  const whole = text.replace(/\s+/g, " ").trim();
  const quote = part && whole.includes(part) ? part : whole;
  return quote.length > 300 ? `${quote.slice(0, 300)}...` : quote;
}

/** A typed answer to a part of the conversation, quoted before it. */
export function withQuote(text: string, quote: string | null): string {
  if (!quote) return text;
  return `> ${quote.replace(/\n/g, "\n> ")}\n\n${text}`;
}
