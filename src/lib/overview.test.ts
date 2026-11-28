import { describe, expect, it } from "vitest";

import type { LapView, RunMark } from "./laps";
import { unreadRun } from "./overview";

// The run the Overview keeps on the road as finished and opens (and so marks read, which can't
// be undone) when the lap is clicked: the newest one that ended unread, never a newer one read
// already nor one still going. Picking the wrong one reads a result the user never saw.
describe("unreadRun", () => {
  const mark = (id: string, result: RunMark["result"], unread = false): RunMark => ({ id, due: 0, result, unread });
  const lap = (last: RunMark[]) => ({ last }) as unknown as LapView;

  it.each([
    ["none kept", [], null],
    ["all read", [mark("a", "ok"), mark("b", "failed")], null],
    ["the newest, unread", [mark("a", "ok"), mark("b", "ok", true)], "b"],
    ["an older unread behind a newer read one", [mark("a", "failed", true), mark("b", "skipped")], "a"],
    ["the newest of two unread", [mark("a", "ok", true), mark("b", "failed", true)], "b"],
    ["one still going is no result", [mark("a", "ok", true), mark("b", null)], "a"],
  ])("%s", (_, last, id) => {
    expect(unreadRun(lap(last))?.id ?? null).toBe(id);
  });
});
