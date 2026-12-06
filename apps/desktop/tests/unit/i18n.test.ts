import { describe, expect, it } from "vitest";
import { en } from "../../src/i18n/en";
import { es } from "../../src/i18n/es";
import { translate } from "../../src/i18n";

describe("translations", () => {
  it("Spanish and English have exactly the same keys", () => {
    expect(Object.keys(es).sort()).toEqual(Object.keys(en).sort());
  });
  it("no empty strings", () => {
    for (const [k, v] of [...Object.entries(en), ...Object.entries(es)]) expect(v.trim(), k).not.toBe("");
  });
  it("placeholders match between languages", () => {
    const ph = (s: string) => (s.match(/\{\w+\}/g) ?? []).sort().join();
    for (const k of Object.keys(en) as (keyof typeof en)[]) expect(ph(es[k]), k).toBe(ph(en[k]));
  });
  it("interpolates variables", () => {
    expect(translate("en", "rc.doneFailed", { n: 3 })).toContain("3 files");
  });
  it("credits only ENYELL STUDIOS / Enyell Valdez", () => {
    const all = JSON.stringify([en, es]);
    expect(all).not.toMatch(/Angel/i);
  });
});
