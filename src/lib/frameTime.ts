/** A 60th of a second (ms): the frame the window's steps were made for, before it drew at the
 * screen's own rate (120 frames a second on a ProMotion screen). */
export const FRAME_MS = 1000 / 60;
/** The longest a frame may count for (ms): after a stall, a step doesn't leap. */
const LONGEST = 50;
/** A frame this near a 60th of a second (as a share of it) counts as one: at 60 frames a second
 * each frame steps as it always did, whatever its time stamp's jitter. */
const NEAR = 0.12;

/** How many 60ths of a second each frame of a loop stands for, from the frames' rAF times: one
 * for the first, half of one at 120 frames a second, three at the most after a stall. */
export function frameClock(): (stamp: number) => number {
  let last = 0;
  return (stamp) => {
    const frames = last ? Math.min(LONGEST, Math.max(0, stamp - last)) / FRAME_MS : 1;
    last = stamp;
    return Math.abs(frames - 1) < NEAR ? 1 : frames;
  };
}

/** Whole pixels to scroll by in a frame, at `perFrame` pixels a 60th of a second for `frames` of
 * them: what is left of a pixel goes with the next frame, so the speed holds at any rate. */
export function pixelSteps(): (perFrame: number, frames: number) => number {
  let left = 0;
  return (perFrame, frames) => {
    if (!perFrame) left = 0;
    const move = left + perFrame * frames;
    const whole = Math.round(move);
    left = move - whole;
    return whole;
  };
}
