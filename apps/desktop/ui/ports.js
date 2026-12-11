// C2 Cloud: a port of the cloud computer, in this computer's browser. What the customer
// started in their container (a development server on port 3000, say) is opened at
// http://127.0.0.1:<port> here: the app listens on this computer's loopback only and
// carries each connection over its own link to the server (c2ly_core::forward).
//
// The port here is always the cloud computer's own number, so the address can be kept as
// a bookmark; and the ports opened are remembered on this computer ("c2ly-ports"), those
// marked "auto" opened again each time the app starts.

let portTimer = 0;
const PORTS_KEY = "c2ly-ports";
const portWhy = {}; // port → why it could not be opened at start

function savedPorts() {
  try { const v = JSON.parse(localStorage.getItem(PORTS_KEY) || "[]"); return Array.isArray(v) ? v.filter((p) => p && p.port >= 1024 && p.port <= 65535) : []; } catch { return []; }
}
function savePorts(list) { try { localStorage.setItem(PORTS_KEY, JSON.stringify(list)); } catch {} }
function rememberPort(port) {
  const list = savedPorts();
  if (!list.some((p) => p.port === port)) { list.push({ port, auto: true }); list.sort((a, b) => a.port - b.port); savePorts(list); }
}

function portNote(text) {
  const n = E("portnote"); if (!n) return;
  n.textContent = text || ""; n.hidden = !text;
}

// The app's own words for what the core says in English.
function portError(port, err) {
  const s = String(err || "");
  return /not free/.test(s) ? t("port.busy", { p: port }) : s;
}

// Opened at its own number, never at another one: a bookmark must keep working.
async function openPort(port) {
  const local = await invoke("port_forward", { port, local: port });
  delete portWhy[port];
  return local;
}

async function drawPorts() {
  const list = E("portlist"); if (!list) return;
  let rows = [];
  try { rows = await invoke("port_list"); } catch (_) { rows = []; }
  const running = new Map(rows.map((r) => [r.local, r]));
  const saved = savedPorts();
  const ports = [...new Set([...saved.map((p) => p.port), ...rows.map((r) => r.local)])].sort((a, b) => a - b);
  list.textContent = "";
  for (const port of ports) {
    const r = running.get(port), keep = saved.find((p) => p.port === port);
    const row = document.createElement("div"); row.className = "portitem" + (r ? "" : " off");
    const a = document.createElement("a"); a.textContent = "http://127.0.0.1:" + port;
    a.addEventListener("click", async (e) => {
      e.preventDefault();
      try { if (!r) await openPort(port); invoke("open_url", { url: "http://127.0.0.1:" + port }).catch(() => {}); }
      catch (err) { portWhy[port] = portError(port, err); }
      drawPorts();
    });
    const meta = document.createElement("span"); meta.className = "faint";
    meta.textContent = r ? ((r.local !== r.remote ? t("port.same", { r: r.remote }) + " · " : "") + t("port.conns", { n: r.connections })) : t("port.stopped");
    const grow = document.createElement("span"); grow.className = "grow";
    row.append(a, meta, grow);
    if (keep) {
      const auto = document.createElement("label"); auto.className = "portauto"; auto.title = t("port.autoD");
      const box = document.createElement("input"); box.type = "checkbox"; box.checked = !!keep.auto;
      box.addEventListener("change", () => { savePorts(savedPorts().map((p) => (p.port === port ? { ...p, auto: box.checked } : p))); });
      auto.append(box, document.createTextNode(" " + t("port.auto")));
      row.append(auto);
    }
    const go = document.createElement("button"); go.type = "button"; go.className = "ghost small"; go.textContent = r ? t("port.stop") : t("port.start");
    go.addEventListener("click", async () => {
      if (r) await invoke("port_stop", { local: port }).catch(() => {});
      else { try { await openPort(port); } catch (err) { portWhy[port] = portError(port, err); } }
      drawPorts();
    });
    const forget = document.createElement("button"); forget.type = "button"; forget.className = "ghost small"; forget.textContent = "×"; forget.title = t("port.forget");
    forget.addEventListener("click", async () => {
      if (r) await invoke("port_stop", { local: port }).catch(() => {});
      savePorts(savedPorts().filter((p) => p.port !== port)); delete portWhy[port];
      drawPorts();
    });
    row.append(go, forget);
    list.append(row);
    const why = (r && r.error) || (!r && portWhy[port]);
    if (why) { const w = document.createElement("div"); w.className = "portnote"; w.textContent = why; list.append(w); }
  }
}

function togglePorts(show) {
  const p = E("portpanel"); if (!p) return;
  p.hidden = show === undefined ? !p.hidden : !show;
  clearInterval(portTimer);
  if (!p.hidden) { portNote(""); drawPorts(); portTimer = setInterval(drawPorts, 2000); E("portnum")?.focus(); }
}

E("portbtn")?.addEventListener("click", () => togglePorts());
E("portclose")?.addEventListener("click", () => togglePorts(false));
E("portform")?.addEventListener("submit", async (e) => {
  e.preventDefault();
  const port = parseInt(E("portnum").value, 10);
  if (!(port >= 1024 && port <= 65535)) { portNote(t("port.bad")); return; }
  portNote("");
  try {
    const local = await openPort(port);
    rememberPort(port);
    E("portnum").value = "";
    await drawPorts();
    invoke("open_url", { url: "http://127.0.0.1:" + local }).catch(() => {});
  } catch (err) { portNote(portError(port, err)); }
});

// The remembered ports marked "auto", opened again once the app knows there is a cloud
// computer (the browser is not opened for them: the bookmark is).
let portsRestored = false;
async function restorePorts() {
  if (portsRestored) return; portsRestored = true;
  for (const p of savedPorts().filter((p) => p.auto)) {
    try { await openPort(p.port); } catch (err) { portWhy[p.port] = portError(p.port, err); }
  }
}

// Shown where there is a cloud computer: with the terminal's button.
function drawPortButton() {
  const b = E("portbtn"); if (!b) return;
  b.hidden = !(typeof cloudOn === "function" && cloudOn());
  if (b.hidden) togglePorts(false);
  else restorePorts();
}
setInterval(drawPortButton, 1500);
drawPortButton();
