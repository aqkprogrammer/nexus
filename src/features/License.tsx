import { useEffect, useState } from "react";
import { ExternalLink, KeyRound, RefreshCw } from "lucide-react";
import { Button, Input, KeyValue, Status, Toggle } from "../components/ui";
import { ConfirmDialog } from "../components/ui/interactive";
import { api, on } from "../lib/ipc";
import { percent } from "../lib/format";
import { toast, useApp, useLicense } from "../stores";
import type { LicenseStatus, UpdateInfo } from "../lib/types";

const LABEL: Record<LicenseStatus["state"], string> = {
  unlocked: "Unlocked build", licensed: "Licensed", trial: "Free trial", expired: "Trial ended", revoked: "License no longer valid",
};

export function LicensePanel() {
  const status = useLicense((s) => s.status);
  const [key, setKey] = useState("");
  const [busy, setBusy] = useState(false);
  const [leaving, setLeaving] = useState(false);
  const act = async (work: () => Promise<LicenseStatus>, done: string) => {
    setBusy(true);
    try {
      useLicense.setState({ status: await work() });
      setKey("");
      toast.good(done);
    } catch (error) {
      toast.error("That did not work", error);
    } finally {
      setBusy(false);
    }
  };
  if (!status) return null;
  const store = (page: "buy" | "portal") => api.openStore(page).catch((e) => toast.error("Could not open the page", e));
  return (
    <div className="space-y-4">
      <div className="flex items-center gap-3"><KeyRound size={20} className="text-accent" /><span className="display text-xl text-ink">{LABEL[status.state]}</span>
        {status.state === "trial" && <Status tone={status.daysLeft <= 3 ? "warn" : "good"}>{status.daysLeft} {status.daysLeft === 1 ? "day" : "days"} left</Status>}</div>
      {status.state === "unlocked" ? <p className="text-soft">This copy was built without a store, so everything is available.</p> : (
        <>
          {!status.canClean && <p className="text-soft">Scanning, What Changed, alerts and Undo keep working. Removing files needs a license.</p>}
          {status.keyHint && <KeyValue label="License key" value={status.keyHint} />}
          {status.state !== "licensed" && (
            <form className="flex gap-2" onSubmit={(e) => { e.preventDefault(); void act(() => api.activateLicense(key), "License activated. Thank you."); }}>
              <Input aria-label="License key" value={key} onChange={(e) => setKey(e.target.value)} placeholder="Paste your license key" className="mono flex-1" autoComplete="off" spellCheck={false} />
              <Button variant="primary" disabled={busy || !key.trim()} onClick={() => void act(() => api.activateLicense(key), "License activated. Thank you.")}>{busy ? "Checking…" : "Activate"}</Button>
            </form>
          )}
          <div className="flex flex-wrap gap-2">
            {status.state !== "licensed" && status.canBuy && <Button icon={ExternalLink} onClick={() => void store("buy")}>Buy a license</Button>}
            {status.canManage && <Button icon={ExternalLink} onClick={() => void store("portal")}>Manage purchases</Button>}
            {status.keyHint && <Button disabled={busy} onClick={() => void act(() => api.recheckLicense(), "License checked")}>Check again</Button>}
            {status.keyHint && <Button disabled={busy} onClick={() => setLeaving(true)}>Deactivate this Mac…</Button>}
          </div>
          <p className="text-xs text-soft">Activating sends your key and this Mac's model to Polar, the payment provider, and NEXUS confirms it weekly. Being offline never locks you out.</p>
        </>
      )}
      <ConfirmDialog open={leaving} title="Deactivate this Mac?" body="This frees a place so you can use the key on another Mac." confirmLabel="Deactivate"
        onCancel={() => setLeaving(false)} onConfirm={() => { setLeaving(false); void act(() => api.deactivateLicense(), "This Mac is deactivated"); }} />
    </div>
  );
}

export function UpdatePanel() {
  const settings = useApp((s) => s.settings);
  const update = useApp((s) => s.updateSettings);
  const [info, setInfo] = useState<UpdateInfo | null>(null);
  const [busy, setBusy] = useState(false);
  const [asking, setAsking] = useState(false);
  const [progress, setProgress] = useState<number | null>(null);
  useEffect(() => on<{ done: number; total: number | null }>("update://progress", (p) => setProgress(p.total ? (p.done / p.total) * 100 : null)), []);
  const check = async () => {
    setBusy(true);
    try {
      const found = await api.checkUpdate();
      setInfo(found);
      useLicense.setState({ update: found.available });
    } catch (error) {
      toast.error("Could not check for updates", error);
    } finally {
      setBusy(false);
    }
  };
  const install = async () => {
    setBusy(true);
    try {
      await api.installUpdate();
    } catch (error) {
      toast.error("The update was not installed", error);
    } finally {
      setBusy(false);
      setProgress(null);
    }
  };
  return (
    <div className="mt-5 space-y-3 border-t border-line pt-5">
      <div className="flex items-center gap-3">
        <Button icon={RefreshCw} disabled={busy} onClick={() => void check()}>Check for updates</Button>
        {info?.available && <Button variant="primary" disabled={busy} onClick={() => setAsking(true)}>{busy ? `Installing${progress != null ? ` ${percent(progress)}` : "…"}` : `Install ${info.available}`}</Button>}
        {info && !info.available && <span className="text-soft">{info.configured ? "You have the latest version." : "This copy was built without an update source."}</span>}
      </div>
      {info?.notes && <p className="max-h-40 overflow-y-auto whitespace-pre-wrap text-xs text-soft">{info.notes}</p>}
      <div className="flex items-center justify-between gap-6"><div><div className="text-[13px] text-ink">Check daily</div><div className="text-xs text-soft">Contacts the download server. Updates install only when you choose to.</div></div>
        <Toggle label="Check for updates daily" checked={settings?.checkUpdates ?? true} onChange={(checkUpdates) => void update({ checkUpdates })} /></div>
      <ConfirmDialog open={asking} title={`Install ${info?.available}?`} body="NEXUS will download it, verify its signature, then restart." confirmLabel="Install and restart"
        onCancel={() => setAsking(false)} onConfirm={() => { setAsking(false); void install(); }} />
    </div>
  );
}

/** Sits above the mode switch. Quiet until there is something to do. */
export function SalesNotice({ collapsed }: { collapsed: boolean }) {
  const { status, update } = useLicense();
  const open = (section: string) => { useApp.setState({ settingsSection: section, route: "settings" }); };
  if (collapsed) return null;
  const pill = "flex h-8 w-full items-center rounded-lg border border-accent/30 bg-accent/10 px-2.5 text-xs text-ink";
  return (
    <div className="space-y-1.5 px-2.5 pb-2 empty:hidden">
      {update && <button type="button" className={pill} onClick={() => open("About")}>Update to {update}</button>}
      {status && ["trial", "expired", "revoked"].includes(status.state) && (
        <button type="button" className={pill} onClick={() => open("License")}>{status.state === "trial" ? `Trial: ${status.daysLeft} ${status.daysLeft === 1 ? "day" : "days"} left` : LABEL[status.state]}</button>
      )}
    </div>
  );
}
