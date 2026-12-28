// Posta, the mail page (window/mail/*) and Settings › Integrations › Posta (window/settings/MailPart):
// what the snapshot says of it (`Snapshot.mail`, the switches under `settings.integrations.mail`),
// what the core said last of the accounts (`mail_view`), the composer and the outbox, and the
// events the core sends the main window (`mail-changed`, `mail-outbox`, `reveal-mail`). A mail's
// text lives in the page's memory alone while it shows: never written down, logged or sent on.

import { getCurrentWindow } from "@tauri-apps/api/window";
import { listen } from "@tauri-apps/api/event";
import { computed, ref, watch } from "vue";

import { pageAsked } from "./checkpoint";
import { clock, dayName } from "./day";
import { beside, type QuitStage } from "./fileEdit";
import { language, t, type Key } from "./i18n";
import { mailText } from "./mailHtml";
import { api, snapshot } from "./store";
import type { Agent, MailAccountView, MailAddr, MailAttachment, MailBody, MailDraft, MailOutbox, MailProblem, MailProvider, MailSettings, MailView } from "./types";

/** The core's own, as it has them when none are stored. */
const DEFAULTS: MailSettings = { on: false, accounts: [], overview: true, bar: true, remoteImages: false, notify: "mine" };

export const mailSettings = computed<MailSettings>(() => ({ ...DEFAULTS, ...snapshot.value?.settings.integrations?.mail }));

/** Posta is on: its sidebar row, its page, the Overview's chip and the counts are there. */
export const mailOn = computed(() => mailSettings.value.on);

/** The counts while it is on (null while off, or from a core without Posta). */
export const mailSummary = computed(() => (mailOn.value ? (snapshot.value?.mail ?? null) : null));

/** New mail for you, unread: the sidebar's badge, the chip's N, the popover's count. */
export const mailFresh = computed(() => mailSummary.value?.fresh ?? 0);

/** Settings › Integrations › Posta as the core last said it (`mail_view`): asked as the page or the
 * part shows, and after each change it answers with. */
export const mailView = ref<MailView | null>(null);

export async function loadMailView(): Promise<void> {
  try {
    mailView.value = await api.mailView();
  } catch {
    // Kept as it was: the rows say what they last knew.
  }
}

export function accountView(id: string): MailAccountView | null {
  return mailView.value?.accounts.find((account) => account.id === id) ?? null;
}

/** The account's name as the summary has it, else as the view does. */
export function accountName(id: string): string {
  return mailSummary.value?.accounts.find((account) => account.id === id)?.name ?? accountView(id)?.name ?? "";
}

/* ---------- what the page is asked for from outside it ---------- */

/** The mail the page selects as it opens (a notification's click). */
export const mailPick = ref<string | null>(null);

/** Settings opens on Posta's part (the page's "Yeniden bağlan", "Hesap ekle" of the empty page). */
export const mailSettingsAsked = ref(false);

/** Bumped by `mail-changed`: the page asks for its list again. */
export const mailChanged = ref(0);

/* ---------- the composer and the outbox ---------- */

export type Line = "to" | "cc" | "bcc";
export const LINES: Line[] = ["to", "cc", "bcc"];

/** The floating composer: its draft, and what was typed into an address line that isn't a chip yet;
 * the original's words under a fold and its attachments that go along (a reply's, a forward's); why
 * it came back (a send that failed); the agent that wrote its text and in which project. `kept`: its
 * words as the server's Drafts last held them, or as they came when nothing of them was written here
 * (null while they are nowhere but in the composer). `key` changes with every new one. */
export type Composer = {
  key: number;
  draft: MailDraft;
  typed: Record<Line, string>;
  quote?: { from: string; date: number; text: string } | null;
  carried?: MailAttachment[];
  problem?: MailProblem | null;
  agent?: { agent: Agent; project: string } | null;
  kept: string | null;
};

/** What a composer is made from: its draft and what goes with it. */
type Opening = Omit<Composer, "key" | "typed" | "kept"> & { typed?: Record<Line, string> };

export const composer = ref<Composer | null>(null);
let keys = 0;

/** A composer asked for while the open one holds words that are nowhere else: the open one asks
 * first (Save draft, Delete, Cancel: MailCompose), and Cancel keeps it and lets this one go. */
export const replacing = ref<Composer | null>(null);

/** The outbox as the core last sent it. */
export const outbox = ref<MailOutbox[]>([]);

/** What was sent from a composer, by its nonce, until it went: one that fails comes back whole. */
const sentFrom = new Map<string, Composer>();

/** Composers set aside while another one was being written (a send that failed, one taken back, one
 * whose opening was cancelled): the page's foot offers each back. */
export const failedBack = ref<Composer[]>([]);

/** The mails that couldn't be sent and wait on the user (back in a composer, or still in the
 * outbox): the sidebar's mark, since a send may fail with another page up. */
export const mailFailed = computed(
  () => new Set([...composers().flatMap((box) => (box?.problem ? [box.draft.nonce] : [])), ...outbox.value.flatMap((box) => (box.state === "failed" ? [box.nonce] : []))]).size,
);

/** When a sent mail's "Gönderildi" goes from the page's foot, by nonce. */
export const sentShown = ref(new Map<string, number>());

/** A composer's words as one string: whether they changed since they were kept. */
function wordsOf(box: Pick<Composer, "draft" | "typed">): string {
  const draft = box.draft;
  return JSON.stringify([draft.account, draft.to, draft.cc, draft.bcc, draft.subject, draft.markdown, draft.attachments.map((file) => file.token), box.typed]);
}

/** It holds something written: an address, a subject, a text, a file. */
export function hasWords(box: Pick<Composer, "draft" | "typed">): boolean {
  const draft = box.draft;
  return !!(
    draft.markdown.trim() ||
    draft.subject.trim() ||
    draft.to.length ||
    draft.cc.length ||
    draft.bcc.length ||
    draft.attachments.length ||
    LINES.some((line) => box.typed[line].trim())
  );
}

/** It holds words that are nowhere else: closing it, putting another in its place or quitting would
 * lose them. */
export function unkept(box: Composer | null | undefined): boolean {
  return !!box && hasWords(box) && wordsOf(box) !== box.kept;
}

/** The words a draft's save sends, as `kept` records them: the draft as it stands, an address
 * line's typed text left out (the server's draft holds no text that isn't an address yet). Taken
 * before the save is sent: what is typed while it goes is not in it. */
function savedWords(box: Composer): string {
  return wordsOf({ draft: box.draft, typed: { to: "", cc: "", bcc: "" } });
}

/** The composer saved as a draft on its server, again while it changed during a save (three rounds
 * at most): true when all its words are kept. False when an address line holds text that isn't an
 * address (the rest is saved; that text stays typed and the composer unkept, never dropped) or the
 * words kept changing. A save that fails throws, nothing marked kept. */
export async function keepDraft(box: Composer): Promise<boolean> {
  for (let round = 0; round < 3 && unkept(box); round += 1) {
    // Every line taken (no short cut): a bad one doesn't keep the next one's addresses out.
    const whole = LINES.map((line) => takeLine(box, line)).every(Boolean);
    const words = savedWords(box);
    const sent = composed(box, false);
    box.draft.draftId = await api.mailDraftSave(sent);
    box.kept = words;
    if (!whole) return false;
  }
  return !unkept(box);
}

/** An address line of it holds text that isn't an address. */
export function badTyped(box: Composer): boolean {
  return LINES.some((line) => box.typed[line].trim() !== "");
}

/** A composer made: `kept` when its words are already somewhere (a draft of the server's) or none of
 * them were written yet (a reply's addresses and subject). */
function fresh(next: Opening, kept: boolean): Composer {
  const box: Composer = { ...next, typed: next.typed ?? { to: "", cc: "", bcc: "" }, key: ++keys, kept: null };
  if (kept) box.kept = wordsOf(box);
  return box;
}

/** A composer in place of the open one: at once, unless the open one holds words that are nowhere
 * else, which asks first (MailCompose). */
function show(box: Composer): void {
  if (!unkept(composer.value)) {
    composer.value = box;
    return;
  }
  // Asked for again before the open one answered: the one asked for before is set aside.
  if (unkept(replacing.value)) setAside(replacing.value as Composer);
  replacing.value = box;
}

/** The open composer's answer about the one waiting to take its place: it comes in, or it is let go
 * (set aside at the page's foot when its words are nowhere else). */
export function replaced(go: boolean): void {
  const next = replacing.value;
  replacing.value = null;
  if (!next) return;
  if (go) composer.value = next;
  else if (unkept(next)) setAside(next);
}

/** The composer `key` goes (closed, sent): one waiting to take its place comes in. */
export function closeComposer(key: number): void {
  if (composer.value?.key !== key) return;
  composer.value = replacing.value;
  replacing.value = null;
}

/** A composer kept at the page's foot, offered back. */
function setAside(box: Composer): void {
  failedBack.value = [...failedBack.value, { ...box, key: ++keys }];
}

/** A new mail from `account` (else the first account that is on). */
export function newMail(account?: string): void {
  const first = mailView.value?.accounts.find((each) => each.on) ?? mailView.value?.accounts[0];
  show(fresh({ draft: emptyDraft(account ?? first?.id ?? "") }, true));
}

export function emptyDraft(account: string): MailDraft {
  return { nonce: crypto.randomUUID(), account, to: [], cc: [], bcc: [], subject: "", markdown: "", attachments: [] };
}

/** `Re: …`, once. */
export function replySubject(subject: string): string {
  return /^\s*(re|aw|sv|ynt|ответ)\s*:/i.test(subject) ? subject : `Re: ${subject}`;
}

/** `Fwd: …`, once. */
export function forwardSubject(subject: string): string {
  return /^\s*(fwd?|wg|ilt)\s*:/i.test(subject) ? subject : `Fwd: ${subject}`;
}

function sameAddress(a: string, b: string): boolean {
  return a.trim().toLowerCase() === b.trim().toLowerCase();
}

/** The addresses without the account's own and without repeats. */
function others(addrs: MailAddr[], own: string): MailAddr[] {
  const seen = new Set<string>();
  return addrs.filter((addr) => {
    const key = addr.address.trim().toLowerCase();
    if (!key || sameAddress(key, own) || seen.has(key)) return false;
    seen.add(key);
    return true;
  });
}

/** The mail's words for a reply's or a forward's quote under the composer's fold. */
export function quoteOf(body: MailBody): string {
  if (body.text?.trim()) return body.text.trim();
  return body.html ? mailText(body.html) : "";
}

/** A reply to the mail shown (`all`: its other addressees too), from the account it came to. The
 * core puts the quote under the text and threads it; the composer shows it under a fold. A text the
 * agent wrote (`markdown`) is nowhere else until it is saved or sent. */
export function openReply(body: MailBody, all: boolean, quote: string, markdown = "", agent: Composer["agent"] = null): void {
  const item = body.item;
  const own = accountView(item.account)?.address ?? "";
  const from = body.replyTo.length ? body.replyTo : [item.from];
  // A mail of the account's own (Sent, a thread's own part) is answered to those it went to.
  const sentTo = from.every((addr) => sameAddress(addr.address, own)) ? others(item.to, own) : [];
  const back = sentTo.length ? sentTo : from;
  const to = others(all ? [...back, ...item.to] : back, own);
  const cc = all ? others(item.cc, own).filter((addr) => !to.some((each) => sameAddress(each.address, addr.address))) : [];
  show(
    fresh(
      {
        draft: { ...emptyDraft(item.account), to: to.length ? to : back, cc, subject: replySubject(item.subject), markdown, reply: { id: item.id, all }, inReplyTo: body.inReplyTo, references: body.references },
        quote: { from: item.from.name || item.from.address, date: item.date, text: quote },
        agent,
      },
      !markdown.trim(),
    ),
  );
}

/** The mail shown, forwarded with its attachments, from the account it came to. */
export function openForward(body: MailBody, quote: string): void {
  const item = body.item;
  // Held by the core from here on: the mail may be archived before the forward goes. A read that
  // fails now is tried again as it goes.
  void api.mailForwardTake(item.id).then(tellHeld, () => undefined);
  show(
    fresh(
      {
        draft: { ...emptyDraft(item.account), subject: forwardSubject(item.subject), forward: item.id },
        quote: { from: item.from.name || item.from.address, date: item.date, text: quote },
        carried: body.attachments,
      },
      true,
    ),
  );
}

/** The mail as it goes: the text written, then (a reply's, a forward's) the original's words quoted
 * in Markdown under a line naming who wrote them and when. On a send, the account's signature goes
 * between the two, below `-- `, where the core finds it and puts none of its own; so it does in a
 * draft opened again, whose text holds its quote (`signedOver`). A draft keeps the quote and no
 * signature. The composer itself keeps the text alone, so a send taken back comes back
 * as it was written. The draft's own fields (its `draftId`, its `messageId`) go back as they came. */
export function composed(box: Composer, sending: boolean): MailDraft {
  const quote = box.quote;
  const signature = sending ? (accountView(box.draft.account)?.signature.trim() ?? "") : "";
  if (!quote?.text.trim()) return { ...box.draft, markdown: signature ? signedOver(box.draft.markdown, signature) : box.draft.markdown };
  const head = t(box.draft.forward ? "mail.compose.forwardHead" : "mail.compose.quoteHead", { name: quote.from, when: fullWhen(quote.date) });
  // Two spaces end each quoted line: the HTML part keeps its line breaks.
  const quoted = quote.text
    .replace(/\r\n?/g, "\n")
    .split("\n")
    .map((line) => (line.trim() ? `> ${line.replace(/\s+$/, "")}  ` : ">"))
    .join("\n");
  const parts = [box.draft.markdown.replace(/\s+$/, "")];
  if (signature) parts.push(`-- \n${signature}`);
  parts.push(`${head}\n\n${quoted}`);
  return { ...box.draft, markdown: parts.filter(Boolean).join("\n\n") };
}

/** A text that ends with the quote `composed` put under it (its line naming who wrote, then quoted
 * lines alone), with the signature over that line; any other text, or one signed there already, as
 * it is: the core signs it at its end. */
function signedOver(markdown: string, signature: string): string {
  const lines = markdown.trimEnd().split("\n");
  let head = lines.length - 1;
  while (head >= 0 && (!lines[head].trim() || lines[head].startsWith(">"))) head -= 1;
  const heads: Key[] = ["mail.compose.quoteHead", "mail.compose.forwardHead"];
  if (head < 0 || head === lines.length - 1 || !heads.some((key) => headOf(key).test(lines[head]))) return markdown;
  const above = lines.slice(0, head).join("\n").trimEnd();
  if (signedIn(above, signature)) return markdown;
  return [above, `-- \n${signature}`, lines.slice(head).join("\n")].filter(Boolean).join("\n\n");
}

/** The line over a quote, whoever wrote it and whenever. */
function headOf(key: Key): RegExp {
  const words = t(key, { name: "\0", when: "\0" }).split("\0");
  return new RegExp(`^${words.map((each) => each.replace(/[.*+?^${}()|[\]\\]/g, "\\$&")).join(".+")}$`);
}

/** The signature stands in the text below its `-- ` already, told by its letters and digits alone:
 * the editor writes the marks around them its own way (`_Ada_` as `*Ada*`, an address as a link, the
 * `-- ` as `\--` or into a heading). The core tells it the same way (compose.rs, `signed`). */
function signedIn(text: string, signature: string): boolean {
  const lines = unescaped(text).split("\n");
  const said = letters(unescaped(signature));
  if (!said) return `\n${lines.join("\n")}`.includes(`\n--\n${unescaped(signature)}`);
  return lines.some((line, at) => /^(--|#+ --( .*)?)$/.test(line) && letters(lines.slice(at).join("\n")).startsWith(said));
}

/** A text's words without what the editor writes them with: its `\`, the spaces at a line's end. */
const unescaped = (text: string): string => text.replace(/\\/g, "").replace(/[^\S\n]+$/gm, "");

/** A text's letters and digits, a link's words alone counted. */
const letters = (text: string): string => text.replace(/\[([^[\]]*)\]\([^()]*\)/g, "$1").replace(/[^\p{L}\p{N}]/gu, "");

/** What was typed into an address line, as chips: the addresses that are whole go in, the rest stays
 * typed. False when something typed isn't an address. */
export function takeLine(box: Composer, line: Line): boolean {
  const raw = box.typed[line];
  if (!raw.trim()) return true;
  const parts = parseAddrs(raw);
  const bad = parts.filter((addr) => !validAddr(addr));
  const have = new Set(box.draft[line].map((addr) => addr.address.toLowerCase()));
  for (const addr of parts.filter(validAddr)) {
    if (have.has(addr.address.toLowerCase())) continue;
    have.add(addr.address.toLowerCase());
    box.draft[line].push(addr);
  }
  box.typed[line] = bad.map((addr) => (addr.name ? `${addr.name} <${addr.address}>` : addr.address)).join(", ");
  return bad.length === 0;
}

/** A draft of the server's Drafts folder, in the composer. */
export async function openDraft(id: string): Promise<void> {
  show(fresh({ draft: await api.mailDraftOpen(id) }, true));
}

/** Into the outbox: the composer goes, and comes back with the draft if the send fails. */
/** Sends what the composer holds; with `archive` (a reply's "Gönder ve arşivle") the conversation
 * it answers is archived once it went. */
export async function sendMail(from: Composer, archive = false): Promise<void> {
  const box = await api.mailSend({ ...composed(from, true), archive });
  sentFrom.set(from.draft.nonce, { ...from, problem: null });
  takeOutbox([...outbox.value.filter((each) => each.nonce !== box.nonce), box]);
  closeComposer(from.key);
}

export async function sendNow(nonce: string): Promise<void> {
  const box = await api.mailSendNow(nonce);
  takeOutbox(outbox.value.map((each) => (each.nonce === nonce ? box : each)));
}

/** "Geri al": the mail leaves the outbox and its composer comes back. */
export async function undoSend(nonce: string): Promise<void> {
  const draft = await api.mailSendUndo(nonce);
  const from = sentFrom.get(nonce);
  sentFrom.delete(nonce);
  outbox.value = outbox.value.filter((each) => each.nonce !== nonce);
  // The composer it was sent from comes back as it was written (its quote still under the fold),
  // with what the core gave the draft meanwhile; else the core's draft, quote and all.
  show(fresh(from ? { ...from, draft: withCore(from.draft, draft), problem: null } : { draft, problem: null }, false));
}

/** The draft as written, with what the core gave it: its server draft and its Message-ID, which a
 * new try is sent under (docs/MAIL.md §5). */
function withCore(written: MailDraft, core: MailDraft): MailDraft {
  return { ...written, draftId: core.draftId ?? written.draftId, messageId: core.messageId ?? written.messageId };
}

/** A send that failed: its draft taken back from the core's outbox (with its Message-ID, so that a
 * mail that may have gone goes again as the same message), into the composer it was sent from. */
async function takeBack(from: Composer, problem: MailProblem, nonce: string): Promise<void> {
  const core = await api.mailSendUndo(nonce).catch(() => null);
  comeBack({ ...from, draft: core ? withCore(from.draft, core) : from.draft, problem });
}

/** A send that failed with no composer of this page behind it (the page was loaded again since it
 * was sent): its draft taken back from the core into a composer of its own. Once at a time; one the
 * core won't hand back (on its way into the Drafts) stays in the outbox, counted for a quit. */
async function recover(nonce: string, problem: MailProblem): Promise<void> {
  try {
    comeBack({ draft: await api.mailSendUndo(nonce), problem });
  } catch {
    // It stays in the outbox as it is.
  }
}

/** The failed sends being taken back, by nonce: a quit waits for them, and none is taken twice. */
const backs = new Map<string, Promise<void>>();

function bringBack(nonce: string, back: () => Promise<void>): void {
  if (backs.has(nonce)) return;
  backs.set(
    nonce,
    back().finally(() => backs.delete(nonce)),
  );
}

/** A composer that comes back (a send that failed): in place, unless another one holds words that
 * are nowhere else. */
function comeBack(back: Opening): void {
  const box = fresh(back, false);
  if (unkept(composer.value)) setAside(box);
  else show(box);
}

/** A composer set aside, opened again: through the open one's question when it has words of its own. */
export function reopenFailed(back: Composer): void {
  failedBack.value = failedBack.value.filter((each) => each.key !== back.key);
  show({ ...back, key: ++keys });
}

function takeOutbox(list: MailOutbox[]): void {
  outbox.value = list;
  for (const box of list) {
    const from = sentFrom.get(box.nonce);
    if (box.state === "failed") {
      sentFrom.delete(box.nonce);
      const problem = box.problem ?? "server";
      bringBack(box.nonce, from ? () => takeBack(from, problem, box.nonce) : () => recover(box.nonce, problem));
    } else if (box.state === "sent" && from) {
      sentFrom.delete(box.nonce);
      sentShown.value = new Map(sentShown.value).set(box.nonce, Date.now() + 4000);
    }
  }
}

export async function loadOutbox(): Promise<void> {
  try {
    takeOutbox(await api.mailOutbox());
  } catch {
    // Nothing waits that the page knows of.
  }
}

/* ---------- a quit, an update's restart ---------- */

/** The question when a mail couldn't be kept before a quit or an update's restart (MailQuitAsk):
 * `done(true)` goes on all the same, `done(false)` keeps Pitwall as it is. */
export const quitAsk = ref<{ reason: "quit" | "update"; count: number; problems: string[]; done: (go: boolean) => void } | null>(null);

/** What a quit would lose of the mail: each composer whose words are nowhere else (the open one, one
 * waiting to take its place, those set aside) and each mail of the outbox that hasn't gone (waiting,
 * going, or failed and not yet back in a composer). Counted with the Files window's unsaved files
 * (lib/fileEdit `beside`), so a quit asks first. */
const unsavedCount = computed(
  () => composers().filter((box) => unkept(box)).length + outbox.value.filter((box) => box.state !== "sent").length,
);

/** Every composer the page holds: the open one, one waiting to take its place, those set aside. */
function composers(): (Composer | null)[] {
  return [composer.value, replacing.value, ...failedBack.value];
}
watch(unsavedCount, (count) => (beside.count.value = count), { immediate: true });

/** Which files the composers hold, told to the core, which lets go of a forward's no longer among
 * them. */
function tellHeld(): void {
  const tokens = [...composers(), ...sentFrom.values()].flatMap((box) => (box ? [...box.draft.attachments.map((file) => file.token), ...(box.draft.forward ? [box.draft.forward] : [])] : []));
  void api.mailAttachKeep(tokens).catch(() => undefined);
}

/** Files let go (taken off a composer, or their composer closed): the core's copies go at once, for
 * the room every attachment shares, but for one that another composer or a mail on its way holds. */
export function dropFiles(tokens: string[], from?: Composer): void {
  const held = new Set([...composers(), ...sentFrom.values()].flatMap((box) => (box && box.key !== from?.key ? box.draft.attachments.map((file) => file.token) : [])));
  const free = tokens.filter((token) => !held.has(token));
  if (free.length) void api.mailAttachDrop(free).catch(() => undefined);
}
// At once when a forward's composer goes: its files take of the room every attachment shares.
watch(() => composers().map((box) => box?.draft.forward ?? "").join("\n"), tellHeld);

/** The words of the composers the user let go at a quit's first asking, by key: not asked about again
 * past the flag, unless they changed since. */
let letGo = new Map<number, string>();

/** A composer whose words the quit would lose without the user having said so. */
function atRisk(box: Composer | null): boolean {
  return !!box && unkept(box) && letGo.get(box.key) !== wordsOf(box);
}

/** Before a quit or an update's restart: the outbox's mails that haven't gone are put into their
 * Drafts (one on its way is waited for by the core, and parked when it fails) and every composer
 * with words that are nowhere else is saved as a draft on its server, again while one changed or
 * came back meanwhile, without a word when it all worked. What couldn't be is asked about: "Quit
 * anyway" lets the waiting ones go unsent, Cancel keeps everything as it is. Before the chequered
 * flag (`first`) the outbox is left alone: a quit called off there still sends its mails. */
async function settle(reason: "quit" | "update", stage: QuitStage = "all"): Promise<boolean> {
  if (stage !== "last") letGo = new Map();
  // Why each one couldn't be kept, as the dialog says it.
  const problems: string[] = [];
  // The outbox first: parking stops its timers at once, so no waiting mail goes out while the
  // composers are saved.
  let left: string[] = [];
  const waiting = stage === "first" ? [] : outbox.value.filter((box) => box.state !== "sent").map((box) => box.nonce);
  if (!waiting.length) await Promise.allSettled([...backs.values()]);
  else {
    try {
      // Only what couldn't go into the Drafts comes back; the rest is parked, its copy let go.
      const failed = await api.mailOutboxPark();
      left = failed.map((each) => each.nonce);
      for (const each of failed) if (each.problem) problems.push(problemText(each.problem));
      for (const nonce of waiting) if (!left.includes(nonce)) sentFrom.delete(nonce);
    } catch (failure) {
      problems.push(problemText(failure));
      left = waiting;
    }
    // What failed comes back to its composers before they are kept.
    await loadOutbox();
    await Promise.allSettled([...backs.values()]);
  }
  // A composer that couldn't be kept isn't tried again; one that changed while it was kept, or
  // came in meanwhile, is (a few rounds at most).
  const given = new Set<number>();
  for (let round = 0; round < 5; round += 1) {
    const open = composers().filter((box): box is Composer => !!box && atRisk(box) && !given.has(box.key));
    if (!open.length) break;
    for (const box of open) {
      try {
        if (await keepDraft(box)) continue;
        // Saved without the text that isn't an address yet: going on loses that text.
        if (badTyped(box)) problems.push(t("mail.compose.badAddress"));
      } catch (failure) {
        problems.push(problemText(failure));
      }
      given.add(box.key);
    }
  }
  const lost = composers().filter(atRisk).length;
  // A mail back in a composer is counted there, not twice.
  left = left.filter((nonce) => outbox.value.some((box) => box.nonce === nonce && box.state !== "sent"));
  const count = lost + left.length;
  if (!count) return true;
  const go = await new Promise<boolean>((resolve) => (quitAsk.value = { reason, count, problems, done: resolve }));
  quitAsk.value = null;
  if (go) for (const box of composers()) if (box && unkept(box)) letGo.set(box.key, wordsOf(box));
  if (go && left.length) await api.mailOutboxDrop().catch(() => undefined);
  return go;
}
beside.settle = settle;

/* ---------- the core's events ---------- */

let listening = false;

/** How often the composers' files are told to the core (its sweep drops one held an hour). */
const KEEP_FILES_MS = 10 * 60 * 1000;

/** The core's mail events, heard once for the window's life (WindowApp). */
export async function listenMail(): Promise<void> {
  if (listening) return;
  listening = true;
  const win = getCurrentWindow();
  await win.listen("mail-changed", () => (mailChanged.value += 1));
  await win.listen<MailOutbox[]>("mail-outbox", (event) => takeOutbox(event.payload));
  // The files the composers hold, told to the core now and then: its hourly sweep keeps them.
  setInterval(tellHeld, KEEP_FILES_MS);
  await listen<{ id?: string } | null>("reveal-mail", (event) => {
    mailPick.value = event.payload?.id ?? null;
    pageAsked.value = "mail";
  });
}

/* ---------- words ---------- */

const PROBLEMS: readonly MailProblem[] = [
  "auth",
  "noMailbox",
  "expired",
  "offline",
  "tls",
  "server",
  "notFound",
  "tooBig",
  "noOAuth",
  "cancelled",
  "timeout",
  "refused",
  "keyring",
  "busy",
  "agent",
  "noFolder",
];

/** The core's reason for a failure (a `MailProblem`), whatever else came. */
export function problemOf(reason: unknown): MailProblem {
  const said = String(reason ?? "").trim();
  return (PROBLEMS as readonly string[]).includes(said) ? (said as MailProblem) : "server";
}

/** A Google or Microsoft account: signed in through the browser, with no password of its own. */
function signsIn(provider: MailProvider | undefined): boolean {
  return provider === "google" || provider === "microsoft";
}

/** What went wrong, in a sentence of the app's own; `provider`, the account's, when one is known
 * (a refused sign-in isn't a password for Google's and Microsoft's). */
export function problemText(reason: unknown, provider?: MailProvider): string {
  const problem = problemOf(reason);
  if (problem === "auth" && signsIn(provider)) return t("mail.problem.authOAuth");
  return t(`mail.problem.${problem}` as Key);
}

/** How an account stands, in a few words; null while it is well. */
export function stateText(state: MailAccountView["state"] | undefined, provider?: MailProvider): string | null {
  if (state === "auth" && signsIn(provider)) return t("mail.state.authOAuth");
  if (state === "expired" || state === "auth" || state === "noMailbox" || state === "offline" || state === "connecting" || state === "off") return t(`mail.state.${state}` as Key);
  return null;
}

/** Why an account's mail is missing, over the list. */
export function lostText(state: MailAccountView["state"] | undefined, provider: MailProvider | undefined, name: string): string {
  if (state === "expired") return t("mail.lost.expired", { name });
  if (state === "noMailbox") return t("mail.lost.noMailbox", { name });
  return t(signsIn(provider) ? "mail.lost.authOAuth" : "mail.lost.auth", { name });
}

/** It needs the user: its sign-in ended, its password was refused, or its mailbox didn't open. */
export function needsUser(state: MailAccountView["state"] | undefined): boolean {
  return state === "expired" || state === "auth" || state === "noMailbox";
}

/** The provider's mark in the folders and Settings: a letter, as the canvas has it. */
export function providerMark(provider: MailAccountView["provider"] | undefined): string {
  return provider === "google" ? "G" : provider === "microsoft" ? "M" : "@";
}

/** A person as the list names them. */
export function who(addr: MailAddr | undefined): string {
  return addr ? addr.name || addr.address : "";
}

/** `Ada Yılmaz <ada@ornek.com>`, `ada@ornek.com`, one address each, out of what was typed. */
export function parseAddrs(text: string): MailAddr[] {
  return text
    .split(/[,;\n]/)
    .map((part) => part.trim())
    .filter(Boolean)
    .map((part) => {
      const named = part.match(/^\s*"?([^"<]*?)"?\s*<([^>]+)>\s*$/);
      return named ? { name: named[1].trim(), address: named[2].trim() } : { name: "", address: part.replace(/^<|>$/g, "") };
    });
}

/** Looks like an address someone can be written to. */
export function validAddr(addr: MailAddr): boolean {
  return /^[^\s@]+@[^\s@]+\.[^\s@]+$/.test(addr.address);
}

const dates = new Map<string, Intl.DateTimeFormat>();

function format(options: Intl.DateTimeFormatOptions, key: string): Intl.DateTimeFormat {
  const id = `${language.value}:${key}`;
  let made = dates.get(id);
  if (!made) {
    made = new Intl.DateTimeFormat(language.value, options);
    dates.set(id, made);
  }
  return made;
}

const DAY = 86_400_000;

/** The list's heading over a day's mail: Today, Yesterday, a weekday, a date. */
export function dayLabel(at: number, now: number): string {
  const day = dayName(at);
  if (day === dayName(now)) return t("day.today");
  if (day === dayName(now - DAY)) return t("day.yesterday");
  if (now - at < 6 * DAY) return format({ weekday: "long" }, "weekday").format(at);
  return format({ day: "numeric", month: "long", year: new Date(at).getFullYear() === new Date(now).getFullYear() ? undefined : "numeric" }, "date").format(at);
}

/** A row's time: the clock today, the weekday this week, else the date. */
export function shortWhen(at: number, now: number): string {
  if (dayName(at) === dayName(now)) return clock(at);
  if (now - at < 6 * DAY) return format({ weekday: "short" }, "short-weekday").format(at);
  return format({ day: "numeric", month: "short" }, "short-date").format(at);
}

/** A quote's date: the day in full and the time. */
export function fullWhen(at: number): string {
  return format({ dateStyle: "medium", timeStyle: "short" }, "full").format(at);
}

/** The reading pane's date: the day and the time. */
export function longWhen(at: number, now: number): string {
  return `${dayLabel(at, now)} ${clock(at)}`;
}

/** `48 KB`, `1.2 MB`, in the language's digits. */
export function fileSize(bytes: number): string {
  const kb = bytes / 1024;
  if (kb < 1024) return new Intl.NumberFormat(language.value, { style: "unit", unit: "kilobyte", maximumFractionDigits: 0 }).format(Math.max(1, Math.round(kb)));
  return new Intl.NumberFormat(language.value, { style: "unit", unit: "megabyte", maximumFractionDigits: 1 }).format(kb / 1024);
}
