// The local bridge's window side (see src-tauri/src/bridge.rs): other front ends on
// this computer (the VS Code extension) send the calls the window would make; they run
// here, with the same identity, connection and settings, and the answers go back.
// Loaded after app.js. Does nothing where this UI itself runs over the bridge.
if (!window.__C2_REMOTE) {
  window.__bridgeInvoke = async ({ client, id, cmd, args }) => {
    let ok = true, value = null;
    try {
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
}
