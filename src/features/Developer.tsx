import { useEffect, useMemo, useState } from "react";
import { Code2, Container, FolderGit2, Info, Smartphone, Trash2 } from "lucide-react";
import { Button, Check, EmptyState, Panel, ScreenHeader, Segmented, Skeleton, Status, Tag } from "../components/ui";
import { VirtualList } from "../components/ui/interactive";
import { api } from "../lib/ipc";
import { ago, bytes, shortPath } from "../lib/format";
import { useApp, useStorage } from "../stores";
import { itemMenu, reveal, reviewTrash, useHome, useLoad } from "./shared";

const STALE = [{ value: "0", label: "All" }, { value: "30", label: "Unused 1 month" }, { value: "90", label: "3 months" }, { value: "180", label: "6 months" }];

export function Developer() {
  const home = useHome();
  const navigate = useApp((s) => s.navigate);
  const summary = useStorage((s) => s.summary);
  const report = useLoad(() => api.getDeveloperReport(), [summary?.finishedAt, summary?.adjustedAt]);
  const [stale, setStale] = useState("0");
  const [picked, setPicked] = useState<Set<string>>(new Set());
  const projects = useMemo(() => {
    const limit = Date.now() / 1000 - Number(stale) * 86_400;
    return (report.data?.projects ?? []).filter((p) => stale === "0" || (p.lastUsed > 0 && p.lastUsed < limit));
  }, [report.data, stale]);
  const total = projects.reduce((s, p) => s + p.total, 0);
  const selected = projects.flatMap((p) => p.artifacts).filter((a) => picked.has(a.path));
  // One folder at a time: each can hold hundreds of thousands of files.
  const [frees, setFrees] = useState<Record<string, number>>({});
  const next = [...selected, ...projects.flatMap((p) => p.artifacts)].find((a) => frees[a.path] === undefined)?.path;
  useEffect(() => {
    if (!next) return;
    let alive = true;
    const store = (size: number) => alive && setFrees((f) => ({ ...f, [next]: size }));
    api.measureFreeable(next).then(store).catch(() => store(0));
    return () => { alive = false; };
  }, [next]);
  useEffect(() => setFrees({}), [summary?.finishedAt, summary?.adjustedAt]);
  const freed = (paths: string[]) => paths.every((p) => frees[p] !== undefined) ? paths.reduce((s, p) => s + frees[p], 0) : null;
  const totalFreed = freed(projects.flatMap((p) => p.artifacts.map((a) => a.path)));
  const toggle = (paths: string[], on: boolean) => setPicked((s) => {
    const next = new Set(s);
    paths.forEach((p) => (on ? next.add(p) : next.delete(p)));
    return next;
  });
  const header = <ScreenHeader title="Developer" subtitle="Rebuildable space, grouped by project and when you last worked on it." />;

  if (report.loading && !report.data) return <div className="space-y-4">{header}<Skeleton className="h-64" /></div>;
  if (!report.data) {
    return <div className="space-y-4">{header}<Panel edge><EmptyState icon={Code2} title="Scan first" body="Projects are found from your latest storage scan."><Button variant="primary" onClick={() => navigate("storage")}>Go to storage scan</Button></EmptyState></Panel></div>;
  }
  return (
    <div className="space-y-4 pb-16">
      {header}
      <Panel padded={false} title={<span className="flex items-center gap-2"><FolderGit2 size={13} />Projects</span>}
        aside={<div className="flex items-center gap-3"><span className="text-xs text-soft">{bytes(total)} on disk{totalFreed != null ? `, frees at least ${bytes(totalFreed)}` : ", measuring what it would free…"}</span><Segmented layoutId="dev-stale" value={stale} onChange={setStale} options={STALE} /></div>}>
        {projects.length === 0 ? <p className="px-5 py-6 text-soft">No projects match.</p> : (
          <VirtualList label="Projects" items={projects} rowHeight={58} maxHeight={520} keyOf={(p) => p.path} render={(p) => {
            const paths = p.artifacts.map((a) => a.path);
            const on = paths.filter((x) => picked.has(x)).length;
            return (
              <div className="row-hover flex h-full items-center gap-3 border-b border-line/40 px-5" onContextMenu={itemMenu(p.path, "developer")}>
                <Check label={`Select build files in ${p.name}`} checked={on === paths.length} indeterminate={on > 0 && on < paths.length} onChange={(v) => toggle(paths, v)} />
                <div className="min-w-0 flex-1">
                  <div className="flex items-center gap-2"><span className="truncate text-[13px] text-ink">{p.name}</span>
                    {!p.hasLockfile && <Status tone="warn">No lockfile: a reinstall may differ</Status>}</div>
                  <div className="mono truncate text-[11px] text-faint">{shortPath(p.path, home)} · {p.artifacts.map((a) => `${a.name} ${bytes(a.size)}`).join(", ")}</div>
                </div>
                <span className="w-32 shrink-0 text-right text-xs text-soft">{p.lastUsed ? `Edited ${ago(p.lastUsed * 1000)}` : "Unknown"}</span>
                <div className="w-32 shrink-0 text-right"><div className="mono text-[13px] text-ink">{bytes(p.total)}</div><div className="text-[11px] text-soft">{freed(paths) == null ? "measuring…" : `frees ${bytes(freed(paths))}+`}</div></div>
              </div>
            );
          }} />
        )}
        <p className="flex items-start gap-1.5 border-t border-line px-5 py-3 text-xs text-soft"><Info size={13} className="mt-0.5 shrink-0" />Only build output and dependencies are offered. Your source code is never selected, and everything goes to the Trash. Package managers share files between projects, so a folder can free less than its size.</p>
      </Panel>
      {report.data.simulators.length > 0 && (
        <Panel padded={false} title={<span className="flex items-center gap-2"><Smartphone size={13} />Simulators</span>} aside={<span className="text-xs text-soft">Remove these in Xcode, so its records stay correct</span>}>
          <VirtualList label="Simulators" items={report.data.simulators} rowHeight={38} maxHeight={260} keyOf={(s) => s.path} render={(s) => (
            <div className="flex h-full items-center gap-3 border-b border-line/40 px-5">
              <span className="min-w-0 flex-1 truncate text-[13px] text-ink">{s.name}</span><Tag>{s.runtime}</Tag>
              <span className="mono w-20 text-right text-xs text-soft">{bytes(s.size)}</span><Button size="sm" onClick={() => reveal(s.path)}>Reveal</Button>
            </div>
          )} />
        </Panel>
      )}
      {report.data.shared.length > 0 && (
        <Panel padded={false} title={<span className="flex items-center gap-2"><Container size={13} />Shared tools</span>}>
          {report.data.shared.map((h) => (
            <div key={h.path} className="flex h-11 items-center gap-3 border-b border-line/40 px-5 last:border-0">
              <span className="min-w-0 flex-1 truncate text-[13px] text-ink" title={h.path}>{shortPath(h.path, home)}</span>
              <span className="mono text-xs text-soft">{bytes(h.size)}</span>
              {h.kind === "xcodeDerivedData" || h.kind === "docker" ? <Button size="sm" onClick={() => navigate("cleaner")}>Open cleaner</Button> : <Button size="sm" onClick={() => reveal(h.path)}>Reveal</Button>}
            </div>
          ))}
        </Panel>
      )}
      {selected.length > 0 && (
        <div className="sticky bottom-0 z-10 flex items-center gap-4 rounded-xl border border-accent/30 bg-[var(--panel-solid)] px-5 py-3">
          <div><div className="label">Frees at least</div><div className="display text-xl text-ink">{freed(selected.map((a) => a.path)) == null ? "Measuring…" : bytes(freed(selected.map((a) => a.path)))}</div></div>
          <Button size="sm" onClick={() => setPicked(new Set())}>Clear</Button>
          <Button variant="primary" icon={Trash2} className="ml-auto" onClick={() => reviewTrash(selected.map((a) => a.path), "developer", "Project build files", () => { setPicked(new Set()); void report.reload(); })}>Review move to Trash</Button>
        </div>
      )}
    </div>
  );
}
