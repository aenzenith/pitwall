// "İkinci göz" (core/second_eye/): each card's look by another agent, as the core tells it, and what
// is picked and typed for it meanwhile, in this page's memory alone.

import { getCurrentWindow } from "@tauri-apps/api/window";
import { reactive, ref } from "vue";

import type { Key } from "./i18n";
import { invoke } from "./invoke";
import type { Agent } from "./types";

export type EyeScope = "card" | "uncommitted";
export type EyeKind = "error" | "risk" | "suggestion";
export type EyeFinding = { id: number; kind: EyeKind; title: string; detail: string; file: string | null; line: number | null };
/** A finding of the look before; `fixed` null: the reader said nothing of it. */
export type EyeEarlier = EyeFinding & { fixed: boolean | null; said: string };
/** An answer of another shape than findings is shown as it was written. */
export type EyeOutcome = { kind: "findings"; findings: EyeFinding[] } | { kind: "text"; text: string };
export type EyeWhy = "nothing" | "withheld" | "noGit" | "noBase" | "git" | "agentOff" | "agent" | "limit" | "timeout" | "unread" | "gone";
/** What came of sending the findings. */
export type EyeCame = "sent" | "typed" | "starting" | "dialog" | "ended" | "away" | "unheard" | "failed" | "noSession" | "nothing";
/** What the change may hold beside the card's own work, and what of it the reader wasn't given. */
export type EyeNotes = { mixed: string[]; others: boolean; foreign: boolean; cut: number; unnamed: number; withheld: string[] };

export type EyeRecord = {
  writer: Agent;
  reader: Agent;
  scope: EyeScope;
  focus: string;
  /** 0 while no look answered. */
  round: number;
  at: number;
  took: number;
  files: number;
  notes: EyeNotes;
  outcome: EyeOutcome | null;
  earlier: EyeEarlier[];
  failed: { why: EyeWhy; reader: Agent; at: number } | null;
  sent: { at: number; ids: number[] } | null;
  again: boolean;
};

export type EyeView = {
  card: string;
  /** The card's own change can be told. */
  base: boolean;
  /** `since` null: it waits its turn. */
  going: { reader: Agent; since: number | null } | null;
  record: EyeRecord | null;
  skipped: "fuel" | "same" | null;
  held: boolean;
  unsent: EyeCame | null;
};

export type EyesView = { told: boolean; cards: EyeView[] };

export const eyeApi = {
  state: () => invoke<EyesView>("second_eyes"),
  read: (id: string, reader: Agent, scope: EyeScope, focus: string) => invoke<void>("second_eye_read", { id, reader, scope, focus }),
  stop: (id: string) => invoke<void>("second_eye_stop", { id }),
  send: (id: string, ids: number[], note: string, resume: boolean) => invoke<EyeCame>("second_eye_send", { id, ids, note, resume }),
  again: (id: string, on: boolean) => invoke<void>("second_eye_again", { id, on }),
  told: () => invoke<void>("second_eye_told"),
};

const eyes = ref<EyesView | null>(null);
let heard = 0;
let connected = false;

/** The main window's, once something shows a card's look: hears `second-eyes` and asks for where
 * they stand now. */
export function followEyes(): void {
  if (connected) return;
  connected = true;
  void getCurrentWindow()
    .listen<EyesView>("second-eyes", (event) => {
      heard++;
      eyes.value = event.payload;
    })
    .then(() => {
      const before = heard;
      return eyeApi.state().then((state) => {
        // An event that came in meanwhile is newer.
        if (heard === before) eyes.value = state;
      });
    })
    .catch(() => {
      connected = false;
    });
}

export function eyeOf(card: string | null | undefined): EyeView | null {
  return (card && eyes.value?.cards.find((each) => each.card === card)) || null;
}

/** The core said where the looks stand. */
export const eyesKnown = (): boolean => eyes.value !== null;

/** The user was told that the change goes to the reader's provider. */
export const eyeTold = (): boolean => eyes.value?.told ?? true;

/** What is still open: the earlier findings not said to be fixed, then the new ones (`Record::open`). */
export function openFindings(record: EyeRecord): EyeFinding[] {
  const found = record.outcome?.kind === "findings" ? record.outcome.findings : [];
  return [...record.earlier.filter((each) => each.fixed !== true), ...found];
}

/** What is picked and typed for a card's look, until the page goes. */
export type EyeDraft = {
  reader: Agent | null;
  scope: EyeScope | null;
  focus: string;
  /** The look (`EyeRecord.at`) whose findings `picked` are. */
  of: number;
  picked: Set<number>;
  note: string;
  /** What is on its way to the card's session: kept here until it went. `before`: when something was
   * last sent to it. */
  sending: { ids: number[]; note: string; before: number } | null;
};

const drafts = reactive(new Map<string, EyeDraft>());

export function eyeDraft(card: string): EyeDraft {
  if (!drafts.has(card)) drafts.set(card, { reader: null, scope: null, focus: "", of: -1, picked: new Set(), note: "", sending: null });
  return drafts.get(card) as EyeDraft;
}

export const KIND_KEY: Record<EyeKind, Key> = { error: "secondEye.kind.error", risk: "secondEye.kind.risk", suggestion: "secondEye.kind.suggestion" };
