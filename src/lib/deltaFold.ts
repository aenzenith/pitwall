/**
 * A long answer of Delta's, folded (the user's pick, 14 Dec: "önce kısa özet"): Delta is told to
 * lead with a short summary and to put a blank line before its details (core/assistant/prompt.md),
 * and the bar shows that summary, the details under "Show details · N lines". Its Markdown is
 * never cut inside a fenced block.
 */

/** An answer of this many lines with text, or fewer, shows whole. */
const FOLD_ABOVE = 10;
/** The summary's most lines: a first block longer than that shows its first lines. */
const HEAD_MAX = 8;
/** Details shorter than this aren't worth a button. */
const REST_MIN = 3;

export type Folded = {
  /** What shows while folded: the answer's first block. */
  head: string;
  /** How many lines with text the fold holds. */
  rest: number;
};

/** `text` folded after its summary; null when it shows whole. */
export function foldAnswer(text: string): Folded | null {
  const lines = text.replace(/\s+$/, "").split("\n");
  if (lines.filter((line) => line.trim()).length <= FOLD_ABOVE) return null;

  let fence = false;
  let filled = 0;
  // Where the summary ends: the first blank line outside a fence, else the last line end outside
  // one within the summary's room.
  let cut = -1;
  let safe = 0;
  for (let at = 0; at < lines.length; at++) {
    const line = lines[at];
    if (/^\s*(```|~~~)/.test(line)) fence = !fence;
    if (!line.trim()) {
      if (!fence && filled > 0) {
        cut = at;
        break;
      }
      continue;
    }
    filled += 1;
    if (filled > HEAD_MAX) break;
    if (!fence) safe = at + 1;
  }
  if (cut < 0) cut = safe;
  if (cut <= 0) return null;

  const rest = lines.slice(cut).filter((line) => line.trim()).length;
  if (rest < REST_MIN) return null;
  return { head: lines.slice(0, cut).join("\n").trimEnd(), rest };
}
