// Files emptied from the Recycle Bin. Each drive has its own bin; emptying it deletes the
// `$R…` file (the data) and the `$I…` record (original path and deletion time). A quick scan
// finds both while their entries survive and shows the files under their original names.

import { useApp } from "../lib/app";
import { bytes } from "../lib/format";
import type { Device, Volume } from "../lib/api";
import { useI18n } from "../i18n";
import { Button, Empty, ErrorText, Notice, PageHeader } from "../components/ui";

export default function RecycleBin() {
  const { t } = useI18n();
  const { system, systemError, startRecovery } = useApp();

  const deviceOf = (v: Volume): Device | undefined => system?.devices.find((d) => d.volumes.some((x) => x.letter === v.letter));
  const volumes = (system?.volumes ?? []).filter((v) => v.drive_type === "fixed" && v.filesystem);
  const trimmed = volumes.some((v) => {
    const d = deviceOf(v);
    return d?.ssd && d.trim;
  });

  return (
    <div>
      <PageHeader title={t("rb.title")} lead={t("rb.lead")} />
      <div className="mb-8 max-w-[760px] space-y-3">
        <Notice tone="info">{t("rb.stillThere")}</Notice>
        <Notice tone="warn">{t("rb.stop")}</Notice>
        {trimmed && <Notice tone="warn">{t("rb.trim")}</Notice>}
      </div>
      <ErrorText error={systemError ? new Error(systemError) : null} />
      {system && volumes.length === 0 && <Empty>{t("rb.none")}</Empty>}
      {volumes.length > 0 && (
        <table className="data-table">
          <thead>
            <tr>
              <th className="w-14">{t("rb.drive")}</th>
              <th>{t("c.name")}</th>
              <th className="w-24">{t("rb.fs")}</th>
              <th className="w-40">{t("rb.media")}</th>
              <th className="w-28 text-right">{t("c.size")}</th>
              <th className="w-56" />
            </tr>
          </thead>
          <tbody>
            {volumes.map((v) => {
              const d = deviceOf(v);
              const letter = v.letter.slice(0, 2);
              return (
                <tr key={v.letter}>
                  <td className="font-semibold">{letter}</td>
                  <td>
                    {v.label ?? <span className="text-faint">{t("dt.fixed")}</span>}
                    {v.is_system && <span className="ml-3 text-[12.5px] text-mute">{t("drv.system")}</span>}
                  </td>
                  <td className="text-mute">{v.filesystem}</td>
                  <td className={d?.ssd && d.trim ? "text-warn" : "text-mute"}>
                    {d?.ssd ? (d.trim ? t("rb.ssdTrim") : t("drv.ssd")) : d?.ssd === false ? t("drv.hdd") : "—"}
                  </td>
                  <td className="tabular text-right font-mono text-mute">{bytes(v.total_bytes)}</td>
                  <td className="text-right">
                    <Button variant="primary" className="h-8" onClick={() => startRecovery({ source: letter, mode: "quick", recycleBin: true })}>
                      {t("rb.search")}
                    </Button>
                  </td>
                </tr>
              );
            })}
          </tbody>
        </table>
      )}
      <p className="mt-6 max-w-[760px] text-[13px] text-mute">{t("rb.how")}</p>
    </div>
  );
}
