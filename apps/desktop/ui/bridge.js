// The local bridge's window side (see src-tauri/src/bridge.rs): other front ends on
// this computer (the VS Code extension) send the calls the window would make; they run
// here, with the same identity, connection and settings, and the answers go back. The
// bridge checks each call first (a program's scope); what needs the owner's yes is
// asked here (__bridgeAsk), and so is pairing a new program.
// Loaded after app.js. Does nothing where this UI itself runs over the bridge.
if (!window.__C2_REMOTE) {
  window.__bridgeInvoke = async ({ client, id, cmd, args }) => {
    let ok = true, value = null;
    try {
      // Rust handles control directly. Never forward a quota decision as a window call.
      if (cmd === "control" && ["company_quota_accept", "company_quota_decline"].includes(args?.msg?.t)) {
        throw new Error("Quota decisions require the desktop window");
      }
      if (cmd === "__prefs") {
        // The window's settings, so the other front end starts the way this one is.
        value = {};
        for (let i = 0; i < localStorage.length; i++) {
          const k = localStorage.key(i);
          if (k && k.startsWith("c2ly-")) value[k] = localStorage.getItem(k);
        }
      } else if (cmd === "__version") value = await window.__TAURI__.app.getVersion();
      else if (cmd === "__recent") value = recent.slice(-((args && args.n) || 60)); // the window's own log, as the report dialog sends it
      else value = await invoke(cmd, args || {});
    } catch (e) { ok = false; value = String(e); }
    invoke("bridge_reply", { client, id, ok, value }).catch(() => {});
  };

  // A question of the bridge: a program asks to be paired ({kind: "pair", name, scope}),
  // or a paired one wants something that needs a yes ({kind: "call", name, what}).
  // No answer within `secs` is a no.
  window.__bridgeAsk = async (q) => {
    const body = el("div");
    if (q.kind === "pair") {
      body.append(el("p", "", escHtml(t("bridge.pairBody", { name: q.name }))));
      body.append(el("p", "hint" + (q.scope === "full" ? " status-err" : ""), escHtml(t(q.scope === "full" ? "bridge.scopeFull" : "bridge.scopeNormal"))));
      body.append(el("p", "hint", escHtml(t("bridge.pairNote"))));
    } else {
      body.append(el("p", "", escHtml(t("bridge.callBody", { name: q.name }))));
      if (q.i18n) {
        const note = el("p", q.danger ? "status-warn" : "", "");
        note.textContent = t(q.i18n);
        body.append(note);
      }
      const code = el("code"); code.textContent = q.what; body.append(code);
    }
    const left = el("p", "hint"); body.append(left);
    let n = q.secs || 120;
    const title = t(q.kind === "pair" ? "bridge.pairTitle" : "bridge.callTitle");
    notify("approval", title);
    const asked = dialog(title, body, [[t("ask.deny"), "ghost", false], [t("ask.allow"), (q.scope === "full" || q.danger) ? "danger" : "primary", true]]);
    const mine = document.querySelector(".dlgback");
    const tick = setInterval(() => { n -= 1; left.textContent = t("ask.left", { s: n }); }, 1000);
    const yes = await Promise.race([asked, new Promise((res) => setTimeout(() => res(false), (q.secs || 120) * 1000))]);
    clearInterval(tick);
    mine?.remove();
    invoke("bridge_answer", { ask: q.ask, allow: yes === true }).catch(() => {});
    line(t(yes === true ? "bridge.allowed" : "bridge.denied", { name: q.name }));
    if (q.kind === "pair" && typeof renderSettings === "function") renderSettings();
  };
}
