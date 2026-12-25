import { getCurrentWindow } from "@tauri-apps/api/window";
import { shallowRef } from "vue";

import { t } from "./i18n";
import { api } from "./store";
import type { SendSkip } from "./terminalSend";
import type { ProjectCapture } from "./types";

/**
 * "Önce / Sonra" (`core/captures.rs`): the pages a card's agent names before it changes them, and
 * the ones a project lists for every card, taken before the work and once it is done. The core takes, keeps and compares them; here is what the window shows
 * of it, and the marked picture made from one of them.
 */

/** Why a page has no picture (`Why` in `capture/mod.rs`). */
export type CaptureWhy =
  | { why: "stopped" | "noAddress" | "own" | "closed" | "signIn" | "slow" | "failed" }
  | { why: "notLocal" | "certificate"; host: string }
  | { why: "otherServer"; project: string }
  | { why: "status"; code: number }
  | { why: "elsewhere"; to: string };

/** One page at one width: its picture's size in pixels, or why there is none. */
export type CaptureSide = { size?: [number, number]; missed?: CaptureWhy };
/** A region of a picture, in its pixels. */
export type CaptureRegion = { x: number; y: number; w: number; h: number };
/** `named`: the card's agent picked it, its earlier picture taken at `beforeAt`; `late`: the agent had
 * changed something by then. */
export type CapturePair = { page: string; width: number; named?: boolean; beforeAt?: number; late?: boolean; before: CaptureSide; after: CaptureSide | null; changed: CaptureRegion[] | null };

/** A card's pictures. `taking`: which are being taken now; `waiting`: the later ones wait for the
 * turn's end; `others`: another card of the project was worked on meanwhile. */
export type CaptureView = { card: string; path: string; beforeAt: number; afterAt: number | null; others: boolean; pairs: CapturePair[]; taking: "before" | "after" | null; waiting: boolean };

export type CaptureTry = { page: string; status: number | null; missed: CaptureWhy | null };
export type CaptureMeans = { supported: boolean; signsIn: boolean; signedIn: boolean };
export type CaptureSent = { skipped: SendSkip | null; typed: boolean };

/** The most pages a project lists (`CAPTURE_PAGES`). */
export const PAGES_MAX = 6;

/** Every card's pictures, once asked for (`connectCaptures`). */
export const captures = shallowRef<CaptureView[]>([]);

let link: Promise<unknown> | null = null;

/** Hears `captures` (sent to the main window only, with every card's after each change) and asks
 * for the current ones; once for the window's life. */
export function connectCaptures(): void {
  link ??= (async () => {
    let heard = false;
    await getCurrentWindow().listen<CaptureView[]>("captures", (event) => {
      heard = true;
      captures.value = event.payload;
    });
    const now = await api.captures();
    if (!heard) captures.value = now;
  })().catch(() => {
    link = null;
  });
}

/** What a project's captures take, before the user set any: the pages its cards' agents name, at both widths. */
export function captureOf(kept: ProjectCapture | undefined): ProjectCapture {
  return kept ? { on: kept.on, pages: [...kept.pages], widths: [...kept.widths], wait: kept.wait } : { on: false, pages: [], widths: [1280, 390], wait: 1 };
}

/** The page typed as the core keeps it, a whole address pasted from its path on (an app may keep its
 * pages after `#`); null: none. */
export function pageOf(typed: string): string | null {
  let text = typed.trim();
  if (!text) return null;
  if (/^https?:\/\//i.test(text)) {
    try {
      const url = new URL(text);
      text = url.pathname + url.search + url.hash;
    } catch {
      return null;
    }
  }
  if (!text.startsWith("/")) text = `/${text}`;
  return text.startsWith("//") || text.includes("\\") || /\s/.test(text) || text.length > 300 ? null : text;
}

export function whyText(missed: CaptureWhy): string {
  switch (missed.why) {
    case "notLocal":
      return t("beforeAfter.why.notLocal", { host: missed.host });
    case "certificate":
      return t("beforeAfter.why.certificate", { host: missed.host });
    case "otherServer":
      return t("beforeAfter.why.otherServer", { project: missed.project });
    case "status":
      return t("beforeAfter.why.status", { code: missed.code });
    case "elsewhere":
      return t("beforeAfter.why.elsewhere", { to: missed.to });
    default:
      return t(`beforeAfter.why.${missed.why}`);
  }
}

/** The page wasn't there before the work and is now. */
export function isNew(pair: CapturePair): boolean {
  return pair.before.missed?.why === "status" && pair.before.missed.code === 404 && !!pair.after?.size;
}

/** Both pictures are there to be compared. */
export function compares(pair: CapturePair): boolean {
  return !!pair.before.size && !!pair.after?.size;
}

/** A mark the user drew on a picture: an ellipse in its pixels, and what is written of it. */
export type Mark = CaptureRegion & { note: string };

/** What is written on the marks as the session is told it: by their numbers once there are more. */
export function notesText(marks: Mark[]): string {
  const said = marks.map((mark) => mark.note.trim());
  if (marks.length === 1) return said[0];
  return said.flatMap((note, at) => (note ? [`${at + 1}. ${note}`] : [])).join("\n");
}

const MARK = "#f08a3c";

/** The part of the picture that is sent: every mark with some of the page round it. A whole page
 * is so tall that the agent would see it shrunk past reading. */
export function cropOf(marks: Mark[], size: [number, number], width: number): { top: number; height: number } {
  const scale = size[0] / width;
  const round = 160 * scale;
  let top = Math.max(0, Math.min(...marks.map((mark) => mark.y)) - round);
  let bottom = Math.min(size[1], Math.max(...marks.map((mark) => mark.y + mark.h)) + round);
  // At least a screen's worth.
  const short = Math.min(size[1], 800 * scale) - (bottom - top);
  if (short > 0) {
    top = Math.max(0, top - short / 2);
    bottom = Math.min(size[1], top + Math.min(size[1], 800 * scale));
    top = Math.max(0, bottom - Math.min(size[1], 800 * scale));
  }
  return { top: Math.floor(top), height: Math.ceil(bottom - top) };
}

/** `picture` with the marks and their numbers drawn on it, as a `data:` address. */
export async function drawMarks(picture: string, marks: Mark[], width: number): Promise<string> {
  const image = new Image();
  image.src = picture;
  await image.decode();
  const size: [number, number] = [image.naturalWidth, image.naturalHeight];
  const scale = size[0] / width;
  const { top, height } = cropOf(marks, size, width);
  const canvas = document.createElement("canvas");
  canvas.width = size[0];
  canvas.height = height;
  const pen = canvas.getContext("2d")!;
  pen.drawImage(image, 0, -top);
  pen.lineWidth = 4 * scale;
  pen.strokeStyle = MARK;
  marks.forEach((mark, at) => {
    pen.beginPath();
    pen.ellipse(mark.x + mark.w / 2, mark.y - top + mark.h / 2, mark.w / 2, mark.h / 2, 0, 0, Math.PI * 2);
    pen.stroke();
    const radius = 14 * scale;
    const x = Math.min(size[0] - radius, Math.max(radius, mark.x + mark.w));
    const y = Math.min(height - radius, Math.max(radius, mark.y - top));
    pen.beginPath();
    pen.arc(x, y, radius, 0, Math.PI * 2);
    pen.fillStyle = MARK;
    pen.fill();
    pen.fillStyle = "#101216";
    pen.font = `600 ${16 * scale}px system-ui, sans-serif`;
    pen.textAlign = "center";
    pen.textBaseline = "middle";
    pen.fillText(String(at + 1), x, y);
  });
  const png = canvas.toDataURL("image/png");
  // The core takes 10 MB an image; a chat's agent less.
  return png.length < 5_000_000 ? png : canvas.toDataURL("image/jpeg", 0.88);
}
