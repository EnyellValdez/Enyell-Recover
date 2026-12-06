import { call, inDesktop, openPath, revealPath, type RecoveredFile, type Session, type Stats } from "../lib/api";
import { useApp } from "../lib/app";
import { useCommand } from "../lib/hooks";
import { bytes, date, number } from "../lib/format";
import { useI18n, type Key } from "../i18n";
import { DriveStrip } from "../components/DriveStrip";
import { Button, Empty, ErrorText, Meta, Mono, Notice, PageHeader, Section, Status } from "../components/ui";

// ------------------------------------------------------------------ dashboard

export function Dashboard() {
  const { t, lang } = useI18n();
  const { go, system, startRecovery } = useApp();
  const stats = useCommand<Stats>("stats");
  const sessions = useCommand<Session[]>("sessions", { limit: 6 });
  const interrupted = (sessions.data ?? []).filter((s) => s.status === "interrupted");
  const caps = system?.capabilities;

  return (
    <div>
      <div className="mb-12 grid grid-cols-[minmax(0,1fr)_260px] items-end gap-12">
        <div>
          <h1 className="text-[38px] leading-[1.05] font-semibold tracking-[-0.025em]">{t("dash.title")}</h1>
          <p className="mt-4 max-w-[54ch] text-[15.5px] leading-relaxed text-mute">{t("dash.lead")}</p>
          <div className="mt-7 flex gap-2">
            <Button variant="primary" className="h-10 px-5 text-[14px]" onClick={() => startRecovery({})}>
              {t("dash.start")}
            </Button>
            <Button className="h-10" onClick={() => go("drives")}>
              {t("nav.drives")}
            </Button>
          </div>
        </div>
        <div className="border-l border-line pl-5 text-[13px]">
          <div className="text-[12px] text-faint">{t("dash.system")}</div>
          {caps ? (
            <>
              <div className="mt-1.5 text-[14px] font-medium">
                {caps.os} {caps.display_version ?? ""}
              </div>
              <div className="mt-0.5 text-mute">
                {caps.build ? t("drv.build", { n: caps.build }) : ""} {caps.arch}
              </div>
              <div className="mt-0.5 text-mute">{t(`sup.${caps.support}` as Key)}</div>
              <div className={`mt-2 ${caps.elevated ? "text-ok" : "text-mute"}`}>{caps.elevated ? t("shell.admin") : t("shell.standard")}</div>
            </>
          ) : (
            <div className="mt-1.5 text-mute">{inDesktop ? t("c.loading") : t("shell.browserTitle")}</div>
          )}
        </div>
      </div>

      <div className="mb-11 space-y-3">
        <Notice tone="warn">{t("dash.stopUsing")}</Notice>
        {!inDesktop && <Notice>{t("shell.browserBody")}</Notice>}
      </div>

      <Section title={t("dash.history")}>
        <ErrorText error={inDesktop ? stats.error : null} />
        {stats.data && stats.data.sessions > 0 ? (
          <dl className="grid grid-cols-3 gap-10 border-t border-line pt-5">
            {(
              [
                [number(stats.data.sessions, lang), t("dash.sessions")],
                [number(stats.data.files_found, lang), t("dash.itemsFound")],
                [number(stats.data.files_recovered, lang), t("dash.filesRecovered"), stats.data.files_recovered ? bytes(stats.data.bytes_recovered) : null],
              ] as [string, string, string | null][]
            ).map(([v, l, extra]) => (
              <div key={l}>
                <dd className="tabular text-[30px] leading-none font-semibold tracking-[-0.02em]">{v}</dd>
                <dt className="mt-2 text-[13px] text-mute">
                  {l}
                  {extra && <span className="ml-2 text-faint">{extra}</span>}
                </dt>
              </div>
            ))}
          </dl>
        ) : (
          <Empty>{t("dash.noHistory")}</Empty>
        )}
      </Section>

      {interrupted.length > 0 && (
        <Section title={t("dash.interrupted")}>
          <p className="mb-3 text-[13px] text-mute">{t("dash.interruptedHint")}</p>
          <SessionTable sessions={interrupted} />
        </Section>
      )}

      {(sessions.data?.length ?? 0) > 0 && (
        <Section
          title={t("dash.recent")}
          aside={
            <button className="text-[13px] text-volt-hi hover:underline" onClick={() => go("history")}>
              {t("nav.history")}
            </button>
          }
        >
          <SessionTable sessions={sessions.data ?? []} />
        </Section>
      )}
    </div>
  );
}

const modeKey: Record<string, Key> = { quick: "rc.quick", deep: "rc.deep", carve: "rc.carve", imaging: "nav.imaging" };

export function SessionTable({ sessions, actions }: { sessions: Session[]; actions?: (s: Session) => React.ReactNode }) {
  const { t, lang } = useI18n();
  const { startRecovery } = useApp();
  const mode = (m: string) => (modeKey[m] ? t(modeKey[m]) : m);
  return (
    <table className="data-table">
      <thead>
        <tr>
          <th className="w-12">#</th>
          <th>{t("c.date")}</th>
          <th>{t("c.source")}</th>
          <th>{t("c.mode")}</th>
          <th>{t("c.status")}</th>
          <th className="text-right">{t("c.found")}</th>
          <th className="text-right">{t("c.recovered")}</th>
          <th />
        </tr>
      </thead>
      <tbody>
        {sessions.map((s) => (
          <tr key={s.id}>
            <td className="tabular text-faint">{s.id}</td>
            <td className="tabular text-mute">{date(s.created_unix, lang)}</td>
            <td className="max-w-[280px] truncate" title={s.source}>
              {s.source}
            </td>
            <td className="text-mute">{mode(s.mode)}</td>
            <td>
              <Status s={s.status} />
            </td>
            <td className="tabular text-right">{number(s.files_found, lang)}</td>
            <td className="tabular text-right">{number(s.files_recovered, lang)}</td>
            <td className="text-right whitespace-nowrap">
              {actions ? (
                actions(s)
              ) : s.mode !== "imaging" ? (
                <button className="text-[13px] text-volt-hi hover:underline" onClick={() => startRecovery({ session: s.id })}>
                  {t("ses.open")}
                </button>
              ) : null}
            </td>
          </tr>
        ))}
      </tbody>
    </table>
  );
}

// ------------------------------------------------------------------ drives

export function Drives() {
  const { t } = useI18n();
  const { system, systemError, reloadSystem, startRecovery } = useApp();
  return (
    <div>
      <PageHeader title={t("drv.title")} lead={t("drv.lead")} actions={<Button onClick={reloadSystem}>{t("c.refresh")}</Button>} />
      <ErrorText error={!inDesktop ? new Error("engine-unavailable") : systemError ? new Error(systemError) : null} />
      <div className="space-y-12">
        {system?.devices.map((d) => {
          const warnings: Key[] = [];
          if (d.failure_predicted) warnings.push("drv.warnFailing");
          if (d.contains_system) warnings.push("drv.warnSystem");
          if (d.ssd && d.trim) warnings.push("drv.warnTrim");
          return (
            <section key={d.index} aria-label={d.model ?? `${t("c.disk")} ${d.index}`}>
              <div className="mb-4 flex items-end justify-between gap-6">
                <div className="min-w-0">
                  <h2 className="truncate text-[17px] font-semibold">{d.model ?? `${t("c.disk")} ${d.index}`}</h2>
                  <Meta className="mt-1">
                    <span>
                      {t("c.disk")} {d.index}
                    </span>
                    <span>{d.bus}</span>
                    <span>{d.ssd === true ? t("drv.ssd") : d.ssd === false ? t("drv.hdd") : t("c.unknown")}</span>
                    {d.trim ? <span>{t("drv.trim")}</span> : ""}
                    {d.removable ? <span>{t("drv.removable")}</span> : ""}
                    <span>{t("drv.sector", { n: d.sector_size })}</span>
                  </Meta>
                </div>
                <div className="flex shrink-0 items-center gap-5">
                  <span className="tabular text-[17px] font-semibold">{bytes(d.size)}</span>
                  <Button onClick={() => startRecovery({ source: `disk:${d.index}` })}>{t("drv.recoverHere")}</Button>
                </div>
              </div>

              <DriveStrip device={d} />

              {warnings.length > 0 && (
                <ul className="mt-4 space-y-1.5">
                  {warnings.map((w) => (
                    <li key={w} className={`flex gap-2.5 text-[13px] ${w === "drv.warnFailing" ? "text-bad" : "text-ink"}`}>
                      <span className={`mt-[7px] h-1.5 w-1.5 shrink-0 rounded-full ${w === "drv.warnFailing" ? "bg-bad" : "bg-warn"}`} aria-hidden />
                      {t(w)}
                    </li>
                  ))}
                </ul>
              )}

              {d.volumes.length > 0 && (
                <table className="data-table mt-5">
                  <tbody>
                    {d.volumes.map((v) => (
                      <tr key={v.letter}>
                        <td className="w-14 font-semibold">{v.letter.slice(0, 2)}</td>
                        <td className="w-20 text-mute">{v.filesystem ?? "—"}</td>
                        <td className="truncate">{v.label ?? <span className="text-faint">—</span>}</td>
                        <td className="tabular text-right text-mute">{t("drv.freeOf", { f: bytes(v.free_bytes), t: bytes(v.total_bytes) })}</td>
                        <td className="w-48 text-right">
                          <button className="text-[13px] text-volt-hi hover:underline" onClick={() => startRecovery({ source: v.letter.slice(0, 2) })}>
                            {t("drv.recoverVolume")}
                          </button>
                        </td>
                      </tr>
                    ))}
                  </tbody>
                </table>
              )}
            </section>
          );
        })}
        {system && system.devices.length === 0 && <Empty>{t("drv.none")}</Empty>}
      </div>
    </div>
  );
}

// ------------------------------------------------------------------ history & recovered

export function History() {
  const { t } = useI18n();
  const s = useCommand<Session[]>("sessions", { limit: 500 });
  return (
    <div>
      <PageHeader title={t("his.title")} lead={t("his.lead")} actions={<Button onClick={s.reload}>{t("c.refresh")}</Button>} />
      <ErrorText error={s.error} />
      {s.data && s.data.length === 0 && <Empty>{t("his.none")}</Empty>}
      {s.data && s.data.length > 0 && (
        <SessionTable
          sessions={s.data}
          actions={(x) => <HistoryActions s={x} reload={s.reload} />}
        />
      )}
    </div>
  );
}

function HistoryActions({ s, reload }: { s: Session; reload: () => void }) {
  const { t } = useI18n();
  const { startRecovery } = useApp();
  return (
    <span className="inline-flex gap-3">
      {s.mode !== "imaging" && (
        <button className="text-[13px] text-volt-hi hover:underline" onClick={() => startRecovery({ session: s.id })}>
          {t("ses.open")}
        </button>
      )}
      {s.destination && (
        <button className="text-[13px] text-volt-hi hover:underline" onClick={() => openPath(s.destination!)}>
          {t("c.openFolder")}
        </button>
      )}
      <button
        className="text-[13px] text-mute hover:text-bad"
        onClick={() => call("delete_session", { id: s.id }).then(reload).catch((e) => alert(e.message))}
      >
        {t("c.delete")}
      </button>
    </span>
  );
}

export function Recovered() {
  const { t, lang } = useI18n();
  const r = useCommand<RecoveredFile[]>("recovered_files", { limit: 2000 });
  return (
    <div>
      <PageHeader title={t("rec.title")} lead={t("rec.lead")} actions={<Button onClick={r.reload}>{t("c.refresh")}</Button>} />
      <ErrorText error={r.error} />
      {r.data && r.data.length === 0 && <Empty>{t("rec.none")}</Empty>}
      {r.data && r.data.length > 0 && (
          <table className="data-table table-fixed">
            <thead>
              <tr>
                <th>{t("c.path")}</th>
                <th className="w-24 text-right">{t("c.size")}</th>
                <th className="w-[300px]">SHA-256</th>
                <th className="w-40">{t("c.date")}</th>
                <th className="w-20" />
              </tr>
            </thead>
            <tbody>
              {r.data.map((f) => (
                <tr key={f.id}>
                  <td className="truncate" title={f.output}>
                    {f.output}
                  </td>
                  <td className="tabular text-right text-mute">{bytes(f.bytes)}</td>
                  <td className="truncate" title={f.sha256}>
                    <Mono className="text-mute">{f.sha256}</Mono>
                  </td>
                  <td className="tabular text-mute">{date(f.at_unix, lang)}</td>
                  <td className="text-right">
                    <button className="text-[13px] text-volt-hi hover:underline" onClick={() => revealPath(f.output).catch(() => {})}>
                      {t("c.open")}
                    </button>
                  </td>
                </tr>
              ))}
            </tbody>
          </table>
      )}
    </div>
  );
}
