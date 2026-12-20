// The checkpoint (core/hosts.rs): what Bitbucket and GitHub said of the listed projects (their
// branch's pull request, its newest CI run, the reviews asked of the user), as the snapshot holds
// it, and the words every place that shows it shares: the Overview's gates and lane panel, the
// run's call, the Kontrol noktası page and a project's details. Nothing here asks a host anything;
// the core does, and opens their pages.

import { computed, ref } from "vue";

import { clock } from "./day";
import { t, type Key } from "./i18n";
import { ago } from "./format";
import { panelMeasure } from "./panel";
import { api, snapshot } from "./store";
import type { Agent, Card, CodeRun, CodeView, Host, HostsView, RunStep } from "./types";

/** Every project read, by path. */
export const codes = computed<CodeView[]>(() => snapshot.value?.code ?? []);

export function codeOf(path: string | null | undefined): CodeView | null {
  return path ? (codes.value.find((code) => code.path === path) ?? null) : null;
}

/** Bitbucket or GitHub is there to be read: the sidebar's row shows. */
export const hostsOn = computed(() => !!(snapshot.value?.hosts?.bitbucket || snapshot.value?.hosts?.github));

/** A host's settings, as the snapshot holds them. */
export function hostSettings(host: Host) {
  return snapshot.value?.settings.integrations?.[host];
}

/** The run's call over the Overview: the project it is of. */
export const runCall = ref<string | null>(null);

/** The row the Kontrol noktası page picks as it opens (a notification, "Kontrol noktasında aç"). */
export const checkpointPick = ref<string | null>(null);

/** Red, or ended without starting a job: waiting on the user. */
export function isRed(run: CodeRun | null | undefined): boolean {
  return run?.state === "failed" || run?.state === "nostart";
}

/** Its red run is hidden by the user (the page's right-click) until they show it again: out of the
 * sidebar's count, the road and the lane panel, at the page's foot. */
export function isHidden(code: CodeView | null | undefined): boolean {
  return !!code?.hidden && isRed(code.run);
}

/** The green runs whose gate on the road was clicked, by project: in the page's memory alone. */
const greenSeen = ref(new Map<string, string>());

function greenKey(run: CodeRun): string {
  return `${run.number}:${run.commit}:${run.ended}`;
}

/** Its green run's gate was clicked: gone from the road at once, before its 20 minutes are up. */
export function greenGone(code: CodeView): boolean {
  return code.run?.state === "ok" && greenSeen.value.get(code.path) === greenKey(code.run);
}

/** A click on a project's gate on the road: its green run is seen (a red one stays until hidden). */
export function seeGreen(path: string): void {
  const run = codeOf(path)?.run;
  if (run?.state === "ok") greenSeen.value.set(path, greenKey(run));
}

/** The sidebar's count: red runs not hidden, runs that couldn't start and reviews asked. */
export const checkpointCount = computed(() => codes.value.reduce((n, code) => n + (isRed(code.run) && !isHidden(code) ? 1 : 0) + code.asks.length, 0));

export const HOST_NAMES: Record<Host, string> = { bitbucket: "Bitbucket", github: "GitHub" };

export function failedStep(run: CodeRun | null | undefined): RunStep | null {
  return run?.steps.find((step) => step.state === "failed") ?? null;
}

/** "Pipeline #412 kırmızı": the run's label and where it stands, in the language's order. */
export function runTitle(run: CodeRun): string {
  return t(`checkpoint.runState.${run.state}`, { run: run.label });
}

/** A length as minutes and seconds: "6 dk 12 sn", "45 sn"; an hour or more as hours and minutes:
 * "2 sa 12 dk". */
export function span(ms: number): string {
  const seconds = Math.max(0, Math.round(ms / 1000));
  const h = Math.floor(seconds / 3600);
  if (h) {
    const minutes = Math.floor((seconds % 3600) / 60);
    return minutes ? t("checkpoint.span.hm", { h, m: minutes }) : t("checkpoint.span.h", { h });
  }
  const m = Math.floor(seconds / 60);
  const s = seconds % 60;
  if (m && s) return t("checkpoint.span.ms", { m, s });
  if (m) return t("checkpoint.span.m", { m });
  return t("checkpoint.span.s", { s });
}

/** When a running run is expected to end: its start and the last green run's length. */
export function runEnd(run: CodeRun): number | null {
  return run.state === "running" && run.previous ? run.started + run.previous : null;
}

/** "17:35", in the app's language. */
export { clock };

/** A green run against the last green one: "6 sn hızlı", "1 dk 2 sn yavaş"; none under a second. */
export function delta(run: CodeRun): string | null {
  if (run.state !== "ok" || !run.previous || !run.ended) return null;
  const diff = run.ended - run.started - run.previous;
  if (Math.abs(diff) < 1000) return null;
  return t(diff < 0 ? "checkpoint.run.faster" : "checkpoint.run.slower", { span: span(Math.abs(diff)) });
}

/** How far a running step has come by its length in the last green run (0..1). */
export function stepFill(step: RunStep, at: number): number {
  if (step.state !== "running" || !step.started) return 0;
  if (!step.expected) return 0.5;
  return Math.min(0.96, Math.max(0.04, (at - step.started) / step.expected));
}

/** The run's line under its title: how far it is, or what failed, or when it ended. */
export function runSub(run: CodeRun, at: number): string {
  if (run.state === "nostart") return t("checkpoint.run.noJobs");
  if (run.state === "running") {
    const done = run.steps.filter((step) => step.state === "ok").length;
    const parts = [t("checkpoint.run.progress", { done, all: run.steps.length })];
    const end = runEnd(run);
    if (end) parts.push(end > at ? t("checkpoint.run.left", { minutes: Math.max(1, Math.round((end - at) / 60_000)) }) : t("checkpoint.run.late", { minutes: Math.max(1, Math.round((at - end) / 60_000)) }));
    return parts.join(" · ");
  }
  const red = failedStep(run);
  if (red) return red.part ? `${red.name} › ${red.part}` : red.name;
  return run.ended ? t("checkpoint.run.ended", { ago: ago(run.ended, at) }) : "";
}

/** The run's line in its details: when, how long, against the last green one, its expected end. */
export function runLine(run: CodeRun, at: number): string {
  const parts: string[] = [];
  if (run.ended) parts.push(t("checkpoint.run.ended", { ago: ago(run.ended, at) }), span(run.ended - run.started));
  else parts.push(t("checkpoint.run.started", { ago: ago(run.started, at) }));
  const faster = delta(run);
  if (faster) parts.push(faster);
  const end = runEnd(run);
  if (end) parts.push(t("checkpoint.run.ends", { time: clock(end) }));
  return parts.join(" · ");
}

/** The run's "when": ended so long ago, or started so long ago. */
export function runWhen(run: CodeRun, at: number): string {
  return run.ended ? ago(run.ended, at) : ago(run.started, at);
}

/** The pull request's reviews in a few words. */
export function reviewLine(code: CodeView): string {
  const pr = code.pr;
  if (!pr) return "";
  const parts: string[] = [];
  if (pr.draft) parts.push(t("checkpoint.pr.draft"));
  if (pr.approvals) parts.push(t("checkpoint.pr.approvals", { count: pr.approvals }));
  if (pr.changes) parts.push(t("checkpoint.pr.changes", { count: pr.changes }));
  if (!pr.approvals && !pr.changes) parts.push(t("checkpoint.pr.waiting"));
  return parts.join(" · ");
}

/** "Claude'a ver": the run's card, at the top of "Up next", given at once as the project starts
 * its sessions (as the board's button does). */
export async function giveRun(path: string): Promise<void> {
  const card = await api.hostsCard(path);
  await api.boardGive(card.id, "new", panelMeasure.size());
}

/** The card the board opens its give panel for, once it shows (the chevron beside "Claude'a ver"). */
export const boardGiveFor = ref<{ id: string; path: string } | null>(null);

/** A page the window turns to, asked from inside another (WindowApp watches it). */
export const pageAsked = ref<"board" | "checkpoint" | "mail" | "overview" | null>(null);

/** The chevron: the run's card is written, and the board opens on it with its ways to give. */
export async function giveRunMenu(path: string): Promise<Card> {
  const card = await api.hostsCard(path);
  boardGiveFor.value = { id: card.id, path };
  runCall.value = null;
  pageAsked.value = "board";
  return card;
}

/** "Kontrol noktasında aç": the page, the project's row picked. */
export function openOnCheckpoint(path: string): void {
  checkpointPick.value = path;
  runCall.value = null;
  pageAsked.value = "checkpoint";
}

const GIVE_LABELS: Record<Agent, Key> = { claude: "checkpoint.give.claude", codex: "checkpoint.give.codex" };

/** The give button's words for the project's agent. */
export function giveLabel(agent: Agent): string {
  return t(GIVE_LABELS[agent]);
}

/** Settings › Integrations › Bitbucket and GitHub as last asked of the core (`hosts_view`): asked as
 * the tab shows, and after a connect or a disconnect. */
export const hostsView = ref<HostsView | null>(null);
/** Bitbucket's token is being checked with Bitbucket. */
export const bitbucketConnecting = ref(false);

export async function loadHostsView(): Promise<void> {
  try {
    hostsView.value = await api.hostsView();
  } catch {
    // Kept as it was: the rows say what they last knew.
  }
}
