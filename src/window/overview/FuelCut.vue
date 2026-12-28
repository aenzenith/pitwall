<script setup lang="ts">
// The sessions an agent's usage limit cut (L1), under its fuel: how many stand half-way, and
// "Continue ▾": at the refill, one after another; now with another account that has fuel; or only
// the ones picked. Told to go on, they say when, and a press gives that up. Once the limit has
// refilled the button goes on at once. One whose agent goes on by itself at the refill (Claude
// Code's own setting) only says when, and offers another account. What continues them is the core (core/continues.rs).
import { computed, onBeforeUnmount, ref } from "vue";

import AgentMark from "../../components/AgentMark.vue";
import ContextMenu, { type ContextEntry } from "../../components/ContextMenu.vue";
import Icon from "../../components/Icon.vue";
import Spinner from "../../components/Spinner.vue";
import { accountName, accountsOf } from "../../lib/accounts";
import { partOf } from "../../lib/agentParts";
import { leadOf, left, percentText } from "../../lib/fuel";
import { language, t } from "../../lib/i18n";
import type { AgentFuel } from "../../lib/overview";
import { api, fuel as reading, now, panelPlace, sessions, snapshot } from "../../lib/store";
import type { ClaudeAccount, CutView } from "../../lib/types";
import { sayMoment } from "./words";

defineOptions({ inheritAttrs: false });
const props = defineProps<{
  fuel: AgentFuel;
  /** With its mark, on a line across the card (two dials cut at once). */
  marked?: boolean;
  /** The words at the left, the button at the right end. */
  across?: boolean;
}>();

const cuts = computed(() => (snapshot.value?.cuts ?? []).filter((cut) => cut.agent === props.fuel.agent));
const waits = (cut: CutView): boolean => cut.due !== undefined && cut.due !== null;
const own = computed(() => cuts.value.filter((cut) => cut.own && !waits(cut)));
const loose = computed(() => cuts.value.filter((cut) => !cut.own && !waits(cut)));
const told = computed(() => cuts.value.filter(waits));

const mainOf = (all: ClaudeAccount[]): string => all.find((account) => account.main)?.id ?? "main";
const accountOfCut = (cut: CutView, all: ClaudeAccount[]): string => panelPlace(cut.path)?.terminals.find((tab) => tab.id === cut.tab)?.account ?? mainOf(all);

/** When `cut` can go on: as its log says, else as the reading of the account it runs with does (the
 * core's `refill_after`): the last refill of the windows that ran out, now once a newer reading has
 * none run out. */
function refillFor(cut: CutView): number | null {
  if (cut.resets) return cut.resets;
  const all = accountsOf(props.fuel.agent);
  const limits = all.find((account) => account.id === accountOfCut(cut, all))?.limits ?? partOf(props.fuel.agent).fuel(reading.value)?.limits;
  const out = (limits?.usage?.windows ?? []).filter((window) => (window.id === "five_hour" || window.id === "seven_day") && window.used >= 99.5);
  const ahead = out.map((window) => window.resetsAt).filter((at): at is number => at !== null && at > now.value);
  if (ahead.length) return Math.max(...ahead);
  const over = out.length ? out.every((window) => window.resetsAt !== null) : (limits?.fetchedAt ?? 0) > cut.at;
  return over ? now.value : props.fuel.refill;
}

/** When the last of `list` can go on. */
function refillOf(list: CutView[]): number | null {
  const known = list.map(refillFor).filter((at): at is number => at !== null && at !== undefined);
  return known.length ? Math.max(...known) : null;
}

/** The limit that cut them has refilled. */
const refilled = computed(() => {
  const at = refillOf(loose.value);
  return at !== null ? at <= now.value : !props.fuel.empty;
});

const dueAt = computed(() => (told.value.length ? Math.min(...told.value.map((cut) => cut.due as number)) : null));

/** The accounts with fuel left to go on with now, the fullest first: not the one they were cut on,
 * none whose sessions are kept apart. An agent whose sessions can't move offers none. */
function others(list: CutView[]): Array<{ account: ClaudeAccount; left: number }> {
  if (props.fuel.agent !== "claude") return [];
  const all = accountsOf("claude");
  const cutOn = new Set(list.map((cut) => accountOfCut(cut, all)));
  if (all.some((account) => cutOn.has(account.id) && account.apart)) return [];
  return all
    .filter((account) => !cutOn.has(account.id) && !account.missing && !account.apart)
    .flatMap((account) => {
      const windows = account.limits.usage?.windows ?? [];
      const lead = leadOf(account.limits, now.value);
      const dry = windows.some((window) => (window.id === "five_hour" || window.id === "seven_day") && left(window.used) <= 0 && (window.resetsAt === null || window.resetsAt > now.value));
      return lead && !dry && left(lead.used) > 0 ? [{ account, left: left(lead.used) }] : [];
    })
    .sort((a, b) => b.left - a.left)
    .slice(0, 3);
}

function nameOf(cut: CutView): string {
  return (sessions.value?.sessions ?? []).find((each) => each.id === cut.session)?.title ?? panelPlace(cut.path)?.name ?? "";
}

/* ---------- what is done with them ---------- */

const busy = ref(false);
const error = ref("");
let errorTimer: number | undefined;
onBeforeUnmount(() => window.clearTimeout(errorTimer));

async function run(work: () => Promise<unknown>): Promise<void> {
  if (busy.value) return;
  busy.value = true;
  error.value = "";
  try {
    await work();
  } catch (reason) {
    error.value = String(reason);
    window.clearTimeout(errorTimer);
    errorTimer = window.setTimeout(() => (error.value = ""), 8000);
  } finally {
    busy.value = false;
  }
}

const ids = (list: CutView[]): string[] => list.map((cut) => cut.session);

/* ---------- its menu ---------- */

const menu = ref<InstanceType<typeof ContextMenu> | null>(null);
const button = ref<HTMLButtonElement | null>(null);

/** With another account, now. */
function moves(list: CutView[], offered = list): ContextEntry[] {
  return others(offered).map(({ account, left }): ContextEntry => ({
    kind: "item",
    key: `with:${account.id}`,
    label: t("overview.fuel.withAccount", { name: accountName(account) }),
    icon: "users",
    hint: t("overview.fuel.withAccountHint", { share: percentText(left, language.value) }),
    enabled: list.length > 0,
    run: () => void run(() => api.continueNow(ids(list), account.id)),
  }));
}

/** The ways to go on with `list`. */
function ways(list: CutView[]): ContextEntry[] {
  const at = refillOf(list);
  const past = at !== null && at <= now.value;
  return [
    past
      ? { kind: "item", key: "now", label: t("overview.fuel.continueNow"), icon: "play", enabled: list.length > 0, run: () => void run(() => api.continueNow(ids(list))) }
      : {
          kind: "item",
          key: "refill",
          label: t("overview.fuel.atRefill"),
          icon: "clock",
          hint: at === null ? t("core.start.noRefill") : sayMoment("overview.fuel.atRefillHint", "overview.fuel.atRefillHintDay", at, now.value),
          enabled: list.length > 0 && at !== null,
          run: () => void run(() => api.continueAtRefill(ids(list))),
        },
    ...moves(list, list.length ? list : loose.value),
  ];
}

/** The sessions one by one, those picked ticked, over the same ways. */
function picking(picked: Set<string>): ContextEntry[] {
  return [
    { kind: "head", key: "head", label: t("overview.fuel.pick") },
    ...loose.value.map((cut): ContextEntry => ({
      kind: "item",
      key: cut.session,
      label: nameOf(cut),
      icon: picked.has(cut.session) ? "check" : undefined,
      note: panelPlace(cut.path)?.name,
      keep: true,
      run: () => {
        const next = new Set(picked);
        if (!next.delete(cut.session)) next.add(cut.session);
        menu.value?.update(picking(next));
      },
    })),
    { kind: "sep", key: "line" },
    ...ways(loose.value.filter((cut) => picked.has(cut.session))),
  ];
}

function open(): void {
  const at = button.value?.getBoundingClientRect();
  if (!at || busy.value) return;
  const list = loose.value;
  if (refilled.value) return void run(() => api.continueNow(ids(list)));
  const rows = ways(list);
  if (list.length > 1) rows.push({ kind: "item", key: "pick", label: t("overview.fuel.pickSome"), icon: "checklist", keep: true, run: () => menu.value?.update(picking(new Set(ids(loose.value)))) });
  menu.value?.show({ clientX: at.left, clientY: at.bottom + 6 }, rows);
}

/** When the ones that go on by themselves do, and the accounts they could go on with now. */
const ownAt = computed(() => refillOf(own.value));
const ownMoves = computed(() => own.value.length > 0 && others(own.value).length > 0);
const ownButton = ref<HTMLButtonElement | null>(null);

function openOwn(): void {
  const at = ownButton.value?.getBoundingClientRect();
  if (at && !busy.value) menu.value?.show({ clientX: at.left, clientY: at.bottom + 6 }, moves(own.value));
}

function letGo(): void {
  void run(() => api.continueLetGo(ids(told.value)));
}
</script>

<template>
  <div v-if="cuts.length" v-bind="$attrs" :class="['cutrow', fuel.agent, { across: across || marked }]">
    <template v-if="loose.length">
      <AgentMark v-if="marked" class="mk" :agent="fuel.agent" :size="12" />
      <span :class="['cw', 'num', { bad: error }]" :title="error || undefined">{{ error || t("overview.fuel.cut", { count: loose.length }) }}</span>
      <button ref="button" type="button" class="mb" data-h="btn" :data-tone="fuel.agent" :disabled="busy" :aria-busy="busy" :aria-haspopup="refilled ? undefined : 'menu'" @click="open">
        <Spinner v-if="busy" :size="11" />
        {{ t(refilled ? "overview.fuel.continueNow" : "overview.fuel.continue") }}
        <Icon v-if="!refilled" name="chevron-down" :size="10" />
      </button>
    </template>
    <template v-if="own.length">
      <AgentMark v-if="marked && !loose.length" class="mk" :agent="fuel.agent" :size="12" />
      <span v-if="error && !loose.length" class="cw bad" :title="error">{{ error }}</span>
      <component :is="ownMoves ? 'button' : 'span'" ref="ownButton" :type="ownMoves ? 'button' : undefined" class="due num" :data-h="ownMoves ? 'btn' : undefined" :data-quiet="ownMoves ? '' : undefined" :disabled="(ownMoves && busy) || undefined" :aria-haspopup="ownMoves ? 'menu' : undefined" :title="t('overview.fuel.own')" @click="ownMoves && openOwn()">
        <Icon name="clock" :size="11" /><span>{{ ownAt === null || ownAt <= now ? t("overview.fuel.continuing") : sayMoment("overview.fuel.dueAt", "overview.fuel.dueAtDay", ownAt, now, { count: own.length }) }}</span><Icon v-if="ownMoves" name="chevron-down" :size="10" />
      </component>
    </template>
    <template v-if="told.length && dueAt !== null">
      <AgentMark v-if="marked && !loose.length && !own.length" class="mk" :agent="fuel.agent" :size="12" />
      <button type="button" class="due num" data-h="btn" data-quiet :disabled="busy" :title="t('overview.fuel.letGo')" :aria-label="t('overview.fuel.letGo')" @click="letGo">
        <Icon name="clock" :size="11" /><span>{{ dueAt <= now ? t("overview.fuel.continuing") : sayMoment("overview.fuel.dueAt", "overview.fuel.dueAtDay", dueAt, now, { count: told.length }) }}</span><Icon name="close" :size="9" />
      </button>
    </template>
  </div>
  <ContextMenu ref="menu" />
</template>
