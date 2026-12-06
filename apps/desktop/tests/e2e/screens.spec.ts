// Visual review: renders every page with REAL engine output (see fixtures/make.mjs) and saves
// a screenshot of each to test-results/screens/. The stand-in below only replays that output;
// it exists in the tests and is never part of the app. Skipped when the fixture is missing.

import { existsSync, readFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";
import { test, type Page } from "@playwright/test";

const fixture = join(dirname(fileURLToPath(import.meta.url)), "fixtures", "engine.json");

async function withEngine(page: Page, lang: "es" | "en") {
  const data = JSON.parse(readFileSync(fixture, "utf8"));
  await page.addInitScript(
    ({ data, lang }) => {
      localStorage.setItem("er.lang", lang);
      const items = data.items as { category: string; deleted: boolean; name: string; path: string; size: number }[];
      const answers: Record<string, (a: Record<string, any>) => unknown> = {
        app_info: () => ({
          product: "ENYELL RECOVER 2026",
          tagline: "Advanced Data Recovery Engine",
          version: "0.9.0",
          creator: "Enyell Valdez",
          company: "ENYELL STUDIOS",
          license: "Apache-2.0",
          repository: "https://github.com/EnyellValdez/Enyell-Recover",
          data_dir: "%LOCALAPPDATA%\\EnyellRecover",
          plugin_dir: "%LOCALAPPDATA%\\EnyellRecover\\plugins",
        }),
        system_info: () => data.system,
        signatures: () => data.signatures,
        plugins: () => data.plugins,
        analyze_source: () => data.analysis,
        sessions: () => data.sessions,
        session: () => data.sessions[0],
        stats: () => ({
          sessions: data.sessions.length,
          completed_sessions: data.sessions.length,
          files_found: items.filter((i) => i.deleted).length,
          files_recovered: 0,
          bytes_recovered: 0,
          last_session_unix: data.sessions[0].created_unix,
        }),
        query_items: ({ query }) => {
          let list = items.slice();
          if (query.category) list = list.filter((i) => i.category === query.category);
          if (query.deleted_only) list = list.filter((i) => i.deleted);
          if (query.search) list = list.filter((i) => i.path.toLowerCase().includes(String(query.search).toLowerCase()));
          return { items: list.slice(query.offset ?? 0, (query.offset ?? 0) + (query.limit ?? 200)), total: list.length, recoverable: true, earlier: true };
        },
        category_counts: () => {
          const m = new Map<string, number>();
          for (const i of items) m.set(i.category, (m.get(i.category) ?? 0) + 1);
          return [...m.entries()];
        },
        check_destination: () => ({ ok: true, free_bytes: 1_200_000_000_000 }),
        live_scans: () => [],
        recovered_files: () => [],
        logs: () => [],
        get_setting: () => null,
        "plugin:event|listen": () => 1,
      };
      let cb = 0;
      (window as any).__TAURI_INTERNALS__ = {
        transformCallback: () => ++cb,
        invoke: async (cmd: string, args: Record<string, unknown> = {}) => {
          const f = answers[cmd];
          return f ? f(args) : null;
        },
        metadata: { currentWindow: { label: "main" }, currentWebview: { label: "main" } },
      };
    },
    { data, lang },
  );
}

const pages: [string, string][] = [
  ["dashboard", "Panel"],
  ["drives", "Unidades y dispositivos"],
  ["recovery", "Centro de recuperación"],
  ["recyclebin", "Papelera de reciclaje"],
  ["health", "Salud del disco"],
  ["deep", "Escaneo profundo"],
  ["carving", "Recuperación por firmas"],
  ["imaging", "Imagen de disco"],
  ["plugins", "Plugins"],
  ["settings", "Configuración"],
  ["about", "Acerca de"],
];

test.describe("screens", () => {
  test.skip(!existsSync(fixture), "run tests/e2e/fixtures/make.mjs first");

  test("every page with real engine data", async ({ page }) => {
    await withEngine(page, "es");
    await page.goto("/");
    const nav = page.getByRole("navigation", { name: "Main" });
    for (const [id, label] of pages) {
      await nav.getByRole("button", { name: label, exact: true }).click();
      await page.waitForTimeout(250);
      await page.screenshot({ path: `test-results/screens/${id}.png` });
    }
    // Results of a finished session, as opened from the history.
    await nav.getByRole("button", { name: "Panel", exact: true }).click();
    await page.getByRole("button", { name: "Abrir resultados" }).first().click();
    await page.waitForTimeout(400);
    await page.screenshot({ path: "test-results/screens/results.png" });
    // Analysis step for a source.
    await nav.getByRole("button", { name: "Centro de recuperación", exact: true }).click();
    await page.getByRole("button", { name: "Nueva recuperación" }).click();
    await page.getByRole("button", { name: /Toda la unidad/ }).first().click();
    await page.waitForTimeout(400);
    await page.screenshot({ path: "test-results/screens/analysis.png" });
  });
});
