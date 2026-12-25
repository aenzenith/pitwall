// A queued message taken back to be edited must not go, or look as if it went, and what goes with
// it (its words, its pictures) must not be lost.
import { beforeEach, describe, expect, it, vi } from "vitest";

const heard = vi.hoisted(() => ({ buffer: null as unknown, pictures: {} as Record<string, unknown> }));
vi.mock("../store", async () => ({
  api: { chatBuffer: async () => heard.buffer, chatPictures: async () => heard.pictures, chatControl: async () => null },
  snapshot: (await import("vue")).ref(null),
  settings: (await import("vue")).ref(null),
  visible: (await import("vue")).ref(true),
}));
vi.mock("@tauri-apps/api/event", () => ({ listen: vi.fn().mockResolvedValue(() => {}) }));

import { draftOf } from "./composer";
import { askBack, askedBack, chatModel, editHeld, forgetChat, holdQueued, loadChat, releaseHeld } from "./store";

const A = "aaaaaaaa-0000-4000-8000-000000000001";
const image = { mediaType: "image/png", data: "AAAA" };
const sent = (images: unknown[] = []) => ({ type: "pitwall", kind: "sent", uuid: A, message: { text: "look", images, priority: "next" } });
const life = (state: string) => ({ type: "command_lifecycle", command_uuid: A, state });
const running = { type: "pitwall", kind: "state", state: "running" };

let seq = 0;
async function hear(...frames: unknown[]): Promise<void> {
  seq += frames.length;
  heard.buffer = { frames, seq, state: "running", info: null, pending: [], remote: null };
  await loadChat(1, true);
  await new Promise((done) => setTimeout(done));
}

beforeEach(() => {
  forgetChat(1);
  seq = 0;
  heard.pictures = {};
});

describe("a queued message", () => {
  it("stays to be edited when the CLI says it cancelled it before it answers, and goes again whole", async () => {
    await hear(running, sent([image]), life("queued"));
    expect(chatModel(1).queued[0].images).toEqual([image]);
    askBack(1, A);
    await hear(life("cancelled"));
    expect(chatModel(1).entries).toEqual([]);
    expect(holdQueued(1, A)).toBe(true);
    askedBack(1, A);
    await hear({ type: "pitwall", kind: "withdrawn", uuids: [A] }, life("started"));
    expect(chatModel(1).queued).toHaveLength(1);
    editHeld(1, A, "look here");
    expect(releaseHeld(1, A, "look here")).toMatchObject({ text: "look here", images: [image] });
    expect(chatModel(1).queued).toEqual([]);
  });

  it("taken back by its × leaves no message behind, and one that begins moves on with its pictures", async () => {
    await hear(running, sent(), life("queued"), life("cancelled"));
    expect(chatModel(1).queued).toEqual([]);
    expect(chatModel(1).entries).toEqual([]);
    forgetChat(1);
    seq = 0;
    await hear(running, sent([image]), life("started"));
    expect(chatModel(1).queued).toEqual([]);
    expect(chatModel(1).entries).toMatchObject([{ kind: "user", text: "look", images: [image] }]);
  });

  it("read again without its pictures' data gets them, and can be edited then", async () => {
    heard.pictures = { [A]: [image] };
    await hear(running, sent([{ mediaType: "image/png", data: null }]));
    expect(chatModel(1).queued[0]).toMatchObject({ images: [image], attached: 0, omitted: 0, editable: true });
  });

  it("held as the process ends goes into the composer with its pictures", async () => {
    await hear(running, sent([image]));
    holdQueued(1, A);
    editHeld(1, A, "half written");
    heard.buffer = { frames: [], seq, state: "exited", info: null, pending: [], remote: null };
    await loadChat(1, true);
    expect(draftOf(1).text).toBe("half written");
    expect(draftOf(1).attachments).toMatchObject([{ kind: "image", data: "AAAA" }]);
  });

  it("asked back as the process ends goes into the composer, and one given back without an answer is held", async () => {
    await hear(running, sent([image]));
    askBack(1, A);
    await hear(life("cancelled"));
    askedBack(1, A);
    expect(chatModel(1).queued[0].held).toBe("look");
    forgetChat(1);
    seq = 0;
    await hear(running, sent([image]));
    askBack(1, A);
    heard.buffer = { frames: [], seq, state: "exited", info: null, pending: [], remote: null };
    await loadChat(1, true);
    expect(draftOf(1).text).toBe("look");
    expect(draftOf(1).attachments).toHaveLength(1);
  });
});
