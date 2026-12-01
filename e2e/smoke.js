// Runs inside the real webview against the real Rust backend. HOME is a throwaway fixture.
(async () => {
  const { invoke } = window.__TAURI_INTERNALS__;
  const log = (line) => invoke("e2e_log", { line: String(line) });
  const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
  let failures = 0;
  const check = async (name, ok, detail = "") => {
    if (!ok) failures += 1;
    await log(`${ok ? "PASS" : "FAIL"} ${name}${detail ? `  (${detail})` : ""}`);
  };
  const shot = async (name) => {
    await sleep(700);
    await log(`SHOT ${name}`);
    await sleep(900);
  };
  const button = (label, exact = true) =>
    [...document.querySelectorAll("button")].find((b) => (exact ? b.textContent.trim() === label : b.textContent.includes(label)));
  const until = async (fn, what, ms = 45000) => {
    const end = Date.now() + ms;
    while (Date.now() < end) {
      const value = await fn();
      if (value) return value;
      await sleep(120);
    }
    throw new Error(`timed out waiting for ${what}`);
  };
  const go = async (label) => {
    [...document.querySelectorAll("aside nav button")].find((b) => b.textContent.includes(label)).click();
    await sleep(350);
  };
  const drawerOnScreen = async (name) => {
    const drawer = await until(() => document.querySelector("aside[role=dialog]"), `${name} drawer`);
    await sleep(600);
    const box = drawer.getBoundingClientRect();
    const position = getComputedStyle(drawer).position;
    await check(`${name} drawer is visible`, position === "fixed" && box.left >= 0 && box.right <= innerWidth && box.top >= 0 && box.bottom <= innerHeight,
      `${position} ${Math.round(box.left)},${Math.round(box.top)} ${Math.round(box.width)}x${Math.round(box.height)}`);
  };
  const closeDrawer = async () => {
    document.querySelector("aside[role=dialog] [aria-label=Close]").click();
    await until(() => !document.querySelector("aside[role=dialog]"), "drawer to close", 3000);
  };
  const hold = async () => {
    const target = await until(() => button("Hold to", false), "hold button");
    target.dispatchEvent(new PointerEvent("pointerdown", { bubbles: true }));
    await sleep(1400);
    target.dispatchEvent(new PointerEvent("pointerup", { bubbles: true }));
  };

  try {
    await until(() => document.querySelector("aside nav"), "shell");
    if ((await invoke("get_settings")).onboarded) {
      throw new Error("onboarding was completed before the test began: was the window clicked?");
    }
    await until(() => button("Approve Home and Applications"), "onboarding");
    await check("first run asks before reading any folder", (await invoke("get_settings")).approvedRoots.length === 0);
    await shot("01-onboarding");
    button("Approve Home and Applications").click();
    await until(async () => (await invoke("get_settings")).onboarded, "onboarding to finish");

    await until(async () => (await invoke("get_telemetry"))?.health, "telemetry");
    const sample = await invoke("get_telemetry");
    await check("telemetry reports real memory and disk", sample.memory.total > 1e9 && sample.volume.total > 1e10);
    await check("health score is in range", sample.health.overall >= 0 && sample.health.overall <= 100, sample.health.overall);
    await until(() => !document.body.textContent.includes("Reading…"), "sidebar health");
    await shot("02-command-center");
    await check("ambient motion stays off while the window is unfocused", document.hasFocus() || !document.documentElement.dataset.pulse);

    await check("new users start in Simple mode", (await invoke("get_settings")).mode === "simple" && Boolean(button("Scan my Mac")));
    await shot("02a-simple-home");
    (await until(() => button("Scan my Mac"), "Scan my Mac")).click();
    await until(() => document.body.textContent.includes("You can safely free"), "one-button answer", 120000);
    await check("one button runs both scans and gives an answer", true);
    await shot("02b-simple-answer");
    (await until(() => button("Switch to Pro"), "mode switch")).click();
    await until(async () => (await invoke("get_settings")).mode === "pro", "pro mode");
    await go("Storage Intelligence");
    const summary = await until(() => invoke("get_storage_summary"), "storage scan");
    await check("scan found the fixture files", summary.files >= 8, `${summary.files} files`);
    await check("wire format: size buckets", Array.isArray(summary.over100Mb) && Array.isArray(summary.over1Gb));
    const homeNode = await invoke("get_storage_tree", { path: (await invoke("get_permissions")).home, depth: 1 });
    await check("sparse 8 GB disk image counted by allocation", homeNode.size < 1e9, `${homeNode.size} bytes in home`);
    await check("hogs detected", summary.hogs.some((h) => h.kind === "nodeModules"), summary.hogs.map((h) => h.kind).join(","));
    await until(() => document.querySelector(".tile"), "treemap tiles");
    await check("map rendered real tiles", document.querySelectorAll(".tile").length > 2, document.querySelectorAll(".tile").length);
    document.querySelector("main").scrollTo(0, 380);
    await shot("03-storage-map");
    button("Holographic").click();
    await sleep(900);
    await shot("04-storage-holo");

    button("Explorer").click();
    await until(() => document.body.textContent.includes("Documents"), "explorer rows");
    await check("explorer lists the approved folder", !document.body.textContent.includes("could not be read"));
    await shot("05-explorer");
    [...document.querySelectorAll("main .row-hover")].find((r) => r.textContent.includes("Documents")).click();
    await drawerOnScreen("item details");
    await closeDrawer();

    const refused = await invoke("list_directory", { path: "/etc", showHidden: false }).catch((e) => e);
    await check("unapproved folders are refused", refused.kind === "permission", refused.message);

    const settings = await invoke("get_settings");
    await invoke("save_settings", { settings: { ...settings, cleanupMode: "delete" } });
    const home = (await invoke("get_permissions")).home;
    const cleanerReady = async () => {
      await sleep(500);
      await until(async () => !(await invoke("job_running", { kind: "cleaner" })), "cleaner scan");
      await until(() => button("Review cleanup"), "cleaner results");
      await sleep(300);
    };

    await go("Smart Cleaner");
    const report = await until(() => invoke("get_cleaner_report"), "cleaner scan");
    await check("cleaner found the fixture cache", report.targets.some((t) => t.id === "app-caches" && t.items.length > 0));
    await check("developer caches are not preselected", report.targets.filter((t) => t.group === "developer").every((t) => !t.selectedByDefault));
    await check("Docker preview comes from Docker's own report", report.docker.resources.some((r) => r.id === "builder" && r.reclaimable === 500000000));
    await until(() => button("Review cleanup"), "review button");
    await shot("06-cleaner-results");

    button("Review cleanup").click();
    await until(() => button("Hold to", false), "deletion preview");
    await shot("07-deletion-preview");
    await hold();
    await until(() => button("Stop after this item"), "stop button");
    await until(() => /[1-9] \/ \d/.test(document.querySelector("[role=dialog] footer")?.textContent ?? ""), "first item to finish");
    button("Stop after this item").click();
    await until(() => button("Done"), "stopped result");
    await shot("08-cleanup-stopped");
    const stopped = (await invoke("list_cleanup_runs", { limit: 1 }))[0];
    await check("Stop ends a cleanup early", stopped.status === "cancelled" && stopped.itemsOk > 0 && stopped.itemsSkipped > 0, JSON.stringify(stopped));
    await check("the result says it was stopped", document.body.textContent.includes("Cleanup stopped"));
    button("Done").click();
    await cleanerReady();

    document.querySelector('[aria-label="Select Build cache"]').click();
    await sleep(200);
    button("Review cleanup").click();
    await until(() => button("Hold to", false), "second preview");
    await hold();
    await until(() => button("Done"), "cleanup result");
    await shot("08-cleanup-done");
    const finished = (await invoke("list_cleanup_runs", { limit: 1 }))[0];
    await check("a rerun finishes what was left", finished.status === "completed" && finished.itemsFailed === 0, JSON.stringify(finished));
    button("Done").click();
    await cleanerReady();

    const withTrash = await invoke("get_cleaner_report");
    await check("Trash contents are listed", withTrash.trash.accessible && withTrash.trash.count === 1, JSON.stringify(withTrash.trash.count));
    button("Empty Trash…").click();
    await until(() => button("Hold to", false), "Empty Trash preview");
    await hold();
    await until(() => button("Done"), "Empty Trash result");
    button("Done").click();
    await cleanerReady();
    await check("Trash reads empty afterwards", (await invoke("get_cleaner_report")).trash.count === 0);

    const beforeClip = await invoke("get_storage_summary");
    const clip = `${home}/Movies/clip.mov`;
    await check("the clip starts in the scan results", beforeClip.topFiles.some((f) => f.path === clip));
    const clipPlan = await invoke("prepare_paths_plan", { source: "test", title: "Clip", paths: [clip], dry: false });
    await invoke("execute_plan", { planId: clipPlan.id, confirmed: true });
    const afterClip = await invoke("get_storage_summary");
    await check("figures update without a rescan",
      !afterClip.topFiles.some((f) => f.path === clip) && !afterClip.hogs.some((h) => h.path === clip)
        && afterClip.over100Mb[0] === beforeClip.over100Mb[0] - 1 && beforeClip.totalBytes - afterClip.totalBytes >= 139e6 && afterClip.adjustedAt != null,
      `${beforeClip.totalBytes} -> ${afterClip.totalBytes}`);
    const movies = await invoke("get_storage_tree", { path: `${home}/Movies`, depth: 1 });
    await check("the map loses the removed file", !(movies?.children ?? []).some((c) => c.name === "clip.mov"));
    await go("Storage Intelligence");
    await until(() => document.body.textContent.includes("updated after cleanup"), "adjusted label");
    await check("adjusted figures are labelled", true);

    const clipHere = async () => (await invoke("list_directory", { path: `${home}/Movies`, showHidden: false })).entries.some((e) => e.name === "clip.mov");
    await check("the clip has left its folder", !(await clipHere()));
    await go("Scan History");
    await until(() => button("Undo"), "Undo button").then((b) => b.click());
    await until(clipHere, "clip to come back", 8000);
    await check("Undo puts a file back where it was", true);
    const undone = (await invoke("list_cleanup_runs", { limit: 1 }))[0];
    await check("the log records the restore", undone.restorable === 0 && undone.bytesRestored >= 139e6, JSON.stringify(undone));
    await shot("08c-undo");
    const twice = await invoke("restore_items", { runId: undone.id, itemIds: (await invoke("get_cleanup_items", { runId: undone.id })).map((i) => i.id) });
    await check("the same item cannot be restored twice", twice.restored === 0);
    const again = await invoke("prepare_paths_plan", { source: "test", title: "Clip", paths: [clip], dry: false });
    await invoke("execute_plan", { planId: again.id, confirmed: true });

    await invoke("start_duplicate_scan", { roots: [home], excluded: [], minSize: 1024 });
    const dupes = await until(() => invoke("get_duplicate_report"), "duplicate scan");
    await check("duplicates found", dupes.groups.length === 2 && dupes.groups[0].files.length === 3, `${dupes.groups.length} groups`);
    await check("APFS clones free nothing and are not counted", dupes.groups[1].recoverable === 0 && dupes.recoverable === dupes.groups[0].recoverable, `${dupes.recoverable}`);
    const all = dupes.groups[0].files.map((f) => f.path);
    const blocked = await invoke("prepare_duplicate_plan", { paths: all, dry: true }).catch((e) => e);
    await check("removing every copy is refused", blocked.kind === "safety", blocked.message);
    await go("Duplicate Finder");
    await shot("09-duplicates");
    [...document.querySelectorAll("main button")].find((b) => b.textContent.includes("copy.bin")).click();
    await drawerOnScreen("duplicate compare");
    await closeDrawer();
    const dupePlan = await invoke("prepare_duplicate_plan", { paths: all.slice(1), dry: false });
    await check("duplicate plan is trash-only", dupePlan.items.every((i) => i.action === "trash"));
    await invoke("execute_plan", { planId: dupePlan.id, confirmed: true });
    await check("the group clears once one copy is left", (await invoke("get_duplicate_report")).groups.length === 1);

    const escape = await invoke("prepare_paths_plan", {
      source: "test", title: "Escape", paths: ["/etc/hosts", "/System/Library", `${settings.approvedRoots[0]}/.ssh/id_ed25519`], dry: false,
    });
    await check("protected paths are blocked in plans", escape.blockedCount === 3, escape.items.map((i) => i.blocked).join(" | "));
    const unconfirmed = await invoke("execute_plan", { planId: escape.id, confirmed: false }).catch((e) => e);
    await check("execution requires confirmation", unconfirmed.kind === "safety");
    await invoke("discard_plan", { planId: escape.id });

    await go("Performance Monitor");
    await until(() => document.querySelectorAll("main button.row-hover").length > 10, "process table");
    await shot("10-performance");
    document.querySelector("main button.row-hover").click();
    await drawerOnScreen("process details");
    await closeDrawer();
    const procs = await invoke("list_processes");
    const server = procs.processes.find((p) => p.name === "WindowServer");
    const denied = await invoke("terminate_process", { pid: server.pid, startTime: server.startTime, force: false }).catch((e) => e);
    await check("system processes cannot be terminated", denied.kind === "safety", denied.message);

    await go("Battery Intelligence");
    await shot("11-battery");
    await go("Applications");
    await until(() => document.querySelector("main img"), "app icons", 20000);
    document.querySelector("main button.row-hover").click();
    await drawerOnScreen("application details");
    await closeDrawer();
    const apps = await invoke("list_apps");
    await check("applications listed with metadata", apps.some((a) => a.bundleId));

    [...document.querySelectorAll("main button.row-hover")].find((b) => b.textContent.includes("DisposableTool")).click();
    await drawerOnScreen("uninstall review");
    const supportBox = `[aria-label="Include ${home}/Library/Application Support/DisposableTool"]`;
    (await until(() => document.querySelector(supportBox), "associated files")).click();
    await sleep(200);
    button("Review uninstall").click();
    await until(() => button("Hold to", false), "uninstall preview");
    await shot("11b-uninstall-preview");
    await hold();
    await until(() => button("Done"), "uninstall result");
    const uninstall = (await invoke("list_cleanup_runs", { limit: 1 }))[0];
    await check("uninstall moved the app and chosen data to the Trash", uninstall.source === "uninstall" && uninstall.itemsOk === 2 && uninstall.bytesFreed === 0, JSON.stringify(uninstall));
    button("Done").click();
    await sleep(600);
    await check("the app leaves the list", !(await invoke("list_apps")).some((a) => a.name === "DisposableTool"));

    button("Show macOS apps").click();
    await sleep(1800);
    await shot("12-applications");
    await go("NEXUS AI");
    await until(() => document.body.textContent.includes("System assessment"), "advisor");
    await shot("13-advisor");
    await go("Optimization Center");
    await shot("14-optimization");
    await go("Scan History");
    await shot("15-history");
    await invoke("export_report", { path: `${settings.approvedRoots[0]}/report.md` });
    await check("health report exported", true);

    const rescan = async () => {
      await invoke("start_storage_scan", { deep: false });
      await sleep(400);
      await until(async () => !(await invoke("job_running", { kind: "storage" })), "rescan", 120000);
      return invoke("get_storage_summary");
    };
    const second = await rescan();
    const third = await rescan();
    await check("rescans reuse unchanged folders", second.reusedDirectories > 0, second.reusedDirectories);
    await check("the cache survives a rescan", third.reusedDirectories >= second.reusedDirectories, `${second.reusedDirectories} then ${third.reusedDirectories}`);
    await log("GROW");
    await until(async () => (await invoke("list_directory", { path: `${home}/Documents`, showHidden: false })).entries.some((e) => e.name === "grown.bin" && e.size >= 60e6), "fixture growth");
    await rescan();
    await go("What Changed");
    await until(() => document.body.textContent.includes("grown.bin"), "growth in What Changed");
    await check("What Changed names the file that grew", true);
    await shot("16-changes");
    const snaps = await invoke("list_snapshots");
    const overall = await invoke("compare_snapshots", { from: snaps[snaps.length - 1].id, to: snaps[0].id });
    await check("What Changed sees growth and removal across all scans",
      overall.changes.some((c) => c.name === "grown.bin" && c.isNew && c.delta >= 60e6) && overall.changes.some((c) => c.path.startsWith(`${home}/Movies`) && c.delta <= -139e6),
      overall.changes.map((c) => `${c.name} ${c.delta}`).join(", "));
    await check("What Changed adds up", Math.abs(overall.net - overall.changes.reduce((s, c) => s + c.delta, 0)) < 40e6, `${overall.net}`);
    await go("Developer");
    await until(() => document.body.textContent.includes("No lockfile"), "developer projects");
    const dev = await invoke("get_developer_report");
    await check("projects group their rebuildable folders", dev.projects.some((p) => p.name === "project" && p.artifacts.some((a) => a.name === "node_modules") && !p.hasLockfile));
    const nm = dev.projects.find((p) => p.name === "project").artifacts[0];
    const frees = await invoke("measure_freeable", { path: nm.path });
    await check("developer figures show what would really be freed", frees >= 22e6 && frees <= nm.size + 1e6, `${frees} of ${nm.size}`);
    await until(() => document.body.textContent.includes("frees at least"), "freeable figures");
    await shot("17-developer");

    await go("Settings");
    [...document.querySelectorAll("main button")].find((b) => b.textContent.trim() === "Privacy").click();
    await sleep(300);
    button("Clear history…").click();
    await until(() => document.querySelector("[role=alertdialog]"), "clear confirmation");
    await check("clearing history asks first, and focus is inside the question", document.querySelector("[role=alertdialog]").contains(document.activeElement));
    [...document.querySelectorAll("[role=alertdialog] button")].find((b) => b.textContent.trim() === "Cancel").click();
    await sleep(300);
    await check("cancelling keeps the history", (await invoke("list_cleanup_runs", { limit: 5 })).length > 0);
    [...document.querySelectorAll("main button")].find((b) => b.textContent.trim() === "Appearance").click();
    await sleep(300);
    button("Daylight").click();
    await sleep(500);
    for (const [screen, file] of [["Command Center", "18-light-command"], ["Storage Intelligence", "18-light-storage"], ["Smart Cleaner", "18-light-cleaner"]]) {
      await go(screen);
      await shot(file);
    }
    await check("cached and fresh totals agree", third.files === second.files && third.totalBytes === second.totalBytes);
  } catch (error) {
    failures += 1;
    await log(`FAIL harness: ${error?.message ?? JSON.stringify(error)} [screen: ${document.querySelector("h1")?.textContent}]`);
    await log("SHOT 99-failure");
    await sleep(4000);
  }
  await invoke("e2e_lifecycle", { failures });
})();
