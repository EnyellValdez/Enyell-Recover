import type { ReactNode } from "react";
import { call, inDesktop } from "../lib/api";
import { useApp, type Page } from "../lib/app";
import { useI18n, type Key } from "../i18n";
import { TitleBar } from "./TitleBar";
import { UpdateBar } from "./Updates";

const groups: { title: Key; items: [Page, Key][] }[] = [
  {
    title: "nav.overview",
    items: [
      ["dashboard", "nav.dashboard"],
      ["drives", "nav.drives"],
      ["recovery", "nav.recovery"],
      ["recyclebin", "nav.recycle"],
      ["recovered", "nav.recovered"],
      ["history", "nav.history"],
    ],
  },
  {
    title: "nav.advanced",
    items: [
      ["deep", "nav.deep"],
      ["partitions", "nav.partitions"],
      ["carving", "nav.carving"],
      ["imaging", "nav.imaging"],
      ["health", "nav.health"],
      ["integrity", "nav.integrity"],
      ["metadata", "nav.metadata"],
    ],
  },
  {
    title: "nav.management",
    items: [
      ["reports", "nav.reports"],
      ["plugins", "nav.plugins"],
      ["sessions", "nav.sessions"],
      ["settings", "nav.settings"],
      ["about", "nav.about"],
    ],
  },
];

export function Shell({ children }: { children: ReactNode }) {
  const { page, go, system, activeScan } = useApp();
  const { t } = useI18n();
  const elevated = system?.capabilities.elevated;

  return (
    <div className="flex h-full">
      <nav aria-label="Main" className="flex w-[236px] shrink-0 flex-col bg-sunk">
        <div data-tauri-drag-region className="flex items-center gap-3 px-5 pt-5 pb-7">
          <img src="/logo.png" alt="" className="h-9 w-9" />
          <div className="leading-none">
            <div className="text-[14px] font-bold tracking-[0.06em] text-ink">ENYELL RECOVER</div>
            <div className="mt-1 font-mono text-[11px] text-faint">2026</div>
          </div>
        </div>
        <div className="flex-1 overflow-y-auto px-5 pb-4">
          {groups.map((g) => (
            <div key={g.title} className="mb-6">
              <div className="pb-2 text-[12px] text-faint">{t(g.title)}</div>
              <div className="border-l border-line">
                {g.items.map(([p, k]) => {
                  const active = page === p;
                  return (
                    <button
                      key={p}
                      type="button"
                      onClick={() => go(p)}
                      aria-current={active ? "page" : undefined}
                      className={`relative -ml-px flex h-[30px] w-full items-center border-l-2 pl-3.5 text-left text-[13.5px] transition-colors ${
                        active ? "border-volt font-medium text-ink" : "border-transparent text-mute hover:border-line-strong hover:text-ink"
                      }`}
                    >
                      {t(k)}
                      {p === "recovery" && activeScan !== null && (
                        <span className="scan-head ml-auto h-1.5 w-1.5 rounded-full bg-scan" title={t("shell.scanRunning")} />
                      )}
                    </button>
                  );
                })}
              </div>
            </div>
          ))}
        </div>
        <div className="px-5 py-4 text-[12.5px]">
          {!inDesktop ? (
            <span className="text-warn">{t("shell.browserTitle")}</span>
          ) : elevated ? (
            <span className="flex items-center gap-2 text-ok">
              <span className="h-1.5 w-1.5 rounded-full bg-ok" aria-hidden />
              {t("shell.admin")}
            </span>
          ) : (
            <div>
              <span className="flex items-center gap-2 text-mute">
                <span className="h-1.5 w-1.5 rounded-full border border-mute" aria-hidden />
                {t("shell.standard")}
              </span>
              <button
                type="button"
                title={t("shell.elevateHint")}
                onClick={() => call("relaunch_elevated").catch((e) => alert(e.message))}
                className="mt-1.5 text-volt-hi hover:underline"
              >
                {t("shell.elevate")}
              </button>
            </div>
          )}
        </div>
      </nav>
      <main className="flex min-w-0 flex-1 flex-col">
        <TitleBar />
        <div className="min-h-0 flex-1 overflow-y-auto">
          <UpdateBar />
          <div className="mx-auto max-w-[1120px] px-12 pt-4 pb-16">{children}</div>
        </div>
      </main>
    </div>
  );
}
