// Runs in the VS Code webview before the C2 Cloud UI: a `window.__TAURI__` that talks to the
// C2 Cloud desktop app's local bridge instead of Tauri. The UI files are the desktop app's
// own (media/ui, copied by scripts/sync-ui.sh); they load once the bridge answers.
(() => {
  window.__C2_REMOTE = true;
  const me = document.currentScript;
  const cfg = { port: +me.dataset.port, token: me.dataset.token };
  const scripts = JSON.parse(me.dataset.scripts || "[]");
  const listeners = {}, waiting = new Map();
  let ws = null, nextId = 1, loaded = false;
  // Calls that set up the device: the desktop app made them already; here they are no-ops.
  const LOCAL = new Set(["start", "stop", "set_consent", "set_network", "set_keep_running", "set_mcp", "set_folders", "apply_update", "quit_app", "set_member_name"]);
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
  function connect() {
    if (!cfg.port) { off.hidden = false; setTimeout(connect, 3000); return; }
    ws = new WebSocket("ws://127.0.0.1:" + cfg.port);
    ws.onopen = () => ws.send(JSON.stringify({ t: "hello", token: cfg.token }));
    ws.onmessage = async (ev) => {
      let m; try { m = JSON.parse(ev.data); } catch { return; }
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
      off.hidden = false;
      for (const [, w] of waiting) w[1](new Error("C2 Cloud desktop closed"));
      waiting.clear();
      setTimeout(connect, 3000);
    };
    ws.onerror = () => {};
  }
  window.addEventListener("message", (e) => {
    const m = e.data || {};
    if (m.t === "new" && typeof newConversation === "function") newConversation();
    if (m.t === "bridge" && m.cfg) { cfg.port = +m.cfg.port; cfg.token = m.cfg.token; }
  });
  connect();
})();
