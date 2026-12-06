import { describe, expect, it } from "vitest";
import type { Device, NvmeHealth } from "../../src/lib/api";
import { driveHealth } from "../../src/lib/health";

const nvme = (h: Partial<NvmeHealth> = {}): NvmeHealth => ({
  critical_warning: 0,
  temperature_c: 40,
  available_spare: 100,
  spare_threshold: 10,
  percentage_used: 5,
  data_read_bytes: 0,
  data_written_bytes: 0,
  power_on_hours: 1000,
  power_cycles: 100,
  unsafe_shutdowns: 3,
  media_errors: 0,
  error_log_entries: 900,
  ...h,
});
const drive = (d: Partial<Device>): Device => ({ index: 0, path: "", size: 1, sector_size: 512, bus: "NVMe", removable: false, volumes: [], contains_system: false, ...d });

describe("drive health verdict", () => {
  it("is healthy when the drive reports nothing wrong (error-log entries alone do not count)", () => {
    expect(driveHealth(drive({ health: nvme() }))).toEqual({ verdict: "ok", reasons: [] });
  });
  it("asks for attention on integrity errors, wear and heat", () => {
    const r = driveHealth(drive({ health: nvme({ media_errors: 64, percentage_used: 85, temperature_c: 74 }) }));
    expect(r.verdict).toBe("watch");
    expect(r.reasons.map(([k]) => k)).toEqual(["hl.r.media", "hl.r.worn", "hl.r.hot"]);
    expect(r.reasons[0][1]).toEqual({ n: 64 });
  });
  it("is failing when the critical warning says so", () => {
    expect(driveHealth(drive({ health: nvme({ critical_warning: 0b0100 }) })).verdict).toBe("bad");
    expect(driveHealth(drive({ health: nvme({ critical_warning: 0b1000 }) })).verdict).toBe("bad");
    expect(driveHealth(drive({ health: nvme({ critical_warning: 0b0010 }) })).verdict).toBe("watch");
  });
  it("uses the Windows flag without a health log, and says so when there is none", () => {
    expect(driveHealth(drive({ bus: "SATA", failure_predicted: true })).verdict).toBe("bad");
    expect(driveHealth(drive({ bus: "SATA", failure_predicted: false })).verdict).toBe("ok");
    expect(driveHealth(drive({ bus: "USB" })).verdict).toBe("unknown");
  });
});
