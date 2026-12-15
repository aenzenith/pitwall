import { computed, onBeforeUnmount, ref, watch } from "vue";

import type Icon from "../components/Icon.vue";
import { agentKey } from "./format";
import { t } from "./i18n";
import { projectAgent } from "./start";
import { board, snapshot, visible } from "./store";
import type { Project } from "./types";

/**
 * What Delta's empty bar offers to ask (the user's pick, 14 Dec: "yoldan çıkan öneriler"): what is
 * on the road now, by how much it waits on the user. Drawn from what the window holds already, the
 * snapshot and the board it shows; nothing is read for it. How long the user was away is the page's
 * own: when Pitwall's window was last left and came back, in its memory only.
 */

type IconName = InstanceType<typeof Icon>["$props"]["name"];

export type Suggestion = {
  icon: IconName;
  /** What the row says, and what goes to Delta when `ask` doesn't say more. */
  text: string;
  /** The projects or the count it is about, at the row's end. */
  meta: string;
  /** What goes to Delta: the row's words, with the projects they are about. */
  ask: string;
};

/** The most the bar shows. */
const MOST = 4;
/** An absence this long is offered as "What happened while I was away?". */
const AWAY_MIN_MS = 15 * 60_000;
/** Projects a row names before it counts the rest. */
const NAMED = 2;

/** Names, the first `NAMED` of them and how many more. */
function names(projects: string[]): string {
  const shown = projects.slice(0, NAMED).join(" · ");
  return projects.length > NAMED ? `${shown} +${projects.length - NAMED}` : shown;
}

/** The row's words and, after them, what they are about, for Delta. */
function about(text: string, meta: string): string {
  return meta ? `${text} (${meta.replace(/ · /g, ", ")})` : text;
}

/** A length of time as the app writes one: "48 min", "1 h 05 min". */
function span(ms: number): string {
  const minutes = Math.max(1, Math.round(ms / 60_000));
  const hours = Math.floor(minutes / 60);
  return hours ? t("time.duration", { hours, minutes: String(minutes % 60).padStart(2, "0") }) : t("time.durationMinutes", { minutes });
}

/** Tabs whose agent's turn is over and not yet looked at: of each project, as many of its agents'
 * finished sessions as it has agents' tabs (the snapshot doesn't tie a session to its tab). */
function doneTabs(projects: Project[]): number {
  let count = 0;
  for (const project of projects) {
    const finished = project.claudeSessions.filter((session) => session.turn?.kind === "finished").length;
    const tabs = project.terminals.filter((tab) => tab.kind !== "shell").length;
    count += Math.min(finished, tabs);
  }
  return count;
}

/** The suggestions, most pressing first, and the absence they count; `sent` drops the absence once
 * the user has asked something. */
export function useSuggestions() {
  /** The last absence from Pitwall's window, while it is long enough to be offered. */
  const away = ref<number | null>(null);
  /** Since when the window is left: hidden, or behind another app. */
  let left: number | null = null;

  function leave(): void {
    if (left === null) left = Date.now();
  }
  function back(): void {
    if (left === null || !visible.value || !document.hasFocus()) return;
    const gone = Date.now() - left;
    left = null;
    if (gone >= AWAY_MIN_MS) away.value = gone;
  }
  watch(visible, (shown) => (shown ? back() : leave()));
  window.addEventListener("blur", leave);
  window.addEventListener("focus", back);
  onBeforeUnmount(() => {
    window.removeEventListener("blur", leave);
    window.removeEventListener("focus", back);
  });

  const list = computed<Suggestion[]>(() => {
    const snap = snapshot.value;
    const projects = snap?.projects ?? [];
    const out: Suggestion[] = [];
    const add = (icon: IconName, text: string, meta = "", ask = about(text, meta)) => out.push({ icon, text, meta, ask });

    // A server down: the road's own alarm. What waits on the user is the bar's own first row, which
    // opens its list without asking Delta (src/window/assistant/WaitingCard.vue).
    const crashed = projects.find((project) => project.status === "crashed");
    if (crashed) add("server", t("assistant.sug.crashed", { project: crashed.name }));

    // A red run at the checkpoint (one the user hid stays out, as on the road), handed to the
    // agent of the first project it names.
    const red = (snap?.code ?? [])
      .filter((code) => code.run?.state === "failed" && !code.hidden)
      .map((code) => projects.find((project) => project.path === code.path))
      .filter((project): project is Project => !!project);
    if (red.length) add("pull-request", t(agentKey("assistant.sugs.ci", projectAgent(red[0])), { count: red.length }), names(red.map((project) => project.name)));

    // Cards an agent finished, waiting for the user's review.
    const review = (board.value ?? []).filter((card) => card.column === "review");
    if (review.length) {
      const where = [...new Set(review.map((card) => projects.find((project) => project.path === card.path)?.name).filter((name): name is string => !!name))];
      add("board", t("assistant.sugs.review", { count: review.length }), names(where));
    }

    // Back after a while away.
    if (away.value !== null) add("clock", t("assistant.sugs.away"), t("assistant.sugs.awayMeta", { time: span(away.value) }));

    // Tabs whose work is done, counted where the snapshot can tell; else the general sweep.
    const done = doneTabs(projects);
    if (done) add("close", t("assistant.sugs.sweep", { count: done }));

    // What can always be asked fills the rest.
    add("calendar", t("assistant.sug.today"));
    add("fuel", t("assistant.sug.fuel"));
    if (!done) add("close", t("assistant.sug.sweep"));
    return out.slice(0, MOST);
  });

  /** The user asked Delta something: the absence has been answered for. */
  function sent(): void {
    away.value = null;
  }

  return { list, sent };
}
