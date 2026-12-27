import { computed, reactive, ref, watch } from "vue";

import { voiceDelayOf } from "./chat/wire";
import { setDeltaMarks } from "./night/paint";
import { look, wake } from "./night/live";
import { api, snapshot } from "./store";
import type { Agent, AssistantSettings, AssistantView } from "./types";

/**
 * Delta, Pitwall's assistant (core/assistant.rs): the bar at the foot of the Overview
 * (window/assistant/AssistantBar), Settings › Asistan (window/settings/AssistantPart). What the
 * page holds of it lives here, in its memory only: whether the bar is open, and a request to put
 * the keyboard in it. Its conversation is its chat's (lib/chat/store), its card the snapshot's.
 */

/** Settings › Asistan's defaults, as the core has them (`settings::AssistantSettings`). */
export const ASSISTANT_DEFAULTS: AssistantSettings = {
  on: false,
  agent: "claude",
  account: null,
  model: null,
  codexModel: null,
  allow: { tabs: "ask", servers: "ask", board: "ask", laps: "off", app: "self" },
  reads: { clickup: false, calendar: false, mail: false, gchat: false },
  prompt: "",
  voice: true,
  keep: "day",
  voiceModel: "small",
  voiceSend: true,
  voiceDelay: 1500,
  voiceLanguage: "app",
  brief: { on: false, at: "09:00" },
};

/** The prompt's room, as the core keeps it (`ASSISTANT_PROMPT_MAX`). */
export const ASSISTANT_PROMPT_MAX = 4000;

export const assistantSettings = computed<AssistantSettings>(() => {
  const own = snapshot.value?.settings.assistant;
  const out = { ...ASSISTANT_DEFAULTS, ...(own ?? {}), allow: { ...ASSISTANT_DEFAULTS.allow, ...(own?.allow ?? {}) }, reads: { ...ASSISTANT_DEFAULTS.reads, ...(own?.reads ?? {}) }, brief: { ...ASSISTANT_DEFAULTS.brief, ...(own?.brief ?? {}) } };
  // The voice's as the chat's are (lib/chat/open): any model but the large one is the small one.
  if (out.voiceModel !== "large") out.voiceModel = "small";
  out.voiceDelay = voiceDelayOf(out.voiceDelay);
  return out;
});

/** What a form changes of the settings: only the fields it names, those of `allow`, `reads` and
 * `brief` one by one. */
export type AssistantChange = Partial<Omit<AssistantSettings, "allow" | "reads" | "brief">> & {
  allow?: Partial<AssistantSettings["allow"]>;
  reads?: Partial<AssistantSettings["reads"]>;
  brief?: Partial<AssistantSettings["brief"]>;
};

function changed(base: AssistantSettings, change: AssistantChange): AssistantSettings {
  return { ...base, ...change, allow: { ...base.allow, ...change.allow }, reads: { ...base.reads, ...change.reads }, brief: { ...base.brief, ...change.brief } };
}

/**
 * Settings › Asistan's form (window/settings/AssistantPart), and the first run's switch and agent
 * (window/setup/StepAssistant), which take the same road: each change goes to the core at once
 * (`assistant_set`, which takes the settings whole), one after another, each put on top of what the
 * core last took, so that two changes made before the snapshot comes back both stay. `sent`: the
 * settings with every change made so far; `error`: why the core refused the last.
 */
export function useAssistantForm() {
  const error = ref("");
  /** What the core last took, until the snapshot brings it back. */
  const taken = ref<AssistantSettings | null>(null);
  /** The changes on their way, the oldest first. */
  const going = ref<AssistantChange[]>([]);
  const sent = computed(() => going.value.reduce(changed, taken.value ?? assistantSettings.value));

  /** Those taken that the snapshot didn't show yet: one of them told late never takes back the ones
   * after it. Any other change of the settings is someone else's, and the form starts from it. */
  let untold: string[] = [];
  watch(
    () => JSON.stringify(assistantSettings.value),
    (now) => {
      const at = untold.indexOf(now);
      const late = at >= 0 && at < untold.length - 1;
      untold = late ? untold.slice(at + 1) : [];
      if (!late) taken.value = null;
    },
  );

  let line: Promise<unknown> = Promise.resolve();

  /** Sends `change` on top of the settings; whether the core took it. */
  function put(change: AssistantChange): Promise<boolean> {
    error.value = "";
    going.value = [...going.value, change];
    const turn = line.then(async () => {
      const next = changed(taken.value ?? assistantSettings.value, change);
      try {
        await api.assistantSet(next);
        const now = JSON.stringify(next);
        // Taken back to what the snapshot still shows while an earlier one is untold: it is the
        // word that stands all the same, and the earlier one's news never brings that one back.
        if (untold.length || now !== JSON.stringify(assistantSettings.value)) {
          taken.value = next;
          untold.push(now);
        }
        return true;
      } catch (reason) {
        error.value = String(reason);
        return false;
      } finally {
        going.value = going.value.slice(1);
      }
    });
    line = turn;
    return turn;
  }

  /** A switch's change; refused, the switch goes back to what is saved. */
  async function putSwitch(event: Event, change: (on: boolean) => AssistantChange, now: () => boolean): Promise<void> {
    const box = event.target as HTMLInputElement;
    if (!(await put(change(box.checked)))) box.checked = now();
  }

  return { error, sent, put, putSwitch };
}

export const assistantView = computed<AssistantView>(() => snapshot.value?.assistant ?? { tab: null, proposal: null, problem: null, notice: null, watch: [], undo: null });

/** Delta is on. */
export const deltaOn = computed(() => assistantSettings.value.on);

/** Delta is on and runs as `agent`: turning that agent off is asked about first (DeltaAgentOff). */
export function runsDelta(agent: Agent): boolean {
  return deltaOn.value && assistantSettings.value.agent === agent;
}

/** What Delta's mark shows (`DeltaMark.vue`): thinking, a tool running, an answer not seen yet, a
 * card waiting, stuck. */
export type DeltaMood = "idle" | "think" | "act" | "told" | "ask" | "err";

/** The bar: `open` its talk shown over it; `ask` counts the requests to put the keyboard in its
 * field (⌘J, a click on its mark); `away` while it was opened from another page than the Overview,
 * where it shows only while open; `seed` the words a request puts in its field (a project's menu),
 * `seeds` counting those requests. */
/** `waiting`: the list of what waits on the user stands under the talk ("Seni bekleyenler",
 * src/window/assistant/WaitingCard.vue), from Delta's `show_waiting` or the suggestion's row until
 * its × or the conversation's end; the page's memory only. */
export const delta = reactive({ open: false, ask: 0, away: false, seed: "", seeds: 0, waiting: false });

/** ⌘J: the bar takes the keyboard, its talk opened; a lane looked at is let go first, since the bar
 * leaves while one is (the user's word, 13 Dec). */
export function callDelta(onOverview: boolean): void {
  if (!deltaOn.value) return;
  if (onOverview && look.focus) look.focus = null;
  delta.away = !onOverview;
  delta.ask += 1;
}

/** A project's menu "Ask Delta…": the bar takes the keyboard, the project's name in its field for
 * the question to follow (the user's pick, 14 Dec). */
export function askDeltaAbout(name: string, onOverview: boolean): void {
  if (!deltaOn.value) return;
  delta.seed = `${name} `;
  delta.seeds += 1;
  callDelta(onOverview);
}

/** A question asked from another window (the quick switcher's `?`, lib/deltaAsk): the bar's talk
 * opens on its answer, over the page shown, as a card of Delta's opens it. */
export function deltaAsked(onOverview: boolean): void {
  if (!deltaOn.value) return;
  if (onOverview && look.focus) look.focus = null;
  delta.away = !onOverview;
  delta.open = true;
}

/** A key pressed in Delta's bar or its talk, which is Delta's: a page's own keys under it leave it
 * (Delete there trashes no mail, ⌘↵ gives no card). */
export function inDelta(event: KeyboardEvent): boolean {
  return event.target instanceof Element && event.target.closest("[data-delta]") !== null;
}

export function closeDelta(): void {
  delta.open = false;
  delta.away = false;
}

// The lanes whose projects Delta's card names carry its count on the road, as long as it waits.
watch(
  () => assistantView.value.proposal,
  (proposal) => {
    const marks = new Map<string, number>();
    for (const item of proposal?.items ?? []) if (item.path) marks.set(item.path, (marks.get(item.path) ?? 0) + 1);
    setDeltaMarks(marks);
    wake();
  },
  { immediate: true },
);
