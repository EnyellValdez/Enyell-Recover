import { Children, useState, type ButtonHTMLAttributes, type ReactNode } from "react";
import { useI18n, type Key } from "../i18n";

type Variant = "primary" | "secondary" | "ghost" | "danger";

const variants: Record<Variant, string> = {
  primary: "bg-volt text-white hover:bg-[#2559e0] disabled:bg-raised disabled:text-faint",
  secondary: "text-ink shadow-[inset_0_0_0_1px_var(--color-line-strong)] hover:bg-raised disabled:text-faint",
  ghost: "text-mute hover:text-ink hover:bg-raised disabled:text-faint",
  danger: "text-bad shadow-[inset_0_0_0_1px_var(--color-line-strong)] hover:shadow-[inset_0_0_0_1px_var(--color-bad)]",
};

export function Button({ variant = "secondary", className = "", ...p }: ButtonHTMLAttributes<HTMLButtonElement> & { variant?: Variant }) {
  return (
    <button
      type="button"
      {...p}
      className={`inline-flex h-9 items-center justify-center gap-2 rounded-md px-4 whitespace-nowrap text-[13px] font-medium transition-colors disabled:cursor-not-allowed ${variants[variant]} ${className}`}
    />
  );
}

export function PageHeader({ title, lead, actions }: { title: string; lead?: string; actions?: ReactNode }) {
  return (
    <header className="mb-9 flex items-end justify-between gap-8">
      <div className="max-w-[64ch]">
        <h1 className="text-[26px] leading-tight font-semibold tracking-[-0.015em] text-ink">{title}</h1>
        {lead && <p className="mt-2 text-[14.5px] leading-relaxed text-mute">{lead}</p>}
      </div>
      {actions && <div className="flex shrink-0 gap-2">{actions}</div>}
    </header>
  );
}

export function Section({ title, children, aside }: { title?: string; children: ReactNode; aside?: ReactNode }) {
  return (
    <section className="mb-11">
      {title && (
        <div className="mb-3.5 flex items-baseline justify-between gap-4">
          <h2 className="text-[15px] font-semibold text-ink">{title}</h2>
          {aside}
        </div>
      )}
      {children}
    </section>
  );
}

/** A surface for something the user operates (a form, a picker). Not for plain content. */
export function Panel({ children, className = "" }: { children: ReactNode; className?: string }) {
  return <div className={`rounded-lg bg-panel ${className}`}>{children}</div>;
}

const noticeTone = {
  info: { box: "bg-volt/[0.07]", icon: "text-volt-hi" },
  warn: { box: "bg-warn/[0.08]", icon: "text-warn" },
  bad: { box: "bg-bad/[0.09]", icon: "text-bad" },
  ok: { box: "bg-ok/[0.08]", icon: "text-ok" },
};

function NoticeIcon({ tone }: { tone: keyof typeof noticeTone }) {
  const common = { width: 16, height: 16, viewBox: "0 0 16 16", fill: "none", stroke: "currentColor", strokeWidth: 1.6, "aria-hidden": true } as const;
  if (tone === "warn")
    return (
      <svg {...common}>
        <path d="M8 2.2 14.2 13H1.8L8 2.2Z" strokeLinejoin="round" />
        <path d="M8 6.5v3M8 11.3v.2" strokeLinecap="round" />
      </svg>
    );
  if (tone === "bad")
    return (
      <svg {...common}>
        <circle cx="8" cy="8" r="6.2" />
        <path d="m5.8 5.8 4.4 4.4M10.2 5.8l-4.4 4.4" strokeLinecap="round" />
      </svg>
    );
  if (tone === "ok")
    return (
      <svg {...common}>
        <circle cx="8" cy="8" r="6.2" />
        <path d="m5.3 8.2 1.9 1.9 3.6-3.8" strokeLinecap="round" strokeLinejoin="round" />
      </svg>
    );
  return (
    <svg {...common}>
      <circle cx="8" cy="8" r="6.2" />
      <path d="M8 7.2v3.6M8 5v.2" strokeLinecap="round" />
    </svg>
  );
}

export function Notice({ tone = "info", children }: { tone?: "info" | "warn" | "bad" | "ok"; children: ReactNode }) {
  const c = noticeTone[tone];
  return (
    <div role={tone === "bad" ? "alert" : "status"} className={`flex gap-3 rounded-md px-3.5 py-3 ${c.box}`}>
      <span className={`mt-[2px] shrink-0 ${c.icon}`}>
        <NoticeIcon tone={tone} />
      </span>
      <div className="text-[13.5px] leading-relaxed text-ink">{children}</div>
    </div>
  );
}

export function Empty({ children, action }: { children: ReactNode; action?: ReactNode }) {
  return (
    <div className="flex flex-col items-start gap-3 border-t border-line pt-5 pb-2">
      <p className="max-w-[60ch] text-mute">{children}</p>
      {action}
    </div>
  );
}

/** Facts about one thing, laid out with space instead of "A · B · C" strings. */
export function Meta({ children, className = "" }: { children: ReactNode; className?: string }) {
  return (
    <div className={`flex flex-wrap items-baseline gap-x-4 gap-y-0.5 text-[12.5px] text-mute ${className}`}>
      {Children.toArray(children).filter((c) => c !== "")}
    </div>
  );
}

export function Progress({ value, tone = "scan", label }: { value: number; tone?: "scan" | "volt" | "ok"; label?: string }) {
  const c = { scan: "bg-scan", volt: "bg-volt", ok: "bg-ok" }[tone];
  return (
    <div className="h-1 w-full overflow-hidden rounded-full bg-sunk" role="progressbar" aria-label={label} aria-valuenow={Math.round(value * 100)} aria-valuemin={0} aria-valuemax={100}>
      <div className={`h-full ${c} transition-[width] duration-300`} style={{ width: `${Math.max(0, Math.min(1, value)) * 100}%` }} />
    </div>
  );
}

const qualityTone: Record<string, string> = {
  verified: "text-ok",
  excellent: "text-ok",
  structural: "text-ink",
  good: "text-ink",
  truncated: "text-warn",
  partial: "text-warn",
  damaged: "text-bad",
  overwritten: "text-bad",
  unknown: "text-mute",
};

export function Quality({ q }: { q: string }) {
  const { t } = useI18n();
  const key = `q.${q}` as Key;
  return (
    <span className={`inline-flex items-center gap-1.5 text-[12.5px] ${qualityTone[q] ?? "text-mute"}`}>
      <span className="h-1.5 w-1.5 rounded-full bg-current" aria-hidden />
      {t(key) === key ? q : t(key)}
    </span>
  );
}

const statusTone: Record<string, string> = {
  running: "text-scan",
  paused: "text-warn",
  completed: "text-ok",
  cancelled: "text-mute",
  failed: "text-bad",
  interrupted: "text-warn",
};

export function Status({ s }: { s: string }) {
  const { t } = useI18n();
  const key = `st.${s}` as Key;
  return <span className={`text-[12.5px] font-medium ${statusTone[s] ?? "text-mute"}`}>{t(key) === key ? s : t(key)}</span>;
}

export function Mono({ children, className = "" }: { children: ReactNode; className?: string }) {
  return <span className={`selectable tabular font-mono text-[12.5px] ${className}`}>{children}</span>;
}

export function CopyText({ text }: { text: string }) {
  const { t } = useI18n();
  const [done, setDone] = useState(false);
  return (
    <button
      type="button"
      className="text-[12px] text-volt-hi hover:underline"
      onClick={() => {
        navigator.clipboard.writeText(text).then(() => {
          setDone(true);
          setTimeout(() => setDone(false), 1500);
        });
      }}
    >
      {done ? t("c.copied") : t("c.copy")}
    </button>
  );
}

export function ErrorText({ error }: { error: unknown }) {
  const { t } = useI18n();
  if (!error) return null;
  const msg = (error as Error)?.message ?? String(error);
  if (msg === "engine-unavailable") return <Notice tone="info">{t("shell.browserBody")}</Notice>;
  return (
    <Notice tone="bad">
      <strong className="font-semibold">{t("c.error")}.</strong> {msg}
    </Notice>
  );
}

/** A labelled control. Use `group` when the content is several buttons rather than one input. */
export function Field({ label, hint, children, group }: { label: string; hint?: string; children: ReactNode; group?: boolean }) {
  const inner = (
    <>
      <span className="mb-1.5 block text-[13px] font-medium text-ink">{label}</span>
      {children}
      {hint && <span className="mt-1.5 block text-[12.5px] text-mute">{hint}</span>}
    </>
  );
  return group ? (
    <div role="group" aria-label={label} className="block">
      {inner}
    </div>
  ) : (
    <label className="block">{inner}</label>
  );
}

export const inputCls =
  "h-9 w-full rounded-md border border-line-strong bg-sunk px-3 text-[13px] text-ink placeholder:text-faint focus:border-volt focus:outline-none";

export function KV({ k, v }: { k: string; v: ReactNode }) {
  return (
    <div className="flex justify-between gap-4 border-b border-line/60 py-2 last:border-0">
      <dt className="text-mute">{k}</dt>
      <dd className="text-right text-ink">{v}</dd>
    </div>
  );
}

/** Same look as inputCls, sized to its content (for selects in a toolbar). */
export const selectCls =
  "h-9 w-auto rounded-md border border-line-strong bg-sunk px-3 text-[13px] text-ink focus:border-volt focus:outline-none";
