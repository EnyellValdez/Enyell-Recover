// A bootable USB stick (Rufus) has a big NTFS partition and a small FAT one. Files deleted
// from the small one do not show up when the big one is scanned, so an empty result on one
// volume must point at the drive's other volumes. The engine is replaced by a stand-in that
// exists only in this test; it answers like the real engine did for such a stick.

import { expect, test } from "@playwright/test";

test("an empty volume points at the other partitions of the same drive", async ({ page }) => {
  await page.addInitScript(() => {
    localStorage.setItem("er.lang", "es");
    const vol = (letter: string, label: string, fs: string, total: number, offset: number) => ({
      letter,
      label,
      filesystem: fs,
      total_bytes: total,
      free_bytes: total / 2,
      drive_type: "removable",
      disk_number: 2,
      offset_on_disk: offset,
      is_system: false,
    });
    const e = vol("E:\\", "CCCOMA_X64FRE_ES-ES_DV9", "NTFS", 15_726_501_888, 1_048_576);
    const f = vol("F:\\", "RUFUS_BOOT", "FAT", 1_064_448, 15_727_550_464);
    const session = {
      id: 7,
      created_unix: 1_796_570_000,
      updated_unix: 1_796_570_060,
      source: "E:",
      source_kind: "volume",
      mode: "quick",
      status: "completed",
      progress: 1,
      resume_offset: 0,
      files_found: 0,
      files_recovered: 0,
      bytes_scanned: 0,
      options_json: "{}",
    };
    const started: unknown[] = [];
    (window as any).__started = started;
    const answers: Record<string, (a: Record<string, any>) => unknown> = {
      app_info: () => ({ product: "ENYELL RECOVER 2026", version: "1.0.0", creator: "Enyell Valdez", company: "ENYELL STUDIOS", license: "Apache-2.0" }),
      system_info: () => ({
        capabilities: { os: "Windows 10", arch: "x86_64", elevated: true, support: "tested", raw_device_access: true, notes: [] },
        devices: [
          { index: 2, path: "\\\\.\\PhysicalDrive2", size: 15_728_640_000, sector_size: 512, model: "General USB", bus: "USB", removable: true, ssd: null, trim: null, volumes: [e, f], contains_system: false },
        ],
        volumes: [e, f],
      }),
      sessions: () => [session],
      session: () => session,
      stats: () => ({ sessions: 1, completed_sessions: 1, files_found: 0, files_recovered: 0, bytes_recovered: 0, last_session_unix: session.created_unix }),
      query_items: () => ({ items: [], total: 0, recoverable: true, earlier: false }),
      category_counts: () => [],
      live_scans: () => [],
      signatures: () => [],
      start_scan: ({ req }) => {
        started.push(req);
        return 8;
      },
      "plugin:event|listen": () => 1,
    };
    let cb = 0;
    (window as any).__TAURI_INTERNALS__ = {
      transformCallback: () => ++cb,
      invoke: async (cmd: string, args: Record<string, unknown> = {}) => (answers[cmd] ? answers[cmd](args) : null),
      metadata: { currentWindow: { label: "main" }, currentWebview: { label: "main" } },
    };
  });

  await page.goto("/");
  await page.getByRole("button", { name: "Abrir resultados" }).first().click();
  await expect(page.getByText("No hay archivos borrados en E:. Esta unidad tiene más particiones (F:).")).toBeVisible();
  await page.screenshot({ path: "test-results/screens/usb-other-partition.png" });

  await page.getByRole("button", { name: /Buscar en F:/ }).click();
  await expect.poll(() => page.evaluate(() => (window as any).__started)).toEqual([
    { source: "F:", mode: "quick", range: null, types: [], byte_level: false },
  ]);
});
