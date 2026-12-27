// A link of an agent's answer becomes a file the core is asked to open: nothing of another scheme,
// or of another computer, may come out as one.
import { expect, it } from "vitest";

import { fileLink } from "./fileLink";

it.each([
  ["src/app.ts:3:7", "src/app.ts", 3],
  ["src/app.ts#L12", "src/app.ts", 12],
  ["C:/work/app.ts:4", "C:/work/app.ts", 4],
  ["file:///work/pit%20wall/app.ts#L3-L7", "/work/pit wall/app.ts", 3],
  ["file://localhost/work/app.ts:9", "/work/app.ts", 9],
  ["file:///C:/work/app.ts", "C:/work/app.ts", 1],
  ["file:///work/pitwall", "/work/pitwall", 1],
])("%s names a file", (href, file, line) => expect(fileLink(href)).toEqual({ file, line }));

it.each(["file://server/share/a.ts", "file:////server/share/a.ts", "file:a.ts", "ftp://x/a.ts", "javascript:alert(1)", "#top"])("%s names none", (href) => expect(fileLink(href)).toBeNull());
