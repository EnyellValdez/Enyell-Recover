// In-app updates. A new version is published as a GitHub release of
// EnyellValdez/Enyell-Recover; the updater reads its latest.json, checks the installer's
// signature against the public key built into the app, and only then installs it.

import { createContext, useCallback, useContext, useEffect, useMemo, useRef, useState, type ReactNode } from "react";
import type { Update } from "@tauri-apps/plugin-updater";
import { call, inDesktop } from "../lib/api";
import { useApp } from "../lib/app";
import { useI18n } from "../i18n";
import { Button } from "./ui";

type State =
  | { kind: "idle" }
  | { kind: "checking" }
  | { kind: "latest" }
  | { kind: "available"; version: string; notes: string }
  | { kind: "downloading"; got: number; total: number | null }
  | { kind: "installing" }
  | { kind: "error"; message: string };

interface Updates {
  state: State;
  dismissed: boolean;
  check: () => Promise<void>;
  install: () => Promise<void>;
  dismiss: () => void;
}

const Ctx = createContext<Updates | null>(null);

export function UpdatesProvider({ children }: { children: ReactNode }) {
  const [state, setState] = useState<State>({ kind: "idle" });
  const [dismissed, setDismissed] = useState(false);
  const update = useRef<Update | null>(null);

  const check = useCallback(async () => {
    if (!inDesktop) return;
    setState({ kind: "checking" });
    try {
      const { check } = await import("@tauri-apps/plugin-updater");
      const u = await check();
      update.current = u;
      if (u) {
        setDismissed(false);
        setState({ kind: "available", version: u.version, notes: u.body ?? "" });
      } else {
        setState({ kind: "latest" });
      }
    } catch (e) {
      setState({ kind: "error", message: (e as Error)?.message ?? String(e) });
    }
  }, []);

  const install = useCallback(async () => {
    const u = update.current;
    if (!u) return;
    let got = 0;
    let total: number | null = null;
    try {
      setState({ kind: "downloading", got, total });
      await u.downloadAndInstall((ev) => {
        if (ev.event === "Started") total = ev.data.contentLength ?? null;
        if (ev.event === "Progress") got += ev.data.chunkLength;
        if (ev.event === "Finished") setState({ kind: "installing" });
        else setState({ kind: "downloading", got, total });
      });
      setState({ kind: "installing" });
      const { relaunch } = await import("@tauri-apps/plugin-process");
      await relaunch();
    } catch (e) {
      setState({ kind: "error", message: (e as Error)?.message ?? String(e) });
    }
  }, []);

  // Check once at start-up unless the user turned it off.
  useEffect(() => {
    if (!inDesktop) return;
    call<string | null>("get_setting", { key: "auto_update" })
      .then((v) => {
        if (v !== "false") check();
      })
      .catch(() => check());
  }, [check]);

  const value = useMemo(() => ({ state, dismissed, check, install, dismiss: () => setDismissed(true) }), [state, dismissed, check, install]);
  return <Ctx.Provider value={value}>{children}</Ctx.Provider>;
}

export function useUpdates(): Updates {
  const v = useContext(Ctx);
  if (!v) throw new Error("useUpdates outside UpdatesProvider");
  return v;
}

function pct(got: number, total: number | null) {
  return total ? `${Math.round((got / total) * 100)} %` : "";
}

/** Bar shown above every page when a new version is published. */
export function UpdateBar() {
  const { state, dismissed, install, dismiss } = useUpdates();
  const { activeScan } = useApp();
  const { t } = useI18n();
  const [showNotes, setShowNotes] = useState(false);
  if (dismissed) return null;
  if (state.kind !== "available" && state.kind !== "downloading" && state.kind !== "installing") return null;

  return (
    <div role="status" className="border-b border-volt/40 bg-volt/[0.08]">
      <div className="mx-auto flex max-w-[1120px] items-center gap-4 px-12 py-2.5 text-[13.5px]">
        <span className="h-2 w-2 shrink-0 rounded-full bg-volt" aria-hidden />
        <div className="min-w-0 flex-1">
          {state.kind === "available" && t("upd.available", { v: state.version })}
          {state.kind === "downloading" && t("upd.downloading", { p: pct(state.got, state.total) })}
          {state.kind === "installing" && t("upd.restarting")}
          {state.kind === "available" && activeScan !== null && <span className="ml-3 text-warn">{t("upd.scanBusy")}</span>}
        </div>
        {state.kind === "available" && (
          <>
            {state.notes && (
              <button type="button" className="text-volt-hi hover:underline" onClick={() => setShowNotes((s) => !s)}>
                {t("upd.notes")}
              </button>
            )}
            <Button variant="ghost" className="h-8" onClick={dismiss}>
              {t("upd.later")}
            </Button>
            <Button variant="primary" className="h-8" disabled={activeScan !== null} onClick={install}>
              {t("upd.install")}
            </Button>
          </>
        )}
      </div>
      {showNotes && state.kind === "available" && (
        <div className="mx-auto max-w-[1120px] px-12 pb-3">
          <pre className="selectable max-h-48 overflow-auto font-sans text-[13px] whitespace-pre-wrap text-mute">{state.notes}</pre>
        </div>
      )}
    </div>
  );
}

/** "Check for updates" control with its current status, for About and Settings. */
export function UpdateCheck() {
  const { state, check, install } = useUpdates();
  const { activeScan } = useApp();
  const { t } = useI18n();
  const busy = state.kind === "checking" || state.kind === "downloading" || state.kind === "installing";
  return (
    <div className="flex flex-wrap items-center gap-4">
      {state.kind === "available" ? (
        <Button variant="primary" disabled={activeScan !== null} onClick={install}>
          {t("upd.install")}
        </Button>
      ) : (
        <Button disabled={busy || !inDesktop} onClick={check}>
          {t("upd.check")}
        </Button>
      )}
      <span className={`text-[13px] ${state.kind === "error" ? "text-bad" : "text-mute"}`}>
        {state.kind === "checking" && t("upd.checking")}
        {state.kind === "latest" && t("upd.latest")}
        {state.kind === "available" && t("upd.available", { v: state.version })}
        {state.kind === "downloading" && t("upd.downloading", { p: pct(state.got, state.total) })}
        {state.kind === "installing" && t("upd.restarting")}
        {state.kind === "error" && t("upd.failed", { e: state.message })}
      </span>
    </div>
  );
}
