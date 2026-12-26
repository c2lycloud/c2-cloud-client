// Runs in the VS Code webview before the C2 Cloud UI: a `window.__TAURI__` that talks to the
// C2 Cloud desktop app's local bridge instead of Tauri. The UI files are the desktop app's
// own (media/ui, copied by scripts/sync-ui.sh); they load once the bridge answers.
(() => {
  window.__C2_REMOTE = true;
  const me = document.currentScript;
  const cfg = { port: +me.dataset.port, token: me.dataset.token, key: me.dataset.key || "", bridge: +me.dataset.bridge || 0 };
  const appName = me.dataset.app || "VS Code";
  const host = typeof acquireVsCodeApi === "function" ? acquireVsCodeApi() : null;
  // Pairing: the desktop app asks its owner, then gives this extension a key of its own,
  // kept by the extension in VS Code's secret storage.
  let denied = false;
  const keep = (key) => { cfg.key = key; host && host.postMessage({ t: "key", key }); };
  const scripts = JSON.parse(me.dataset.scripts || "[]");
  const listeners = {}, waiting = new Map();
  let ws = null, nextId = 1, loaded = false;
  // Calls that set up the device: the desktop app made them already; here they are no-ops.
  const LOCAL = new Set(["start", "stop", "set_consent", "set_network", "set_keep_running", "set_mcp", "set_folders", "apply_update", "quit_app", "set_member_name", "zoom_page"]);
  function invoke(cmd, args) {
    if (LOCAL.has(cmd)) return Promise.resolve(null);
    if (!ws || ws.readyState !== 1) return Promise.reject(new Error("C2 Cloud desktop is not running"));
    return new Promise((res, rej) => {
      const id = nextId++;
      waiting.set(id, [res, rej]);
      ws.send(JSON.stringify({ t: "invoke", id, cmd, args: args || {} }));
    });
  }
  window.__TAURI__ = {
    core: { invoke },
    event: { listen: (name, cb) => { (listeners[name] = listeners[name] || []).push(cb); return Promise.resolve(() => {}); } },
    app: { getVersion: () => invoke("__version") },
  };
  const fire = (name, payload) => (listeners[name] || []).forEach((cb) => { try { cb({ payload }); } catch {} });
  const off = document.getElementById("c2off");
  function loadScripts() {
    return scripts.reduce((p, src) => p.then(() => new Promise((res) => {
      const s = document.createElement("script"); s.src = src; s.onload = res; s.onerror = res; document.body.appendChild(s);
    })), Promise.resolve()).then(() => {
      // Narrow by default in a side bar: the conversation list stays folded.
      document.getElementById("side")?.classList.add("hidden");
    });
  }
  const say = (which) => { const p = off.querySelector("p"); if (p) p.textContent = off.dataset[which] || ""; off.hidden = false; };
  off.addEventListener("click", () => { if (denied) { denied = false; say("pair"); connect(); } });
  function connect() {
    if (denied) return;
    if (!cfg.port) { say("wait"); setTimeout(connect, 3000); return; }
    ws = new WebSocket("ws://127.0.0.1:" + cfg.port);
    ws.onopen = () => {
      // An app before bridge 2 takes its token as the sign-in.
      if (cfg.bridge < 2) ws.send(JSON.stringify({ t: "hello", token: cfg.token }));
      else if (cfg.key) ws.send(JSON.stringify({ t: "hello", key: cfg.key }));
      else { say("pair"); ws.send(JSON.stringify({ t: "pair", token: cfg.token, name: appName, scope: "full" })); }
    };
    ws.onmessage = async (ev) => {
      let m; try { m = JSON.parse(ev.data); } catch { return; }
      if (m.t === "paired") { keep(m.key); return; }
      if (m.t === "error") {
        // A key the app no longer knows (removed in its settings): pair again.
        if (/unknown key/.test(m.error || "")) keep("");
        else if (/did not allow/.test(m.error || "")) { denied = true; say("denied"); }
        return;
      }
      if (m.t === "hello") {
        off.hidden = true;
        if (!loaded) {
          loaded = true;
          const prefs = await invoke("__prefs").catch(() => ({}));
          for (const [k, v] of Object.entries(prefs || {})) { try { localStorage.setItem(k, v); } catch {} }
          await loadScripts();
        }
        for (const s of m.state || []) fire(s.name, s.payload);
      } else if (m.t === "reply") {
        const w = waiting.get(m.id);
        if (w) { waiting.delete(m.id); (m.ok ? w[0] : w[1])(m.value); }
      } else if (m.t === "event") fire(m.name, m.payload);
    };
    ws.onclose = () => {
      if (!denied) say(cfg.key || cfg.bridge < 2 ? "wait" : "pair");
      for (const [, w] of waiting) w[1](new Error("C2 Cloud desktop closed"));
      waiting.clear();
      setTimeout(connect, 3000);
    };
    ws.onerror = () => {};
  }
  window.addEventListener("message", (e) => {
    const m = e.data || {};
    if (m.t === "new" && typeof newConversation === "function") newConversation();
    if (m.t === "bridge" && m.cfg) { cfg.port = +m.cfg.port; cfg.token = m.cfg.token; cfg.bridge = +m.cfg.bridge || 0; }
  });
  connect();
})();
