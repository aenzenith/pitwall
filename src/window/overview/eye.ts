// A card in review's second look, for the Overview's call: how it is started, where it stands and
// where its findings go (SecondEye, EyeFindings).

import { computed, reactive, ref, watch } from "vue";

import { agentsFor } from "../../lib/agents";
import { partOf } from "../../lib/agentParts";
import { agentKey, type AgentKey } from "../../lib/format";
import { current, isWeek, left, percentText, windowName } from "../../lib/fuel";
import { language, t, type Key } from "../../lib/i18n";
import { eyeApi, eyeDraft, eyeOf, eyesKnown, eyeTold, followEyes, openFindings, type EyeCame, type EyeRecord, type EyeScope, type EyeWhy } from "../../lib/secondEye";
import { fuel, now } from "../../lib/store";
import type { Agent, Card } from "../../lib/types";

/** Under this share left of its week the reader's limit is told of; nothing starts by itself there
 * (second_eye: `WEEK_LEAST`). */
const WEEK_LEAST = 15;

const CAME: Partial<Record<EyeCame, Key>> = {
  starting: "secondEye.came.starting",
  failed: "secondEye.came.failed",
  noSession: "secondEye.came.noSession",
  nothing: "secondEye.came.nothing",
};
const CAME_AGENT: Partial<Record<EyeCame, AgentKey>> = {
  typed: "secondEye.came.typed",
  dialog: "secondEye.came.dialog",
  ended: "secondEye.came.ended",
  away: "secondEye.came.away",
  unheard: "secondEye.came.unheard",
};
const WHY: Record<Exclude<EyeWhy, "agentOff" | "agent" | "limit" | "timeout" | "unread">, Key> = {
  nothing: "secondEye.why.nothing",
  withheld: "secondEye.why.withheld",
  noGit: "secondEye.why.noGit",
  noBase: "secondEye.why.noBase",
  git: "secondEye.why.git",
  gone: "secondEye.why.gone",
};
const WHY_AGENT: Record<"agentOff" | "agent" | "limit" | "timeout" | "unread", AgentKey> = {
  agentOff: "secondEye.why.agentOff",
  agent: "secondEye.why.agent",
  limit: "secondEye.why.limit",
  timeout: "secondEye.why.timeout",
  unread: "secondEye.why.unread",
};

function whyText(why: EyeWhy, reader: Agent): string {
  return why in WHY_AGENT ? t(agentKey(WHY_AGENT[why as keyof typeof WHY_AGENT], reader)) : t(WHY[why as keyof typeof WHY]);
}

function cameText(came: EyeCame, writer: Agent): string {
  const agents = CAME_AGENT[came];
  if (agents) return t(agentKey(agents, writer));
  const plain = CAME[came];
  return plain ? t(plain) : "";
}

export function useEye(card: () => Card | null, writer: () => Agent) {
  followEyes();
  const id = computed(() => card()?.id ?? null);
  const view = computed(() => eyeOf(id.value));
  const record = computed<EyeRecord | null>(() => view.value?.record ?? null);
  const going = computed(() => view.value?.going ?? null);
  const answered = computed(() => (record.value?.outcome ? record.value : null));

  /** The other agents first, the writer itself last. */
  const readers = computed(() => {
    const all = agentsFor("background");
    return [...all.filter((each) => each !== writer()), ...all.filter((each) => each === writer())];
  });
  const draft = computed(() => eyeDraft(id.value ?? ""));
  const reader = computed<Agent | null>(() => {
    const all = readers.value;
    const picked = draft.value.reader ?? record.value?.reader;
    if (picked && all.includes(picked)) return picked;
    return all[0] ?? null;
  });
  const base = computed(() => view.value?.base ?? false);
  const scope = computed<EyeScope>(() => (base.value ? (draft.value.scope ?? record.value?.scope ?? "card") : "uncommitted"));

  /** The reader's fuel: what is left of its session (else its week), and of a week running low. */
  const left_ = computed(() => {
    const windows = reader.value ? partOf(reader.value).fuel(fuel.value)?.limits?.usage?.windows : null;
    if (!windows?.length) return { shown: null, week: null };
    const at = now.value;
    const read = windows.map((window) => current(window, at));
    const weeks = read.filter(isWeek).map((window) => left(window.used));
    const week = weeks.length ? Math.min(...weeks) : null;
    const lead = read.find((window) => !isWeek(window)) ?? read[0];
    return { shown: `${windowName(lead, t)} · ${t("fuel.left", { value: percentText(left(lead.used), language.value) })}`, week };
  });
  const lowWeek = computed(() => (left_.value.week !== null && left_.value.week < WEEK_LEAST ? percentText(left_.value.week, language.value) : null));

  /** The card's session worked again after the look: what was found is of an older state. */
  const stale = computed(() => !!answered.value && (card()?.movedAt ?? 0) > answered.value.at);

  const error = ref("");
  const busy = ref(false);
  /** The session ended: it can be continued and given the findings. */
  const ended = ref(false);

  /** The findings of a new look come ticked, but for the suggestions and what was sent already. */
  watch(
    () => answered.value?.at,
    () => {
      const found = answered.value;
      if (!found || draft.value.of === found.at) return;
      draft.value.of = found.at;
      draft.value.picked = new Set(
        openFindings(found)
          .filter((each) => each.kind !== "suggestion" && !found.sent?.ids.includes(each.id))
          .map((each) => each.id),
      );
    },
    { immediate: true },
  );

  /** Once it went, and only then (it may wait for its session), what was sent leaves the form. */
  watch(
    () => answered.value?.sent?.at ?? 0,
    (at) => {
      const { sending } = draft.value;
      if (!sending || at <= sending.before) return;
      draft.value.sending = null;
      for (const each of sending.ids) draft.value.picked.delete(each);
      if (draft.value.note.trim() === sending.note) draft.value.note = "";
    },
    { immediate: true },
  );

  const picked = computed(() => (answered.value ? openFindings(answered.value).filter((each) => draft.value.picked.has(each.id)) : []));

  function toggle(finding: number): void {
    const set = draft.value.picked;
    if (!set.delete(finding)) set.add(finding);
  }

  async function read(): Promise<void> {
    if (!id.value || !reader.value || busy.value || going.value) return;
    busy.value = true;
    error.value = "";
    try {
      if (!eyeTold()) await eyeApi.told();
      await eyeApi.read(id.value, reader.value, scope.value, draft.value.focus.trim());
    } catch (why) {
      error.value = typeof why === "string" && (why in WHY || why in WHY_AGENT) ? whyText(why as EyeWhy, reader.value) : String(why);
    } finally {
      busy.value = false;
    }
  }

  function stop(): void {
    if (id.value) void eyeApi.stop(id.value).catch((failure) => (error.value = String(failure)));
  }

  async function send(resume = false): Promise<void> {
    if (!id.value || !answered.value || busy.value) return;
    busy.value = true;
    error.value = "";
    ended.value = false;
    try {
      const ids = picked.value.map((each) => each.id);
      const note = draft.value.note.trim();
      draft.value.sending = { ids, note, before: answered.value.sent?.at ?? 0 };
      const came = await eyeApi.send(id.value, ids, note, resume);
      if (came !== "sent" && came !== "typed" && came !== "starting") draft.value.sending = null;
      if (came !== "sent" && came !== "starting") error.value = cameText(came, answered.value.writer);
      ended.value = came === "ended";
    } catch (failure) {
      error.value = String(failure);
    } finally {
      busy.value = false;
    }
  }

  function again(on: boolean): void {
    if (id.value) void eyeApi.again(id.value, on).catch((failure) => (error.value = String(failure)));
  }

  return reactive({
    view,
    record,
    answered,
    going,
    readers,
    draft,
    reader,
    base,
    scope,
    left: computed(() => left_.value.shown),
    lowWeek,
    stale,
    known: computed(eyesKnown),
    told: computed(eyeTold),
    error,
    busy,
    ended,
    picked,
    failed: computed(() => (record.value?.failed ? whyText(record.value.failed.why, record.value.failed.reader) : "")),
    unsent: computed(() => (view.value?.unsent ? cameText(view.value.unsent, writer()) : "")),
    toggle,
    read,
    stop,
    send,
    again,
  });
}

export type Eye = ReturnType<typeof useEye>;
