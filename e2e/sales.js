// Licensing and updates in the real app. sales.sh sets the state and runs the servers.
(async () => {
  const { invoke } = window.__TAURI_INTERNALS__;
  const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
  const log = (line) => invoke("e2e_log", { line });
  let failures = 0;
  const check = async (name, ok, detail = "") => {
    if (!ok) failures += 1;
    await log(`${ok ? "PASS" : "FAIL"} ${name}  ${ok ? "" : detail}`);
  };
  const until = async (fn, what, ms = 20000) => {
    for (const end = Date.now() + ms; Date.now() < end; await sleep(100)) {
      const value = await fn();
      if (value) return value;
    }
    throw new Error(`timed out: ${what}`);
  };
  const button = (label) => [...document.querySelectorAll("button")].find((b) => b.textContent.trim() === label);
  const attempt = (cmd, args) => invoke(cmd, args).then((ok) => ({ ok }), (error) => ({ error }));
  const mode = async (name) => { await log(`MODE ${name}`); await sleep(1500); };
  try {
    await until(() => document.querySelector("aside nav"), "shell");
    const { home } = await invoke("get_permissions");
    await invoke("approve_root", { path: `${home}/Documents` });
    const plan = (dry) => invoke("prepare_paths_plan", { source: "test", title: "T", paths: [`${home}/Documents/victim.txt`], dry });
    const run = async (dry) => attempt("execute_plan", { planId: (await plan(dry)).id, confirmed: true });
    const there = async () => (await invoke("list_directory", { path: `${home}/Documents`, showHidden: false })).entries.some((e) => e.name === "victim.txt");
    const activate = (key) => attempt("activate_license", { key });

    let s = await invoke("get_license");
    await check("an expired trial is recognised", s.state === "expired" && !s.canClean, JSON.stringify(s));
    const refused = await run(false);
    await check("removing files is refused after the trial", refused.error?.kind === "license" && (await there()), JSON.stringify(refused));
    await check("dry runs stay free", (await run(true)).ok?.dryRun === true);
    await check("scanning stays free", "ok" in (await attempt("start_storage_scan", { deep: false })));
    const seed = (await invoke("list_cleanup_runs", { limit: 20 })).find((r) => r.source === "seed");
    const ids = (await invoke("get_cleanup_items", { runId: seed.id })).map((i) => i.id);
    const undone = await invoke("restore_items", { runId: seed.id, itemIds: ids });
    await check("Undo stays free after the trial", undone.restored === 1, JSON.stringify(undone));
    await check("the sidebar says the trial ended", Boolean(await until(() => button("Trial ended"), "notice")));

    await check("an unknown key is refused", (await activate("WRONG")).error?.kind === "license");
    await check("a key at its Mac limit is refused", (await activate("FULL")).error?.message.includes("maximum number of Macs"));
    await check("a key for another product is refused", (await activate("OTHER")).error?.message.includes("different product"));
    await mode("wifi");
    await check("a captive portal is not reported as a bad key", (await activate("GOOD-1234")).error?.kind === "unavailable");
    await mode("ok");

    button("Trial ended").click();
    const input = await until(() => document.querySelector('[aria-label="License key"]'), "license field");
    Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, "value").set.call(input, "GOOD-1234");
    input.dispatchEvent(new Event("input", { bubbles: true }));
    await sleep(200);
    button("Activate").click();
    await until(async () => (await invoke("get_license")).state === "licensed", "activation");
    await sleep(800);
    await check("entering a key in the app unlocks it", document.body.textContent.includes("…1234"));
    await check("the full key is not shown again", !document.body.textContent.includes("GOOD-1234"));

    await mode("wifi");
    s = await invoke("recheck_license");
    await check("hotel Wi-Fi does not lock a customer", s.state === "licensed", s.state);
    await mode("down");
    s = await invoke("recheck_license");
    await check("the license server being down does not lock a customer", s.state === "licensed", s.state);
    await mode("revoked");
    s = await invoke("recheck_license");
    await check("a refunded license is locked", s.state === "revoked" && !s.canClean, s.state);
    await mode("ok");
    s = await invoke("recheck_license");
    await check("and comes back if reinstated", s.state === "licensed", s.state);
    const cleaned = await run(false);
    await check("a licensed copy can remove files", cleaned.ok?.itemsOk === 1 && !(await there()), JSON.stringify(cleaned));
    s = await invoke("deactivate_license");
    await check("deactivating returns to the ended trial", s.state === "expired", s.state);

    await mode("update-tampered");
    await check("an update is offered", (await invoke("check_update")).available === "9.9.9");
    await check("updating needs confirmation", (await attempt("install_update", { confirmed: false })).error?.kind === "safety");
    const tampered = await attempt("install_update", { confirmed: true });
    await check("a tampered update is refused", /signature/i.test(tampered.error?.message ?? ""), JSON.stringify(tampered));
    await log("ASSERT_OLD");
    await mode("update-wrongkey");
    await invoke("check_update");
    const wrong = await attempt("install_update", { confirmed: true });
    await check("an update signed by another key is refused", /sign|key/i.test(wrong.error?.message ?? ""), JSON.stringify(wrong));
    await log("ASSERT_OLD");
    await mode("update-older");
    await check("an older version is not offered", (await invoke("check_update")).available === null);
    await mode("update-good");
    await invoke("check_update");
    const good = await attempt("install_update", { confirmed: true });
    await check("a properly signed update installs", "ok" in good, JSON.stringify(good.error));
  } catch (error) {
    failures += 1;
    await log(`FAIL harness: ${error?.message ?? JSON.stringify(error)}`);
  }
  await log(`DONE failures=${failures}`);
  await invoke("e2e_exit", { code: failures ? 1 : 0 });
})();
