const UNITS = ["B", "KB", "MB", "GB", "TB", "PB"];

/** Binary sizes shown with the familiar Windows unit names (1 KB = 1024 B). */
export function bytes(n: number | null | undefined): string {
  if (n === null || n === undefined || !Number.isFinite(n)) return "—";
  if (n < 1024) return `${n} B`;
  let v = n;
  let i = 0;
  while (v >= 1024 && i < UNITS.length - 1) {
    v /= 1024;
    i++;
  }
  return `${v >= 100 ? v.toFixed(0) : v >= 10 ? v.toFixed(1) : v.toFixed(2)} ${UNITS[i]}`;
}

export function rate(bps: number): string {
  return bps > 0 ? `${bytes(bps)}/s` : "—";
}

export function percent(f: number): string {
  return `${(Math.max(0, Math.min(1, f)) * 100).toFixed(1)} %`;
}

export function date(unix: number | null | undefined, lang: string): string {
  if (!unix) return "—";
  return new Intl.DateTimeFormat(lang === "es" ? "es-ES" : "en-US", { dateStyle: "medium", timeStyle: "short" }).format(new Date(unix * 1000));
}

export function number(n: number, lang: string): string {
  return new Intl.NumberFormat(lang === "es" ? "es-ES" : "en-US").format(n);
}

/** Remaining time from progress, or null while it cannot be estimated honestly. */
export function eta(done: number, total: number, bps: number): number | null {
  if (bps <= 0 || done <= 0 || total <= done) return null;
  return (total - done) / bps;
}

export function duration(s: number | null): string {
  if (s === null || !Number.isFinite(s)) return "—";
  const h = Math.floor(s / 3600);
  const m = Math.floor((s % 3600) / 60);
  const sec = Math.floor(s % 60);
  return h > 0 ? `${h} h ${m} min` : m > 0 ? `${m} min ${sec} s` : `${sec} s`;
}
