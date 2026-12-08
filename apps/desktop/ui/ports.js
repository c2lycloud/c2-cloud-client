// C2 Cloud: a port of the cloud computer, in this computer's browser. What the customer
// started in their container (a development server on port 3000, say) is opened at
// http://127.0.0.1:<port> here: the app listens on this computer's loopback only and
// carries each connection over its own link to the server (c2ly_core::forward).

let portTimer = 0;

function portNote(text) {
  const n = E("portnote"); if (!n) return;
  n.textContent = text || ""; n.hidden = !text;
}

async function drawPorts() {
  const list = E("portlist"); if (!list) return;
  let rows = [];
  try { rows = await invoke("port_list"); } catch (_) { rows = []; }
  list.textContent = "";
  for (const r of rows) {
    const row = document.createElement("div"); row.className = "portitem";
    const a = document.createElement("a"); a.textContent = "http://127.0.0.1:" + r.local;
    a.addEventListener("click", (e) => { e.preventDefault(); invoke("open_url", { url: "http://127.0.0.1:" + r.local }).catch(() => {}); });
    const meta = document.createElement("span"); meta.className = "faint";
    meta.textContent = (r.local !== r.remote ? t("port.same", { r: r.remote }) + " · " : "") + t("port.conns", { n: r.connections });
    const grow = document.createElement("span"); grow.className = "grow";
    const stop = document.createElement("button"); stop.type = "button"; stop.className = "ghost small"; stop.textContent = t("port.stop");
    stop.addEventListener("click", async () => { await invoke("port_stop", { local: r.local }).catch(() => {}); drawPorts(); });
    row.append(a, meta, grow, stop);
    list.append(row);
    if (r.error) { const why = document.createElement("div"); why.className = "portnote"; why.textContent = r.error; list.append(why); }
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
    const local = await invoke("port_forward", { port });
    E("portnum").value = "";
    await drawPorts();
    invoke("open_url", { url: "http://127.0.0.1:" + local }).catch(() => {});
  } catch (err) { portNote(String(err)); }
});

// Shown where there is a cloud computer: with the terminal's button.
function drawPortButton() {
  const b = E("portbtn"); if (!b) return;
  b.hidden = !(typeof cloudOn === "function" && cloudOn());
  if (b.hidden) togglePorts(false);
}
setInterval(drawPortButton, 1500);
drawPortButton();
