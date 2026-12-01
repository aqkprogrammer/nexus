import { useEffect, useMemo, useState } from "react";
import { ArrowDownRight, ArrowUpRight, GitCompareArrows, Info, Radar as RadarIcon } from "lucide-react";
import { Button, EmptyState, ErrorState, Panel, ScreenHeader, Segmented, Select, Skeleton, Status, Tag, cx } from "../components/ui";
import { VirtualList, rowProps } from "../components/ui/interactive";
import { api } from "../lib/ipc";
import { bytes, dateTime, shortPath } from "../lib/format";
import { pickBaseline } from "../lib/score";
import { useApp, useStorage } from "../stores";
import type { Change } from "../lib/types";
import { ItemDrawer, itemMenu, useHome, useLoad } from "./shared";

export function signed(delta: number) {
  return `${delta >= 0 ? "+" : "−"}${bytes(Math.abs(delta))}`;
}

const RANGES = [{ value: "last", label: "Last scan" }, { value: "7", label: "7 days" }, { value: "30", label: "30 days" }, { value: "custom", label: "Choose" }];

export function Changes() {
  const home = useHome();
  const navigate = useApp((s) => s.navigate);
  const frequency = useApp((s) => s.settings?.scanFrequency);
  const update = useApp((s) => s.updateSettings);
  const { scanning, start, summary } = useStorage();
  const snapshots = useLoad(() => api.listSnapshots(), [summary?.finishedAt]);
  const [range, setRange] = useState("last");
  const [custom, setCustom] = useState<string | null>(null);
  const [direction, setDirection] = useState("all");
  const [details, setDetails] = useState<Change | null>(null);
  const list = snapshots.data ?? [];
  const latest = list[0];
  const baseline = range === "custom" ? list.find((s) => String(s.id) === custom) ?? list[1] : pickBaseline(list, range);
  const report = useLoad(
    () => (latest && baseline && baseline.id !== latest.id ? api.compareSnapshots(baseline.id, latest.id) : Promise.resolve(null)),
    [latest?.id, baseline?.id],
  );
  useEffect(() => { if (range === "custom" && !custom && list[1]) setCustom(String(list[1].id)); }, [range, custom, list]);
  const shown = useMemo(
    () => (report.data?.changes ?? []).filter((c) => direction === "all" || (direction === "up") === (c.delta > 0)),
    [report.data, direction],
  );
  const biggest = shown.reduce((m, c) => Math.max(m, Math.abs(c.delta)), 1);

  const header = (
    <ScreenHeader title="What Changed" subtitle="See exactly what grew, and what went away.">
      <Button variant="primary" icon={RadarIcon} disabled={scanning} onClick={() => void start(false)}>{scanning ? "Scanning…" : "Scan now"}</Button>
    </ScreenHeader>
  );

  if (snapshots.loading && !snapshots.data) return <div className="space-y-4">{header}<Skeleton className="h-72" /></div>;
  if (list.length < 2) {
    return (
      <div className="space-y-4">
        {header}
        <Panel edge>
          <EmptyState icon={GitCompareArrows} title={list.length === 0 ? "No scans to compare yet" : "One scan recorded"}
            body={list.length === 0 ? "NEXUS remembers folder sizes at each scan. Run one now, and the next will show what changed." : "Scan again later, or let NEXUS do it daily in the background, and the difference appears here."}>
            {list.length === 0 && <Button variant="primary" onClick={() => navigate("storage")}>Go to storage scan</Button>}
            {frequency === "manual" && <Button onClick={() => void update({ scanFrequency: "daily" })}>Scan daily in the background</Button>}
            {frequency !== "manual" && <Tag>Automatic scans: {frequency}</Tag>}
          </EmptyState>
        </Panel>
      </div>
    );
  }

  const r = report.data;
  return (
    <div className="space-y-4">
      {header}
      <div className="flex flex-wrap items-center gap-2">
        <Segmented layoutId="change-range" value={range} onChange={setRange} options={RANGES} />
        {range === "custom" && custom && (
          <Select label="Compare with" value={custom} onChange={setCustom} options={list.slice(1).map((s) => ({ value: String(s.id), label: dateTime(s.takenAt) }))} />
        )}
        {r && <span className="text-xs text-soft">{dateTime(r.from)} to {dateTime(r.to)}</span>}
      </div>
      {report.error ? <ErrorState title="These scans could not be compared" body={report.error} onRetry={() => void report.reload()} />
        : !r ? (report.loading ? <Skeleton className="h-56" /> : <Panel><EmptyState icon={GitCompareArrows} title="Nothing that far back" body="Pick a shorter range, or choose a scan." /></Panel>) : (
        <>
          <Panel edge>
            <div className="flex flex-wrap items-center gap-x-12 gap-y-4">
              <div className="min-w-56">
                <div className="label">Your files</div>
                <div className={cx("display text-[40px] leading-tight", r.net > 0 ? "text-serious" : "text-good")}>{signed(r.net)}</div>
                <div className="text-soft">{r.net > 0 ? "more than before" : r.net < 0 ? "less than before" : "no net change"}</div>
              </div>
              <div><div className="label">Grew</div><div className="display text-2xl text-ink">{bytes(r.grown)}</div></div>
              <div><div className="label">Shrank</div><div className="display text-2xl text-ink">{bytes(r.shrunk)}</div></div>
              {r.cleanedByNexus > 0 && <div><div className="label">Cleaned by NEXUS</div><div className="display text-2xl text-ink">{bytes(r.cleanedByNexus)}</div></div>}
            </div>
            {(r.approximate || r.notCompared.length > 0) && (
              <p className="mt-4 flex items-start gap-1.5 text-xs text-soft">
                <Info size={13} className="mt-0.5 shrink-0" />
                <span>
                  {r.approximate && "One of these scans reused unchanged folders, so a file that grew in place could be missed. Deep rescan reads everything. "}
                  {r.notCompared.length > 0 && `Left out because only one scan could see them: ${r.notCompared.slice(0, 4).map((p) => shortPath(p, home)).join(", ")}${r.notCompared.length > 4 ? ` and ${r.notCompared.length - 4} more` : ""}.`}
                </span>
              </p>
            )}
          </Panel>
          <Panel padded={false} title="Where it changed" aside={
            <Segmented layoutId="change-direction" value={direction} onChange={setDirection} options={[{ value: "all", label: "All" }, { value: "up", label: "Grew" }, { value: "down", label: "Shrank" }]} />
          }>
            {shown.length === 0 ? <p className="px-5 py-6 text-soft">No folder changed by more than 10 MB.</p> : (
              <VirtualList label="Changed folders" items={shown} rowHeight={52} maxHeight={560} keyOf={(c) => `${c.path}-${c.delta}`} render={(c) => (
                <div {...rowProps(() => !c.isGone && setDetails(c), `${c.name}, ${signed(c.delta)}`)} onContextMenu={c.isGone ? undefined : itemMenu(c.path, "changes", () => setDetails(c))}
                  className="row-hover flex h-full items-center gap-3 border-b border-line/40 px-5">
                  {c.delta > 0 ? <ArrowUpRight size={16} className="shrink-0 text-serious" /> : <ArrowDownRight size={16} className="shrink-0 text-good" />}
                  <div className="min-w-0 flex-1">
                    <div className="flex items-center gap-2"><span className="truncate text-[13px] text-ink">{c.name}</span>
                      {c.isNew && <Tag>New</Tag>}{c.isGone && <Tag>Removed</Tag>}{c.scattered && <Tag>Spread across smaller items</Tag>}</div>
                    <div className="mono truncate text-[11px] text-faint">{shortPath(c.path, home)}</div>
                  </div>
                  <div className="hidden w-32 md:block"><div className="h-1.5 rounded-full bg-white/5"><div className="h-full rounded-full" style={{ width: `${Math.max(2, (Math.abs(c.delta) / biggest) * 100)}%`, background: c.delta > 0 ? "var(--serious)" : "var(--good)" }} /></div></div>
                  <span className="mono w-24 shrink-0 text-right text-[13px] text-ink">{signed(c.delta)}</span>
                  <span className="mono w-24 shrink-0 text-right text-xs text-soft">{c.isGone ? "gone" : `now ${bytes(c.after)}`}</span>
                </div>
              )} />
            )}
          </Panel>
          {frequency === "manual" && <div className="flex items-center gap-3"><Status tone="neutral">Automatic scans are off.</Status><Button size="sm" onClick={() => void update({ scanFrequency: "daily" })}>Scan daily in the background</Button></div>}
        </>
      )}
      <ItemDrawer source="changes" onClose={() => setDetails(null)} item={details && { path: details.path, size: details.after, kind: "other" }} />
    </div>
  );
}
