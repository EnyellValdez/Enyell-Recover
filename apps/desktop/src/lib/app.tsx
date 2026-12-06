import { createContext, useCallback, useContext, useEffect, useMemo, useState, type ReactNode } from "react";
import { call, inDesktop, type SystemInfo } from "./api";

export type Page =
  | "dashboard"
  | "drives"
  | "recovery"
  | "recyclebin"
  | "recovered"
  | "history"
  | "deep"
  | "partitions"
  | "carving"
  | "imaging"
  | "health"
  | "integrity"
  | "metadata"
  | "reports"
  | "plugins"
  | "sessions"
  | "settings"
  | "about";

/** What the Recovery center should start with when opened from another page. */
export interface RecoveryIntent {
  source?: string;
  mode?: "quick" | "deep" | "carve";
  range?: [number, number];
  session?: number;
  /** Look only for files emptied from the Recycle Bin of `source`. */
  recycleBin?: boolean;
  nonce: number;
}

interface AppCtx {
  page: Page;
  go: (p: Page) => void;
  intent: RecoveryIntent | null;
  startRecovery: (i: Omit<RecoveryIntent, "nonce">) => void;
  system: SystemInfo | null;
  systemError: string | null;
  reloadSystem: () => void;
  activeScan: number | null;
  setActiveScan: (s: number | null) => void;
}

const Ctx = createContext<AppCtx | null>(null);

export function AppProvider({ children }: { children: ReactNode }) {
  const [page, setPage] = useState<Page>("dashboard");
  const [intent, setIntent] = useState<RecoveryIntent | null>(null);
  const [system, setSystem] = useState<SystemInfo | null>(null);
  const [systemError, setSystemError] = useState<string | null>(null);
  const [activeScan, setActiveScan] = useState<number | null>(null);

  const reloadSystem = useCallback(() => {
    if (!inDesktop) return;
    call<SystemInfo>("system_info")
      .then((s) => {
        setSystem(s);
        setSystemError(null);
      })
      .catch((e) => setSystemError(String(e.message ?? e)));
  }, []);
  useEffect(reloadSystem, [reloadSystem]);

  const value = useMemo<AppCtx>(
    () => ({
      page,
      go: setPage,
      intent,
      startRecovery: (i) => {
        setIntent({ ...i, nonce: Date.now() });
        setPage("recovery");
      },
      system,
      systemError,
      reloadSystem,
      activeScan,
      setActiveScan,
    }),
    [page, intent, system, systemError, reloadSystem, activeScan],
  );
  return <Ctx.Provider value={value}>{children}</Ctx.Provider>;
}

export function useApp(): AppCtx {
  const v = useContext(Ctx);
  if (!v) throw new Error("useApp outside AppProvider");
  return v;
}
