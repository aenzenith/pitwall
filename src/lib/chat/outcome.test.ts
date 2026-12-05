import { describe, expect, it } from "vitest";

import { turnOutcome } from "./outcome";
import type { ResultFrame } from "./wire";

const frame = (more: Partial<ResultFrame>): ResultFrame => ({ type: "result", subtype: "success", is_error: false, terminal_reason: "completed", ...more }) as ResultFrame;
const unchecked = (id: string, why = "no_check_in_session") => ({ tool_name: "Bash", tool_use_id: id, auto_mode_unchecked: why });
const declined = (id: string) => ({ tool_name: "Edit", tool_use_id: id });

// Claude Code 2.1.337 ends a turn in which auto mode couldn't check a call as a success with
// `is_error`: read as a failure, Claude's whole answer came again in a red card under it.
describe("a turn's end", () => {
  it("is no failure when auto mode only couldn't check a call, which is named with why", () => {
    const out = turnOutcome(frame({ is_error: true, errors: ["some actions did not run"], permission_denials: [unchecked("a"), unchecked("b", "no_verdict")] }));
    expect(out.failed).toBe(false);
    expect([...out.unchecked]).toEqual([
      ["a", "no_check_in_session"],
      ["b", "no_verdict"],
    ]);
  });

  it("is no failure either with a call the user turned down beside it", () => {
    const out = turnOutcome(frame({ is_error: true, permission_denials: [declined("a"), unchecked("b")] }));
    expect(out.failed).toBe(false);
    expect([...out.unchecked.keys()]).toEqual(["b"]);
  });

  it("still fails when the turn ended for another reason, or nothing was left unchecked", () => {
    expect(turnOutcome(frame({ is_error: true, terminal_reason: "api_error", api_error_status: 529, permission_denials: [unchecked("a")] })).failed).toBe(true);
    expect(turnOutcome(frame({ is_error: true, terminal_reason: "prompt_too_long", permission_denials: [unchecked("a")] })).failed).toBe(true);
    expect(turnOutcome(frame({ subtype: "error_max_turns", is_error: true, terminal_reason: "max_turns", permission_denials: [unchecked("a")] })).failed).toBe(true);
    expect(turnOutcome(frame({ is_error: true, permission_denials: [declined("a")] })).failed).toBe(true);
  });

  it("is no failure when the user stopped it", () => {
    const out = turnOutcome(frame({ subtype: "error_during_execution", is_error: true, terminal_reason: "aborted_tools" }));
    expect(out).toMatchObject({ aborted: true, failed: false });
  });
});
