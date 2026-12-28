import { beforeEach, describe, expect, it, vi } from "vitest";

// What a quit does to Posta's mail can't be undone: a word dropped or a mail sent stays so. The core
// is a mock that keeps what it was asked, in order; nothing of Tauri, the files or the page is opened.
const { calls, saved, saves, api } = vi.hoisted(() => {
  const calls: string[] = [];
  const saved: string[] = [];
  const saves: Array<(id: string) => void> = [];
  const api = {
    mailOutboxPark: vi.fn(async () => {
      calls.push("park");
      return [];
    }),
    mailOutboxDrop: vi.fn(async () => undefined),
    mailOutbox: vi.fn(async () => []),
    mailDraftSave: vi.fn((draft: { markdown: string; to: unknown[] }) => {
      calls.push("save");
      saved.push(JSON.stringify({ markdown: draft.markdown, to: draft.to }));
      return new Promise<string>((resolve) => saves.push(resolve));
    }),
  };
  return { calls, saved, saves, api };
});
vi.mock("@tauri-apps/api/window", () => ({ getCurrentWindow: () => ({ listen: vi.fn() }) }));
vi.mock("@tauri-apps/api/event", () => ({ listen: vi.fn() }));
vi.mock("./checkpoint", () => ({ pageAsked: vi.fn() }));
vi.mock("./day", () => ({ clock: vi.fn(), dayName: vi.fn() }));
vi.mock("./fileEdit", async () => ({ beside: { count: (await import("vue")).ref(0), settle: null } }));
vi.mock("./i18n", async () => ({ language: (await import("vue")).ref("en"), t: (key: string, params?: Record<string, string>) => (key === "mail.compose.quoteHead" ? `On ${params?.when}, ${params?.name} wrote:` : key) }));
vi.mock("./mailHtml", () => ({ mailText: vi.fn() }));
vi.mock("./store", async () => ({ api, snapshot: (await import("vue")).ref(null) }));

import { beside } from "./fileEdit";
import { composed, composer, hasWords, keepDraft, mailView, openReply, outbox, quitAsk, unkept, type Composer } from "./mail";
import type { MailBody } from "./types";

function written(markdown: string, to = ""): Composer {
  const draft = { nonce: "n", account: "acc", to: [], cc: [], bcc: [], subject: "", markdown, attachments: [] };
  return { key: 1, draft, typed: { to, cc: "", bcc: "" }, kept: null };
}

/** Every save asked for so far answered. */
async function answerSaves(): Promise<void> {
  for (let round = 0; round < 10; round++) {
    while (saves.length) saves.shift()!(`d${saved.length}`);
    await new Promise((resolve) => setTimeout(resolve, 0));
  }
}

beforeEach(() => {
  calls.length = 0;
  saved.length = 0;
  saves.length = 0;
  composer.value = null;
  outbox.value = [];
  quitAsk.value = null;
});

describe("a composer saved as a draft", () => {
  it("keeps what was typed during the save as unsaved, and saves it in another round", async () => {
    const box = written("A");
    const keeping = keepDraft(box);
    // The user types while the save is on its way.
    box.draft.markdown = "AB";
    await answerSaves();
    expect(await keeping).toBe(true);
    expect(saved.map((each) => JSON.parse(each).markdown)).toEqual(["A", "AB"]);
    expect(unkept(box)).toBe(false);
  });

  it("never counts an address that isn't whole as kept", async () => {
    const box = written("Hi", "alice@");
    const keeping = keepDraft(box);
    await answerSaves();
    expect(await keeping).toBe(false);
    expect(box.typed.to).toBe("alice@");
    expect(hasWords(box) && unkept(box)).toBe(true);
  });
});

describe("a draft opened again", () => {
  const quote = "On 24 Dec 2026, Bob wrote:\n\n> Are you in?  \n>\n> Bob";
  const sent = (markdown: string) => composed(written(markdown), true).markdown;
  const sign = (signature: string) => {
    mailView.value = { accounts: [{ id: "acc", signature }] } as typeof mailView.value;
  };
  beforeEach(() => sign("Ada\nAcme"));

  it("is signed over the quote it holds, once", () => {
    const signed = `I am.\n\n-- \nAda\nAcme\n\n${quote}`;
    expect(sent(`I am.\n\n${quote}`)).toBe(signed);
    // A send taken back holds the signature already, and the editor writes its line another way.
    expect(sent(signed)).toBe(signed);
    const edited = signed.replace("-- \n", "\\--\n");
    expect(sent(edited)).toBe(edited);
  });

  it.each([
    ["_Ada_", "\\--\n*Ada*"],
    ["Ada\n* one\n* two", "\\--\nAda\n\n- one\n- two"],
    ["Ada <ada@acme.com>", "\\--\nAda [ada@acme.com](mailto:ada@acme.com)"],
    ["Ada\n---\nAcme", "## -- Ada\n\nAcme"],
  ])("knows the signature %j as the editor writes it", (signature, edited) => {
    sign(signature);
    expect(sent(`I am.\n\n${edited}\n\n${quote}`)).toBe(`I am.\n\n${edited}\n\n${quote}`);
    expect(sent(`I am.\n\n-- \nBob\n\n${quote}`)).toContain(`\n\n-- \n${signature}\n\n${quote}`);
  });

  it("is left to the core to sign when it doesn't end with that quote", () => {
    for (const text of ["I am.", "As the song goes:\n\n> la la", `I am.\n\n${quote}\n\nSee above.`]) expect(sent(text)).toBe(text);
    expect(composed(written(`I am.\n\n${quote}`), false).markdown).toBe(`I am.\n\n${quote}`);
  });
});

describe("a quit", () => {
  it("parks the outbox before it saves any composer, so no waiting mail goes out meanwhile", async () => {
    composer.value = written("Hi");
    outbox.value = [{ nonce: "w", account: "acc", subject: "", at: Date.now() + 1000, state: "waiting" }];
    const settling = beside.settle!("quit");
    await answerSaves();
    expect(await settling).toBe(true);
    expect(calls).toEqual(["park", "save"]);
  });

  it("leaves the waiting mail to go until the chequered flag let the quit by", async () => {
    outbox.value = [{ nonce: "w", account: "acc", subject: "", at: Date.now() + 1000, state: "waiting" }];
    expect(await beside.settle!("quit", "first")).toBe(true);
    expect(calls).toEqual([]);
    expect(await beside.settle!("quit", "last")).toBe(true);
    expect(calls).toEqual(["park"]);
  });

  it("asks before it lets go of an address that isn't whole", async () => {
    composer.value = written("Hi", "alice@");
    const settling = beside.settle!("quit");
    await answerSaves();
    expect(quitAsk.value?.count).toBe(1);
    expect(quitAsk.value?.problems).toContain("mail.compose.badAddress");
    quitAsk.value!.done(false);
    expect(await settling).toBe(false);
    expect(composer.value?.typed.to).toBe("alice@");
  });
});

describe("a reply", () => {
  const me = { name: "Me", address: "me@acme.com" };
  const bob = { name: "Bob", address: "bob@acme.com" };
  const cem = { name: "Cem", address: "cem@acme.com" };
  const mail = (from: typeof me, to: (typeof me)[], cc: (typeof me)[] = []) =>
    ({ item: { id: "1", account: "acc", from, to, cc, subject: "Hi", date: 0 }, replyTo: [], attachments: [] }) as unknown as MailBody;
  const answered = (body: MailBody, all: boolean) => {
    composer.value = null;
    openReply(body, all, "");
    return [composer.value!.draft.to, composer.value!.draft.cc].map((line) => line.map((addr) => addr.address));
  };
  beforeEach(() => {
    mailView.value = { accounts: [{ id: "acc", address: me.address }] } as typeof mailView.value;
  });

  it("to a mail of one's own goes to those it went to, never back to oneself", () => {
    expect(answered(mail(me, [bob]), false)).toEqual([["bob@acme.com"], []]);
    expect(answered(mail(me, [bob, me], [cem]), true)).toEqual([["bob@acme.com"], ["cem@acme.com"]]);
    // Written to oneself: there is no one else.
    expect(answered(mail(me, [me]), false)).toEqual([["me@acme.com"], []]);
  });

  it("to anyone else's goes to its sender", () => {
    expect(answered(mail(bob, [me, cem]), false)).toEqual([["bob@acme.com"], []]);
    expect(answered(mail(bob, [me, cem]), true)).toEqual([["bob@acme.com", "cem@acme.com"], []]);
  });
});
