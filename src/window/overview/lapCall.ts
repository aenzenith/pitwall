// A lap's run in the Overview's call (OverviewCall, kind `lap`): what the Laps page's run dialog
// (LapResultDialog) reads of a run that has ended, in the call's own look. Its result is read when
// the call opens and held here only: what the agent last said (read from its session's own log),
// the script's kept output, or why the agent wasn't called. A run that still goes is told by its
// state and since when it runs. One whose agent waits in its tab on a permission or a question is
// answered here as a session's terminal tab is (askCall: its dialog read off the tab's screen, the
// keys picked written to it as typed, or the tab itself shown when its screen can't be read): the
// tab is the laps' own, taken as the Laps page's dialog takes it (`lap_terminal`) and let go when
// the call closes (`lap_terminal_left`), in no panel and never lent to one.

import { computed, onBeforeUnmount, ref, watch } from "vue";

import { lapAgent, phaseText, reasonText, refusalText, resultLabel, runDay, runLength, type LapResult, type LapView } from "../../lib/laps";
import { t } from "../../lib/i18n";
import { api, now } from "../../lib/store";
import type { Agent } from "../../lib/types";

type Asked = {
  /** The run the call is of; null: no lap call. */
  run: () => string | null;
  lap: () => LapView | null;
  /** Another Pitwall runs the laps: nothing is run from here. */
  elsewhere: () => boolean;
  /** The call closes (the job runs again). */
  close: () => void;
  /** The size the call shows a terminal at. */
  size: () => { cols: number; rows: number } | null;
};

export function useLapCall(asked: Asked) {
  const going = computed(() => {
    const run = asked.run();
    return run !== null && asked.lap()?.running?.run === run;
  });
  const running = computed(() => (going.value ? (asked.lap()?.running ?? null) : null));

  const result = ref<LapResult | null>(null);
  const error = ref("");

  function loadResult(): void {
    const run = asked.run();
    if (!run) return;
    api
      .lapResult(run)
      .then((read) => (result.value = read))
      .catch((reason) => (error.value = refusalText(reason)));
  }

  /** Called once the call is up: a run that has ended is read; one that waits in its tab, its tab
   * taken. */
  function start(): void {
    if (asked.run() && !going.value) loadResult();
    if (waits.value) void takeTab();
  }

  // The run ended while its call was open: its result.
  watch(going, (on, was) => {
    if (was && !on) loadResult();
  });

  /** How long the run that goes has run, by the second. */
  const clock = ref(Date.now());
  let ticker: number | undefined;
  watch(
    going,
    (on) => {
      window.clearInterval(ticker);
      ticker = on ? window.setInterval(() => (clock.value = Date.now()), 1000) : undefined;
      clock.value = Date.now();
    },
    { immediate: true },
  );

  /* ---------- a wait in its tab ---------- */

  /** The run's agent waits on the user in its tab: a permission (its tool, as the hook names it)
   * or a question. An agent in the background has no tab, and nothing to answer here. */
  const waits = computed(() => {
    const r = running.value;
    return !!r && r.tab !== null && (r.permission !== null || r.asking === true);
  });
  const tool = computed(() => running.value?.permission ?? null);
  const question = computed(() => running.value?.asking === true || tool.value === "AskUserQuestion");
  const waiter = computed<Agent>(() => {
    const lap = asked.lap();
    return lap ? lapAgent(lap) : "claude";
  });

  /** The run's tab, as the core gave it to the call; held until the call closes. */
  const tab = ref<number | null>(null);
  let taking = false;
  let closed = false;

  /** The tab given back to the laps, which close it once its agent has left. */
  function leave(id: number | null): void {
    if (id !== null) void api.lapTerminalLeft(id).catch(() => undefined);
  }

  /** The tab the run waits in, as the laps' state has it. */
  const wanted = (): number | null => (waits.value ? (running.value?.tab ?? null) : null);

  /** The run's tab, as the Laps page's dialog asks for it, one ask at a time; one that came after
   * the call closed, or that another took the place of, is let go. */
  async function takeTab(): Promise<void> {
    const r = asked.run();
    if (!r || taking) return;
    taking = true;
    const askedFor = wanted();
    try {
      const got = await api.lapTerminal(r, asked.size());
      if (got.kind === "tab") {
        if (closed) leave(got.id);
        else {
          if (tab.value !== got.id) leave(tab.value);
          tab.value = got.id;
        }
      }
    } catch {
      // No tab to show: the call says the run's state alone.
    } finally {
      taking = false;
    }
    // The run moved to another tab meanwhile: that one.
    const moved = wanted();
    if (!closed && moved !== null && moved !== askedFor && moved !== tab.value) void takeTab();
  }

  // A run that waits in its tab (and one whose tab changed): its tab, to read its dialog off.
  watch(wanted, (id) => {
    if (id !== null && id !== tab.value) void takeTab();
  });

  const run = computed(() => result.value?.run ?? null);
  const agent = computed(() => run.value?.agent ?? null);

  /** The agent wasn't called: the script's gate held it back. */
  const gated = computed(() => run.value?.reason === "gate");
  /** What the agent said is shown: an agent's run the gate let through. */
  const saidShown = computed(() => !!run.value?.agent && !gated.value);

  const lines = computed(() => result.value?.script ?? null);
  const output = computed(() => (lines.value ?? []).join("\n"));
  /** The command line the script ran, as the output's first line says it (`$ …`). */
  const command = computed(() => (result.value?.command ? result.value.command.split("\n").map((line) => `$ ${line}`).join("\n") : null));
  const said = computed(() => result.value?.message ?? "");
  /** The script's output is shown: a run that had a script. */
  const scriptShown = computed(() => !!run.value && (lines.value !== null || run.value.script));

  const length = computed(() => {
    if (running.value) return runLength(clock.value - running.value.startedAt);
    const r = run.value;
    if (!r || r.endedAt === null || (r.result === "skipped" && r.endedAt - r.startedAt < 1000)) return null;
    return runLength(r.endedAt - r.startedAt);
  });

  /** The section's label: what the run is at, since when and for how long; or how it ended, when
   * and how long it took. */
  const label = computed(() => {
    const lap = asked.lap();
    if (running.value && lap) return [phaseText(running.value, lap), runDay(running.value.startedAt, now.value), length.value].filter(Boolean).join(" · ");
    const r = run.value;
    if (!r) return "";
    return [resultLabel(r.result), runDay(r.due, now.value), length.value].filter(Boolean).join(" · ");
  });

  /** A script's exit code, for a run that had one. */
  const code = computed(() => (run.value?.script && run.value.code !== null ? run.value.code : null));
  /** Under the output: how the script ended and how long it took. */
  const tail = computed(() => (code.value !== null && length.value ? t("laps.result.tail", { code: code.value, length: length.value }) : null));
  /** The script printed nothing (or only blank lines). */
  const blank = computed(() => !lines.value || lines.value.every((line) => !line.trim()));

  /** Why the agent wasn't called: the script did well (exit 0), or printed nothing. */
  const gateLine = computed(() => {
    const r = run.value;
    if (!r || !gated.value) return null;
    const empty = blank.value && (r.code !== 0 || asked.lap()?.gate.script !== "onFailure");
    return empty ? t("laps.result.gate.empty") : t("laps.result.gate.passed", { code: r.code ?? 0 });
  });

  /** A skipped run, or one that didn't do well: why, in Pitwall's words. */
  const why = computed(() => {
    const r = run.value;
    if (!r || gated.value || r.result === "ok" || r.result === null) return null;
    if (r.reason === "exit" && !saidShown.value) return null;
    return reasonText(r, asked.lap()?.gate.script ?? "none", undefined, asked.lap()?.when);
  });

  /* ---------- the buttons ---------- */

  const busy = ref(false);
  const copied = ref(false);
  let copiedTimer: ReturnType<typeof setTimeout> | undefined;

  /** What Copy copies: what the agent said, else the script's output. */
  const copyText = computed(() => (saidShown.value && said.value ? said.value : output.value));

  function copy(): void {
    if (!copyText.value) return;
    void api.copyText(copyText.value).then(() => {
      copied.value = true;
      clearTimeout(copiedTimer);
      copiedTimer = setTimeout(() => (copied.value = false), 1200);
    });
  }

  /** The script job once more, now. */
  async function again(): Promise<void> {
    if (busy.value || !run.value) return;
    busy.value = true;
    error.value = "";
    try {
      await api.lapRunNow(run.value.lap);
      asked.close();
    } catch (reason) {
      error.value = refusalText(reason);
    } finally {
      busy.value = false;
    }
  }

  const canAgain = computed(() => {
    const lap = asked.lap();
    return !!lap && lap.kind === "script" && !lap.running && !asked.elsewhere();
  });

  onBeforeUnmount(() => {
    clearTimeout(copiedTimer);
    window.clearInterval(ticker);
    // The call let go of the run's tab: the laps close it once its agent has left.
    closed = true;
    leave(tab.value);
  });

  return {
    start,
    going,
    waits,
    tool,
    question,
    waiter,
    tab,
    result,
    error,
    run,
    agent,
    saidShown,
    said,
    scriptShown,
    lines,
    output,
    command,
    blank,
    tail,
    label,
    gateLine,
    why,
    busy,
    copied,
    copyText,
    copy,
    again,
    canAgain,
  };
}
