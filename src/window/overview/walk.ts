// One call after another (S1): while the Overview's call is up, what else waits on you is a step
// away, ← → (A, D) or the arrows in its head. The order is the radio's as the call opened; what
// comes meanwhile goes to its end, and what was answered elsewhere drops out. In the page's memory
// alone.

import { computed, ref, watch } from "vue";

import { lanes, lapList, radio } from "../../lib/overview";
import type { Mark } from "../../lib/beforeAfter";
import { board, panelPlace, sessions } from "../../lib/store";
import { answer, asks, call, callFor, type Call } from "./acts";

/** What keeps a call apart from another. */
export function keyOf(open: Call | null): string {
  if (!open) return "";
  if (open.kind === "session" || open.kind === "finished") return `${open.kind}:${open.session}`;
  return open.kind === "review" ? `review:${open.card}` : `lap:${open.run}`;
}

/** Everything that waits on you and opens in the call: the radio's order, then the laps that wait
 * in their tab. */
const waiting = computed<Call[]>(() => {
  const list: Call[] = [];
  for (const item of radio.value) {
    if (item.kind === "review") list.push({ kind: "review", card: item.card.id });
    else if (item.kind === "permission" || item.kind === "asking" || item.kind === "finished") {
      const opens = callFor(item.lane, item.agent);
      if (opens) list.push(opens);
    }
  }
  for (const lap of lapList.value) {
    const run = lap.running;
    if (run && run.tab !== null && (run.permission || run.asking)) list.push({ kind: "lap", lap: lap.id, run: run.run });
  }
  const seen = new Set<string>();
  return list.filter((each) => !seen.has(keyOf(each)) && !!seen.add(keyOf(each)));
});

/** Whether a call of the order still has something to show: a finished turn looked at stays in it
 * (its light went out as it was read), until its session works or asks again. */
function stands(open: Call): boolean {
  if (open.kind === "review") return (board.value ?? []).some((card) => card.id === open.card && card.column === "review");
  if (open.kind === "lap") {
    const run = lapList.value.find((lap) => lap.id === open.lap)?.running;
    return run?.run === open.run && !!(run.permission || run.asking);
  }
  const agent = lanes.value.find((lane) => lane.path === open.path)?.agents.find((each) => each.session === open.session);
  if (open.kind === "session") return asks(agent?.state);
  return !agent || !(agent.state === "working" || asks(agent.state));
}

const order = ref<Call[]>([]);
/** The next call takes the place of the one before it: it comes up with no entrance. */
export const stepped = ref(false);

/** What is typed into a call's reply box, by its call, while the calls are up: a step away and
 * back finds it. Emptied as they close. */
export const drafts = new Map<string, string>();

/** The marks drawn on a card's pictures (BeforeAfter), by its call, as long. */
export const drawings = new Map<string, Map<string, Mark[]>>();

watch(
  [call, waiting],
  () => {
    const open = call.value;
    if (!open) {
      order.value = [];
      drafts.clear();
      drawings.clear();
      return;
    }
    const here = keyOf(open);
    const kept = order.value.filter((each) => keyOf(each) === here || stands(each));
    const known = new Set(kept.map(keyOf));
    const fresh = waiting.value.filter((each) => !known.has(keyOf(each)));
    // Opened on what the radio doesn't hold (a run's result): it stands first.
    const list = [...kept, ...fresh];
    order.value = list.some((each) => keyOf(each) === here) ? list : [open, ...list];
  },
  { immediate: true },
);

const at = computed(() => order.value.findIndex((each) => keyOf(each) === keyOf(call.value)));

/** Where the call stands among them (1-based), and how many there are. */
export const place = computed(() => ({ at: at.value + 1, count: at.value < 0 ? 0 : order.value.length }));

const by = (delta: number): Call | null => {
  const list = order.value;
  return at.value < 0 || list.length < 2 ? null : list[(at.value + delta + list.length) % list.length];
};

export function step(delta: number): void {
  const to = by(delta);
  if (!to) return;
  stepped.value = true;
  call.value = to;
}

/** What the call before or after this one is of, for its arrow's tooltip. */
export function nameBy(delta: number): string {
  const to = by(delta);
  if (!to) return "";
  if (to.kind === "review") return (board.value ?? []).find((card) => card.id === to.card)?.title ?? "";
  if (to.kind === "lap") return lapList.value.find((lap) => lap.id === to.lap)?.name ?? "";
  const row = (sessions.value?.sessions ?? []).find((each) => each.id === to.session);
  return row?.title ?? panelPlace(to.path)?.name ?? "";
}

/** The first thing that waits on you, from anywhere (its shortcut): in the call, else as the
 * radio's own click answers it. Nothing waits: nothing happens. */
export function openFirst(): void {
  if (call.value) return;
  const first = waiting.value[0];
  if (first) call.value = first;
  else if (radio.value[0]) answer(radio.value[0]);
}
