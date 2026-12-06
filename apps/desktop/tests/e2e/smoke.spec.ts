import { expect, test } from "@playwright/test";

test("shell, navigation and language switch work in the browser preview", async ({ page }) => {
  await page.goto("/");
  await page.evaluate(() => localStorage.setItem("er.lang", "es"));
  await page.reload();
  await expect(page.getByRole("heading", { name: "Recupera tus archivos" })).toBeVisible();
  // No engine in a browser: the app must say so instead of showing data.
  await expect(page.getByRole("navigation", { name: "Main" }).getByText("Vista en navegador")).toBeVisible();

  const nav = page.getByRole("navigation", { name: "Main" });
  await nav.getByRole("button", { name: "Centro de recuperación" }).click();
  await expect(page.getByRole("heading", { name: "¿Dónde estaban los archivos?" })).toBeVisible();

  await nav.getByRole("button", { name: "Configuración" }).click();
  await page.getByRole("button", { name: "English", exact: true }).click();
  await expect(nav.getByRole("button", { name: "Settings" })).toHaveAttribute("aria-current", "page");

  await nav.getByRole("button", { name: "About" }).click();
  await expect(page.getByText("Created by Enyell Valdez. Developed by ENYELL STUDIOS.", { exact: false })).toBeVisible();
  await page.screenshot({ path: "test-results/about.png" });
});
