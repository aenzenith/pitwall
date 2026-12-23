// What a click on the Overview does, the same from the road, the tower, the radio and a lane's
// panel: every one an existing call of the core (no command of its own). The page hands in where
// it sends the window (a project in the list, another page) once it is up (`setGo`).

import { ref } from "vue";

import { decidingSessions, showCanvas } from "../../lib/canvas";
import type { LapView } from "../../lib/laps";
import { flyBack, flyTo, look } from "../../lib/night/live";
import { minutes } from "../../lib/night/paint";
import { hoursFor, momentOf } from "../../lib/night/road";
import { isWait, lanes, lapList, trayChoice, unreadRun, type Lane, type LaneAgent, type RadioItem } from "../../lib/overview";
import type { View } from "../../lib/pages";
import { cardRequest, openPanelOn, panelMeasure, revealTab, showOutput } from "../../lib/panel";
import { sessionTerminal } from "../../lib/sessions";
import { api, board, rootPlace, sessions, snapshot } from "../../lib/store";
import { terminalSettings } from "../../lib/terminalSettings";
import type { Card, TerminalView } from "../../lib/types";

type Go = { project: (path: string) => void; page: (page: View) => void };

let go: Go = { project: () => undefined, page: () => undefined };

/** Where the page's acts send the window: the project in the list, another page. */
export function setGo(to: Go): void {
  go = to;
}

export function openProject(path: string): void {
  // The projects folder is no project: its place is the terminal panel.
  if (rootPlace.value?.path === path) openPanelOn(path);
  else go.project(path);
}

/* ---------- looking ---------- */

/** A lane looked at, or let go when it is the one looked at already; the moment flown to is left. */
export function focusLane(path: string | null | undefined): void {
  look.focus = path && look.focus !== path ? path : null;
  flyBack();
}

/** A lane looked at (the keyboard, the tower's arrows), whichever was before. */
export function selectLane(path: string): void {
  look.focus = path;
  flyBack();
}

/* ---------- the call: what a click opens over the page ---------- */

/** What a click on the Overview opens at the top of the page (OverviewCall), with no terminal
 * panel opened and no other page gone to: a session that waits on a permission or a question, to
 * answer it there (its tab lent to the call, a chat's card alone), a session whose turn finished
 * (what it last said, and a reply to it; `at`, when it finished), a card in review, a lap's run. */
export type Call =
  | { kind: "session"; path: string; session: string }
  | { kind: "finished"; path: string; session: string; at: number | null }
  | { kind: "review"; card: string }
  | { kind: "lap"; lap: string; run: string };

export const call = ref<Call | null>(null);

/** The runs asked to be read from here: a run read stays read, so each is asked once. */
const reading = new Set<string>();

/** A run's result opened is read, as the Laps page reads it: by its mark among the last ten, else
 * (an older one) by whether the job has any unread run. */
export function readRun(lap: LapView, run: string): void {
  const mark = lap.last.find((each) => each.id === run);
  if (!(mark ? mark.unread : lap.unread > 0) || reading.has(run)) return;
  reading.add(run);
  void api.lapRead(run).catch(() => reading.delete(run));
}

/** A lap's result (or, while it goes, its terminal) in the call over the page: its run under way,
 * else its newest whose result wasn't opened yet (the one the road shows finished), else its last.
 * A job that never ran has nothing to show here: the Laps page. */
function openLap(lap: LapView): void {
  const run = lap.running?.run ?? unreadRun(lap)?.id ?? lap.last[lap.last.length - 1]?.id ?? null;
  if (!run) return go.page("laps");
  call.value = { kind: "lap", lap: lap.id, run };
  readRun(lap, run);
}

/** A lap of no lane, from its gantry's sign at now (under way, waiting, failed): it opens. */
export function lapOpen(id: string): void {
  const lap = lapList.value.find((each) => each.id === id);
  if (lap) openLap(lap);
}

/** The camera to a moment ahead (`lap:<id>`, `refill:<agent>`, `dry:<agent>`, `meet:<id>`), the horizon opened as
 * far as it must to hold the moment; it stays there until Esc, the back button or a click on the
 * empty road. A lap flown to,
 * one under way (its gate is behind now), one with neither a gate nor a gantry ahead on the road, or
 * one further than the road ever goes, opens instead; a refill that far leaves the camera where it is. */
export function fly(key: string): void {
  // Flown there already: it stays until Esc, the back button or a click on the empty road.
  if (look.fly === key && !key.startsWith("lap:")) return;
  // The horizon that keeps the moment on the road (lib/night/road: `hoursFor`); none when it is
  // further than the road ever goes, or the road holds nothing of it.
  const at = momentOf(key);
  const hours = at === null ? null : hoursFor(at - minutes(Date.now()));
  if (key.startsWith("lap:")) {
    const id = key.slice(4);
    const lap = lapList.value.find((each) => each.id === id);
    if (lap && (look.fly === key || lap.running || lap.nextAt === null || hours === null)) return openLap(lap);
  }
  if (hours !== null) flyTo(key, hours);
}

/* ---------- the agents, the servers, the cards ---------- */

/** The Pitwall tab a session runs in, while it is open: its row's, else the chat whose session it
 * is. */
export function sessionTab(session: string): TerminalView | null {
  const projects = snapshot.value?.projects ?? [];
  const row = (sessions.value?.sessions ?? []).find((each) => each.id === session);
  const found = row ? sessionTerminal(row, projects) : null;
  if (found) return found;
  for (const project of projects) {
    const chat = project.terminals.find((each) => each.kind === "chat" && each.chat?.session === session);
    if (chat) return chat;
  }
  return null;
}

/** It waits on an answer: a permission or a question (a finished turn waits on none). */
export function asks(state: LaneAgent["state"] | null | undefined): boolean {
  return state === "permission" || state === "asking";
}

/** The card in review a session's finished turn is for: that card's call is the session's. */
function reviewOf(session: string): Card | null {
  return (board.value ?? []).find((card) => card.session === session && card.column === "review") ?? null;
}

/** Whether a session whose turn finished opens in the call (Settings › Terminal: "Biten oturuma
 * tıklayınca", `finished`), what it last said there: wherever it runs, a card of it in review
 * opening that card's call instead. */
export function finishedHere(agent: LaneAgent | null): boolean {
  return !!agent?.session && agent.state === "finished" && terminalSettings.value.finished === "call";
}

/** Whether a click on a session opens the call over the page (else it is brought up where it
 * runs): it waits on a permission or a question in one of Pitwall's tabs, or its turn finished
 * and Settings says so. */
export function answersHere(agent: LaneAgent | null): boolean {
  if (!agent?.session) return false;
  return (asks(agent.state) && sessionTab(agent.session) !== null) || finishedHere(agent);
}

/** The call a session of a lane opens, when a click on it opens one. */
export function callFor(lane: Lane, agent: LaneAgent | null): Call | null {
  const session = agent?.session;
  if (!agent || !session || !answersHere(agent)) return null;
  if (!finishedHere(agent)) return { kind: "session", path: lane.path, session };
  const card = reviewOf(session);
  return card ? { kind: "review", card: card.id } : { kind: "finished", path: lane.path, session, at: agent.since ?? null };
}

/** A session (the one asked for, else one that waits on you): in the call over the page while it
 * waits on an answer in one of Pitwall's tabs, to answer it there, or once its turn finished (as
 * Settings says), to read what it said and reply; else brought up where it runs, its tab in the
 * terminal panel. With no session to name, the project in the list. */
export function bring(lane: Lane, agent: LaneAgent | null = null): void {
  // A light only a tab's program tells of: that tab.
  if (agent && !agent.session && agent.tab !== undefined) return revealTab(lane.path, agent.tab);
  const asked = agent?.session ? agent : (lane.agents.find((each) => asks(each.state) && each.session) ?? lane.agents.find((each) => isWait(each.state) && each.session) ?? null);
  const session = asked?.session ?? null;
  if (!session) return openProject(lane.path);
  const opens = callFor(lane, asked);
  if (opens) call.value = opens;
  else reveal(lane.path, session);
}

/** A session brought up where it runs: its tab in the terminal panel, its editor window or
 * terminal (core: `reveal_claude`, Codex's too). The call's "Put in the panel". */
export function reveal(path: string, session: string): void {
  void api.revealClaude(path, session).catch(() => undefined);
}

/** An agent's light clicked on the road: its session brought up where it runs (its tab in the
 * terminal panel), at work or idle; one that waits on a permission or a question as the radio
 * brings it (in the call over the page), and one whose turn finished too, while Settings › Terminal
 * says so (the user's word, 2026-12-04: "bitti tıklanınca terminal yerine ilk önce dialog
 * açılsın"). Its lane is not looked at for it (the user's word, 2026-11-28: "ajana tıklayınca
 * sadece sekmesini açsın, şeriti seçmesin"). A light with no session to name (no hook) does
 * nothing; one only a tab's program tells of brings that tab up. */
export function openAgent(lane: Lane, agent: LaneAgent): void {
  // Its canvas waits for decisions ("Karar" on its light): the canvases' window, on that one.
  const canvas = agent.session && agent.state === "finished" ? decidingSessions.value.get(agent.session) : undefined;
  if (canvas) return showCanvas(canvas.id);
  if (asks(agent.state) || finishedHere(agent)) return bring(lane, agent);
  if (agent.session) reveal(lane.path, agent.session);
  else if (agent.tab !== undefined) revealTab(lane.path, agent.tab);
}

/** A crashed server's output, in the terminal panel. */
export function showCrash(path: string): void {
  showOutput(path, null);
}

export function restart(path: string): void {
  void api.act(path, "restart").catch(() => undefined);
}

export function toggleServer(path: string): void {
  const project = snapshot.value?.projects.find((each) => each.path === path);
  if (!project || project.status === "busy") return;
  void api.act(path, project.status === "running" ? "stop" : "start").catch(() => undefined);
}

/** A card in review, in the call over the page: what its agent last said, the files changed. */
export function review(card: Card): void {
  call.value = { kind: "review", card: card.id };
}

/** A card of a lane's panel double-clicked: the Board page's own dialog, over the Overview (no page
 * is gone to), to edit it there. */
export const cardEdit = ref<Card | null>(null);

export function editCard(event: MouseEvent, card: Card): void {
  // A button of the row keeps its own clicks: a double-click on Ver gives the card, nothing more.
  if (event.target instanceof Element && event.target.closest("button")) return;
  cardEdit.value = card;
}

/** A card open on the Board (the page selects it as it comes up): the call's "open on the board". */
export function reviewOnBoard(card: Card): void {
  call.value = null;
  cardRequest.value = { id: card.id, path: card.path };
  go.page("board");
}

/** A command held for the go-ahead: its own button is the yes. */
export function runHeld(path: string, id: string): void {
  void api.runCommand(path, id).catch(() => undefined);
}

export function skipHeld(path: string, id: string): void {
  void api.skipHeld(path, id).catch(() => undefined);
}

/** A call of the radio answered: a wait opens its session in the call (or where it runs, with no
 * tab of Pitwall's), a crash shows its output, a card in review opens in the call, a held
 * command's lane is looked at (its buttons are in the lane's panel). */
export function answer(item: RadioItem): void {
  if (item.kind === "crash") showCrash(item.lane.path);
  else if (item.kind === "review") review(item.card);
  else if (item.kind === "held") selectLane(item.lane.path);
  else bring(item.lane, item.agent);
}

/** The cards being given or told to wait: off the tray until the board says where they went. */
export const sending = ref<ReadonlySet<string>>(new Set());

/** Why a card's last give or wait didn't go, by card: said on its row until the next try. */
export const refused = ref<ReadonlyMap<string, string>>(new Map());

function refuse(id: string, why: string | null): void {
  const next = new Map(refused.value);
  if (why) next.set(id, why);
  else next.delete(id);
  refused.value = next;
}

function send(id: string, call: () => Promise<unknown>): void {
  sending.value = new Set([...sending.value, id]);
  refuse(id, null);
  void call()
    .catch((error) => refuse(id, String(error)))
    .finally(() => {
      const left = new Set(sending.value);
      left.delete(id);
      sending.value = left;
    });
}

function projectOf(card: Card): Lane["project"] | null {
  return lanes.value.find((lane) => lane.path === card.path)?.project ?? snapshot.value?.projects.find((each) => each.path === card.path) ?? null;
}

/** A card up next given now, as the Board's own Give gives it: as its project starts its sessions;
 * its tab at the panel's size. */
export function giveNow(card: Card): void {
  // A newer Pitwall's agent's card takes no pick of its project's: the core then refuses it.
  send(card.id, () => api.boardGive(card.id, "new", panelMeasure.size(), card.foreignAgent ? null : trayChoice(projectOf(card))));
}

/** A card up next told to wait for its agent's refill, started as its project starts its sessions. */
export function giveAtRefill(card: Card): void {
  const start = card.foreignAgent ? null : trayChoice(projectOf(card));
  if (start) send(card.id, () => api.boardSchedule(card.id, start));
}

/** A card that waits for its refill: given now (the core gives it only while it still waits). */
export function giveWaiting(card: Card): void {
  send(card.id, () => api.boardGiveNow(card.id, panelMeasure.size()));
}

export function unschedule(card: Card): void {
  send(card.id, () => api.boardUnschedule(card.id));
}
