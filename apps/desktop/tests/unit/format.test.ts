import { describe, expect, it } from "vitest";
import { bytes, duration, eta, percent } from "../../src/lib/format";

describe("format", () => {
  it("bytes", () => {
    expect(bytes(512)).toBe("512 B");
    expect(bytes(1536)).toBe("1.50 KB");
    expect(bytes(64 * 1024 ** 3)).toBe("64.0 GB");
    expect(bytes(null)).toBe("—");
  });
  it("percent is clamped", () => {
    expect(percent(1.7)).toBe("100.0 %");
    expect(percent(0.123)).toBe("12.3 %");
  });
  it("eta is null when it cannot be estimated", () => {
    expect(eta(0, 100, 10)).toBeNull();
    expect(eta(50, 100, 0)).toBeNull();
    expect(eta(50, 150, 10)).toBe(10);
    expect(duration(3725)).toBe("1 h 2 min");
  });
});
