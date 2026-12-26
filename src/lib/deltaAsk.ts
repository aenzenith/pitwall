import { emitTo } from "@tauri-apps/api/event";

import { messageText, outgoing, type Attachment } from "./chat/composer";
import type { ChatOutgoing } from "./chat/wire";
import { api, snapshot } from "./store";
import type { Agent } from "./types";

/**
 * Asking Delta from anywhere (core/assistant.rs): the bar's own way of sending (window/assistant/
 * AssistantBar), which the quick switcher's `?` takes too, and the word the main window's bar is
 * given so that it opens on the answer. Kept apart from lib/assistant, which holds the bar's state
 * and draws on the road: the switcher, the popover and the mini tower load nothing of that.
 */

/** Delta is on, as the snapshot says: its `?` and its rows in a project's menu show only then. */
export function deltaIsOn(): boolean {
  return !!snapshot.value?.settings.assistant?.on;
}

/** A message to Delta as the bar writes one, as the chat's composer writes its own
 * (lib/chat/composer): its words, then each text file's (`deltaFile`); its pictures and PDFs as the
 * message's own blocks. Nothing of it is written to disk. */
export function deltaMessage(text: string, attachments: Attachment[] = []): ChatOutgoing {
  return outgoing(messageText(text, attachments, null), attachments, "next");
}

/** Sends `text` and what is attached to it to Delta's chat, which the core opens first when need
 * be; the chat's id. Rejects with why it can't (Delta off, no projects folder, its agent off, a
 * message the core refuses). */
export function sendToDelta(text: string, attachments: Attachment[] = []): Promise<number> {
  return api.assistantSend(deltaMessage(text, attachments));
}

/** A text file as it goes inside a message to Delta: its words between a tag that names it, so
 * that Delta knows the file and the bar shows it as one (`deltaFiles`). */
export function deltaFile(name: string, text: string): string {
  const safe = name.replace(/["<>\r\n]/g, "").trim().slice(0, 200) || "file";
  return `<file name="${safe}">\n${text.replace(/\n+$/, "")}\n</file>`;
}

const FILE_BLOCK = /(?:^|\n\n)<file name="([^"<>\n]*)">\n([\s\S]*?)\n<\/file>(?=\n\n|$)/g;

/** A message's words without the text files it carries (`deltaFile`), and those files by their
 * name, their lines and the block each stands in. */
export function deltaFiles(text: string): { text: string; files: { name: string; lines: number; block: string }[] } {
  const files: { name: string; lines: number; block: string }[] = [];
  const rest = text.replace(FILE_BLOCK, (block: string, name: string, body: string) => {
    files.push({ name, lines: body.split("\n").length, block: block.trimStart() });
    return "";
  });
  return { text: files.length ? rest.trim() : text, files };
}

/** What a message sent again says in the user's own words (`ChatOutgoing.words`), for a Codex chat:
 * only there may a skill be named, never in what was pasted. `was` is the message as it was sent,
 * with the words typed for it; one whose words aren't known (a log's, one Codex held) names the
 * skill it begins with, if any. Edited, it keeps those of its skills still in it. */
export function typedWords(agent: Agent, text: string, was: { text: string; words?: string } | null = null): Pick<ChatOutgoing, "words"> {
  if (agent !== "codex") return {};
  if (was?.words === undefined) return { words: /^\s*\/\S+(?=\s|$)/.exec(text)?.[0] ?? "" };
  if (text === was.text) return { words: was.words };
  if (was.words === was.text) return { words: text };
  return { words: was.words.split(/\s+/).filter((word) => word.startsWith("/") && text.includes(word)).join(" ") };
}

/** The main window's bar hears a question asked elsewhere (`DeltaAsked`): its talk opens on the
 * answer, over the page shown; with `show`, Pitwall comes forward on the Overview. */
export const DELTA_ASKED = "delta-asked";
export type DeltaAsked = { show: boolean };

/** Tells the main window's bar of a question just sent from another window; with `show`, Pitwall's
 * window comes up with it. */
export function tellDeltaAsked(show: boolean): void {
  void emitTo("main", DELTA_ASKED, { show } satisfies DeltaAsked);
  if (show) void api.openWindow();
}
