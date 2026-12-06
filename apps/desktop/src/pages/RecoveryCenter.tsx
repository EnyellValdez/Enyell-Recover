import { useEffect, useMemo, useRef, useState } from "react";
import { call, inDesktop, on, pickFile, pickFolder, openPath, type Analysis, type DestinationCheck, type FoundItem, type Preview, type ScanDone, type ScanProgress, type Session, type Signature } from "../lib/api";
import { useApp } from "../lib/app";
import { useTask } from "../lib/hooks";
import { bytes, date, duration, eta, number, percent, rate } from "../lib/format";
import { useI18n, type Key } from "../i18n";
import { Button, Empty, ErrorText, Meta, Mono, Notice, PageHeader, Panel, Progress, Quality, inputCls, selectCls } from "../components/ui";
import { SectorMap } from "../components/SectorMap";
import { DriveStrip } from "../components/DriveStrip";

type Step = "source" | "analysis" | "mode" | "scan" | "results" | "recover";
type Mode = "quick" | "deep" | "carve";
const STEPS: Step[] = ["source", "analysis", "mode", "scan", "results", "recover"];
const PAGE = 200;
const CATS = ["images", "documents", "videos", "audio", "archives", "databases", "executables", "other"];

export default function RecoveryCenter() {
  const { t, lang } = useI18n();
  const { intent, setActiveScan } = useApp();
  const [step, setStep] = useState<Step>("source");
  const [source, setSource] = useState("");
  const [analysis, setAnalysis] = useState<Analysis | null>(null);
  const [analysisErr, setAnalysisErr] = useState<unknown>(null);
  const [mode, setMode] = useState<Mode>("quick");
  const [range, setRange] = useState<[number, number] | null>(null);
  const [types, setTypes] = useState<string[]>([]);
  const [byteLevel, setByteLevel] = useState(false);
  const [sigs, setSigs] = useState<Signature[]>([]);
  const [session, setSession] = useState<number | null>(null);
  const [startErr, setStartErr] = useState<unknown>(null);
  const [recycleOnly, setRecycleOnly] = useState(false);

  // ---- intents from other pages
  useEffect(() => {
    if (!intent) return;
    setRecycleOnly(!!intent.recycleBin);
    if (intent.session) {
      setSession(intent.session);
      setStep("results");
      return;
    }
    if (intent.recycleBin && intent.source) {
      // Files emptied from a Recycle Bin: a quick metadata scan of the whole volume.
      setSource(intent.source);
      setMode("quick");
      setRange(null);
      start({ source: intent.source, mode: "quick", range: null });
      return;
    }
    if (intent.mode) setMode(intent.mode);
    setRange(intent.range ?? null);
    if (intent.source) choose(intent.source, !!intent.range);
    else setStep("source");
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [intent?.nonce]);

  useEffect(() => {
    call<Signature[]>("signatures").then(setSigs).catch(() => {});
  }, []);

  function choose(src: string, skipToMode = false) {
    setSource(src);
    setAnalysis(null);
    setAnalysisErr(null);
    setStep(skipToMode ? "mode" : "analysis");
    call<Analysis>("analyze_source", { source: src }).then(setAnalysis).catch(setAnalysisErr);
  }

  async function start(o?: { source: string; mode: Mode; range: [number, number] | null }) {
    setStartErr(null);
    const s = o ?? { source, mode, range };
    try {
      const id = await call<number>("start_scan", {
        req: { source: s.source, mode: s.mode, range: s.range, types: s.mode === "quick" ? [] : types, byte_level: s.mode !== "quick" && byteLevel },
      });
      setSession(id);
      setActiveScan(id);
      setStep("scan");
    } catch (e) {
      setStartErr(e);
      setStep("mode");
    }
  }

  const idx = STEPS.indexOf(step);
  return (
    <div>
      <PageHeader
        title={t("rc.title")}
        actions={step === "results" ? <Button variant="ghost" onClick={() => setStep("source")}>{t("rc.newScan")}</Button> : undefined}
      />
      <ol className="mb-10 grid grid-cols-6 border-t border-line" aria-label="Steps">
        {STEPS.map((s, i) => (
          <li
            key={s}
            aria-current={i === idx ? "step" : undefined}
            className={`-mt-px border-t-2 pt-2.5 text-[12.5px] ${i === idx ? "border-scan font-medium text-ink" : i < idx ? "border-volt/70 text-mute" : "border-transparent text-faint"}`}
          >
            <span className="tabular mr-1.5 font-mono text-[11.5px]">{i + 1}</span>
            {t(`rc.step.${s}` as Key)}
          </li>
        ))}
      </ol>

      {step === "source" && <SourceStep onChoose={(s) => choose(s)} />}

      {step === "analysis" && (
        <AnalysisStep
          analysis={analysis}
          error={analysisErr}
          onBack={() => setStep("source")}
          onNext={() => setStep("mode")}
          range={range}
          setRange={setRange}
        />
      )}

      {step === "mode" && (
        <div className="space-y-6">
          <div className="grid grid-cols-3 gap-3">
            {(["quick", "deep", "carve"] as Mode[]).map((m) => (
              <button
                key={m}
                type="button"
                onClick={() => setMode(m)}
                aria-pressed={mode === m}
                className={`rounded-lg border p-5 text-left transition-colors ${mode === m ? "border-volt bg-volt/[0.08]" : "border-transparent bg-panel hover:bg-raised"}`}
              >
                <div className="font-semibold">{t(`rc.${m}` as Key)}</div>
                <p className="mt-1.5 text-[13px] text-mute">{t(`rc.${m}Hint` as Key)}</p>
              </button>
            ))}
          </div>
          {mode !== "quick" && (
            <Panel className="p-4">
              <div className="mb-3 flex items-center justify-between">
                <span className="font-medium">{t("rc.types")}</span>
                <button type="button" className="text-[12.5px] text-volt-hi hover:underline" onClick={() => setTypes([])}>
                  {t("rc.typesAll")}
                </button>
              </div>
              <div className="flex flex-wrap gap-1.5">
                {sigs.map((s) => {
                  const on = types.includes(s.id);
                  return (
                    <button
                      key={s.id}
                      type="button"
                      aria-pressed={on}
                      title={s.name}
                      onClick={() => setTypes(on ? types.filter((x) => x !== s.id) : [...types, s.id])}
                      className={`h-7 rounded-md border px-2.5 text-[12.5px] ${on ? "border-volt bg-volt/15 text-ink" : types.length === 0 ? "border-line text-ink" : "border-line text-faint"}`}
                    >
                      .{s.extension}
                    </button>
                  );
                })}
              </div>
              <label className="mt-4 flex items-center gap-2 text-[13px] text-mute">
                <input type="checkbox" checked={byteLevel} onChange={(e) => setByteLevel(e.target.checked)} className="accent-[#2f6bff]" />
                {t("rc.byteLevel")}
              </label>
            </Panel>
          )}
          <ErrorText error={startErr} />
          <div className="flex justify-between">
            <Button onClick={() => setStep(range ? "source" : "analysis")}>{t("c.back")}</Button>
            <Button variant="primary" onClick={() => start()} disabled={!source}>
              {t("rc.startScan")}
            </Button>
          </div>
        </div>
      )}

      {step === "scan" && session !== null && (
        <ScanStep
          session={session}
          onResults={() => setStep("results")}
          onFinished={() => setActiveScan(null)}
        />
      )}

      {step === "results" && session !== null && (
        <ResultsStep
          session={session}
          source={source}
          lang={lang}
          recycleOnly={recycleOnly}
          onNew={() => { setRecycleOnly(false); setStep("source"); }}
          onScan={(s) => { setRecycleOnly(false); setSource(s); setMode("quick"); setRange(null); start({ source: s, mode: "quick", range: null }); }}
        />
      )}

    </div>
  );
}

// ------------------------------------------------------------------ source

function SourceStep({ onChoose }: { onChoose: (s: string) => void }) {
  const { t } = useI18n();
  const { system, systemError } = useApp();
  const [err, setErr] = useState<unknown>(null);
  const onDisk = new Set(system?.devices.flatMap((d) => d.volumes.map((v) => v.letter)) ?? []);
  const loose = system?.volumes.filter((v) => !onDisk.has(v.letter)) ?? [];
  const row = "flex w-full items-center gap-4 border-b border-line py-2.5 text-left transition-colors hover:bg-raised/50";

  return (
    <div className="space-y-10">
      <div>
        <h2 className="text-[18px] font-semibold">{t("rc.chooseSource")}</h2>
        <p className="mt-1 text-mute">{t("rc.chooseSourceHint")}</p>
      </div>
      <ErrorText error={!inDesktop ? new Error("engine-unavailable") : systemError ? new Error(systemError) : err} />

      {system?.devices.map((d) => (
        <section key={d.index} aria-label={d.model ?? `${t("c.disk")} ${d.index}`}>
          <div className="mb-3 flex items-baseline justify-between gap-4">
            <div className="min-w-0">
              <h3 className="truncate text-[15px] font-semibold">{d.model ?? `${t("c.disk")} ${d.index}`}</h3>
              <Meta className="mt-0.5">
                <span>
                  {t("c.disk")} {d.index}
                </span>
                <span>{d.bus}</span>
                {d.removable ? <span>{t("drv.removable")}</span> : ""}
                {d.ssd && d.trim ? <span className="text-warn">{t("drv.trim")}</span> : ""}
              </Meta>
            </div>
            <span className="tabular shrink-0 font-semibold">{bytes(d.size)}</span>
          </div>
          <DriveStrip device={d} />
          <div className="mt-2 border-t border-line">
            {d.volumes.map((v) => (
              <button key={v.letter} type="button" onClick={() => onChoose(v.letter.slice(0, 2))} className={row}>
                <span className="w-10 pl-1 font-semibold">{v.letter.slice(0, 2)}</span>
                <span className="w-16 text-[13px] text-mute">{v.filesystem ?? "—"}</span>
                <span className="min-w-0 flex-1 truncate">
                  {v.label ?? <span className="text-faint">{t(`dt.${v.drive_type}` as Key)}</span>}
                  {v.is_system && <span className="ml-3 text-[12.5px] text-warn">{t("drv.system")}</span>}
                </span>
                <span className="tabular text-[13px] text-mute">{t("drv.freeOf", { f: bytes(v.free_bytes), t: bytes(v.total_bytes) })}</span>
                <span className="w-24 pr-1 text-right text-[13px] text-volt-hi">{t("rc.pick")}</span>
              </button>
            ))}
            <button type="button" onClick={() => onChoose(`disk:${d.index}`)} className={row}>
              <span className="w-10 pl-1 text-mute">—</span>
              <span className="min-w-0 flex-1">
                {t("rc.wholeDisk")}
                <span className="ml-3 text-[12.5px] text-mute">{t("rc.wholeDiskHint")}</span>
              </span>
              <span className="w-24 pr-1 text-right text-[13px] text-volt-hi">{t("rc.pick")}</span>
            </button>
          </div>
        </section>
      ))}

      {loose.length > 0 && (
        <section>
          <h3 className="mb-2 text-[15px] font-semibold">{t("rc.volumes")}</h3>
          <div className="border-t border-line">
            {loose.map((v) => (
              <button key={v.letter} type="button" onClick={() => onChoose(v.letter.slice(0, 2))} className={row}>
                <span className="w-10 pl-1 font-semibold">{v.letter.slice(0, 2)}</span>
                <span className="w-16 text-[13px] text-mute">{v.filesystem ?? "—"}</span>
                <span className="min-w-0 flex-1 truncate">{v.label ?? <span className="text-faint">{t(`dt.${v.drive_type}` as Key)}</span>}</span>
                <span className="tabular text-[13px] text-mute">{t("drv.freeOf", { f: bytes(v.free_bytes), t: bytes(v.total_bytes) })}</span>
                <span className="w-24 pr-1 text-right text-[13px] text-volt-hi">{t("rc.pick")}</span>
              </button>
            ))}
          </div>
        </section>
      )}

      <section className="flex items-center justify-between gap-6 rounded-lg bg-panel px-5 py-4">
        <div>
          <h3 className="text-[15px] font-semibold">{t("rc.imageFile")}</h3>
          <p className="mt-0.5 text-[13px] text-mute">{t("drv.imageHint")}</p>
        </div>
        <Button
          disabled={!inDesktop}
          onClick={() =>
            pickFile([{ name: "Disk images", extensions: ["img", "dd", "raw", "bin", "vhd", "iso", "001"] }, { name: "*", extensions: ["*"] }])
              .then((p) => p && onChoose(p))
              .catch(setErr)
          }
        >
          {t("drv.image")}
        </Button>
      </section>
    </div>
  );
}

// ------------------------------------------------------------------ analysis

function AnalysisStep({
  analysis,
  error,
  onBack,
  onNext,
  range,
  setRange,
}: {
  analysis: Analysis | null;
  error: unknown;
  onBack: () => void;
  onNext: () => void;
  range: [number, number] | null;
  setRange: (r: [number, number] | null) => void;
}) {
  const { t } = useI18n();
  if (error)
    return (
      <div className="space-y-4">
        <ErrorText error={error} />
        <Button onClick={onBack}>{t("c.back")}</Button>
      </div>
    );
  if (!analysis) return <p className="text-mute">{t("rc.analyzing")}</p>;
  const l = analysis.layout;
  return (
    <div className="space-y-5">
      <div>
        <h2 className="text-[17px] font-semibold">{t("rc.layout")}</h2>
        <p className="mt-1 text-mute">
          <Mono>{analysis.label}</Mono> <Mono className="ml-3">{bytes(analysis.size)}</Mono> <span className="ml-3">{t("rc.scheme")}: {l.scheme}</span> <span className="ml-3">{t("drv.sector", { n: l.sector_size })}</span>
        </p>
      </div>
      <Panel>
        <div className="border-b border-line px-4 py-2.5 text-[13px] font-medium">{t("rc.scope")}</div>
        <label className="flex cursor-pointer items-center gap-3 border-b border-line/60 px-4 py-3 hover:bg-raised/40">
          <input type="radio" name="scope" checked={range === null} onChange={() => setRange(null)} className="accent-[#2f6bff]" />
          <span>{t("rc.scopeAll")}</span>
        </label>
        {l.partitions.map((p) => (
          <label key={p.index} className="flex cursor-pointer items-center gap-3 border-b border-line/60 px-4 py-3 last:border-0 hover:bg-raised/40">
            <input
              type="radio"
              name="scope"
              checked={range?.[0] === p.offset}
              onChange={() => setRange([p.offset, p.length])}
              className="accent-[#2f6bff]"
            />
            <span className="w-8 text-mute">#{p.index}</span>
            <span className="flex-1">
              {p.filesystem ? (
                <span className="font-medium">
                  {p.filesystem.kind}
                  {p.filesystem.label ? <span className="ml-2 font-normal text-mute">{p.filesystem.label}</span> : ""}
                </span>
              ) : (
                <span className="text-mute">{t("rc.noFs")}</span>
              )}
              <span className="ml-2 text-[12.5px] text-faint">{p.name || p.type_name}</span>
              {p.filesystem?.kind === "BitLocker" && <div className="mt-1 text-[12.5px] text-warn">{t("rc.bitlocker")}</div>}
            </span>
            <span className="tabular text-[13px] text-mute">{bytes(p.length)}</span>
          </label>
        ))}
      </Panel>
      {l.warnings.map((w) => (
        <Notice key={w} tone="warn">
          {w}
        </Notice>
      ))}
      <div className="flex justify-between">
        <Button onClick={onBack}>{t("c.back")}</Button>
        <Button variant="primary" onClick={onNext}>
          {t("c.next")}
        </Button>
      </div>
    </div>
  );
}

// ------------------------------------------------------------------ scan

function ScanStep({ session, onResults, onFinished }: { session: number; onResults: () => void; onFinished: () => void }) {
  const { t, lang } = useI18n();
  const [p, setP] = useState<ScanProgress | null>(null);
  const [done, setDone] = useState<ScanDone | null>(null);
  const [paused, setPaused] = useState(false);
  const [hits, setHits] = useState<number[]>([]);
  const began = useRef(Date.now());
  const [now, setNow] = useState(Date.now());

  useEffect(() => {
    const offP = on<ScanProgress>("scan-progress", (e) => {
      if (e.session !== session) return;
      setP(e);
      if (e.hits.length) setHits((h) => (h.length > 20000 ? h : h.concat(e.hits)));
    });
    const offD = on<ScanDone>("scan-done", (e) => {
      if (e.session !== session) return;
      setDone(e);
      onFinished();
    });
    const tick = setInterval(() => setNow(Date.now()), 1000);
    return () => {
      offP();
      offD();
      clearInterval(tick);
    };
  }, [session, onFinished]);

  const fraction = done ? (done.status === "completed" ? 1 : (p?.fraction ?? 0)) : (p?.fraction ?? 0);
  const total = p?.total ?? 0;
  const bad = (done?.unreadable ?? []).map(([o]) => (total ? o / total : 0));
  const phase = p?.phase.startsWith("metadata") ? t("rc.phase.metadata") : p ? t("rc.phase.carving") : t("c.loading");
  const remaining = p && !paused ? eta(p.fraction * p.total, p.total, p.bytes_per_second) : null;

  return (
    <div className="space-y-5">
      <div className="flex items-end justify-between">
        <div>
          <div className="text-[13px] text-mute">{done ? t(`st.${done.status}` as Key) : paused ? t("st.paused") : phase}</div>
          <div className="tabular mt-1 text-[40px] leading-none font-semibold tracking-[-0.02em]">{percent(fraction)}</div>
        </div>
        <div className="text-right">
          <div className="tabular text-[28px] leading-none font-semibold text-scan">{number(done?.found ?? p?.found ?? 0, lang)}</div>
          <div className="mt-1 text-[13px] text-mute">{t("c.found")}</div>
        </div>
      </div>

      <Panel className="p-4">
        <SectorMap fraction={fraction} hits={hits} bad={bad} running={!done && !paused} />
        <div className="mt-3 flex items-center gap-5 text-[12px] text-mute">
          <span className="flex items-center gap-1.5">
            <i className="h-2 w-2 rounded-sm bg-scan/40" /> {t("rc.mapRead")}
          </span>
          <span className="flex items-center gap-1.5">
            <i className="h-2 w-2 rounded-sm bg-volt" /> {t("rc.mapHit")}
          </span>
          <span className="flex items-center gap-1.5">
            <i className="h-2 w-2 rounded-sm bg-bad" /> {t("rc.mapBad")}
          </span>
          <span className="ml-auto tabular">
            {bytes(p ? p.position : 0)} / {bytes(total)}
          </span>
        </div>
      </Panel>

      <dl className="grid grid-cols-3 gap-3 text-[13px]">
        <div className="rounded-lg border border-line px-4 py-3">
          <dt className="text-mute">{t("c.speed")}</dt>
          <dd className="tabular mt-0.5 font-medium">{rate(p?.bytes_per_second ?? 0)}</dd>
        </div>
        <div className="rounded-lg border border-line px-4 py-3">
          <dt className="text-mute">{t("c.elapsed")}</dt>
          <dd className="tabular mt-0.5 font-medium">{duration((now - began.current) / 1000)}</dd>
        </div>
        <div className="rounded-lg border border-line px-4 py-3">
          <dt className="text-mute">{t("c.remaining")}</dt>
          <dd className="tabular mt-0.5 font-medium">{done ? "—" : duration(remaining)}</dd>
        </div>
      </dl>

      {paused && !done && <Notice tone="warn">{t("rc.paused")}</Notice>}
      {done?.status === "cancelled" && <Notice>{t("rc.cancelled")}</Notice>}
      {done?.error && (
        <Notice tone="bad">
          {t("rc.failed")}: {done.error}
        </Notice>
      )}
      {done?.warnings.map((w) => (
        <Notice key={w} tone="warn">
          {w}
        </Notice>
      ))}

      <div className="flex gap-2">
        {!done && (
          <>
            {paused ? (
              <Button onClick={() => call("resume_scan", { session }).then(() => setPaused(false))}>{t("c.resume")}</Button>
            ) : (
              <Button onClick={() => call("pause_scan", { session }).then(() => setPaused(true))}>{t("c.pause")}</Button>
            )}
            <Button variant="danger" onClick={() => call("cancel_task", { id: `scan:${session}` })}>
              {t("c.cancel")}
            </Button>
          </>
        )}
        <Button variant={done ? "primary" : "ghost"} className="ml-auto" onClick={onResults}>
          {t("rc.seeResults")}
        </Button>
      </div>
    </div>
  );
}

// ------------------------------------------------------------------ results & recovery

interface Page {
  items: FoundItem[];
  total: number;
  recoverable: boolean;
  earlier?: boolean;
}

function ResultsStep({
  session,
  source,
  lang,
  recycleOnly,
  onNew,
  onScan,
}: {
  session: number;
  source: string;
  lang: string;
  recycleOnly: boolean;
  onNew: () => void;
  onScan: (source: string) => void;
}) {
  const { t } = useI18n();
  const { system } = useApp();
  const [search, setSearch] = useState("");
  const [category, setCategory] = useState("");
  const [deletedOnly, setDeletedOnly] = useState(true);
  const [recycle, setRecycle] = useState(recycleOnly);
  const [sort, setSort] = useState("id");
  const [offset, setOffset] = useState(0);
  const [page, setPage] = useState<Page | null>(null);
  const [err, setErr] = useState<unknown>(null);
  const [counts, setCounts] = useState<[string, number][]>([]);
  const [sel, setSel] = useState<Set<number>>(new Set());
  const [current, setCurrent] = useState<FoundItem | null>(null);
  const [dest, setDest] = useState("");
  const [check, setCheck] = useState<DestinationCheck | null>(null);
  const task = useTask<{ recovered: number; failed: number; bytes: number; destination: string; errors: string[] }>();

  const query = useMemo(
    () => ({ session_id: session, search: search || null, category: category || null, deleted_only: deletedOnly, recycle_bin_only: recycle, sort, limit: PAGE, offset }),
    [session, search, category, deletedOnly, recycle, sort, offset],
  );
  useEffect(() => {
    const h = setTimeout(() => call<Page>("query_items", { query }).then(setPage).catch(setErr), 150);
    return () => clearTimeout(h);
  }, [query]);
  useEffect(() => {
    call<[string, number][]>("category_counts", { session }).then(setCounts).catch(() => {});
    call<string | null>("get_setting", { key: "default_destination" }).then((d) => d && setDest(d)).catch(() => {});
  }, [session]);
  useEffect(() => {
    if (!dest) return setCheck(null);
    call<DestinationCheck>("check_destination", { session, dest }).then(setCheck).catch(() => setCheck(null));
  }, [dest, session]);

  // A USB stick made bootable (Rufus, Media Creation Tool) has two partitions, and what the user
  // calls "the USB" in Explorer may be the small one. When this volume has no deleted files,
  // point at the other volumes of the same physical drive instead of a bare "nothing found".
  const [scanned, setScanned] = useState(source);
  useEffect(() => {
    call<Session | null>("session", { id: session })
      .then((s) => s?.source && setScanned(s.source))
      .catch(() => {});
  }, [session]);
  const letter = /^[A-Za-z]:\\?$/.test(scanned) ? scanned.slice(0, 2).toUpperCase() : null;
  const device = letter ? system?.devices.find((d) => d.volumes.some((v) => v.letter.slice(0, 2).toUpperCase() === letter)) : undefined;
  const siblings = device?.volumes.filter((v) => v.letter.slice(0, 2).toUpperCase() !== letter && v.filesystem) ?? [];
  const nothingDeleted = !!page && page.total === 0 && deletedOnly && !search && !category && !recycle;

  const selectedBytes = page ? page.items.filter((i) => sel.has(i.id)).reduce((a, i) => a + i.size, 0) : 0;
  const recoverable = page?.recoverable ?? false;

  if (task.result) {
    const r = task.result.result;
    return (
      <div className="space-y-5">
        <h2 className="text-[20px] font-semibold">{t("rc.doneTitle")}</h2>
        <Notice tone={r.failed ? "warn" : "ok"}>
          {t("rc.doneBody", { ok: number(r.recovered, lang), bytes: bytes(r.bytes) })}
          {r.failed > 0 && <div className="mt-1">{t("rc.doneFailed", { n: r.failed })}</div>}
        </Notice>
        <Mono className="text-mute">{r.destination}</Mono>
        <div className="flex gap-2">
          <Button variant="primary" onClick={() => openPath(r.destination)}>
            {t("c.openFolder")}
          </Button>
          <Button onClick={onNew}>{t("rc.newScan")}</Button>
        </div>
      </div>
    );
  }

  return (
    <div className="grid grid-cols-[minmax(0,1fr)_320px] gap-5">
      <div className="min-w-0 space-y-3">
        <div className="flex flex-wrap items-center gap-2">
          <input className={`${inputCls} max-w-[280px]`} placeholder={t("rc.search")} value={search} onChange={(e) => { setOffset(0); setSearch(e.target.value); }} aria-label={t("rc.search")} />
          <select className={selectCls} value={category} onChange={(e) => { setOffset(0); setCategory(e.target.value); }} aria-label={t("cat.all")}>
            <option value="">{t("cat.all")}</option>
            {CATS.map((c) => {
              const n = counts.find((x) => x[0] === c)?.[1];
              return n ? (
                <option key={c} value={c}>
                  {t(`cat.${c}` as Key)} ({number(n, lang)})
                </option>
              ) : null;
            })}
          </select>
          <select className={selectCls} value={sort} onChange={(e) => setSort(e.target.value)} aria-label={t("rc.sortBy")}>
            {["id", "size", "name", "quality"].map((s) => (
              <option key={s} value={s}>
                {t(`rc.sort.${s}` as Key)}
              </option>
            ))}
          </select>
          <label className="flex items-center gap-2 text-[13px] text-mute">
            <input type="checkbox" checked={deletedOnly} onChange={(e) => { setOffset(0); setDeletedOnly(e.target.checked); }} className="accent-[#2f6bff]" />
            {t("rc.deletedOnly")}
          </label>
          <label className="flex items-center gap-2 text-[13px] text-mute">
            <input type="checkbox" checked={recycle} onChange={(e) => { setOffset(0); setRecycle(e.target.checked); }} className="accent-[#2f6bff]" />
            {t("rc.recycleOnly")}
          </label>
          <span className="tabular ml-auto text-[13px] text-mute">
            {page ? t("rc.items", { n: number(page.total, lang) }) : "…"}
            {sel.size > 0 && <span className="ml-3 text-ink">{number(sel.size, lang)} {t("rc.selected")}</span>}
          </span>
        </div>

        <ErrorText error={err} />
        {page && !recoverable && <Notice tone="warn">{t("rc.previewOld")}</Notice>}
        {page && recoverable && page.earlier && <Notice tone="info">{t("rc.earlier")}</Notice>}
        {nothingDeleted && device && (
          <Notice tone="info">
            <div>
              {siblings.length > 0
                ? t("rc.otherVolumes", { v: letter ?? "", n: siblings.map((v) => v.letter.slice(0, 2)).join(", ") })
                : t("rc.tryWholeDisk", { v: letter ?? "" })}
            </div>
            <div className="mt-3 flex flex-wrap gap-2">
              {siblings.map((v) => (
                <Button key={v.letter} className="h-8" onClick={() => onScan(v.letter.slice(0, 2))}>
                  {t("rc.searchIn", { v: v.letter.slice(0, 2) })}
                  {v.label ? <span className="ml-2 text-mute">{v.label}</span> : null}
                </Button>
              ))}
              <Button className="h-8" onClick={() => onScan(`disk:${device.index}`)}>
                {t("rc.searchWholeDisk")}
              </Button>
            </div>
          </Notice>
        )}

        <div>
          <table className="data-table table-fixed">
            <thead>
              <tr>
                <th className="w-8">
                  <input
                    type="checkbox"
                    aria-label={t("rc.selectPage")}
                    className="accent-[#2f6bff]"
                    checked={!!page?.items.length && page.items.every((i) => sel.has(i.id))}
                    onChange={(e) => {
                      const s = new Set(sel);
                      page?.items.forEach((i) => (e.target.checked ? s.add(i.id) : s.delete(i.id)));
                      setSel(s);
                    }}
                  />
                </th>
                <th>{t("c.name")}</th>
                <th className="w-24 text-right">{t("c.size")}</th>
                <th className="w-32">{t("rc.quality")}</th>
                <th className="w-40">{t("c.date")}</th>
              </tr>
            </thead>
            <tbody>
              {page?.items.map((i) => (
                <tr
                  key={i.id}
                  onClick={() => setCurrent(i)}
                  className={`cursor-default ${current?.id === i.id ? "[&>td]:bg-volt/[0.12]" : ""}`}
                >
                  <td onClick={(e) => e.stopPropagation()}>
                    <input
                      type="checkbox"
                      aria-label={i.name}
                      className="accent-[#2f6bff]"
                      checked={sel.has(i.id)}
                      onChange={(e) => {
                        const s = new Set(sel);
                        if (e.target.checked) s.add(i.id);
                        else s.delete(i.id);
                        setSel(s);
                      }}
                    />
                  </td>
                  <td className="truncate" title={i.path}>
                    <span className={i.deleted ? "text-ink" : "text-mute"}>{i.name}</span>
                    <span className="ml-2 text-[12px] text-faint">{i.path.slice(0, Math.max(0, i.path.length - i.name.length))}</span>
                  </td>
                  <td className="tabular text-right text-mute">{bytes(i.size)}</td>
                  <td>
                    <Quality q={i.quality} />
                  </td>
                  <td className="tabular text-mute">{date(i.modified, lang)}</td>
                </tr>
              ))}
            </tbody>
          </table>
          {page && page.items.length === 0 && <div className="py-6 text-mute">{page.total === 0 && !search && !category ? t("rc.noneFound") : t("rc.noResults")}</div>}
        </div>
        {page && page.total > PAGE && (
          <div className="flex items-center justify-end gap-2 text-[12.5px] text-mute">
            <Button variant="ghost" disabled={offset === 0} onClick={() => setOffset(Math.max(0, offset - PAGE))}>
              ‹
            </Button>
            <span className="tabular">
              {offset + 1}–{Math.min(offset + PAGE, page.total)} / {number(page.total, lang)}
            </span>
            <Button variant="ghost" disabled={offset + PAGE >= page.total} onClick={() => setOffset(offset + PAGE)}>
              ›
            </Button>
          </div>
        )}
        <p className="text-[12px] text-faint">{t("q.legend")}</p>
      </div>

      <aside className="space-y-4">
        <PreviewPanel session={session} item={current} recoverable={recoverable} />
        <Panel className="p-4">
          <h3 className="font-semibold">{t("rc.destination")}</h3>
          <p className="mt-1 text-[12.5px] text-mute">{t("rc.destinationHint")}</p>
          <div className="mt-3 flex gap-2">
            <input className={inputCls} value={dest} onChange={(e) => setDest(e.target.value)} aria-label={t("rc.destination")} />
            <Button onClick={() => pickFolder().then((d) => d && setDest(d))}>{t("c.browse")}</Button>
          </div>
          {check?.error && <div className="mt-2 text-[12.5px] text-bad">{check.error}</div>}
          {check?.warning && <div className="mt-2 text-[12.5px] text-warn">{check.warning}</div>}
          {check?.ok && check.free_bytes != null && (
            <div className={`mt-2 text-[12.5px] ${selectedBytes > check.free_bytes ? "text-warn" : "text-mute"}`}>
              {bytes(check.free_bytes)} {t("c.free")}
              {selectedBytes > check.free_bytes ? ` — ${t("rc.notEnoughSpace")}` : ""}
            </div>
          )}
          {task.running && task.progress && (
            <div className="mt-3 space-y-1.5">
              <Progress value={task.progress.done / Math.max(1, task.progress.total)} tone="volt" label={t("rc.recovering")} />
              <div className="truncate text-[12px] text-mute">
                {t("rc.recovering")} {task.progress.done}/{task.progress.total} {task.progress.detail ?? ""}
              </div>
            </div>
          )}
          <ErrorText error={task.error} />
          <div className="mt-3 flex flex-col gap-2">
            {task.running ? (
              <Button variant="danger" onClick={task.cancel}>
                {t("c.cancel")}
              </Button>
            ) : (
              <>
                <Button variant="primary" disabled={!recoverable || !dest || !check?.ok || sel.size === 0} onClick={() => task.start("recover_items", { session, items: [...sel], dest })}>
                  {t("rc.recoverSelected")} ({number(sel.size, lang)})
                </Button>
                <Button disabled={!recoverable || !dest || !check?.ok} onClick={() => task.start("recover_items", { session, items: [], dest })}>
                  {t("rc.recoverAll")}
                </Button>
              </>
            )}
          </div>
        </Panel>
      </aside>
    </div>
  );
}

function PreviewPanel({ session, item, recoverable }: { session: number; item: FoundItem | null; recoverable: boolean }) {
  const { t, lang } = useI18n();
  const [pv, setPv] = useState<Preview | null>(null);
  const [err, setErr] = useState<unknown>(null);
  useEffect(() => {
    setPv(null);
    setErr(null);
    if (!item || !recoverable) return;
    call<Preview>("preview_item", { session, item: item.id }).then(setPv).catch(setErr);
  }, [item, session, recoverable]);

  if (!item) return <Empty>{t("rc.previewHint")}</Empty>;
  const meta = (() => {
    try {
      return JSON.parse(item.payload) as Record<string, unknown>;
    } catch {
      return {};
    }
  })();
  return (
    <Panel className="overflow-hidden">
      <div className="border-b border-line px-4 py-3">
        <div className="truncate font-medium" title={item.name}>
          {item.name}
        </div>
        <div className="mt-0.5 flex items-center gap-3 text-[12.5px] text-mute">
          <span>{bytes(item.size)}</span>
          <Quality q={item.quality} />
          <span>{item.deleted ? t("rc.deleted") : t("rc.live")}</span>
        </div>
        {typeof meta.note === "string" && <div className="mt-1.5 text-[12px] text-faint">{meta.note}</div>}
        {Array.isArray(meta.notes) && meta.notes.length > 0 && <div className="mt-1.5 text-[12px] text-faint">{(meta.notes as string[]).join(". ")}</div>}
        {typeof meta.deleted_at === "number" && <div className="mt-1 text-[12px] text-faint">{date(meta.deleted_at as number, lang)}</div>}
      </div>
      <div className="max-h-[300px] overflow-auto bg-base">
        {err ? <div className="p-3"><ErrorText error={err} /></div> : null}
        {!pv && !err && recoverable && <div className="p-4 text-mute">{t("c.loading")}</div>}
        {pv?.kind === "image" && <img alt={item.name} src={`data:${pv.mime};base64,${pv.data}`} className="mx-auto block max-h-[300px] max-w-full" />}
        {pv?.kind === "text" && <pre className="selectable p-3 font-mono text-[12px] whitespace-pre-wrap text-mute">{pv.data}</pre>}
        {pv?.kind === "hex" && <pre className="selectable p-3 font-mono text-[11.5px] leading-[1.45] text-mute">{pv.data}</pre>}
      </div>
      {pv && pv.shown < pv.size && <div className="border-t border-line px-4 py-2 text-[12px] text-faint">{t("rc.previewPartial")}</div>}
    </Panel>
  );
}
