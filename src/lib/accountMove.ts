import { accountById, accountName, accounts, loginEnds, severalAccounts } from "./accounts";
import { peekChat } from "./chat/store";
import { leadOf, percentText } from "./fuel";
import { language, t } from "./i18n";
import { now, sessions } from "./store";
import { agentInfo } from "./agents";
import { isAgent } from "./types";
import type { TerminalView } from "./types";

/**
 * A Claude chat's or Claude Code terminal's session moved to another of Claude's accounts, from
 * its tab's menu and its pane head's (core/account_move.rs): what those menus offer. The core
 * decides again as it moves it, and says why when it doesn't.
 */

/** An account of the list: the one in force checked (picking it does nothing), the others with
 * their 5-hour share, one that can't take the session greyed with why. */
export type MoveTarget = { id: string; label: string; checked: boolean; enabled: boolean; why: string | null; share: string | null };

/** What a tab's "Account ›" row shows: the head over its list, the account it runs with (its
 * name), whether Claude is busy there (the row greyed), and the list. */
export type MoveChoice = { head: string; current: string | null; busy: boolean; targets: MoveTarget[] };

/** Claude is at work in tab `term` or waits on the user there (a question, a permission, a chat's
 * card, a chat starting): its session can't move now. A finished turn not looked at yet holds
 * nothing. */
export function moveBusy(term: TerminalView): boolean {
  if (term.kind === "chat") {
    const chat = peekChat(term.id);
    const state = chat?.state ?? term.chat?.state;
    return state === "running" || state === "requires_action" || state === "starting" || (chat?.pending.length ?? 0) > 0;
  }
  return (sessions.value?.sessions ?? []).some(
    (row) => row.origin.kind === "pitwall" && row.origin.terminal === term.id && (row.phase === "working" || (row.phase === "waiting" && row.turn?.kind !== "finished")),
  );
}

/** Tab `term`'s choice of accounts: a Claude chat's or a Claude Code terminal's while there is
 * more than one of Claude's accounts, else none. Reactive: read where the menu is built. */
export function moveChoice(term: TerminalView): MoveChoice | null {
  // A chat, or a terminal of an agent whose sessions go on with another of its accounts.
  const moves = term.kind === "chat" || (isAgent(term.kind) && !!agentInfo(term.kind)?.moves);
  if (!moves || term.elevated || !severalAccounts.value) return null;
  const current = term.account ?? "main";
  const from = accountById(current);
  const at = now.value;
  const targets = accounts.value.map((account): MoveTarget => {
    const end = loginEnds.value[account.id];
    const why = account.missing
      ? t("accounts.missing")
      : account.apart
        ? t("terminal.move.apart")
        : end && (end.loggedIn === false || (end.endsAt !== null && end.endsAt <= at))
          ? t("terminal.move.signedOut")
          : null;
    const checked = account.id === current;
    const lead = leadOf(account.limits, at);
    return {
      id: account.id,
      label: accountName(account),
      checked,
      enabled: checked || (!why && !from?.apart),
      why: checked ? null : why,
      share: !why && lead ? percentText(lead.used, language.value) : null,
    };
  });
  return {
    head: t(term.kind === "chat" ? "terminal.move.chat" : "terminal.move.session"),
    current: from ? accountName(from) : null,
    busy: moveBusy(term),
    targets,
  };
}
