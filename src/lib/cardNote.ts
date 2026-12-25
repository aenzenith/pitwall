// A card's note as its dialog saves it, while an agent may write at the note's end over the radio
// (`board_note`): what it put there since the dialog opened goes behind the user's own words, where
// a save would else write over it.

export type NoteSaves = {
  /** The note a save writes for `text`, the dialog's own; `now`: the note the board holds. */
  next: (text: string, now: string) => string;
  /** That note was written: what the board holds from here on is measured against it. */
  saved: () => void;
};

/** `opened`: the note as the dialog opened on it. One that saves again (its ClickUp task was turned
 * down after the note was written) neither takes its own words for an agent's nor drops an agent's. */
export function noteSaves(opened: string): NoteSaves {
  let base = opened.trim();
  let added = "";
  let sent = { note: base, added };
  return {
    next(text, now) {
      const held = now.trim();
      const more = held !== base && held.startsWith(base) ? held.slice(base.length).trim() : "";
      const all = [added, more].filter(Boolean).join("\n\n");
      sent = { note: [text.trim(), all].filter(Boolean).join("\n\n"), added: all };
      return sent.note;
    },
    saved() {
      base = sent.note;
      added = sent.added;
    },
  };
}
