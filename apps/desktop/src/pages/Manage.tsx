import { useEffect, useState } from "react";
import { call, openPath, openRepository, pickFolder, pickSave, type AppInfo, type LogEntry, type Session } from "../lib/api";
import { useApp } from "../lib/app";
import { useCommand } from "../lib/hooks";
import { date } from "../lib/format";
import { useI18n, type Lang } from "../i18n";
import { Button, Empty, ErrorText, Field, Mono, Notice, PageHeader, Panel, Section, Status, inputCls } from "../components/ui";
import { SessionTable } from "./Overview";
import { UpdateCheck } from "../components/Updates";

// ------------------------------------------------------------------ reports & logs

export function Reports() {
  const { t, lang } = useI18n();
  const sessions = useCommand<Session[]>("sessions", { limit: 500 });
  const [sel, setSel] = useState<number | null>(null);
  const logs = useCommand<LogEntry[]>("logs", { session: sel, limit: 1000 }, [sel]);
  const [saved, setSaved] = useState<string | null>(null);
  const [err, setErr] = useState<unknown>(null);

  async function exportAs(format: "html" | "csv" | "json") {
    if (sel === null) return;
    setErr(null);
    try {
      const p = await pickSave(`enyell-recover-session-${sel}.${format}`, [{ name: format.toUpperCase(), extensions: [format] }]);
      if (!p) return;
      setSaved(await call<string>("export_session", { id: sel, format, path: p }));
    } catch (e) {
      setErr(e);
    }
  }

  return (
    <div>
      <PageHeader title={t("rep.title")} lead={t("rep.lead")} />
      <div className="mb-5 flex flex-wrap items-center gap-2">
        <select className={`${inputCls} w-auto min-w-[320px]`} value={sel ?? ""} onChange={(e) => { setSaved(null); setSel(e.target.value ? Number(e.target.value) : null); }} aria-label={t("rep.session")}>
          <option value="">{t("rep.allSessions")}</option>
          {sessions.data?.map((s) => (
            <option key={s.id} value={s.id}>
              #{s.id}  {date(s.created_unix, lang)}  {s.source} ({s.mode})
            </option>
          ))}
        </select>
        <Button disabled={sel === null} onClick={() => exportAs("html")}>{t("rep.html")}</Button>
        <Button disabled={sel === null} onClick={() => exportAs("csv")}>{t("rep.csv")}</Button>
        <Button disabled={sel === null} onClick={() => exportAs("json")}>{t("rep.json")}</Button>
        <Button variant="ghost" onClick={logs.reload}>{t("c.refresh")}</Button>
      </div>
      <ErrorText error={err ?? logs.error} />
      {saved && (
        <div className="mb-4">
          <Notice tone="ok">
            {t("rep.saved")}: <Mono>{saved}</Mono>{" "}
            <button className="text-volt-hi hover:underline" onClick={() => openPath(saved)}>{t("c.open")}</button>
          </Notice>
        </div>
      )}
      {logs.data && logs.data.length === 0 && <Empty>{t("rep.noLogs")}</Empty>}
      {logs.data && logs.data.length > 0 && (
        <Panel className="overflow-hidden">
          <table className="w-full text-[13px]">
            <thead className="border-b border-line text-left text-[12px] text-mute">
              <tr>
                <th className="w-44 px-4 py-2 font-medium">{t("c.date")}</th>
                <th className="w-20 px-2 py-2 font-medium">{t("rep.session")}</th>
                <th className="w-24 px-2 py-2 font-medium">{t("rep.level")}</th>
                <th className="px-2 py-2 font-medium">{t("rep.message")}</th>
              </tr>
            </thead>
            <tbody>
              {logs.data.map((l) => (
                <tr key={l.id} className="border-b border-line/50 last:border-0">
                  <td className="tabular px-4 py-1.5 text-mute">{date(l.at_unix, lang)}</td>
                  <td className="tabular px-2 py-1.5 text-mute">{l.session_id ?? "—"}</td>
                  <td className={`px-2 py-1.5 ${l.level === "error" ? "text-bad" : l.level === "warning" ? "text-warn" : "text-mute"}`}>{l.level}</td>
                  <td className="selectable px-2 py-1.5">{l.message}</td>
                </tr>
              ))}
            </tbody>
          </table>
        </Panel>
      )}
    </div>
  );
}

// ------------------------------------------------------------------ plugins

interface PluginList {
  directory: string;
  plugins: { info: { id: string; name: string; version: string; author: string; description: string; path?: string | null; sha256: string; signature_ids: string[] }; enabled: boolean }[];
  errors: { file: string; error: string }[];
}

export function Plugins() {
  const { t } = useI18n();
  const p = useCommand<PluginList>("plugins");
  return (
    <div>
      <PageHeader
        title={t("pl.title")}
        lead={t("pl.lead")}
        actions={
          <>
            {p.data && <Button onClick={() => openPath(p.data!.directory)}>{t("pl.openFolder")}</Button>}
            <Button onClick={p.reload}>{t("c.refresh")}</Button>
          </>
        }
      />
      <ErrorText error={p.error} />
      {p.data && (
        <>
          <p className="mb-4 text-[13px] text-mute">
            {t("pl.folder")}: <Mono>{p.data.directory}</Mono>
          </p>
          {p.data.plugins.length === 0 && <Empty>{t("pl.none")}</Empty>}
          <div className="divide-y divide-line border-y border-line">
            {p.data.plugins.map(({ info, enabled }) => (
              <div key={info.id} className="flex items-start justify-between gap-4 py-4">
                <div className="min-w-0">
                  <div className="font-semibold">
                    {info.name} <span className="text-[12.5px] font-normal text-mute">v{info.version}{info.author ? `, ${t("pl.by")} ${info.author}` : ""}</span>
                  </div>
                  {info.description && <p className="mt-0.5 text-[13px] text-mute">{info.description}</p>}
                  <div className="mt-1.5 text-[12.5px] text-faint">
                    {t("pl.signatures")}: {info.signature_ids.join(", ")}
                  </div>
                  <div className="mt-0.5 truncate text-[12px] text-faint">
                    SHA-256 <Mono>{info.sha256}</Mono>
                  </div>
                </div>
                <label className="flex shrink-0 items-center gap-2 text-[13px]">
                  <input
                    type="checkbox"
                    role="switch"
                    checked={enabled}
                    className="accent-[#2f6bff]"
                    onChange={(e) => call("set_plugin_enabled", { id: info.id, enabled: e.target.checked }).then(p.reload)}
                  />
                  {enabled ? t("pl.enabled") : t("pl.disabled")}
                </label>
              </div>
            ))}
          </div>
          {p.data.errors.length > 0 && (
            <Section title={t("pl.invalid")}>
              <div className="space-y-2">
                {p.data.errors.map((e) => (
                  <Notice key={e.file} tone="bad">
                    <Mono>{e.file}</Mono>: {e.error}
                  </Notice>
                ))}
              </div>
            </Section>
          )}
        </>
      )}
    </div>
  );
}

// ------------------------------------------------------------------ sessions

interface Live {
  session: number;
  source: string;
  running: boolean;
  paused: boolean;
}

export function Sessions() {
  const { t } = useI18n();
  const { startRecovery } = useApp();
  const live = useCommand<Live[]>("live_scans");
  const all = useCommand<Session[]>("sessions", { limit: 500 });
  useEffect(() => {
    const h = setInterval(live.reload, 2000);
    return () => clearInterval(h);
  }, [live.reload]);
  const interrupted = (all.data ?? []).filter((s) => s.status === "interrupted" || s.status === "failed");
  const options = (s: Session) => {
    try {
      return JSON.parse(s.options_json) as { source?: string; range?: [number, number] | null };
    } catch {
      return {};
    }
  };
  return (
    <div>
      <PageHeader title={t("ses.title")} lead={t("ses.lead")} actions={<Button onClick={() => { live.reload(); all.reload(); }}>{t("c.refresh")}</Button>} />
      <Section title={t("ses.live")}>
        <ErrorText error={live.error} />
        {live.data && live.data.filter((l) => l.running).length === 0 && <Empty>{t("ses.none")}</Empty>}
        <div className="space-y-2">
          {live.data
            ?.filter((l) => l.running)
            .map((l) => (
              <Panel key={l.session} className="flex items-center gap-4 px-4 py-3">
                <span className="tabular text-mute">#{l.session}</span>
                <span className="flex-1 truncate">{l.source}</span>
                <Status s={l.paused ? "paused" : "running"} />
                {l.paused ? (
                  <Button onClick={() => call("resume_scan", { session: l.session }).then(live.reload)}>{t("c.resume")}</Button>
                ) : (
                  <Button onClick={() => call("pause_scan", { session: l.session }).then(live.reload)}>{t("c.pause")}</Button>
                )}
                <Button variant="danger" onClick={() => call("cancel_task", { id: `scan:${l.session}` }).then(live.reload)}>{t("c.cancel")}</Button>
                <Button onClick={() => startRecovery({ session: l.session })}>{t("ses.open")}</Button>
              </Panel>
            ))}
        </div>
      </Section>
      {interrupted.length > 0 && (
        <Section title={t("ses.interrupted")}>
          <SessionTable
            sessions={interrupted}
            actions={(s) => {
              const o = options(s);
              return o.source ? (
                <button className="text-[12.5px] text-volt-hi hover:underline" onClick={() => startRecovery({ source: o.source, mode: s.mode as "quick", range: o.range ?? undefined })}>
                  {t("ses.rerun")}
                </button>
              ) : null;
            }}
          />
        </Section>
      )}
    </div>
  );
}

// ------------------------------------------------------------------ settings

export function Settings() {
  const { t, lang, setLang } = useI18n();
  const info = useCommand<AppInfo>("app_info");
  const [dest, setDest] = useState("");
  const [saved, setSaved] = useState(false);
  const [autoUpdate, setAutoUpdate] = useState(true);
  useEffect(() => {
    call<string | null>("get_setting", { key: "default_destination" }).then((d) => d && setDest(d)).catch(() => {});
    call<string | null>("get_setting", { key: "auto_update" }).then((v) => setAutoUpdate(v !== "false")).catch(() => {});
  }, []);
  const save = (v: string) => {
    setDest(v);
    call("set_setting", { key: "default_destination", value: v }).then(() => {
      setSaved(true);
      setTimeout(() => setSaved(false), 1500);
    });
  };
  return (
    <div>
      <PageHeader title={t("set.title")} />
      <div className="max-w-[640px] space-y-7">
        <Field label={t("set.language")} group>
          <div className="flex gap-2">
            {(["es", "en"] as Lang[]).map((l) => (
              <Button key={l} variant={lang === l ? "primary" : "secondary"} onClick={() => setLang(l)} aria-pressed={lang === l}>
                {l === "es" ? "Español" : "English"}
              </Button>
            ))}
          </div>
        </Field>
        <Field label={t("set.destination")} hint={t("set.destinationHint")}>
          <div className="flex gap-2">
            <input className={inputCls} value={dest} onChange={(e) => setDest(e.target.value)} onBlur={(e) => save(e.target.value)} />
            <Button onClick={() => pickFolder().then((p) => p && save(p))}>{t("c.browse")}</Button>
          </div>
          {saved && <span className="mt-1 block text-[12.5px] text-ok">{t("set.saved")}</span>}
        </Field>
        <Field label={t("upd.autoLabel")} hint={t("upd.hint")} group>
          <label className="flex cursor-pointer items-center gap-3 text-[13.5px]">
            <input
              type="checkbox"
              role="switch"
              checked={autoUpdate}
              className="accent-[#2f6bff]"
              onChange={(e) => {
                setAutoUpdate(e.target.checked);
                call("set_setting", { key: "auto_update", value: e.target.checked ? "true" : "false" }).catch(() => {});
              }}
            />
            {t("upd.auto")}
          </label>
          <div className="mt-3">
            <UpdateCheck />
          </div>
        </Field>
        <Field label={t("set.data")} hint={t("set.dataHint")} group>
          <div className="flex items-center gap-3">
            <Mono className="text-mute">{info.data?.data_dir ?? "—"}</Mono>
            {info.data && <Button variant="ghost" onClick={() => openPath(info.data!.data_dir)}>{t("c.openFolder")}</Button>}
          </div>
        </Field>
      </div>
    </div>
  );
}

// ------------------------------------------------------------------ about

export function About() {
  const { t } = useI18n();
  const info = useCommand<AppInfo>("app_info");
  const facts: [string, string][] = [
    [t("ab.version"), info.data?.version ?? "—"],
    [t("ab.created"), "Enyell Valdez"],
    [t("ab.developed"), "ENYELL STUDIOS"],
    [t("ab.license"), "Apache-2.0"],
  ];
  return (
    <div className="max-w-[760px]">
      <div className="mb-10 flex items-center gap-5">
        <img src="/logo.png" alt="ENYELL RECOVER" className="h-24 w-24" />
        <div>
          <h1 className="text-[26px] leading-tight font-semibold tracking-[-0.015em]">ENYELL RECOVER 2026</h1>
          <p className="mt-1 text-mute">{t("ab.lead")}</p>
        </div>
      </div>

      <dl className="mb-8 grid grid-cols-4 gap-6 border-y border-line py-5">
        {facts.map(([k, v]) => (
          <div key={k}>
            <dt className="text-[12px] text-mute">{k}</dt>
            <dd className="mt-1 text-[14px] font-medium text-ink">{v}</dd>
          </div>
        ))}
      </dl>

      <div className="mb-11 flex flex-wrap gap-2">
        <Button variant="primary" onClick={() => openRepository()}>
          <GitHubMark />
          {t("ab.viewSource")}
        </Button>
        <Button onClick={() => openRepository("/issues")}>{t("ab.reportIssue")}</Button>
      </div>

      <Section title={t("upd.title")}>
        <UpdateCheck />
        <p className="mt-3 max-w-[64ch] text-[13px] text-mute">{t("upd.hint")}</p>
      </Section>

      <Section title={t("ab.principles")}>
        <ul className="space-y-2.5 text-[14px]">
          {(["ab.p1", "ab.p2", "ab.p3", "ab.p4"] as const).map((k) => (
            <li key={k} className="flex gap-3">
              <span className="mt-[9px] h-px w-3 shrink-0 bg-line-strong" aria-hidden />
              {t(k)}
            </li>
          ))}
        </ul>
      </Section>

      <Notice>{t("ab.honesty")}</Notice>
      <p className="mt-10 text-[12.5px] text-faint">{t("ab.credits")}</p>
    </div>
  );
}

function GitHubMark() {
  return (
    <svg width="16" height="16" viewBox="0 0 16 16" fill="currentColor" aria-hidden>
      <path d="M8 0C3.58 0 0 3.58 0 8c0 3.54 2.29 6.53 5.47 7.59.4.07.55-.17.55-.38 0-.19-.01-.82-.01-1.49-2.01.37-2.53-.49-2.69-.94-.09-.23-.48-.94-.82-1.13-.28-.15-.68-.52-.01-.53.63-.01 1.08.58 1.23.82.72 1.21 1.87.87 2.33.66.07-.52.28-.87.51-1.07-1.78-.2-3.64-.89-3.64-3.95 0-.87.31-1.59.82-2.15-.08-.2-.36-1.02.08-2.12 0 0 .67-.21 2.2.82.64-.18 1.32-.27 2-.27.68 0 1.36.09 2 .27 1.53-1.04 2.2-.82 2.2-.82.44 1.1.16 1.92.08 2.12.51.56.82 1.27.82 2.15 0 3.07-1.87 3.75-3.65 3.95.29.25.54.73.54 1.48 0 1.07-.01 1.93-.01 2.2 0 .21.15.46.55.38A8.013 8.013 0 0 0 16 8c0-4.42-3.58-8-8-8Z" />
    </svg>
  );
}
