import { useState } from "react";
import { call, pickFile, pickFolder, pickSave, revealPath, type Signature } from "../lib/api";
import { useApp } from "../lib/app";
import { useCommand, useTask } from "../lib/hooks";
import { bytes, date, duration, eta, number, percent, rate } from "../lib/format";
import { useI18n, type Key } from "../i18n";
import { driveHealth, type Verdict } from "../lib/health";
import { Button, CopyText, Empty, ErrorText, Field, KV, Meta, Mono, Notice, PageHeader, Panel, Progress, Quality, Section, inputCls } from "../components/ui";

/** A source picker shared by the tools: volume letter, disk:N or an image file. */
function SourcePicker({ value, onChange }: { value: string; onChange: (s: string) => void }) {
  const { t } = useI18n();
  const { system } = useApp();
  return (
    <div className="flex gap-2">
      <select className={inputCls} value={value} onChange={(e) => onChange(e.target.value)} aria-label={t("c.source")}>
        <option value="">—</option>
        {system?.devices.map((d) => (
          <option key={`d${d.index}`} value={`disk:${d.index}`}>
            {t("c.disk")} {d.index}: {d.model ?? ""} ({bytes(d.size)})
          </option>
        ))}
        {system?.volumes.map((v) => (
          <option key={v.letter} value={v.letter.slice(0, 2)}>
            {v.letter.slice(0, 2)} {v.label ?? ""} ({v.filesystem ?? "?"})
          </option>
        ))}
        {value && !value.startsWith("disk:") && value.length > 3 && <option value={value}>{value}</option>}
      </select>
      <Button onClick={() => pickFile().then((p) => p && onChange(p))}>{t("c.image")}…</Button>
    </div>
  );
}

function TaskBar({ done, total, bps, label, onCancel }: { done: number; total: number; bps?: number; label: string; onCancel: () => void }) {
  const { t } = useI18n();
  return (
    <div className="space-y-2.5 py-2">
      <div className="flex items-baseline justify-between gap-4 text-[13px]">
        <span>{label}</span>
        <Meta className="tabular font-mono">
          <span className="text-ink">{percent(done / Math.max(1, total))}</span>
          <span>{bytes(done)} / {bytes(total)}</span>
          {bps ? <span>{rate(bps)}</span> : ""}
          {bps ? <span>{t("c.remaining")} {duration(eta(done, total, bps))}</span> : ""}
        </Meta>
      </div>
      <Progress value={done / Math.max(1, total)} />
      <Button variant="danger" onClick={onCancel}>
        {t("c.cancel")}
      </Button>
    </div>
  );
}

// ------------------------------------------------------------------ deep scan & carving

export function DeepScan() {
  const { t } = useI18n();
  const { startRecovery } = useApp();
  const [src, setSrc] = useState("");
  return (
    <div>
      <PageHeader title={t("deep.title")} lead={t("deep.lead")} />
      <Panel className="max-w-[640px] space-y-4 p-5">
        <Field label={t("c.source")}>
          <SourcePicker value={src} onChange={setSrc} />
        </Field>
        <Button variant="primary" disabled={!src} onClick={() => startRecovery({ source: src, mode: "deep" })}>
          {t("c.next")}
        </Button>
      </Panel>
    </div>
  );
}

export function Carving() {
  const { t } = useI18n();
  const { startRecovery } = useApp();
  const [src, setSrc] = useState("");
  const sigs = useCommand<Signature[]>("signatures");
  const groups = new Map<string, Signature[]>();
  sigs.data?.forEach((s) => groups.set(s.category, [...(groups.get(s.category) ?? []), s]));
  return (
    <div>
      <PageHeader title={t("carve.title")} lead={t("carve.lead")} />
      <Panel className="mb-8 max-w-[640px] space-y-4 p-5">
        <Field label={t("c.source")}>
          <SourcePicker value={src} onChange={setSrc} />
        </Field>
        <Button variant="primary" disabled={!src} onClick={() => startRecovery({ source: src, mode: "carve" })}>
          {t("c.next")}
        </Button>
      </Panel>
      <Section title={t("carve.supported")}>
        <ErrorText error={sigs.error} />
        <div className="grid grid-cols-2 gap-x-8 gap-y-5 lg:grid-cols-4">
          {[...groups.entries()].map(([cat, list]) => (
            <div key={cat}>
              <div className="mb-1.5 text-[13px] font-medium">{t(`cat.${cat === "image" ? "images" : cat === "document" ? "documents" : cat === "video" ? "videos" : cat === "archive" ? "archives" : cat === "database" ? "databases" : cat === "executable" ? "executables" : cat}` as Key)}</div>
              <ul className="space-y-0.5 text-[13px] text-mute">
                {list.map((s) => (
                  <li key={s.id}>
                    <span className="text-ink">.{s.extension}</span> {s.name}
                  </li>
                ))}
              </ul>
            </div>
          ))}
        </div>
      </Section>
    </div>
  );
}

// ------------------------------------------------------------------ partitions

interface LostReport {
  candidates: { offset: number; filesystem: { kind: string; total_bytes: number; label?: string | null; cluster_size: number }; confidence: string; evidence: string[]; matches_known: boolean }[];
  unreadable_ranges: [number, number][];
  cancelled: boolean;
}

export function Partitions() {
  const { t } = useI18n();
  const { startRecovery } = useApp();
  const [src, setSrc] = useState("");
  const task = useTask<LostReport>();
  const rep = task.result?.result;
  return (
    <div>
      <PageHeader title={t("part.title")} lead={t("part.lead")} />
      <Panel className="mb-6 max-w-[640px] space-y-4 p-5">
        <Field label={t("c.source")}>
          <SourcePicker value={src} onChange={setSrc} />
        </Field>
        <Button variant="primary" disabled={!src || task.running} onClick={() => task.start("lost_partitions", { source: src })}>
          {t("part.search")}
        </Button>
      </Panel>
      <ErrorText error={task.error ?? (task.result?.error ? new Error(task.result.error) : null)} />
      {task.running && task.progress && (
        <TaskBar label={t("part.searching")} done={task.progress.done} total={task.progress.total} onCancel={task.cancel} />
      )}
      {rep && rep.candidates.length === 0 && <Empty>{t("part.none")}</Empty>}
      {rep && rep.candidates.length > 0 && (
        <div className="divide-y divide-line border-y border-line">
          {rep.candidates.map((c) => (
            <div key={c.offset} className="py-4">
              <div className="flex items-start justify-between gap-4">
                <div>
                  <div className="font-semibold">
                    {c.filesystem.kind} <span className="tabular font-mono font-normal text-mute">{bytes(c.filesystem.total_bytes)}</span>
                    {c.filesystem.label ? <span className="ml-2 font-normal text-mute">{c.filesystem.label}</span> : ""}
                    <span className={`ml-3 text-[12.5px] ${c.matches_known ? "text-mute" : "text-warn"}`}>{c.matches_known ? t("part.known") : t("part.lost")}</span>
                  </div>
                  <Meta className="mt-0.5">
                    <span>{t("part.at")} <Mono>{c.offset}</Mono></span>
                    <span>{t("part.confidence")}: {t(`part.conf.${c.confidence.toLowerCase()}` as Key)}</span>
                  </Meta>
                  <ul className="mt-2 list-disc pl-5 text-[12.5px] text-faint">
                    {c.evidence.map((e) => (
                      <li key={e}>{e}</li>
                    ))}
                  </ul>
                </div>
                <Button onClick={() => startRecovery({ source: src, mode: "quick", range: [c.offset, c.filesystem.total_bytes] })}>{t("part.scanThis")}</Button>
              </div>
            </div>
          ))}
        </div>
      )}
    </div>
  );
}

// ------------------------------------------------------------------ imaging

interface ImagingReport {
  image: string;
  map: string;
  bytes: number;
  resumed_from: number;
  bad_ranges: [number, number][];
  bad_bytes: number;
  sha256?: string | null;
  completed: boolean;
  cancelled: boolean;
}

export function Imaging() {
  const { t } = useI18n();
  const [src, setSrc] = useState("");
  const [dest, setDest] = useState("");
  const task = useTask<ImagingReport>();
  const verify = useTask<{ matches: boolean; sha256: string }>();
  const detail = (() => {
    try {
      return JSON.parse(task.progress?.detail ?? "{}") as { bad_bytes?: number; bps?: number };
    } catch {
      return {};
    }
  })();
  const r = task.result?.result;
  return (
    <div>
      <PageHeader title={t("img.title")} lead={t("img.lead")} />
      <Panel className="mb-6 max-w-[720px] space-y-4 p-5">
        <Field label={t("c.source")}>
          <SourcePicker value={src} onChange={setSrc} />
        </Field>
        <Field label={t("img.dest")}>
          <div className="flex gap-2">
            <input className={inputCls} value={dest} onChange={(e) => setDest(e.target.value)} aria-label={t("img.dest")} />
            <Button onClick={() => pickSave("disk.img", [{ name: "Raw image", extensions: ["img"] }]).then((p) => p && setDest(p))}>{t("c.browse")}</Button>
          </div>
        </Field>
        <Button variant="primary" disabled={!src || !dest || task.running} onClick={() => task.start("start_imaging", { source: src, dest })}>
          {t("img.create")}
        </Button>
      </Panel>
      <ErrorText error={task.error ?? (task.result?.error ? new Error(task.result.error) : null)} />
      {task.running && task.progress && (
        <div className="max-w-[720px] space-y-2">
          <TaskBar label={t("img.creating")} done={task.progress.done} total={task.progress.total} bps={detail.bps} onCancel={task.cancel} />
          {!!detail.bad_bytes && <div className="text-[12.5px] text-bad">{t("img.bad")}: {bytes(detail.bad_bytes)}</div>}
        </div>
      )}
      {r && (
        <Panel className="max-w-[720px] p-5">
          <Notice tone={r.completed ? (r.bad_bytes ? "warn" : "ok") : "warn"}>{r.completed ? t("img.done") : t("img.notDone")}</Notice>
          <dl className="mt-3 text-[13px]">
            <KV k={t("img.dest")} v={<Mono>{r.image}</Mono>} />
            <KV k={t("img.map")} v={<Mono>{r.map}</Mono>} />
            <KV k={t("img.bad")} v={`${bytes(r.bad_bytes)} (${r.bad_ranges.length})`} />
            {r.sha256 && <KV k="SHA-256" v={<span className="flex items-center gap-2"><Mono>{r.sha256}</Mono><CopyText text={r.sha256} /></span>} />}
          </dl>
          <Button className="mt-3" onClick={() => revealPath(r.image)}>{t("c.openFolder")}</Button>
        </Panel>
      )}

      <Section title={t("img.verify")}>
        <p className="mb-3 text-[13px] text-mute">{t("img.verifyHint")}</p>
        <Button disabled={verify.running} onClick={() => pickFile([{ name: "Images", extensions: ["img", "dd", "raw", "bin", "vhd"] }]).then((p) => p && verify.start("verify_image", { path: p }))}>
          {t("img.verify")}
        </Button>
        {verify.running && verify.progress && (
          <div className="mt-3 max-w-[720px]">
            <TaskBar label={t("int.hashing")} done={verify.progress.done} total={verify.progress.total} onCancel={verify.cancel} />
          </div>
        )}
        {verify.result && (
          <div className="mt-3 max-w-[720px]">
            {verify.result.error ? (
              <ErrorText error={new Error(verify.result.error)} />
            ) : (
              <Notice tone={verify.result.result.matches ? "ok" : "bad"}>
                {verify.result.result.matches ? t("img.verifyOk") : t("img.verifyBad")}
                <div className="mt-1">
                  <Mono>{verify.result.result.sha256}</Mono>
                </div>
              </Notice>
            )}
          </div>
        )}
      </Section>
    </div>
  );
}

// ------------------------------------------------------------------ health

const verdictCls: Record<Verdict, string> = { ok: "text-ok", watch: "text-warn", bad: "text-bad", unknown: "text-mute" };
const verdictTone: Record<Verdict, "ok" | "warn" | "bad" | "info"> = { ok: "ok", watch: "warn", bad: "bad", unknown: "info" };

export function Health() {
  const { t, lang } = useI18n();
  const { system, systemError, reloadSystem } = useApp();
  return (
    <div>
      <PageHeader title={t("hl.title")} lead={t("hl.lead")} actions={<Button onClick={reloadSystem}>{t("c.refresh")}</Button>} />
      <ErrorText error={systemError ? new Error(systemError) : null} />
      <div className="grid gap-x-12 gap-y-10 lg:grid-cols-2">
        {system?.devices.map((d) => {
          const h = d.health;
          const { verdict, reasons } = driveHealth(d);
          return (
            <section key={d.index} className="border-t border-line-strong pt-4">
              <div className="flex items-baseline justify-between gap-4">
                <span className="truncate font-semibold">{d.model ?? `${t("c.disk")} ${d.index}`}</span>
                <span className="tabular shrink-0 text-mute">{bytes(d.size)}</span>
              </div>
              <div className={`mt-1 text-[22px] font-semibold ${verdictCls[verdict]}`}>{t(`hl.v.${verdict}` as Key)}</div>
              <dl className="mt-2 text-[13px]">
                {h ? (
                  <>
                    <KV k={t("hl.lifeUsed")} v={<span className="tabular">{h.percentage_used} %</span>} />
                    <KV k={t("hl.spare")} v={<span className="tabular">{t("hl.spareOf", { n: h.available_spare, m: h.spare_threshold })}</span>} />
                    <KV k={t("hl.temp")} v={<span className={`tabular ${h.temperature_c >= 70 ? "text-warn" : ""}`}>{h.temperature_c} °C</span>} />
                    <KV k={t("hl.mediaErrors")} v={<span className={`tabular ${h.media_errors > 0 ? "text-warn" : ""}`}>{number(h.media_errors, lang)}</span>} />
                    <KV k={t("hl.hours")} v={<span className="tabular">{number(h.power_on_hours, lang)} h</span>} />
                    <KV k={t("hl.written")} v={<span className="tabular">{bytes(h.data_written_bytes)}</span>} />
                    <KV k={t("hl.read")} v={<span className="tabular">{bytes(h.data_read_bytes)}</span>} />
                    <KV k={t("hl.unsafe")} v={<span className="tabular">{number(h.unsafe_shutdowns, lang)}</span>} />
                  </>
                ) : (
                  <KV
                    k={t("hl.prediction")}
                    v={
                      d.failure_predicted === true ? (
                        <span className="text-bad">{t("hl.predictBad")}</span>
                      ) : d.failure_predicted === false ? (
                        <span className="text-ok">{t("hl.predictOk")}</span>
                      ) : (
                        <span className="text-mute">{t("hl.predictNa")}</span>
                      )
                    }
                  />
                )}
                <KV k={t("hl.media")} v={`${d.ssd === true ? t("drv.ssd") : d.ssd === false ? t("drv.hdd") : t("c.unknown")}${d.trim ? `, ${t("drv.trim")}` : ""}`} />
                <KV k={t("hl.bus")} v={d.bus} />
                <KV k={t("hl.sector")} v={`${d.sector_size} B`} />
                {d.serial && <KV k="Serial" v={<Mono>{d.serial}</Mono>} />}
                {d.revision && <KV k="Firmware" v={<Mono>{d.revision}</Mono>} />}
              </dl>
              <div className="mt-3 space-y-2">
                <Notice tone={verdictTone[verdict]}>
                  {reasons.length > 0 && (
                    <ul className="mb-1 space-y-1">
                      {reasons.map(([k, p]) => (
                        <li key={k}>{t(k, p)}</li>
                      ))}
                    </ul>
                  )}
                  {t(`hl.advice.${verdict}` as Key)}
                </Notice>
                {d.ssd && d.trim && (
                  <p className="text-[12.5px] leading-relaxed text-mute">
                    <span className="text-ink">{t("hl.deleted")}:</span> {t("hl.adviceSsd")}
                  </p>
                )}
              </div>
            </section>
          );
        })}
      </div>
    </div>
  );
}

// ------------------------------------------------------------------ integrity

interface DupResult {
  files_scanned: number;
  groups: { sha256: string; size: number; files: string[] }[];
}

export function Integrity() {
  const { t, lang } = useI18n();
  const hash = useTask<{ path: string; sha256: string; bytes: number }>();
  const dups = useTask<DupResult>();
  const [expected, setExpected] = useState("");
  const h = hash.result?.result;
  const exp = expected.trim().toLowerCase();
  return (
    <div>
      <PageHeader title={t("int.title")} lead={t("int.lead")} />
      <Section title={t("int.hash")}>
        <Panel className="max-w-[760px] space-y-4 p-5">
          <Button disabled={hash.running} onClick={() => pickFile().then((p) => p && hash.start("hash_file", { path: p }))}>
            {t("md.pick")}
          </Button>
          {hash.running && hash.progress && <TaskBar label={t("int.hashing")} done={hash.progress.done} total={hash.progress.total} onCancel={hash.cancel} />}
          <ErrorText error={hash.error ?? (hash.result?.error ? new Error(hash.result.error) : null)} />
          {h && (
            <dl className="text-[13px]">
              <KV k={t("c.path")} v={<Mono>{h.path}</Mono>} />
              <KV k={t("c.size")} v={bytes(h.bytes)} />
              <KV k="SHA-256" v={<span className="flex items-center gap-2"><Mono>{h.sha256}</Mono><CopyText text={h.sha256} /></span>} />
            </dl>
          )}
          <Field label={t("int.compare")}>
            <input className={`${inputCls} font-mono`} value={expected} onChange={(e) => setExpected(e.target.value)} spellCheck={false} />
          </Field>
          {h && exp.length === 64 && <Notice tone={exp === h.sha256 ? "ok" : "bad"}>{exp === h.sha256 ? t("int.match") : t("int.noMatch")}</Notice>}
        </Panel>
      </Section>
      <Section title={t("int.dups")}>
        <p className="mb-3 text-[13px] text-mute">{t("int.dupsHint")}</p>
        <Button disabled={dups.running} onClick={() => pickFolder().then((p) => p && dups.start("find_duplicates", { folder: p }))}>
          {t("rc.chooseFolder")}
        </Button>
        {dups.running && dups.progress && (
          <div className="mt-3 max-w-[760px]">
            <div className="space-y-2.5 py-2">
              <Progress value={dups.progress.done / Math.max(1, dups.progress.total)} />
              <div className="tabular text-[12.5px] text-mute">
                {number(dups.progress.done, lang)} / {number(dups.progress.total, lang)}
              </div>
              <Button variant="danger" onClick={dups.cancel}>{t("c.cancel")}</Button>
            </div>
          </div>
        )}
        {dups.result && (
          <div className="mt-4 space-y-3">
            {dups.result.result.groups.length === 0 ? (
              <Empty>{t("int.dupsNone")}</Empty>
            ) : (
              <>
                <p className="text-[13px] text-mute">{t("int.dupsSummary", { groups: number(dups.result.result.groups.length, lang), files: number(dups.result.result.files_scanned, lang) })}</p>
                {dups.result.result.groups.slice(0, 300).map((g) => (
                  <div key={g.sha256} className="border-t border-line pt-3">
                    <div className="flex justify-between text-[12.5px] text-mute">
                      <Mono>{g.sha256.slice(0, 16)}…</Mono>
                      <Meta>
                        <span>{g.files.length} {t("int.copies")}</span>
                        <span className="tabular font-mono">{bytes(g.size)}</span>
                      </Meta>
                    </div>
                    <ul className="mt-1.5 space-y-0.5 text-[13px]">
                      {g.files.map((f) => (
                        <li key={f} className="truncate">
                          <button className="hover:text-volt-hi" onClick={() => revealPath(f)} title={f}>
                            {f}
                          </button>
                        </li>
                      ))}
                    </ul>
                  </div>
                ))}
              </>
            )}
          </div>
        )}
      </Section>
    </div>
  );
}

// ------------------------------------------------------------------ metadata

interface FileAnalysis {
  path: string;
  size: number;
  extension: string;
  created?: number | null;
  modified?: number | null;
  accessed?: number | null;
  readonly: boolean;
  detected?: { signature: string; type: string; extension: string; integrity: string; length: number; note?: string | null; trailing_bytes: number } | null;
  extension_mismatch?: boolean | null;
}

export function Metadata() {
  const { t, lang } = useI18n();
  const [res, setRes] = useState<FileAnalysis | null>(null);
  const [err, setErr] = useState<unknown>(null);
  const [busy, setBusy] = useState(false);
  async function pick() {
    setErr(null);
    try {
      const p = await pickFile();
      if (!p) return;
      setBusy(true);
      setRes(await call<FileAnalysis>("analyze_file", { path: p }));
    } catch (e) {
      setErr(e);
    } finally {
      setBusy(false);
    }
  }
  return (
    <div>
      <PageHeader title={t("md.title")} lead={t("md.lead")} />
      <Button onClick={pick} disabled={busy}>
        {t("md.pick")}
      </Button>
      <div className="mt-4 max-w-[760px] space-y-4">
        <ErrorText error={err} />
        {res && (
          <Panel className="p-5">
            <Mono className="text-mute">{res.path}</Mono>
            <dl className="mt-3 text-[13px]">
              <KV k={t("c.size")} v={`${bytes(res.size)} (${number(res.size, lang)} B)`} />
              <KV k={t("md.extension")} v={res.extension ? `.${res.extension}` : "—"} />
              <KV k={t("md.detected")} v={res.detected ? `${res.detected.type} (.${res.detected.extension})` : <span className="text-mute">{t("md.notDetected")}</span>} />
              {res.detected && <KV k={t("md.structure")} v={<Quality q={res.detected.integrity} />} />}
              {res.detected && res.detected.trailing_bytes > 0 && <KV k={t("md.trailing")} v={bytes(res.detected.trailing_bytes)} />}
              <KV k={t("md.created")} v={date(res.created, lang)} />
              <KV k={t("md.modified")} v={date(res.modified, lang)} />
              <KV k={t("md.accessed")} v={date(res.accessed, lang)} />
            </dl>
            {res.extension_mismatch != null && (
              <div className="mt-3">
                <Notice tone={res.extension_mismatch ? "warn" : "ok"}>{res.extension_mismatch ? t("md.mismatch") : t("md.consistent")}</Notice>
              </div>
            )}
            {res.detected?.note && <p className="mt-2 text-[12.5px] text-faint">{res.detected.note}</p>}
          </Panel>
        )}
      </div>
    </div>
  );
}
