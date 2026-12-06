import type { Device } from "../lib/api";
import { bytes } from "../lib/format";

/**
 * A drive drawn to scale: each volume sits where it really is on the disk, filled by how much
 * of it is in use. Gaps are space that belongs to no volume (reserved or unallocated).
 */
export function DriveStrip({ device, selected, onPick }: { device: Device; selected?: string | null; onPick?: (letter: string) => void }) {
  const size = Math.max(1, device.size);
  const vols = device.volumes
    .filter((v) => v.offset_on_disk != null && v.total_bytes)
    .sort((a, b) => (a.offset_on_disk ?? 0) - (b.offset_on_disk ?? 0));

  return (
    <div>
      <div className="relative h-7 overflow-hidden rounded-[3px] bg-sunk" aria-hidden>
        {vols.map((v) => {
          const left = ((v.offset_on_disk ?? 0) / size) * 100;
          const width = Math.max(0.8, ((v.total_bytes ?? 0) / size) * 100);
          const used = v.total_bytes ? 1 - (v.free_bytes ?? 0) / v.total_bytes : 0;
          const letter = v.letter.slice(0, 2);
          const active = selected === letter;
          return (
            <div
              key={v.letter}
              className={`absolute inset-y-0 border-x border-base ${active ? "bg-volt/30" : "bg-raised"}`}
              style={{ left: `${left}%`, width: `${width}%` }}
            >
              <div className={`h-full ${active ? "bg-volt/45" : "bg-line-strong/70"}`} style={{ width: `${used * 100}%` }} />
              <span className="absolute inset-y-0 left-2 flex items-center text-[12px] font-semibold text-ink">{letter}</span>
            </div>
          );
        })}
      </div>
      <div className="relative mt-1.5 h-4 text-[11.5px] text-faint">
        <span className="tabular absolute left-0 font-mono">0</span>
        <span className="tabular absolute right-0 font-mono">{bytes(device.size)}</span>
      </div>
      {onPick && vols.length > 0 && <span className="sr-only">{vols.map((v) => v.letter).join(", ")}</span>}
    </div>
  );
}
