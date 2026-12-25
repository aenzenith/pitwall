// A file changed on disk while it is open is taken in quietly and saved over later: what the editor
// holds then must be that file's lines, or the next ⌘S writes something else over it.
import { describe, expect, it, vi } from "vitest";

vi.mock("./store", () => ({ api: { filesUnsaved: async () => {}, explorerSave: vi.fn() }, snapshot: { value: null } }));
vi.mock("./explorer", () => ({ closeFilesNow() {}, dropTab() {}, loadFolder: async () => {}, loadMarks: async () => {}, peekFiles: () => null, readFile: async () => {} }));

import { bufferOf, openBuffer, syncBuffer } from "./fileEdit";

const read = (text: string, version: string) => ({ kind: "text" as const, text, size: text.length, lossy: false, version, stamp: version, bom: false });

describe("a file changed on disk", () => {
  it.each([
    ["mixed", "h\nx\r\ny\r\n", "h\nxx\r\ny\r\n", "h\nxx\ny\n"],
    ["mixed, a line added", "a\nb\r\nc\n", "a\nb\r\nc\nd\n", "a\nb\nc\nd\n"],
    ["CRLF with a lone CR", "a\r\nb\rc\r\n", "a\r\nb\rcc\r\n", "a\nb\ncc\n"],
    ["CRLF", "a\r\nb\r\n", "a\r\nbb\r\n", "a\nbb\n"],
  ])("keeps its lines: %s", (name, before, after, held) => {
    openBuffer("/p", name, read(before, "1"));
    syncBuffer("/p", name, read(after, "2"));
    const buffer = bufferOf("/p", name)!;
    expect(buffer.state.doc.toString()).toBe(held);
    expect(buffer.dirty).toBe(false);
  });
});
