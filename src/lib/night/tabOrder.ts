// The order a lane's sub-lanes stand in across the road (K1 · Alt şeritler): its project's terminal
// tabs as the panel shows them, left to right. A session that runs in one of Pitwall's tabs takes
// that tab's place; the others (VS Code, a terminal app of the user's) come after them, in the order
// they came (lib/night/layout keeps that). The laps' tabs are in no project's list, so never here.
// Pure: lib/night/road hands it the stores' values.

import { tabsInOrder } from "../panel";
import { leaves, type PaneLayout } from "../panes";
import type { SessionRow, TerminalView } from "../types";

/** A project's tabs as the panel shows them, left to right: the row's order (dragged, pinned
 * first; lib/panel `tabsInOrder`); with panes, the panes' terminals first, in the panes' order (a
 * split's from left to right and top to bottom), then the row's, which wait in none of them. */
export function tabsShown(terminals: TerminalView[], order: readonly number[] | undefined, panes: PaneLayout | null | undefined): TerminalView[] {
  const row = tabsInOrder(terminals, order);
  if (!panes) return row;
  const byId = new Map(row.map((tab) => [tab.id, tab]));
  const held: TerminalView[] = [];
  for (const pane of leaves(panes.tree)) {
    const tab = pane.terminal === null ? undefined : byId.get(pane.terminal);
    if (tab) held.push(tab);
  }
  const inPanes = new Set(held.map((tab) => tab.id));
  return [...held, ...row.filter((tab) => !inPanes.has(tab.id))];
}

/** The keys of a lane's sessions that run in `tabs` (its project's, as shown), in those tabs'
 * order: a session's tab is its row's Pitwall terminal, else the chat whose session it is, as the
 * Overview finds it (window/overview/acts `sessionTab`). A session in no tab of them is left out. */
export function tabOrder(agents: ReadonlyArray<{ key: string; session: string | null }>, tabs: readonly TerminalView[], rows: readonly SessionRow[]): string[] {
  const place = new Map(tabs.map((tab, i) => [tab.id, i]));
  const chats = new Map<string, number>();
  tabs.forEach((tab, i) => {
    const session = tab.kind === "chat" ? tab.chat?.session : null;
    if (session && !chats.has(session)) chats.set(session, i);
  });
  const origins = new Map(rows.map((row) => [row.id, row.origin]));
  const placed: Array<{ key: string; at: number }> = [];
  for (const agent of agents) {
    if (!agent.session) continue;
    const origin = origins.get(agent.session);
    const at = (origin?.kind === "pitwall" ? place.get(origin.terminal) : undefined) ?? chats.get(agent.session);
    if (at !== undefined) placed.push({ key: agent.key, at });
  }
  return placed.sort((a, b) => a.at - b.at).map((each) => each.key);
}
