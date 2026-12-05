/**
 * How a turn's `result` frame ended it, for the conversation: stopped by the user, failed (an
 * error card under it), and which calls auto mode refused unchecked.
 */
import type { ResultFrame } from "./wire";

export type TurnOutcome = {
  /** The user stopped it: its interrupt line says so, no failure. */
  aborted: boolean;
  failed: boolean;
  /** The calls auto mode refused without its safety check's verdict, by `tool_use_id`, each with
   * why (`auto_mode_unchecked`). They never ran. */
  unchecked: Map<string, string>;
};

export function turnOutcome(frame: ResultFrame): TurnOutcome {
  // A turn the user stopped ends as an `error_during_execution` too, `terminal_reason`
  // `aborted_streaming` or `aborted_tools` with a diagnostic line of the CLI's in `errors`.
  const aborted = frame.terminal_reason?.startsWith("aborted") === true;
  const unchecked = new Map<string, string>();
  for (const denial of frame.permission_denials ?? []) {
    if (typeof denial?.auto_mode_unchecked === "string" && denial.auto_mode_unchecked) unchecked.set(denial.tool_use_id, denial.auto_mode_unchecked);
  }
  // Since Claude Code 2.1.337 a turn that ended well but had a call auto mode couldn't check ends
  // as a `success` with `is_error` (and a line of the CLI's in `errors`): Claude answered, and the
  // call's own row says it didn't run. A call the user turned down never sets `is_error`, so one
  // beside it changes nothing; a turn that ended for any other reason still failed.
  const uncheckedOnly =
    frame.subtype === "success" &&
    unchecked.size > 0 &&
    (frame.terminal_reason === undefined || frame.terminal_reason === "completed") &&
    (frame.api_error_status === undefined || frame.api_error_status === null);
  const failed = !aborted && !uncheckedOnly && (frame.is_error === true || (frame.subtype !== "success" && frame.subtype !== undefined));
  return { aborted, failed, unchecked };
}
