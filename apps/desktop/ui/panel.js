// The side panel: the open conversation's project folder as a file tree, the changes
// the agent made to its files, and the commands it ran with their whole output. The
// device runs every call itself and reports each one as a `c2ly-activity` event (see
// c2ly_core::activity); the panel keeps them in memory, by folder, for this run of the
// app. Loaded after app.js and uses its helpers.
let ptab = "info";
const activity = [];           // records, oldest first
const ACTIVITY_MAX = 400;
const unseen = { changes: 0, output: 0 };
const openDirs = new Set([""]); // expanded directories of the shown folder
let treeFolder = null, viewing = null; // the folder the tree shows; the file open in it
let filesTurn = 0, fileOpen = 0; // how often the folder changed; the latest file asked for by name
const isChange = (a) => a.tool === "fs_edit" || a.tool === "fs_write";
// A cloud conversation's records are its own steps (see cloudStep); a conversation on
// this computer has what the device reported for its folder: each says in which it was done,
// and is opened and put back there, wherever the connection works by now.
const inShown = (a) => !!a.root && a.root === filesRoot();
const here = () => convCloud()
  ? activity.filter((a) => a.cloud && a.conv === current).sort((x, y) => x.at - y.at)
  : activity.filter((a) => !a.cloud && inShown(a));
const convRuns = (id) => sessions.some((s) => s.id === id && s.running);
const clock = (ms) => new Date(ms).toLocaleTimeString([], { hour: "2-digit", minute: "2-digit", second: "2-digit" });

// ---- open, close, resize ------------------------------------------------------------
function setPanel(open) {
  prefs.panel = open; savePrefs();
  E("panel").hidden = !open;
  E("paneltoggle").classList.toggle("on", open);
  if (open) { if (typeof placeFloat === "function") placeFloat(); drawPanel(); }
}
function togglePanel() { setPanel(!prefs.panel); }
E("paneltoggle").addEventListener("click", togglePanel);
E("leadchip").addEventListener("click", () => leadShow());
E("panelclose").addEventListener("click", () => setPanel(false));
E("panel").style.width = (prefs.panelWidth || 400) + "px";
// Floating, as the official app's pane can be: a card over the conversation, moved by
// its tab bar and sized by its edges; or docked as a column beside it. Remembered.
function viewW() { return window.innerWidth; }
function viewH() { return window.innerHeight; }
function placeFloat() {
  const p = E("panel"), f = prefs.panelFloat;
  if (!f) { p.classList.remove("float"); p.style.left = p.style.top = p.style.height = p.style.maxWidth = ""; return; }
  p.classList.add("float");
  p.style.maxWidth = viewW() - 24 + "px"; // (first: the one of a narrower window would be measured)
  const w = Math.min(p.offsetWidth || prefs.panelWidth || 400, viewW() - 24);
  const h = Math.max(260, Math.min(f.h || viewH() * 0.72, viewH() - 24));
  const x = Math.max(8, Math.min(f.x ?? viewW() - w - 24, viewW() - w - 8));
  const y = Math.max(8, Math.min(f.y ?? 64, viewH() - 80));
  Object.assign(p.style, { left: x + "px", top: y + "px", height: h + "px" });
}
function drawFloatButton() {
  const b = E("panelfloat"), on = !!prefs.panelFloat;
  b.textContent = on ? "▣" : "⧉"; b.title = t(on ? "panel.dock" : "panel.float");
}
E("panelfloat").addEventListener("click", () => {
  prefs.panelFloat = prefs.panelFloat ? null : { x: null, y: null, h: null };
  savePrefs(); placeFloat(); drawFloatButton();
});
window.addEventListener("resize", () => { if (prefs.panelFloat) placeFloat(); });
// ---- snapping -------------------------------------------------------------------------
// A card being moved is pulled to what it comes near: the window's edges, the bottom of
// the title bar, and the edges of the other cards (side by side, or one under another).
const SNAP = 20, GAP = 8, TOP = 52;
function snapTo(el, x, y) {
  const w = el.offsetWidth, h = el.offsetHeight, W = viewW(), H = viewH();
  const xs = [GAP, W - w - GAP], ys = [TOP, H - h - GAP];
  // the docked panel's edge, as if it were the window's
  const dock = E("panel");
  if (dock && !dock.hidden && !prefs.panelFloat && el !== dock) xs.push(dock.getBoundingClientRect().left - w - GAP);
  for (const o of document.querySelectorAll(".panel.float")) {
    if (o === el || o.hidden) continue;
    const ox = o.offsetLeft, oy = o.offsetTop, ow = o.offsetWidth, oh = o.offsetHeight;
    xs.push(ox - w - GAP, ox + ow + GAP, ox, ox + ow - w);
    ys.push(oy - h - GAP, oy + oh + GAP, oy, oy + oh - h);
  }
  const near = (v, list) => { let best = v, d = SNAP + 1; for (const c of list) if (Math.abs(c - v) < d) { d = Math.abs(c - v); best = c; } return best; };
  return [near(x, xs), near(y, ys)];
}
// Where a card dropped on the window's right edge docks: shown while it is there.
function dockHint(on) {
  let d = E("dockhint");
  if (!d) { d = el("div", "dockhint", ""); d.id = "dockhint"; document.body.appendChild(d); }
  d.classList.toggle("show", on);
}
const atRightEdge = (e) => e.clientX > viewW() - 18;
// Moving a card by its head (not by its buttons): snapping as it goes, docking on the
// right edge. `onDrop(docked)` says how it ended.
function dragCard(el, ev, pos, onDrop, canDock) {
  ev.preventDefault();
  const sx = ev.clientX, sy = ev.clientY, x0 = el.offsetLeft, y0 = el.offsetTop;
  el.classList.add("moving");
  const move = (e) => {
    const [x, y] = snapTo(el, x0 + (e.clientX - sx), y0 + (e.clientY - sy));
    pos(x, y);
    if (canDock) dockHint(atRightEdge(e));
  };
  const up = (e) => {
    document.removeEventListener("mousemove", move); document.removeEventListener("mouseup", up);
    el.classList.remove("moving"); dockHint(false);
    onDrop(!!canDock && atRightEdge(e));
  };
  document.addEventListener("mousemove", move); document.addEventListener("mouseup", up);
}
// The panel: moved by its tab bar while it floats, docked again on the right edge; a
// docked panel pulled out by its tab bar floats.
document.querySelector("#panel .ptabs").addEventListener("mousedown", (ev) => {
  if (ev.target.closest("button") || ev.button !== 0) return;
  const p = E("panel");
  if (!prefs.panelFloat) {
    const sx = ev.clientX;
    const pull = (e) => {
      if (sx - e.clientX < 40) return;
      document.removeEventListener("mousemove", pull);
      const r = p.getBoundingClientRect();
      prefs.panelFloat = { x: r.left - 40, y: r.top + 20, h: null };
      placeFloat(); drawFloatButton();
      dragCard(p, e, (x, y) => { prefs.panelFloat.x = x; prefs.panelFloat.y = y; placeFloat(); }, dockMain, true);
    };
    const stop = () => { document.removeEventListener("mousemove", pull); document.removeEventListener("mouseup", stop); };
    document.addEventListener("mousemove", pull); document.addEventListener("mouseup", stop);
    return;
  }
  dragCard(p, ev, (x, y) => { prefs.panelFloat.x = x; prefs.panelFloat.y = y; placeFloat(); }, dockMain, true);
});
function dockMain(docked) {
  if (docked) { prefs.panelFloat = null; placeFloat(); drawFloatButton(); }
  savePrefs();
}

// ---- one tab on its own card --------------------------------------------------------
// A tab pulled out of the tab bar becomes a card of its own (overview, files, changes or
// output), floating where it is dropped and kept there; its head docks it back.
prefs.panelCards = prefs.panelCards || {};
const PTABS = ["info", "tasks", "files", "changes", "output"];
const cardOpen = (k) => !!prefs.panelCards[k];
const tabHere = (k) => k !== "tasks" || leadOn(); // a server that hands out tasks
const inBar = (k) => tabHere(k) && !cardOpen(k);
function cardEl(k) {
  let c = E("pcard-" + k);
  if (c) return c;
  c = el("aside", "panel float pcard", "<div class='ptabs chead'><b></b><span class='grow'></span><button class='icon' type='button' data-act='dock'>▣</button><button class='icon' type='button' data-act='close'>×</button></div><div class='pbody'></div><div class='pgripb'></div>");
  c.id = "pcard-" + k; c.dataset.tab = k;
  c.querySelector("[data-act=dock]").addEventListener("click", () => dockCard(k));
  c.querySelector("[data-act=close]").addEventListener("click", () => dockCard(k));
  c.querySelector(".chead").addEventListener("mousedown", (ev) => {
    if (ev.target.closest("button") || ev.button !== 0) return;
    c.style.zIndex = String(++cardZ);
    dragCard(c, ev, (x, y) => { Object.assign(prefs.panelCards[k], { x, y }); placeCard(k); }, (docked) => docked ? dockCard(k) : savePrefs(), true);
  });
  c.querySelector(".pgripb").addEventListener("mousedown", (ev) => {
    ev.preventDefault();
    const sy = ev.clientY, h0 = c.offsetHeight;
    const move = (e) => { prefs.panelCards[k].h = Math.max(160, h0 + (e.clientY - sy)); placeCard(k); };
    const up = () => { document.removeEventListener("mousemove", move); document.removeEventListener("mouseup", up); savePrefs(); };
    document.addEventListener("mousemove", move); document.addEventListener("mouseup", up);
  });
  c.addEventListener("mousedown", () => { c.style.zIndex = String(++cardZ); });
  document.body.appendChild(c);
  return c;
}
let cardZ = 41;
function placeCard(k) {
  const f = prefs.panelCards[k], c = cardEl(k);
  c.hidden = false;
  c.querySelector(".chead b").textContent = t("panel." + k);
  c.querySelector("[data-act=dock]").title = t("panel.cardDock");
  c.querySelector("[data-act=close]").title = t("panel.close");
  const w = Math.max(240, Math.min(f.w || 340, viewW() - 16)), h = Math.max(160, Math.min(f.h || 320, viewH() - TOP - GAP));
  const x = Math.max(GAP, Math.min(f.x ?? viewW() - w - 24, viewW() - w - GAP)), y = Math.max(TOP, Math.min(f.y ?? 80, viewH() - 60));
  Object.assign(c.style, { left: x + "px", top: y + "px", width: w + "px", height: h + "px" });
}
function drawCards() {
  for (const k of PTABS) {
    const c = E("pcard-" + k);
    if (!cardOpen(k) || !tabHere(k)) { if (c) c.remove(); continue; }
    placeCard(k);
    unseen[k] = 0;
    const body = cardEl(k).querySelector(".pbody");
    if (k === "info") drawInfo(body); else if (k === "tasks") drawTasks(body); else if (k === "files") drawFiles(body); else if (k === "changes") drawChanges(body); else drawOutput(body);
  }
  // The panel shows what is not on a card of its own.
  document.querySelectorAll("#panel [data-ptab]").forEach((b) => { b.hidden = !inBar(b.dataset.ptab); });
}
function tearOff(k, e, from) {
  const r = from.getBoundingClientRect();
  prefs.panelCards[k] = { x: e.clientX - 60, y: e.clientY - 18, w: Math.round(r.width) || 340, h: null };
  if (ptab === k) ptab = PTABS.find(inBar) || ptab;
  savePrefs(); drawCards(); drawPanel();
  const c = cardEl(k); c.style.zIndex = String(++cardZ);
  dragCard(c, e, (x, y) => { Object.assign(prefs.panelCards[k], { x, y }); placeCard(k); }, (docked) => docked ? dockCard(k) : savePrefs(), true);
  // When every tab has a card of its own, the empty panel closes.
  if (!PTABS.some(inBar) && prefs.panel) setPanel(false);
}
function dockCard(k) {
  delete prefs.panelCards[k]; savePrefs();
  const c = E("pcard-" + k); if (c) c.remove();
  ptab = k;
  drawCards();
  if (!prefs.panel) setPanel(true); else drawPanel();
}
window.addEventListener("resize", () => { for (const k of PTABS) if (cardOpen(k) && tabHere(k)) placeCard(k); });
// A tab is pulled out by dragging it away from the tab bar.
document.querySelectorAll("#panel [data-ptab]").forEach((b) => b.addEventListener("mousedown", (ev) => {
  if (ev.button !== 0) return;
  const sx = ev.clientX, sy = ev.clientY;
  const pull = (e) => {
    if (Math.hypot(e.clientX - sx, e.clientY - sy) < 36) return;
    stop(); tearOff(b.dataset.ptab, e, E("panel"));
  };
  const stop = () => { document.removeEventListener("mousemove", pull); document.removeEventListener("mouseup", stop); };
  document.addEventListener("mousemove", pull); document.addEventListener("mouseup", stop);
}));
// Its width by the left edge (a floating card keeps its right edge where it is).
E("pgrip").addEventListener("mousedown", (ev) => {
  ev.preventDefault();
  const p = E("panel"), startX = ev.clientX, startW = p.offsetWidth, right = p.offsetLeft + startW;
  const move = (e) => {
    const w = Math.max(280, Math.min(viewW() * (prefs.panelFloat ? 0.9 : 0.7), startW + (startX - e.clientX)));
    p.style.width = w + "px";
    if (prefs.panelFloat) { prefs.panelFloat.x = right - w; placeFloat(); }
  };
  const up = () => { document.removeEventListener("mousemove", move); document.removeEventListener("mouseup", up); prefs.panelWidth = p.offsetWidth; savePrefs(); };
  document.addEventListener("mousemove", move); document.addEventListener("mouseup", up);
});
// Its height by the bottom edge, while it floats.
E("pgripb").addEventListener("mousedown", (ev) => {
  if (!prefs.panelFloat) return;
  ev.preventDefault();
  const p = E("panel"), sy = ev.clientY, h0 = p.offsetHeight;
  const move = (e) => { prefs.panelFloat.h = h0 + (e.clientY - sy); placeFloat(); };
  const up = () => { document.removeEventListener("mousemove", move); document.removeEventListener("mouseup", up); savePrefs(); };
  document.addEventListener("mousemove", move); document.addEventListener("mouseup", up);
});
drawFloatButton(); placeFloat();
setTimeout(drawCards, 0); // the cards left floating last time
document.querySelectorAll("#panel [data-ptab]").forEach((b) => b.addEventListener("click", () => { ptab = b.dataset.ptab; drawPanel(); }));

// Another folder than the one shown: what was open is of the one before, never the file of the
// same name in this one. Before anything is opened or drawn.
function filesFollow() {
  const root = filesRoot();
  if (treeFolder === root) return;
  treeFolder = root;
  filesTurn += 1;
  filesDrawn = ++filesDraw; // what was asked for before is late, also once this folder is shown again
  openDirs.clear(); openDirs.add(""); viewing = null;
  // Until the new one has been read, nothing of the old one stays.
  if (ptab === "files" && !filesCloud()) E("pbody").replaceChildren();
  if (cardOpen("files") && !filesCloud()) cardEl("files").querySelector(".pbody").replaceChildren();
}
// Called by app.js whenever the shown folder may have changed.
function panelSync() {
  filesFollow();
  if (panelConv !== current) { panelConv = current; unseen.changes = unseen.output = 0; }
  leadSync();
  if (prefs.panel) drawPanel();
  else { drawBadges(); drawCards(); }
}

function drawBadges() {
  for (const k of ["changes", "output"]) {
    const n = E("pn-" + k);
    n.textContent = unseen[k] > 99 ? "99+" : String(unseen[k] || "");
  }
  const { live, needs } = leadCounts();
  E("pn-tasks").textContent = live ? String(live) : "";
  const total = unseen.changes + unseen.output + needs;
  E("panelbadge").textContent = total && !prefs.panel ? String(Math.min(total, 99)) : "";
}

function drawPanel() {
  if (!inBar(ptab)) ptab = PTABS.find(inBar) || ptab;
  if (prefs.panel && ptab !== "files") unseen[ptab] = 0;
  document.querySelectorAll("#panel [data-ptab]").forEach((b) => b.classList.toggle("cur", b.dataset.ptab === ptab));
  drawBadges();
  const body = E("pbody");
  if (ptab === "info") drawInfo(body);
  else if (ptab === "tasks") drawTasks(body);
  else if (ptab === "files") drawFiles(body);
  else if (ptab === "changes") drawChanges(body);
  else drawOutput(body);
  drawCards();
}

// ---- events ------------------------------------------------------------------------
let treeRefresh = null, panelConv = null;
// In a cloud conversation Claude Code's own tools run in the container and no device
// reports them: the conversation's steps are the record. Each edit and each command of
// the open conversation is kept as it is drawn, live or from its history, once each.
const cloudSteps = new Map(); // step id → its record
function cloudStep(v, atSec) {
  if (!v || !v.id || !current || cloudSteps.has(v.id)) return;
  const n = v.name || "";
  let a = null;
  if (n === "Bash") a = { tool: "exec", command: v.command || "" };
  else if (/^(Write|Edit|MultiEdit|NotebookEdit)$/.test(n) && v.path) {
    a = { tool: n === "Write" ? "fs_write" : "fs_edit", path: v.path, old: typeof v.old === "string" ? v.old : "", new: typeof v.new === "string" ? v.new : "", added: v.added, removed: v.removed, whole: n === "Write" };
  }
  if (!a) return;
  Object.assign(a, { cloud: true, conv: current, id: v.id, at: atSec ? atSec * 1000 : Date.now(), ok: true, cut: a.tool === "exec", running: true });
  cloudSteps.set(v.id, a); activity.push(a);
  if (activity.length > ACTIVITY_MAX) { const gone = activity.shift(); if (gone.id) cloudSteps.delete(gone.id); }
  if (!atSec) panelSoon();
}
function cloudStepDone(v, live) {
  const a = v && cloudSteps.get(v.id);
  if (!a || !a.running) return;
  a.running = false;
  if (a.tool === "exec") {
    a.stdout = String(v.text || ""); a.bad = !!v.error;
    a.more = Math.max(0, (v.lines || 0) - (a.stdout ? a.stdout.split("\n").length : 0));
  } else if (v.error) { a.ok = false; a.error = String(v.text || v.summary || ""); }
  if (!live) return;
  const tab = isChange(a) ? "changes" : "output";
  if (!(prefs.panel && ptab === tab)) unseen[tab]++;
  panelSoon();
  if (isChange(a) && a.ok) cloudFilesChanged();
}
// A command the customer ran themself in the container (`!`): in Output with Claude's.
function cloudBang(command, r) {
  if (!current) return;
  activity.push({ cloud: true, conv: current, tool: "exec", command: "! " + command, stdout: String(r.out || ""), bad: r.code !== 0, at: Date.now(), ok: true, cut: true });
  if (activity.length > ACTIVITY_MAX) { const gone = activity.shift(); if (gone.id) cloudSteps.delete(gone.id); }
  panelSoon();
}
// A new turn begins: a step of the conversation that never ended (the turn was stopped,
// the server restarted) will not end any more.
function cloudTurn() {
  for (const a of activity) if (a.cloud && a.conv === current && a.running) { a.running = false; a.halted = true; }
}
// Several steps in a row are drawn once.
let panelTimer = null;
function panelSoon() {
  if (PTABS.some(cardOpen)) { clearTimeout(panelTimer); panelTimer = setTimeout(() => prefs.panel ? drawPanel() : drawCards(), 150); return; }
  if (!prefs.panel || ptab === "files") return drawBadges();
  clearTimeout(panelTimer); panelTimer = setTimeout(drawPanel, 150);
}
listen("c2ly-activity", (e) => {
  let a; try { a = JSON.parse(String(e.payload)); } catch { return; }
  // Whose it is, as the call says; from an older server, the one conversation that runs.
  const run = sessions.filter((c) => c.running);
  if (a.of) a.conv = a.of;
  else if (run.length === 1) a.conv = run[0].id;
  // A background job that is waited for is asked about every two seconds: one line, which
  // follows it. A line each would push out all the rest, and what can be undone with it.
  let asked = false;
  if (a.tool === "job_output" && a.ok) {
    const i = activity.findIndex((x) => x.tool === "job_output" && x.ok && x.running && x.job === a.job && x.conv === a.conv && x.root === a.root && x.command === a.command);
    if (i >= 0) {
      const was = activity[i]; asked = a.running;
      if (a.running && was.stdout === a.stdout) { was.at = a.at; was.seconds = a.seconds; if (was.tick) was.tick(); return; }
      activity.splice(i, 1);
    }
  }
  activity.push(a);
  if (activity.length > ACTIVITY_MAX) activity.shift();
  if (convCloud() || !inShown(a)) return;
  const tab = isChange(a) ? "changes" : "output";
  if (!asked && !(prefs.panel && ptab === tab) && !cardOpen(tab)) unseen[tab]++;
  if (cardOpen(tab) || (cardOpen("files") && isChange(a))) { clearTimeout(treeRefresh); treeRefresh = setTimeout(() => prefs.panel ? drawPanel() : drawCards(), 400); }
  if (!prefs.panel) return drawBadges();
  if (ptab === tab) drawPanel();
  else if (ptab === "files" && isChange(a)) {
    // The tree and the open file catch up once the edits pause.
    clearTimeout(treeRefresh); treeRefresh = setTimeout(drawPanel, 600);
  } else drawBadges();
});

// ---- overview: where the conversation runs, its context, connectors, what it made ----
// As the official app's side pane: a few quiet rows, each a fact of this conversation.
const handedFiles = []; // files Claude handed over (send_file): {conv, path, name, at}
let infoMore = false, infoBranch = { key: "", name: "" };
const INFO_IC = {
  cloud: "M7 18a4.5 4.5 0 0 1-.5-9 6 6 0 0 1 11.6 1.5A4 4 0 0 1 17 18z",
  pc: "M4 5h16v10H4zM9 19h6M12 15v4",
  folder: "M3 7a2 2 0 0 1 2-2h4l2 2h8a2 2 0 0 1 2 2v8a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2z",
  branch: "M6 3v12M18 9a3 3 0 1 0 0-6 3 3 0 0 0 0 6zM6 21a3 3 0 1 0 0-6 3 3 0 0 0 0 6zM18 9a9 9 0 0 1-9 9",
  file: "M14 3H7a2 2 0 0 0-2 2v14a2 2 0 0 0 2 2h10a2 2 0 0 0 2-2V8zM14 3v5h5",
};
const infoIcon = (k) => `<svg class="ic" viewBox="0 0 24 24"><path d="${INFO_IC[k]}"/></svg>`;
function infoRow(icon, label, value, onClick) {
  const r = el(onClick ? "button" : "div", "irow", infoIcon(icon) + "<span class='il'></span><span class='grow'></span><span class='iv'></span>");
  if (onClick) { r.type = "button"; r.addEventListener("click", onClick); }
  r.querySelector(".il").textContent = label; r.querySelector(".iv").textContent = value || "";
  return r;
}
function infoHead(key, value, onClick) {
  const h = el(onClick ? "button" : "div", "ihead", "<span class='il'></span><span class='grow'></span><span class='iv'></span>");
  if (onClick) { h.type = "button"; h.addEventListener("click", onClick); }
  h.querySelector(".il").textContent = t(key) + (onClick ? " ›" : ""); h.querySelector(".iv").textContent = value || "";
  return h;
}
// The branch of the folder's repository, from .git/HEAD (read once per folder).
async function infoGitBranch(cloud, root) {
  const key = (cloud ? "cloud:" : "pc:") + root;
  if (infoBranch.key === key) return infoBranch.name;
  const mine = infoBranch = { key, name: "" };
  try {
    const head = cloud ? new TextDecoder().decode((await cloudPeek(".git/HEAD")).bytes) : await invoke("read_text", { root, rel: ".git/HEAD" });
    const m = String(head).match(/^ref: refs\/heads\/(.+)$/m);
    mine.name = m ? m[1].trim() : String(head).trim().slice(0, 8);
  } catch {}
  return mine.name;
}
// What this conversation made: files written (newest first, each once) and handed over. On this
// computer those of the shown folder: the same name in the one before is another file.
function infoOutputs() {
  const conv = current, cloud = convCloud();
  const mine = activity.filter((a) => isChange(a) && a.ok && !a.undone && (cloud ? a.cloud && a.conv === conv : !a.cloud && conv && a.conv === conv && inShown(a)));
  const out = new Map();
  for (const a of [...mine].reverse()) if (!out.has(a.path)) out.set(a.path, { path: a.path, at: a.at, root: a.root, made: a.tool === "fs_write" && a.whole !== false });
  for (const f of handedFiles.filter((f) => f.conv === conv && (cloud || inShown(f)))) out.set(f.path, { path: f.path, at: f.at, root: f.root, handed: true });
  return [...out.values()].sort((x, y) => y.at - x.at);
}
async function drawInfo(body) {
  const cloud = convCloud(), root = cloud ? "" : shownFolder();
  const box = el("div", "pinfo", "");
  box.appendChild(infoHead("info.env"));
  box.appendChild(infoRow(cloud ? "cloud" : "pc", t(cloud ? "info.cloud" : "info.pc"), ""));
  box.appendChild(infoRow("folder", cloud ? "c2ly-work" : root ? baseName(root) : t("folder.none"), cloud ? t("info.container") : root, cloud ? () => { setFilesPlace(true); ptab = "files"; drawPanel(); } : null));
  const br = infoRow("branch", "", ""); br.hidden = true; box.appendChild(br);
  // Context: how large this conversation is now, and how near to being compacted.
  const n = convStats.context || 0, fill = n ? ctxFill(n) : 0;
  box.appendChild(infoHead("info.ctx", n ? tk(n) : "—"));
  const meter = el("div", "imeter" + (n >= CTX_HIGH ? " high" : n >= CTX_WARN ? " warn" : ""), "<i></i>"); meter.firstChild.style.width = fill + "%"; box.appendChild(meter);
  if (n && convAgent() === "claude") box.appendChild(el("div", "ihint", escHtml(t("info.ctxD"))));
  // Connectors: the computer's MCP servers that are up (and, in the cloud, the plugins).
  const ready = (mcpState || []).filter((s) => s.state === "ready").length;
  const plug = cloud && plugins && plugins.installed ? plugins.installed.length : null;
  box.appendChild(infoHead("info.conn", t("info.connN", { n: ready }) + (plug != null ? " · " + t("info.plugN", { n: plug }) : ""), () => openSettings(cloud && plug != null ? "plugins" : "mcp")));
  // What it made.
  box.appendChild(infoHead("info.out"));
  const outs = infoOutputs();
  if (!outs.length) box.appendChild(el("div", "ihint", escHtml(t(current ? "info.outNone" : "info.outNew"))));
  for (const o of outs.slice(0, infoMore ? 50 : 5)) {
    const r = infoRow("file", o.path.split("/").pop(), clock(o.at).slice(0, 5), () => {
      if (cloud) { cloudViewing = o.path; setFilesPlace(true); ptab = "files"; drawPanel(); } else openPanelFile(o.path, o.root);
    });
    r.title = o.path; box.appendChild(r);
  }
  if (outs.length > 5) {
    const more = el("button", "imore", ""); more.type = "button"; more.textContent = t(infoMore ? "info.less" : "info.more");
    more.addEventListener("click", () => { infoMore = !infoMore; drawPanel(); }); box.appendChild(more);
  }
  body.replaceChildren(box);
  if (!(mcpState || []).length && prefs.mcp && prefs.mcp.length) invoke("mcp_status").then((st) => { mcpState = st; if (ptab === "info" && prefs.panel) drawPanel(); }).catch(() => {});
  if (cloud || root) {
    const name = await infoGitBranch(cloud, root);
    if (name && ptab === "info") { br.querySelector(".il").textContent = name; br.hidden = false; }
  }
}

// ---- files -------------------------------------------------------------------------
// With the cloud on, the Files page shows this computer's folder or the container's work
// folder, as its switch says (kept in prefs); until the switch is used, the open
// conversation's place. The cloud's files are the same whatever conversation is open.
function filesCloud() {
  if (!cloudOn()) return false;
  return prefs.filesPlace ? prefs.filesPlace === "cloud" : convCloud();
}
function setFilesPlace(cloud) {
  if (!cloudOn() || filesCloud() === cloud) return;
  prefs.filesPlace = cloud ? "cloud" : "pc"; savePrefs();
}
// The switch "This computer | Cloud" at the start of the page's head (none without the cloud).
function filesSwitch(head) {
  if (!cloudOn()) return;
  const sw = el("span", "pseg", ""), on = filesCloud();
  for (const [cloud, key] of [[false, "files.pc"], [true, "files.cloud"]]) {
    const b = el("button", cloud === on ? "cur" : ""); b.type = "button"; b.textContent = t(key);
    b.addEventListener("click", () => { setFilesPlace(cloud); drawPanel(); });
    sw.appendChild(b);
  }
  head.prepend(sw);
}
let filesDraw = 0, filesDrawn = 0; // a slow read does not cover what was asked for after it
const filesLate = (no) => no < filesDrawn || filesCloud();
async function drawFiles(body) {
  if (!filesCloud()) filesFollow();
  const no = ++filesDraw;
  if (filesCloud()) { filesDrawn = no; return drawCloudFiles(body); }
  const root = filesRoot();
  const head = el("div", "phead", "<span class='ptitle'></span><span class='grow'></span>");
  filesSwitch(head);
  const refresh = el("button", "icon"); refresh.type = "button"; refresh.textContent = "↻"; refresh.title = t("panel.refresh");
  refresh.addEventListener("click", drawPanel);
  head.appendChild(refresh);
  if (!root) {
    // Nothing to show yet: say what can be shown instead.
    const acts = el("div", "pacts", "");
    const pick = el("button", "ghost small"); pick.type = "button"; pick.textContent = t("files.pickFolder");
    pick.addEventListener("click", async () => { await pickFolder(); drawPanel(); });
    acts.appendChild(pick);
    if (cloudOn()) {
      const see = el("button", "ghost small"); see.type = "button"; see.textContent = t("files.seeCloud");
      see.addEventListener("click", () => { setFilesPlace(true); drawPanel(); });
      acts.appendChild(see);
    }
    body.replaceChildren(head, el("div", "pempty", escHtml(t("panel.noFolder"))), acts);
    return;
  }
  if (viewing) return drawFile(body, root, viewing, no);
  head.querySelector(".ptitle").textContent = "📁 " + baseName(root);
  head.querySelector(".ptitle").title = root;
  const tree = el("div", "tree");
  const touched = new Set(here().filter((a) => isChange(a) && a.ok).map((a) => a.path));
  const scroll = body.scrollTop;
  await addDir(tree, root, "", 0, touched);
  if (treeFolder !== root || viewing || filesLate(no)) return; // something else is shown meanwhile
  filesDrawn = no;
  body.replaceChildren(head, tree);
  body.scrollTop = scroll;
}
async function addDir(box, root, rel, depth, touched) {
  let items;
  try { items = await invoke("list_dir", { root, rel }); }
  catch (err) { box.appendChild(el("div", "pnote err", escHtml(String(err)))); return; }
  if (!items.length && depth === 0) box.appendChild(el("div", "pempty", escHtml(t("panel.emptyFolder"))));
  for (const [name, dir] of items) {
    const path = rel ? rel + "/" + name : name;
    const r = el("div", "trow" + (dir ? " dir" : "") + (touched.has(path) ? " touched" : ""), "<span class='caret'></span><span class='n'></span>");
    r.style.paddingLeft = 8 + depth * 14 + "px";
    r.querySelector(".caret").textContent = dir ? (openDirs.has(path) ? "▾" : "▸") : "";
    r.querySelector(".n").textContent = name;
    r.title = path;
    r.addEventListener("click", () => {
      if (filesCloud() || filesRoot() !== root) return drawPanel(); // (a row of the folder before)
      if (dir) { openDirs.has(path) ? openDirs.delete(path) : openDirs.add(path); drawPanel(); }
      else { viewing = path; drawPanel(); }
    });
    box.appendChild(r);
    if (dir && openDirs.has(path)) await addDir(box, root, path, depth + 1, touched);
  }
}
// ---- files of the cloud container -----------------------------------------------------
// In C2 Cloud the work is in the container, so the tree is the container's work folder,
// read through the server; a file is fetched to this computer's Downloads folder.
const cloudDirs = new Set([""]);
const filesShown = () => ptab === "files" || cardOpen("files"); // in the panel or on a card of its own
let cloudDraw = 0, cloudTimer = null, cloudViewing = null; // the file of the container shown in the panel
/** Another account: its container is another one, and nothing of the former's is shown. */
function cloudForget() {
  cloudDraw++; cloudViewing = null; cloudDirs.clear(); cloudDirs.add(""); infoBranch = { key: "", name: "" };
  if (cloudShown) { URL.revokeObjectURL(cloudShown); cloudShown = null; }
}
// Called when files may have appeared there (a turn ended, an upload arrived).
function cloudFilesChanged() {
  if (typeof cloudFiles !== "undefined" && cloudFiles && !cloudFiles.then) cloudFiles = null; // the names @ offers are read again
  if (typeof cloudSkills !== "undefined" && cloudSkills && !cloudSkills.asking) cloudSkills.at = 0; // and those / offers
  if (!(prefs.panel && ptab === "files") && !cardOpen("files")) return;
  if (!filesCloud()) return;
  clearTimeout(cloudTimer); cloudTimer = setTimeout(drawPanel, 500);
}
async function drawCloudFiles(body) {
  if (cloudViewing) return drawCloudFile(body, cloudViewing);
  const mine = ++cloudDraw;
  const head = el("div", "phead", "<span class='ptitle'></span><span class='grow'></span>");
  head.querySelector(".ptitle").textContent = "☁ " + t("panel.cloud");
  filesSwitch(head);
  // Files sent from here go to the container only, never with the next message.
  const up = el("button", "ghost small"); up.type = "button"; up.textContent = t("files.upload"); up.title = t("files.uploadD");
  up.addEventListener("click", async () => { const acct = acctTurn; for (const p of await invoke("pick_files").catch(() => [])) await uploadPath(p, true, acct); });
  head.appendChild(up);
  const refresh = el("button", "icon"); refresh.type = "button"; refresh.textContent = "↻"; refresh.title = t("panel.refresh");
  refresh.addEventListener("click", drawPanel);
  head.appendChild(refresh);
  // What is on its way from the panel (done ones leave the list and show in the tree).
  const going = el("div", "pups", "");
  for (const u of uploads.filter((u) => u.panel)) going.appendChild(uploadChip(u));
  const tree = el("div", "tree");
  const scroll = body.scrollTop;
  try { await addCloudDir(tree, "", 0, acctTurn); }
  catch (err) { tree.appendChild(el("div", "pnote err", escHtml(serverText(String((err && err.message) || err))))); }
  if (mine !== cloudDraw || !filesShown()) return; // drawn again meanwhile
  body.replaceChildren(...[head, going.childNodes.length ? going : null, tree, el("div", "pnote hint", escHtml(t("panel.cloudHint")))].filter(Boolean));
  body.scrollTop = scroll;
}
async function addCloudDir(box, rel, depth, acct) {
  const v = await cloudList(rel, acct);
  if (!v.entries.length && depth === 0) box.appendChild(el("div", "pempty", escHtml(t("panel.cloudEmpty"))));
  for (const e of v.entries) {
    const path = rel ? rel + "/" + e.name : e.name;
    const r = el("div", "trow" + (e.dir ? " dir" : " cfile"), "<span class='caret'></span><span class='n'></span><span class='grow'></span>");
    r.style.paddingLeft = 8 + depth * 14 + "px";
    r.querySelector(".caret").textContent = e.dir ? (cloudDirs.has(path) ? "▾" : "▸") : "";
    r.querySelector(".n").textContent = e.name;
    r.title = path;
    if (e.dir) r.addEventListener("click", () => { cloudDirs.has(path) ? cloudDirs.delete(path) : cloudDirs.add(path); drawPanel(); });
    else {
      const size = el("span", "sz"); size.textContent = sz(e.size); r.appendChild(size);
      r.appendChild(dlButton(path));
      r.addEventListener("click", () => { cloudViewing = path; drawPanel(); });
    }
    r.appendChild(cloudRemoveButton(path, e.dir));
    box.appendChild(r);
    if (e.dir && cloudDirs.has(path)) await addCloudDir(box, path, depth + 1, acct);
  }
  if (v.more) box.appendChild(el("div", "pnote hint", escHtml(t("panel.cloudMore"))));
}
// Remove a file or a folder of the container, once the customer has confirmed it: there
// is no bin to take it back from.
function cloudRemoveButton(path, dir) {
  const x = el("button", "rm"), acct = acctTurn; x.type = "button"; x.textContent = "×"; x.title = t("panel.remove");
  x.addEventListener("click", async (ev) => {
    ev.preventDefault(); ev.stopPropagation();
    if (!(await askConfirm(t(dir ? "panel.removeDirAsk" : "panel.removeAsk", { p: path }), t("panel.remove"), true)) || acct !== acctTurn) return;
    x.disabled = true;
    try {
      await cloudRemove(path, acct);
      if (cloudViewing && (cloudViewing === path || cloudViewing.startsWith(path + "/"))) cloudViewing = null;
      delete downloads[path];
    } catch (err) { if (acct !== acctTurn) return; add(el("div", "note err", escHtml(t("panel.removeFail", { p: path, err: serverText(String((err && err.message) || err)) })))); }
    drawPanel();
  });
  return x;
}
// One file of the container, in the panel: text with line numbers, an image as an
// image; anything else, or what is too large to show, is for the download button.
const CLOUD_IMG = { png: "image/png", jpg: "image/jpeg", jpeg: "image/jpeg", gif: "image/gif", webp: "image/webp" };
const CLOUD_LINES = 5000;
let cloudShown = null; // the address of the image on screen, let go when it leaves
async function drawCloudFile(body, rel) {
  const mine = ++cloudDraw;
  const head = el("div", "phead", "<button type='button' class='icon back'>‹</button><span class='ptitle'></span><span class='grow'></span>");
  head.querySelector(".back").addEventListener("click", () => { cloudViewing = null; drawPanel(); });
  head.querySelector(".ptitle").textContent = rel; head.querySelector(".ptitle").title = rel;
  head.appendChild(dlButton(rel));
  head.appendChild(cloudRemoveButton(rel, false));
  let node, note = null;
  try {
    const f = await cloudPeek(rel);
    const ext = (rel.match(/\.(\w+)$/) || [])[1]?.toLowerCase() || "";
    if (CLOUD_IMG[ext] && f.whole) {
      if (cloudShown) URL.revokeObjectURL(cloudShown);
      cloudShown = URL.createObjectURL(new Blob([f.bytes], { type: CLOUD_IMG[ext] }));
      node = el("div", "pimg"); const img = el("img"); img.alt = rel; img.src = cloudShown; node.appendChild(img);
    } else if (CLOUD_IMG[ext] || f.bytes.subarray(0, 8000).includes(0)) {
      node = el("div", "pempty", escHtml(t(CLOUD_IMG[ext] ? "panel.tooLarge" : "panel.binary", { s: sz(f.size) })));
    } else {
      // A part may end in the middle of a line (or of a character): the last line is left out.
      let text = new TextDecoder("utf-8").decode(f.bytes);
      if (!f.whole) { text = text.slice(0, Math.max(0, text.lastIndexOf("\n"))); note = el("div", "pnote hint", escHtml(t("panel.firstPart", { s: sz(f.bytes.length), all: sz(f.size) }))); }
      node = el("pre", "code numbered");
      // So many lines as the panel stays quick with; the rest is for the download.
      let lines = text.replace(/\n$/, "").split("\n");
      if (lines.length > CLOUD_LINES) {
        lines = lines.slice(0, CLOUD_LINES);
        note = el("div", "pnote hint", escHtml(t("panel.firstPart", { s: t("panel.lines", { n: CLOUD_LINES }), all: sz(f.size) })));
      }
      lines.forEach((l, i) => {
        const row = el("div", "ln"); row.dataset.n = i + 1; row.innerHTML = l ? highlight(l.length > 2000 ? l.slice(0, 2000) + "…" : l, ext) : " ";
        node.appendChild(row);
      });
    }
  } catch (err) { node = el("div", "pnote err", escHtml(serverText(String((err && err.message) || err)))); }
  if (mine !== cloudDraw || cloudViewing !== rel || !filesShown()) return;
  body.replaceChildren(...[head, node, note].filter(Boolean));
  body.scrollTop = 0;
}
// Something still on the screen names a file of the folder it was drawn in (`of`; none: whichever
// is shown): said when another one is shown now, which may well have one of the same name.
function ofAnotherFolder(of, rel) {
  if (!of || convCloud() || samePath(of, filesRoot())) return false;
  add(el("div", "note err", escHtml(t("file.elsewhere", { p: rel, f: of }))));
  return true;
}
// Open one file of the shown folder in the panel (a path clicked in the conversation).
async function openPanelFile(rel, of) {
  rel = String(rel || "").replace(/:\d+(:\d+)?$/, "").replace(/^\.\//, "");
  if (convCloud()) {
    // The container's work folder is the root there, however the path was written.
    const at = rel.indexOf("/c2ly-work/");
    cloudViewing = (at >= 0 ? rel.slice(at + 11) : rel).replace(/^\/+/, "");
    if (!cloudViewing) return;
    setFilesPlace(true); ptab = "files"; setPanel(true);
    return;
  }
  if (ofAnotherFolder(of, rel)) return;
  filesFollow();
  // Nor over what was opened since, or once the folder was another one meanwhile.
  const root = filesRoot(), id = current, who = connKey(), conn = prefs.active, shown = viewing, no = ++fileOpen, then = filesTurn;
  const moved = () => current !== id || prefs.active !== conn || connKey() !== who || convCloud() || filesRoot() !== root || viewing !== shown || no !== fileOpen || then !== filesTurn;
  if (!rel) return;
  if (!root) { noFolderNote(); return; }
  // A bare name the answer used (`room.json`) is looked up in the tree first; what comes with its
  // folder (a link's whole path, a file that was made) is that file or none.
  try {
    const hits = await invoke("find_file", { root, rel, exact: !!of });
    if (moved()) return;
    if (hits.length === 1) rel = hits[0];
    else if (!hits.length) { add(el("div", "note err", escHtml(t("file.gone", { p: rel, f: root })))); return; }
  } catch (err) {
    if (!moved()) add(el("div", "note err", escHtml(rel + ": " + serverText(String((err && err.message) || err)))));
    return;
  }
  filesFollow(); viewing = rel; ptab = "files"; setFilesPlace(false);
  setPanel(true); drawPanel();
}
async function drawFile(body, root, rel, no) {
  const head = el("div", "phead", "<button type='button' class='icon back'>‹</button><span class='ptitle'></span><span class='grow'></span>");
  head.querySelector(".back").addEventListener("click", () => { viewing = null; drawPanel(); });
  head.querySelector(".ptitle").textContent = rel;
  head.querySelector(".ptitle").title = rel;
  const ed = el("button", "ghost small"); ed.type = "button"; ed.textContent = t("panel.openIn", { e: editorName() });
  // This file, wherever the panel has gone meanwhile: never one of the same name elsewhere.
  const open = (editor) => { if (filesCloud() || filesRoot() !== root) drawPanel(); else openInEditor(rel, null, editor, root, true); };
  ed.addEventListener("click", () => open());
  head.appendChild(ed);
  if (VIEWED.test(rel)) {
    const see = el("button", "ghost small"); see.type = "button"; see.textContent = t("panel.openView");
    see.addEventListener("click", () => open("system"));
    head.insertBefore(see, ed);
  }
  let node;
  try {
    const text = await invoke("read_text", { root, rel });
    const lang = (rel.match(/\.(\w+)$/) || [])[1]?.toLowerCase() || "";
    node = el("pre", "code numbered");
    text.replace(/\n$/, "").split("\n").forEach((l, i) => {
      const row = el("div", "ln"); row.dataset.n = i + 1; row.innerHTML = l ? highlight(l, lang) : " ";
      node.appendChild(row);
    });
  } catch (err) { node = el("div", "pnote err", escHtml(String(err))); }
  if (viewing !== rel || treeFolder !== root || filesLate(no)) return;
  filesDrawn = no;
  body.replaceChildren(head, node);
}

// ---- changes -----------------------------------------------------------------------
// A line diff: common head and tail, then a longest-common-subsequence table for the
// middle (or all-out, all-in when that would be too large).
function diffLines(a, b) {
  let s = 0; while (s < a.length && s < b.length && a[s] === b[s]) s++;
  let e = 0; while (e < a.length - s && e < b.length - s && a[a.length - 1 - e] === b[b.length - 1 - e]) e++;
  const x = a.slice(s, a.length - e), y = b.slice(s, b.length - e);
  const mid = [];
  if (x.length * y.length > 2e6) {
    x.forEach((l) => mid.push(["-", l])); y.forEach((l) => mid.push(["+", l]));
  } else {
    const n = x.length, m = y.length, L = Array.from({ length: n + 1 }, () => new Uint32Array(m + 1));
    for (let i = n - 1; i >= 0; i--) for (let j = m - 1; j >= 0; j--) L[i][j] = x[i] === y[j] ? L[i + 1][j + 1] + 1 : Math.max(L[i + 1][j], L[i][j + 1]);
    let i = 0, j = 0;
    while (i < n && j < m) {
      if (x[i] === y[j]) { mid.push([" ", x[i]]); i++; j++; }
      else if (L[i + 1][j] >= L[i][j + 1]) mid.push(["-", x[i++]]);
      else mid.push(["+", y[j++]]);
    }
    while (i < n) mid.push(["-", x[i++]]);
    while (j < m) mid.push(["+", y[j++]]);
  }
  return [...a.slice(0, s).map((l) => [" ", l]), ...mid, ...a.slice(a.length - e).map((l) => [" ", l])];
}
const splitLines = (s) => (s == null || s === "" ? [] : String(s).replace(/\n$/, "").split("\n"));
function diffView(ops) {
  const pre = el("pre", "code diff");
  // Long unchanged runs fold to a line, keeping three lines of context each side.
  for (let i = 0; i < ops.length; ) {
    if (ops[i][0] === " ") {
      let j = i; while (j < ops.length && ops[j][0] === " ") j++;
      const keepHead = i === 0 ? 0 : 3, keepTail = j === ops.length ? 0 : 3;
      if (j - i > keepHead + keepTail + 1) {
        ops.slice(i, i + keepHead).forEach((o) => pre.appendChild(diffRow(o)));
        pre.appendChild(el("div", "fold", escHtml(t("panel.unchanged", { n: j - i - keepHead - keepTail }))));
        ops.slice(j - keepTail, j).forEach((o) => pre.appendChild(diffRow(o)));
      } else ops.slice(i, j).forEach((o) => pre.appendChild(diffRow(o)));
      i = j;
    } else pre.appendChild(diffRow(ops[i++]));
  }
  return pre;
}
function diffRow([k, l]) {
  const d = el("div", k === "+" ? "add" : k === "-" ? "del" : "same");
  d.textContent = k + " " + l;
  return d;
}
function drawChanges(body) {
  drawEdits(body);
  if (convCloud()) body.prepend(gitBox());
}
function drawEdits(body) {
  const items = here().filter(isChange).reverse();
  if (!items.length) return body.replaceChildren(el("div", "pempty", escHtml(t(convCloud() ? "panel.cloudNoChanges" : "panel.noChanges"))));
  const box = el("div", "plist");
  items.forEach((a, idx) => {
    const ops = a.ok ? diffLines(splitLines(a.old), splitLines(a.new)) : [];
    // A cloud step says its own counts (an edit in several places brings no text).
    const added = a.cloud && a.added != null ? a.added : ops.filter((o) => o[0] === "+").length;
    const removed = a.cloud && a.added != null ? a.removed || 0 : ops.filter((o) => o[0] === "-").length;
    const kind = a.halted ? t("panel.stopped") : a.cloud && a.running ? t(convRuns(a.conv) ? "panel.running" : "panel.stopped")
      : a.tool === "fs_edit" ? t("panel.edited") : a.whole ? t("panel.wrote") : a.old == null ? t("panel.created") : t("panel.rewrote");
    const card = el("details", "pcard" + (a.ok ? "" : " err"), "<summary><span class='pth'></span><span class='grow'></span><span class='stat'></span></summary>");
    card.open = idx === 0;
    const pth = card.querySelector(".pth");
    pth.textContent = a.path; pth.title = t("panel.openFile");
    pth.addEventListener("click", (ev) => { ev.preventDefault(); if (!a.cloud && !inShown(a)) return drawPanel(); if (a.cloud) cloudViewing = a.path; else { filesFollow(); viewing = a.path; } setFilesPlace(!!a.cloud); ptab = "files"; drawPanel(); });
    card.querySelector(".stat").innerHTML = a.ok
      ? `<span class='k'>${escHtml(a.undone ? t("panel.undone") : kind)}</span> <span class='plus'>+${added}</span> <span class='minus'>−${removed}</span> <span class='at'>${clock(a.at)}</span>`
      : `<span class='k'>${escHtml(t("panel.failed"))}</span> <span class='at'>${clock(a.at)}</span>`;
    if (a.ok && !a.cloud) {
      const o = el("button", "undo"); o.type = "button"; o.textContent = editorName(); o.title = t("panel.openIn", { e: editorName() });
      o.addEventListener("click", (ev) => { ev.preventDefault(); ev.stopPropagation(); openInEditor(a.path, a.ok && a.old ? changedLine(a) : null, undefined, a.root, !!a.root); });
      card.querySelector(".stat").appendChild(o);
    }
    if (a.ok && !a.undone && !a.cut && !a.running) {
      const u = el("button", "undo"); u.type = "button"; u.textContent = t("panel.undo"); u.title = t("panel.undoHint");
      u.addEventListener("click", (ev) => { ev.preventDefault(); ev.stopPropagation(); undoChange(a); });
      card.querySelector(".stat").appendChild(u);
    }
    // The diff is drawn when the card is first opened.
    const fill = () => {
      if (card.dataset.drawn) return; card.dataset.drawn = "1";
      card.appendChild(!a.ok ? el("div", "pnote err", escHtml(a.error || "")) : ops.length ? diffView(ops) : el("div", "pnote hint", escHtml(t("panel.noDiff"))));
    };
    if (card.open) fill();
    card.addEventListener("toggle", () => card.open && fill());
    box.appendChild(card);
  });
  const live = items.filter((a) => a.ok && !a.undone && !a.cut && !a.running);
  if (live.length > 1) {
    const all = el("button", "undoall"); all.type = "button"; all.textContent = t("panel.undoAll", { n: live.length });
    all.addEventListener("click", async () => {
      if (!(await askConfirm(t("panel.undoAllAsk", { n: live.length })))) return;
      // Newest first, so each file goes back through its changes in order.
      for (const a of live) if (!(await undoChange(a, true))) break;
      drawPanel();
    });
    box.prepend(el("div", "pbar")); box.firstChild.appendChild(all);
  }
  body.replaceChildren(box);
}

// The first line an edit changed (1-based): where the editor opens.
function changedLine(a) {
  const o = splitLines(a.old), n = splitLines(a.new);
  let i = 0;
  while (i < o.length && i < n.length && o[i] === n[i]) i++;
  return i + 1;
}

// A cloud change is put back by the server, from the copy the container kept before the
// step. Putting back an older change of a file also takes back the later ones
// of that file (it returns to how it was then): the customer is asked first.
const undoWait = {};
function onUndoAnswer(kind, text) {
  let v = {}; try { v = JSON.parse(text); } catch {}
  const w = undoWait[v.id]; if (w) { delete undoWait[v.id]; w(kind === "undo_done" ? null : String(v.error || "")); }
}
async function cloudUndo(a, quiet) {
  const later = activity.filter((x) => x.cloud && x.conv === a.conv && isChange(x) && x.path === a.path && x.ok && !x.undone && x.at > a.at);
  if (later.length && !quiet && !(await askConfirm(t("panel.undoLater", { p: a.path, n: later.length }), t("panel.undo"), true))) return false;
  const id = newId("u");
  const err = await new Promise((resolve) => {
    const timer = setTimeout(() => { delete undoWait[id]; resolve(t("bang.noAnswer")); }, 30000);
    undoWait[id] = (e) => { clearTimeout(timer); resolve(e); };
    invoke("control", { msg: { t: "cloud_undo", id, session: a.conv, step: a.id } }).catch((e) => { clearTimeout(timer); delete undoWait[id]; resolve(String(e)); });
  });
  if (err !== null) {
    add(el("div", "note err", escHtml(t("panel.undoFail", { p: a.path, err: serverText(err) }))));
    return false;
  }
  a.undone = true;
  for (const x of later) x.undone = true;
  cloudFilesChanged();
  if (!quiet) drawPanel();
  return true;
}
// Put one change back; says why not. The record is marked, the tree catches up.
async function undoChange(a, quiet) {
  if (a.cloud) return cloudUndo(a, quiet);
  try {
    await invoke("undo_change", { root: a.root, rel: a.path, old: a.old == null ? null : a.old, new: a.new, edit: a.tool === "fs_edit", all: !!a.all });
    a.undone = true;
    if (!quiet) drawPanel();
    return true;
  } catch (err) {
    add(el("div", "note err", escHtml(t("panel.undoFail", { p: a.path, err: String(err) }))));
    return false;
  }
}

// ---- checkpoints -------------------------------------------------------------------
// The changes a conversation made to files from a moment on (ms), that can still be put
// back: done, kept whole, not undone yet. Newest first, the order to undo them in.
function changesSince(conv, ms) {
  return activity.filter((a) => a.conv === conv && isChange(a) && a.ok && !a.cut && !a.undone && a.at >= ms && (a.cloud || a.root)).reverse();
}
// Put the files back as they were at that moment, after the owner sees which files.
// True when there was nothing to do or everything went back.
async function restoreSince(conv, ms) {
  const list = changesSince(conv, ms);
  if (!list.length) return true;
  // The same name in two folders is two files: then each is said with its folder.
  const roots = new Set(list.map((a) => a.root || ""));
  const files = [...new Set(list.map((a) => (roots.size > 1 && a.root ? a.root.replace(/[\\/]+$/, "") + "/" : "") + a.path))];
  const body = el("div", "", "");
  body.appendChild(el("p", "hint", escHtml(t("ckpt.ask", { n: list.length, f: files.length }))));
  const ul = el("ul", "ckptfiles"); files.slice(0, 20).forEach((f) => ul.appendChild(el("li", "", escHtml(f))));
  if (files.length > 20) ul.appendChild(el("li", "", "…"));
  body.appendChild(ul);
  if (!(await dialog(t("ckpt.title"), body, [[t("ckpt.go"), "primary", true], [t("rewind.cancel"), "ghost", false]]))) return false;
  let ok = 0, failed = 0;
  for (const a of list) { if (await undoChange(a, true)) ok++; else { failed++; break; } }
  add(el("div", failed ? "note err" : "note", escHtml(t(failed ? "ckpt.partly" : "ckpt.done", { n: ok }))));
  if (prefs.panel) drawPanel();
  return !failed;
}

// How long a background job has run, as its computer says (an older app does not).
const ranFor = (a) => a.seconds >= 60 ? t(a.seconds >= 3600 ? "panel.ranHours" : "panel.ranMins", { h: Math.floor(a.seconds / 3600), m: Math.floor(a.seconds / 60) % 60 }) : t("panel.running");

// ---- output ------------------------------------------------------------------------
function drawOutput(body) {
  const items = here().filter((a) => !isChange(a)).reverse();
  if (!items.length) return body.replaceChildren(el("div", "pempty", escHtml(t(convCloud() ? "panel.cloudNoOutput" : "panel.noOutput"))));
  const box = el("div", "plist");
  items.forEach((a, idx) => {
    const card = el("details", "pcard", "<summary><code class='cmd'></code><span class='grow'></span><span class='stat'></span></summary>");
    card.open = idx === 0;
    card.querySelector(".cmd").textContent = (a.tool === "job_output" ? t("panel.job", { n: a.job }) + " " : "") + (a.command || "");
    card.querySelector(".cmd").title = a.command || "";
    let state, cls;
    if (!a.ok) { state = t("panel.failed"); cls = "bad"; }
    // A cloud step tells whether the command failed, not its exit code.
    else if (a.halted) { state = t("panel.stopped"); cls = "bad"; }
    else if (a.cloud && a.running) { const on = convRuns(a.conv); state = t(on ? "panel.running" : "panel.stopped"); cls = on ? "run" : "bad"; }
    else if (a.cloud) { state = a.bad ? "✗" : "✓"; cls = a.bad ? "bad" : "good"; }
    else if (a.timed_out) { state = t("panel.timedOut"); cls = "bad"; }
    else if (a.tool === "exec" && a.job != null) { state = t("panel.started", { n: a.job }); cls = "run"; }
    else if (a.running) { state = ranFor(a); cls = "run"; }
    else { state = a.code === 0 ? "✓ 0" : "✗ " + a.code; cls = a.code === 0 ? "good" : "bad"; }
    card.querySelector(".stat").innerHTML = `<span class='exit ${cls}'>${escHtml(state)}</span> <span class='at'>${clock(a.at)}</span>`;
    // The line follows the job without being drawn again: what is open under it stays so.
    if (a.running && !a.cloud) a.tick = () => { card.querySelector(".exit").textContent = ranFor(a); card.querySelector(".at").textContent = clock(a.at); };
    if (!a.ok) card.classList.add("err");
    const fill = () => {
      if (card.dataset.drawn) return; card.dataset.drawn = "1";
      if (!a.ok) return card.appendChild(el("div", "pnote err", escHtml(a.error || "")));
      const pre = el("pre", "code out");
      if (a.stdout) pre.appendChild(document.createTextNode(a.stdout));
      if (a.stderr) { const s = el("span", "stderr"); s.textContent = a.stderr; pre.appendChild(s); }
      if (!a.stdout && !a.stderr) pre.appendChild(el("span", "muted", escHtml(t(a.halted ? "panel.stopped" : a.cloud && a.running ? (convRuns(a.conv) ? "panel.running" : "panel.stopped") : a.running ? "panel.quiet" : "panel.noText"))));
      if (a.truncated) pre.appendChild(el("div", "fold", escHtml(t("panel.cut"))));
      if (a.more) pre.appendChild(el("div", "fold", escHtml(t("panel.moreLines", { n: a.more }))));
      card.appendChild(pre);
    };
    if (card.open) fill();
    card.addEventListener("toggle", () => card.open && fill());
    box.appendChild(card);
  });
  body.replaceChildren(box);
}

setPanel(!!prefs.panel);

// ---- Git in the customer's container (C2 Cloud): the repositories in the work folder
// (it and the folders one or two levels down), their branch and what changed, and the
// usual steps with one button each: a branch for this task, the diff, commit all, push,
// and asking Claude for a pull request. Each runs through the same shell as `!` in the
// composer (one command at a time, two minutes at most), as the customer.
let gitState = null, gitBusy = "", gitOut = "";
const shq = (s) => "'" + String(s).replace(/'/g, "'\\''") + "'";
const GIT_LIST = "for d in . * */*; do [ -e \"$d/.git\" ] || continue; printf '### %s\\t%s\\n' \"$d\" \"$(git -C \"$d\" branch --show-current 2>/dev/null)\"; git -C \"$d\" status --short 2>/dev/null | head -200; done";
async function gitRun(label, command, refresh) {
  if (gitBusy) return;
  gitBusy = label; gitOut = ""; drawPanel();
  const a = await cloudShell(command);
  gitBusy = "";
  if (a.error) gitOut = serverText(String(a.error));
  else if (!refresh || a.code) gitOut = String(a.out || "").trim() || (a.code ? t("git.failed", { c: a.code }) : t("git.done"));
  if (refresh || !a.error) await gitList(true);
  else drawPanel();
}
async function gitList(quiet) {
  if (!quiet) { gitBusy = "list"; drawPanel(); }
  const a = await cloudShell(GIT_LIST);
  if (!quiet) gitBusy = "";
  if (a.error) { gitOut = serverText(String(a.error)); drawPanel(); return; }
  const repos = [];
  for (const line of String(a.out || "").split("\n")) {
    if (line.startsWith("### ")) { const [d, b] = line.slice(4).split("\t"); repos.push({ dir: d, branch: b || "", files: [] }); }
    else if (line.trim() && repos.length) repos[repos.length - 1].files.push(line);
  }
  gitState = { repos, at: Date.now() };
  drawPanel();
}
function gitBox() {
  const box = el("details", "pcard gitbox", "<summary><b class='cmd'></b><span class='grow'></span><span class='stat'></span></summary>");
  box.open = true;
  box.querySelector(".cmd").textContent = "Git";
  const bar = el("div", "gitbar");
  const btn = (label, act, primary) => { const b = el("button", primary ? "primary small" : "ghost small"); b.type = "button"; b.textContent = label; b.disabled = !!gitBusy; b.addEventListener("click", act); return b; };
  bar.appendChild(btn(t(gitState ? "git.refresh" : "git.look"), () => gitList(false)));
  box.appendChild(bar);
  if (gitBusy) box.appendChild(el("div", "pnote hint", escHtml(t("git.working"))));
  if (!gitState) { box.appendChild(el("div", "pnote hint", escHtml(t("git.hint")))); }
  else if (!gitState.repos.length) box.appendChild(el("div", "pnote hint", escHtml(t("git.none"))));
  for (const r of (gitState ? gitState.repos : [])) {
    const name = r.dir === "." ? t("git.work") : r.dir;
    const card = el("div", "gitrepo", "<div class='gh'><b></b> <span class='br'></span> <span class='n'></span></div><pre class='gf'></pre><div class='gitbar'></div>");
    card.querySelector("b").textContent = name;
    card.querySelector(".br").textContent = r.branch ? "⎇ " + r.branch : t("git.detached");
    card.querySelector(".n").textContent = r.files.length ? t("git.changed", { n: r.files.length }) : t("git.clean");
    const gf = card.querySelector(".gf"); if (r.files.length) gf.textContent = r.files.slice(0, 30).join("\n") + (r.files.length > 30 ? "\n…" : ""); else gf.remove();
    const g = "git -C " + shq(r.dir);
    const acts = card.querySelector(".gitbar");
    acts.appendChild(btn(t("git.branch"), async () => {
      const n = await askText(t("git.branchAsk"), "c2/");
      if (n == null) return;
      if (!/^[A-Za-z0-9._\/-]{1,80}$/.test(n) || n.startsWith("-") || n.includes("..")) { gitOut = t("git.badName"); drawPanel(); return; }
      gitRun("branch", g + " switch -c " + shq(n), true);
    }));
    // A repository with no commit yet has no HEAD: what is staged and what is new then.
    const base = "$(" + g + " rev-parse -q --verify HEAD >/dev/null && echo HEAD || echo --cached)";
    acts.appendChild(btn(t("git.diff"), () => gitRun("diff", "b=" + base + "; " + g + " diff --stat $b; " + g + " diff $b | head -c 60000; " + g + " ls-files --others --exclude-standard | head -50", false)));
    if (r.files.length) acts.appendChild(btn(t("git.commit"), async () => {
      const m = await askText(t("git.commitAsk"), "");
      if (m == null || !m.trim()) return;
      const id = "n=$(" + g + " config user.name || echo 'C2 Cloud'); e=$(" + g + " config user.email || echo 'cloud@c2ly.cloud'); ";
      gitRun("commit", id + g + " add -A && " + g + " -c user.name=\"$n\" -c user.email=\"$e\" commit -m " + shq(m.trim()), true);
    }, true));
    acts.appendChild(btn(t("git.push"), () => gitRun("push", g + " push -u origin HEAD 2>&1", true)));
    acts.appendChild(btn(t("git.pr"), () => {
      const i = E("input"); i.value = t("git.prAsk", { d: name }); i.dispatchEvent(new Event("input")); i.focus();
    }));
    box.appendChild(card);
  }
  if (gitOut) { const o = el("pre", "gitout"); o.textContent = gitOut; box.appendChild(o); }
  box.querySelector(".stat").textContent = gitState ? clock(gitState.at) : "";
  return box;
}
