// The app draws its own title bar: the Windows one is turned off (`decorations: false`), so the
// window is one graphite surface. The strip is a drag region; double-click maximizes.

import { useEffect, useState } from "react";
import { inDesktop } from "../lib/api";
import { useI18n } from "../i18n";

type Win = Awaited<ReturnType<typeof getWindow>>;

async function getWindow() {
  const { getCurrentWindow } = await import("@tauri-apps/api/window");
  return getCurrentWindow();
}

export function TitleBar() {
  const { t } = useI18n();
  const [win, setWin] = useState<Win | null>(null);
  const [maximized, setMaximized] = useState(false);

  useEffect(() => {
    if (!inDesktop) return;
    let off: (() => void) | undefined;
    getWindow().then(async (w) => {
      setWin(w);
      setMaximized(await w.isMaximized());
      off = await w.onResized(async () => setMaximized(await w.isMaximized()));
    });
    return () => off?.();
  }, []);

  return (
    <div data-tauri-drag-region className="flex h-9 shrink-0 items-stretch justify-end">
      {win && (
        <div className="flex">
          <Control label={t("win.minimize")} onClick={() => win.minimize()}>
            <path d="M2.5 6.5h7" />
          </Control>
          <Control label={maximized ? t("win.restore") : t("win.maximize")} onClick={() => win.toggleMaximize()}>
            {maximized ? (
              <>
                <rect x="2.5" y="4" width="5.5" height="5.5" rx="1.2" />
                <path d="M4.5 4V3.2c0-.4.3-.7.7-.7h3.6c.4 0 .7.3.7.7v3.6c0 .4-.3.7-.7.7H8" />
              </>
            ) : (
              <rect x="2.5" y="2.5" width="7" height="7" rx="1.5" />
            )}
          </Control>
          <Control label={t("win.close")} danger onClick={() => win.close()}>
            <path d="M3 3l6 6M9 3l-6 6" />
          </Control>
        </div>
      )}
    </div>
  );
}

function Control({ label, danger, onClick, children }: { label: string; danger?: boolean; onClick: () => void; children: React.ReactNode }) {
  return (
    <button
      type="button"
      aria-label={label}
      title={label}
      onClick={onClick}
      className={`grid w-11 place-items-center text-mute transition-colors ${danger ? "hover:bg-bad hover:text-white" : "hover:bg-raised hover:text-ink"}`}
    >
      <svg width="12" height="12" viewBox="0 0 12 12" fill="none" stroke="currentColor" strokeWidth="1.2" strokeLinecap="round" strokeLinejoin="round" aria-hidden>
        {children}
      </svg>
    </button>
  );
}
