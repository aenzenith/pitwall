// What Delta's bar takes with a message (AssistantBar): a picture and a PDF as the chat's composer
// takes them (lib/chat/composer), a text file as its words inside the message (`deltaFile`). All of
// it lives in the page's memory until it is sent, and nothing of it is written to disk.

import { lineCount, newKey, readImage, readPdf, TEXT_MAX, type Attachment } from "./chat/composer";
import { deltaFile } from "./deltaAsk";
import { language, t, type Key } from "./i18n";
import type { Agent } from "./types";
import { partOf } from "./agentParts";

/** Why Delta on an agent that reads no PDF refuses one; none for an agent that reads it. */

/** Files one message carries at most, of every kind (the core's `ATTACHMENTS_MAX` for its pictures
 * and PDFs). */
export const DELTA_FILES_MAX = 20;

/** Types a text file comes with. */
const TEXT_TYPE = /^text\/|^application\/(?:json|ld\+json|xml|x-yaml|yaml|toml|x-toml|javascript|x-javascript|typescript|x-typescript|x-sh|x-shellscript|sql|x-ndjson|graphql|x-httpd-php)$/;
/** Names a text file goes by, whatever type the system gives it (a `.ts` is a video to some). */
const TEXT_NAME =
  /\.(?:txt|text|log|out|md|markdown|mdx|rst|adoc|csv|tsv|json|jsonl|ndjson|ya?ml|toml|ini|cfg|conf|properties|env|xml|html?|svg|css|scss|sass|less|js|mjs|cjs|jsx|ts|mts|cts|tsx|vue|svelte|astro|rs|go|py|rb|php|java|kt|kts|swift|m|mm|c|h|cc|cpp|cxx|hpp|cs|fs|scala|dart|lua|pl|r|sql|sh|bash|zsh|fish|ps1|bat|cmd|diff|patch|lock|gradle|tf|graphql|gql|proto|blade\.php)$/i;
/** Files of text that carry no extension. */
const TEXT_BARE = /^(?:\.?[a-z0-9_-]+rc|\.env(?:\..+)?|\.gitignore|\.gitattributes|\.editorconfig|\.npmrc|dockerfile|makefile|procfile|gemfile|rakefile|vagrantfile|readme|license|licence|changelog|authors|codeowners)$/i;

/** Whether `file` may be text: by its name first, then by its type, or by nothing at all. */
function textLike(file: File): boolean {
  if (TEXT_NAME.test(file.name) || TEXT_BARE.test(file.name) || TEXT_TYPE.test(file.type)) return true;
  return (!file.type || file.type === "application/octet-stream") && !file.name.includes(".");
}

const UTF8 = new TextDecoder("utf-8", { fatal: true });

/** A file's words, its line ends made `\n`; null for what isn't UTF-8 text. */
async function readText(file: File): Promise<string | null> {
  try {
    const text = UTF8.decode(await file.arrayBuffer());
    if (text.includes("\u0000")) return null;
    return text.replace(/^﻿/, "").replace(/\r\n?/g, "\n");
  } catch {
    return null;
  }
}

/** What a message to Delta holds already: its words' length and how many files. */
export type Holds = { agent: Agent; text: number; files: number };

/** A file taken, or the word that says why it wasn't. */
export type Taken = { attachment: Attachment } | { refused: string };

const refused = (refusal: string): Taken => ({ refused: refusal });

/** The message holds as many files as it can. */
export const tooMany = (name: string): { refused: string } => ({ refused: t("assistant.attach.tooMany", { name, count: DELTA_FILES_MAX }) });

/** The length a text attachment adds to the message (`messageText` puts two line breaks before it). */
export function textLength(attachments: Attachment[]): number {
  return attachments.reduce((sum, each) => sum + (each.kind === "pasted" ? each.text.length + 2 : 0), 0);
}

/** A file dropped or pasted on the bar as the message takes it, checked against what it holds
 * (`holds`, read as the file is done, since several are read at once). */
export async function takeFile(file: File, holds: () => Holds): Promise<Taken> {
  const name = file.name || "file";
  const isPdf = file.type === "application/pdf" || /\.pdf$/i.test(file.name);
  const pdfRefused = partOf(holds().agent).pdfRefused;
  if (isPdf && pdfRefused) return refused(t(pdfRefused, { name }));
  if (holds().files >= DELTA_FILES_MAX) return tooMany(name);
  if (file.type.startsWith("image/") || isPdf) {
    let attachment: Attachment;
    try {
      if (isPdf) attachment = { kind: "pdf", key: newKey(), data: await readPdf(file), name };
      else {
        const image = await readImage(file);
        attachment = { kind: "image", key: newKey(), mediaType: image.mediaType, data: image.data, name, scaled: image.scaled };
      }
    } catch {
      return refused(t(isPdf ? "assistant.attach.tooLarge" : "assistant.attach.unreadable", { name }));
    }
    return { attachment };
  }
  return takeText(file, () => holds().text, "assistant.attach.unsupported");
}

/** A text file as its words inside the message (`deltaFile`), its length checked against what the
 * message holds (`held`); `unsupported` says that a file isn't one. Delta's bar and the chats whose
 * agent takes text files (Composer) read it the same way. */
export async function takeText(file: File, held: () => number, unsupported: Key): Promise<Taken> {
  const name = file.name || "file";
  if (!textLike(file)) return refused(t(unsupported, { name }));
  const max = TEXT_MAX.toLocaleString(language.value);
  // A file of more bytes than four times the limit holds more characters than it, whatever they are.
  if (file.size > TEXT_MAX * 4) return refused(t("assistant.attach.tooLong", { name, max }));
  const text = await readText(file);
  if (text === null) return refused(t(unsupported, { name }));
  if (text.length > TEXT_MAX) return refused(t("assistant.attach.tooLong", { name, max }));
  const block = deltaFile(name, text);
  if (held() + block.length + 2 > TEXT_MAX) return refused(t("assistant.attach.full", { name, max }));
  return { attachment: { kind: "pasted", key: newKey(), text: block, lines: lineCount(text.replace(/\n+$/, "")), name } };
}
