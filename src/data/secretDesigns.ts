import type { Design } from "./settingsStore";

/**
 * Designs that aren't offered to everyone (by request 2026-12-28: a bit unfinished, for people Merk
 * tells about them). Five clicks within a second on "Merk" in the Settings footer unlock them for
 * good (`secretDesigns` in the settings).
 */
export const SECRET_DESIGNS: readonly Design[] = ["ow1-blue", "ow1-violet"];

const CLICKS = 5;
const WITHIN_MS = 1000;
let times: number[] = [];

/** Counts a click at `time` (ms); true when it's the last of five quick ones. */
export function countSecretClick(time: number): boolean {
  times = [...times, time].slice(-CLICKS);
  if (times.length < CLICKS || time - times[0]! > WITHIN_MS) return false;
  times = [];
  return true;
}
