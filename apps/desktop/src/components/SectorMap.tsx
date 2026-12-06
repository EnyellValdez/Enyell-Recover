import { useEffect, useRef } from "react";

/**
 * The surface of the source as a grid of cells, filled in as the scan advances. Cyan cells
 * were read, blue cells hold files that were found, red cells could not be read.
 * Drawn on a canvas: tens of thousands of cells stay cheap.
 */
export function SectorMap({
  fraction,
  hits,
  bad,
  running,
  cols = 96,
  rows = 18,
}: {
  fraction: number;
  hits: number[];
  bad: number[];
  running: boolean;
  cols?: number;
  rows?: number;
}) {
  const ref = useRef<HTMLCanvasElement>(null);

  useEffect(() => {
    const c = ref.current;
    if (!c) return;
    const dpr = window.devicePixelRatio || 1;
    const w = c.clientWidth;
    const h = c.clientHeight;
    c.width = w * dpr;
    c.height = h * dpr;
    const g = c.getContext("2d");
    if (!g) return;
    g.scale(dpr, dpr);
    const n = cols * rows;
    const gap = 2;
    const cw = (w - gap * (cols - 1)) / cols;
    const ch = (h - gap * (rows - 1)) / rows;
    const hitSet = new Set(hits.map((f) => Math.min(n - 1, Math.floor(f * n))));
    const badSet = new Set(bad.map((f) => Math.min(n - 1, Math.floor(f * n))));
    const done = Math.floor(Math.max(0, Math.min(1, fraction)) * n);
    for (let i = 0; i < n; i++) {
      const x = (i % cols) * (cw + gap);
      const y = Math.floor(i / cols) * (ch + gap);
      let color = "#242833";
      if (i < done) color = "rgba(34, 211, 238, 0.34)";
      if (hitSet.has(i)) color = "#3d7bff";
      if (badSet.has(i)) color = "#f2555a";
      g.fillStyle = color;
      g.fillRect(x, y, cw, ch);
    }
    if (running && done < n) {
      const x = (done % cols) * (cw + gap);
      const y = Math.floor(done / cols) * (ch + gap);
      g.fillStyle = "#22d3ee";
      g.fillRect(x, y, cw, ch);
    }
  }, [fraction, hits, bad, running, cols, rows]);

  return <canvas ref={ref} className={`block h-[190px] w-full ${running ? "" : ""}`} aria-hidden />;
}
