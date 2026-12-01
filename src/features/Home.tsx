import { useEffect, useRef, useState } from "react";
import { ArrowRight, ArrowUpRight, Bell, CheckCircle2, Radar as RadarIcon, ShieldCheck } from "lucide-react";
import { Radar, Ring } from "../components/viz/gauges";
import { Button, Panel, scoreTone, Status } from "../components/ui";
import { api } from "../lib/ipc";
import { ago, bytes, count, shortPath } from "../lib/format";
import { pickBaseline } from "../lib/score";
import { useApp, useCleaner, usePlan, useStorage, useTelemetry, type Route } from "../stores";
import { signed } from "./Changes";
import { FolderAccess, useHome, useLoad } from "./shared";

/** One button, one answer. Everything else is a click away in Pro mode. */
export function Home() {
  const home = useHome();
  const navigate = useApp((s) => s.navigate);
  const roots = useApp((s) => s.settings?.approvedRoots ?? []);
  const mode = useApp((s) => s.settings?.cleanupMode);
  const sample = useTelemetry((s) => s.sample);
  const storage = useStorage();
  const cleaner = useCleaner();
  const [chained, setChained] = useState(false);
  const wasScanning = useRef(false);
  const busy = storage.scanning || cleaner.scanning;

  useEffect(() => {
    if (wasScanning.current && !storage.scanning && chained) {
      setChained(false);
      if (!storage.error) void useCleaner.getState().start();
    }
    wasScanning.current = storage.scanning;
  }, [storage.scanning, storage.error, chained]);

  const alerts = useLoad(() => api.listAlerts(3), [sample == null]);
  const growth = useLoad(async () => {
    const list = await api.listSnapshots();
    const base = pickBaseline(list, "7") ?? list[1];
    return list[0] && base && base.id !== list[0].id ? api.compareSnapshots(base.id, list[0].id) : null;
  }, [storage.summary?.finishedAt]);

  if (roots.length === 0) return <Panel edge><FolderAccess /></Panel>;

  const scan = () => { setChained(true); void storage.start(false); };
  const report = cleaner.report;
  const safeIds = report?.targets.filter((t) => t.selectedByDefault && !t.appRunning).flatMap((t) => t.items) ?? [];
  const safe = safeIds.reduce((s, i) => s + i.size, 0);
  const review = () => void usePlan.getState().open((dry) => api.prepareCleanup(safeIds.map((i) => i.id), [], dry));
  const percent = storage.scanning
    ? (storage.progress && sample ? Math.min(80, (storage.progress.bytes / Math.max(sample.volume.used, 1)) * 80) : 2)
    : 80 + (cleaner.progress?.percent ?? 0) * 0.2;
  const grew = (growth.data?.changes ?? []).filter((c) => c.delta > 0).slice(0, 4);
  const health = sample?.health;

  return (
    <div className="mx-auto max-w-[980px] space-y-4">
      <Panel edge>
        <div className="flex min-h-[320px] flex-col items-center justify-center py-6 text-center">
          {busy ? (
            <>
              <Radar percent={percent} size={210} label="Scanning your Mac" />
              <h1 className="display mt-5 text-2xl text-ink">{storage.scanning ? "Looking through your files" : "Checking what is safe to remove"}</h1>
              <p className="mt-1 text-soft">{storage.scanning ? `${bytes(storage.progress?.bytes ?? 0)} across ${count(storage.progress?.files ?? 0)} files` : cleaner.progress?.current}</p>
              <Button className="mt-4" onClick={() => { setChained(false); storage.cancel(); cleaner.cancel(); }}>Cancel</Button>
            </>
          ) : report ? (
            <>
              <CheckCircle2 size={34} strokeWidth={1.4} className="text-good" />
              <h1 className="display mt-3 text-[34px] leading-tight text-ink">{safe > 0 ? <>You can safely free {bytes(safe)}</> : "Nothing needs cleaning"}</h1>
              <p className="mt-1 max-w-lg text-balance text-soft">{safe > 0 ? `Caches, logs and temporary files that apps recreate. You will see every item first.${mode === "trash" ? " They go to the Trash, and the space returns when you empty it." : ""}` : "No low-risk clutter was found."}</p>
              <div className="mt-5 flex gap-2">
                {safe > 0 && <Button variant="primary" onClick={review}>See what will be removed</Button>}
                <Button icon={RadarIcon} onClick={scan}>Scan again</Button>
              </div>
              <p className="mt-3 text-xs text-faint">Checked {ago(report.scannedAt)}</p>
            </>
          ) : (
            <>
              <h1 className="display text-[34px] leading-tight text-ink">What is filling your Mac?</h1>
              <p className="mt-1 max-w-md text-soft">One scan shows where your space went and what is safe to remove. Scanning changes nothing.</p>
              <Button variant="primary" icon={RadarIcon} className="mt-5 !h-11 !px-6 !text-[15px]" onClick={scan}>Scan my Mac</Button>
              <p className="mt-3 flex items-center gap-1.5 text-xs text-soft"><ShieldCheck size={13} className="text-accent" />Everything stays on this Mac</p>
            </>
          )}
        </div>
      </Panel>
      <div className="grid gap-4 md:grid-cols-2">
        <Panel title="This Mac">
          <div className="flex items-center gap-5">
            <Ring value={health?.overall ?? null} size={84} stroke={7}><span className="display text-2xl text-ink">{health ? Math.round(health.overall) : "--"}</span></Ring>
            <div className="min-w-0 space-y-1.5">
              <div className="text-ink">{sample ? `${bytes(sample.volume.available)} free of ${bytes(sample.volume.total)}` : "Reading…"}</div>
              {health && <Status tone={scoreTone(health.storage.score)}>Storage: {health.storage.status}</Status>}
              {health && <div><Status tone={scoreTone(health.memory.score)}>Memory: {health.memory.status}</Status></div>}
              {health?.battery && <div><Status tone={scoreTone(health.battery.score)}>Battery: {health.battery.status}</Status></div>}
            </div>
          </div>
        </Panel>
        <Panel title="What grew" aside={<Button size="sm" onClick={() => navigate("changes")}>See all<ArrowRight size={12} /></Button>}>
          {grew.length === 0 ? <p className="text-soft">{growth.data ? "Nothing grew noticeably." : "Appears after your second scan."}</p> : (
            <ul className="space-y-1">
              {grew.map((c) => (
                <li key={c.path} className="flex items-center gap-2"><ArrowUpRight size={14} className="shrink-0 text-serious" />
                  <span className="min-w-0 flex-1 truncate text-[13px] text-ink" title={c.path}>{shortPath(c.path, home)}</span><span className="mono text-xs text-soft">{signed(c.delta)}</span></li>
              ))}
            </ul>
          )}
        </Panel>
      </div>
      {(alerts.data?.length ?? 0) > 0 && (
        <Panel title={<span className="flex items-center gap-2"><Bell size={13} />Recent alerts</span>}>
          {alerts.data!.map((a) => (
            <button key={a.id} type="button" onClick={() => navigate(a.route as Route)} className="row-hover flex w-full items-center gap-3 rounded-lg px-2 py-2 text-left">
              <span className="min-w-0 flex-1"><span className="block text-[13px] text-ink">{a.title}</span><span className="block truncate text-xs text-soft">{a.detail}</span></span>
              <span className="text-xs text-faint">{ago(a.ts)}</span>
            </button>
          ))}
        </Panel>
      )}
    </div>
  );
}
