/**
 * Numbered rewards in a month ("01. Beach", "02. Pool", "3 - Garden"): a reward imported
 * into such a month gets the next number in the same style, so the list goes on
 * ("06. <name>"). Used by the import review to fill in the name.
 */

/** A title's leading number: its digits as written, the separator after it, the rest. */
export interface Numbered {
  n: number;
  digits: string;
  sep: string;
  rest: string;
}

// 1 to 3 digits, then ". " / ") " / " - " / "_" / ": " or a space, then the name. "4K Set"
// isn't numbered (no separator), a year ("2026 Recap") is too long.
const NUMBERED = /^(\d{1,3})(\s*[.)\]:\-–—_]\s*|\s+)(\S.*)$/;

export function parseNumbered(title: string): Numbered | null {
  const m = NUMBERED.exec(title.trim());
  if (!m) return null;
  return { n: Number(m[1]), digits: m[1], sep: m[2], rest: m[3] };
}

/** How a month numbers its rewards, and the number that comes next. */
export interface Numbering {
  next: number;
  /** Digits to pad to ("01" = 2, "1" = 1). */
  width: number;
  sep: string;
}

/**
 * The numbering of a month's rewards, when they're numbered: at least half of them
 * start with a number. Its style is the one of the highest number, padded like the
 * others ("01." -> "06."). null when they aren't (or the month is empty).
 */
export function numberingOf(titles: string[]): Numbering | null {
  const list = titles.map((t) => t.trim()).filter(Boolean);
  const nums = list.map(parseNumbered).filter((x): x is Numbered => !!x);
  if (!nums.length || nums.length * 2 < list.length) return null;
  const top = nums.reduce((a, b) => (b.n > a.n ? b : a));
  const padded = nums.some((x) => x.digits.length > 1 && x.digits.startsWith("0"));
  const width = padded ? Math.max(...nums.map((x) => x.digits.length)) : 1;
  return { next: top.n + 1, width, sep: top.sep };
}

/** The title with the number in front, in the month's style ("06. Beach"). */
export function numbered(title: string, n: number, f: Pick<Numbering, "width" | "sep">): string {
  return `${String(n).padStart(f.width, "0")}${f.sep}${title.trim()}`;
}
