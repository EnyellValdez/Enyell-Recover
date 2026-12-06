// Turns what a drive reports about itself into one verdict and the reasons behind it.
// Only the drive's own data is used; nothing is guessed when the drive reports nothing.

import type { Device } from "./api";
import type { Key } from "../i18n";

export type Verdict = "bad" | "watch" | "ok" | "unknown";
export type Reason = [Key, Record<string, string | number>?];

/** Temperature from which an SSD is considered hot (most throttle around 70-80 °C). */
const HOT_C = 70;
/** Life used from which replacement should be planned. */
const WORN_PCT = 80;

export function driveHealth(d: Device): { verdict: Verdict; reasons: Reason[] } {
  const h = d.health;
  const bad: Reason[] = [];
  const watch: Reason[] = [];

  if (d.failure_predicted === true && !h) bad.push(["hl.r.predicted"]);
  if (h) {
    if (h.critical_warning & 0b0001) bad.push(["hl.r.spare"]);
    if (h.critical_warning & 0b0100) bad.push(["hl.r.reliability"]);
    if (h.critical_warning & 0b1000) bad.push(["hl.r.readonly"]);
    if (h.media_errors > 0) watch.push(["hl.r.media", { n: h.media_errors }]);
    if (h.percentage_used >= WORN_PCT) watch.push(["hl.r.worn", { n: h.percentage_used }]);
    if (h.critical_warning & 0b0010 || h.temperature_c >= HOT_C) watch.push(["hl.r.hot", { n: h.temperature_c }]);
    if (!(h.critical_warning & 0b0001) && h.available_spare <= h.spare_threshold + 10) watch.push(["hl.r.spareLow", { n: h.available_spare }]);
  }

  if (bad.length) return { verdict: "bad", reasons: [...bad, ...watch] };
  if (watch.length) return { verdict: "watch", reasons: watch };
  if (h || d.failure_predicted === false) return { verdict: "ok", reasons: [] };
  return { verdict: "unknown", reasons: [] };
}
