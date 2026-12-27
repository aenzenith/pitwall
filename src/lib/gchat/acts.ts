// What can be done with a message, wherever it is drawn (a talk, a thread, a list of those found):
// its menu's rows, and the ways that need more than one call of the core's.
import type { ContextEntry } from "../../components/ContextMenu.vue";
import { agentsFor } from "../agents";
import { agentKey } from "../format";
import { t } from "../i18n";
import { panelMeasure } from "../panel";
import { projectAgent } from "../start";
import { api, snapshot } from "../store";
import type { Agent, Card, GChatMsg, Project } from "../types";
import { lineOf, me, namingOf, nameOf, openInGoogle, rowOf, say, sheet, tried, wordsOf } from "./store";
import { usedEmoji } from "./emoji";
import { worded } from "./text";

/** What the pane a message stands in does with it. */
export type PaneActs = {
  thread?: (msg: GChatMsg) => void;
  quote?: (msg: GChatMsg) => void;
  edit?: (msg: GChatMsg) => void;
  draft?: (msg: GChatMsg) => void;
};

export function react(msg: GChatMsg, emoji: string): void {
  if (!emoji.startsWith("customEmojis/")) usedEmoji(emoji);
  void tried(() => api.gchatReact(msg.name, emoji));
}

/** The project a chat's card goes to first: the one it is bound to. */
export function projectOf(space: string): Project | null {
  const path = rowOf(space)?.projects[0];
  return snapshot.value?.projects.find((project) => project.path === path) ?? null;
}

/** A message as a card: its first line the title, its words the note, its page in Google Chat under
 * them. The user sees the card before it is saved. */
export async function cardWords(msg: GChatMsg, space: string): Promise<{ title: string; note: string }> {
  const plain = lineOf(msg);
  const title = [...(wordsOf(msg).split("\n").find((line) => line.trim()) ?? plain)].slice(0, 140).join("");
  const page = await api.gchatPage(msg.name).catch(() => "");
  const where = rowOf(space)?.title ?? "";
  const from = `${nameOf(msg.user)}${where && where !== nameOf(msg.user) ? ` · ${where}` : ""}`;
  return { title, note: [worded(msg.text, namingOf(msg)).trim(), msg.files.map((file) => `- ${file.name}`).join("\n"), page ? `${from}: ${page}` : from].filter(Boolean).join("\n\n") };
}

export async function gaveCard(card: Card, agent: Agent): Promise<void> {
  try {
    await api.boardGive(card.id, "new", panelMeasure.size());
    say(t(agentKey("gchat.card.given", agent)));
  } catch {
    say(t(agentKey("mail.card.giveFailed", agent)));
  }
}

export function menuOf(msg: GChatMsg, space: string, acts: PaneActs): ContextEntry[] {
  const rows: ContextEntry[] = [];
  const item = (key: string, label: string, icon: NonNullable<Extract<ContextEntry, { kind: "item" }>["icon"]>, run: () => void, more: Partial<Extract<ContextEntry, { kind: "item" }>> = {}): void => void rows.push({ kind: "item", key, label, icon, run, ...more });
  const project = projectOf(space);
  const agent = projectAgent(project);
  if (!msg.private) {
    if (acts.thread) item("thread", t("gchat.msg.thread"), "reply", () => acts.thread?.(msg));
    if (acts.quote) item("quote", t("gchat.msg.quote"), "quote", () => acts.quote?.(msg));
    item("forward", t("gchat.msg.forward"), "forward", () => (sheet.value = { kind: "forward", msg }));
    item("pin", t("gchat.msg.pin"), "pin", () => void tried(() => api.gchatPin(msg.name, true)).then((went) => went && say(t("gchat.msg.pinned"))));
  }
  item("copy", t("gchat.msg.copy"), "copy", () => void api.copyText(wordsOf(msg)));
  item("link", t("gchat.msg.copyLink"), "link", () => void tried(async () => api.copyText(await api.gchatPage(msg.name))).then((went) => went && say(t("gchat.msg.linkCopied"))));
  item("page", t("gchat.msg.open"), "external", () => void openInGoogle(msg.name));
  if (!msg.mine) item("unread", t("gchat.msg.unread"), "eye", () => void tried(() => api.gchatRead(space, msg.name)));
  rows.push({ kind: "sep", key: "s1" });
  item("card", t("gchat.msg.card.make"), "board", () => (sheet.value = { kind: "card", msg, space, give: null }), { note: project?.name });
  if (agentsFor("cards").includes(agent)) rows.push({ kind: "item", key: "give", label: t(agentKey("gchat.msg.give", agent)), agent, run: () => (sheet.value = { kind: "card", msg, space, give: agent }) });
  if (acts.draft && !msg.mine) rows.push({ kind: "item", key: "draft", label: t("gchat.msg.draft"), icon: "sparkles", run: () => acts.draft?.(msg) });
  if (msg.mine && msg.user === me.value) {
    rows.push({ kind: "sep", key: "s2" });
    if (acts.edit) item("edit", t("gchat.msg.edit"), "pencil", () => acts.edit?.(msg));
    item("delete", t("gchat.msg.delete"), "trash", () => askDelete(msg), { danger: true });
  }
  return rows;
}

export function askDelete(msg: GChatMsg): void {
  sheet.value = { kind: "confirm", title: t("gchat.msg.deleteTitle"), text: t("gchat.msg.deleteText"), yes: t("gchat.msg.deleteYes"), danger: true, run: () => api.gchatDelete(msg.name) };
}
