// C2 window. The Rust shell runs the device loop and streams its log lines here as
// events; this page renders conversations and settings and sends requests back through
// `invoke`. Choices that belong to this computer live in localStorage ("c2ly-prefs");
// Claude Code's own settings, instructions and sign-in live on the server.
const program = window.__TAURI__.core.invoke;
const invoke = (cmd, args) => (cmd === "control" ? toServer(args.msg) : program(cmd, args));
/** What only asks, and has nothing of anyone's in it. */
const ASKS = new Set(["chat_list", "shop_get", "limit_resets", "account_get", "sub_get", "ticket_list", "agents_get", "term_list", "company_quota_get"]);
const NOT_SAID = "the server has not said whose account this is yet, so nothing is sent; try again in a moment, or disconnect and connect again in the settings";
/** All that goes to the server goes through here. Nothing of an employee's leaves before the
 *  server has said on this very line that it is theirs (`lineKnown`): it waits for that word for a
 *  moment, and does not go at all when it turns out to be another's. */
async function toServer(msg) {
  const asks = ASKS.has(msg.t) || (msg.t === "vault" && !!msg.ask && msg.ask.op === "get");
  if (online && !lineKnown && !asks) {
    const acct = acctTurn, known = await whenOnline(15000);
    if (acct !== acctTurn) throw Object.assign(new Error("another account is in use now"), { refused: true });
    if (!known && online) throw new Error(NOT_SAID);
  }
  if (!online) throw new Error("not connected to the server");
  return program("control", { msg });
}
const listen = window.__TAURI__.event.listen;
const E = (id) => document.getElementById(id);
const el = (tag, cls, html) => { const d = document.createElement(tag); if (cls) d.className = cls; if (html != null) d.innerHTML = html; return d; };
const escHtml = (s) => String(s).replace(/[&<>"']/g, (c) => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;", "'": "&#39;" })[c]);
const isMac = navigator.platform.toLowerCase().includes("mac");
const isWin = navigator.platform.toLowerCase().includes("win");
// Claude's hands on this computer (mouse, keyboard): macOS and Windows.
const hasDesktop = isMac || isWin;

// ---- preferences ---------------------------------------------------------------
// C2 Cloud's server: where a new install connects and where short invite codes go.
const DEFAULT_PIN = "965a7151640e1f946f33188edd9984801575925cd5dc38d0d2444f2dee38fdc0";
const HOME_SERVER = { u: "wss://37.59.109.180:8443", p: DEFAULT_PIN, a: "wss://c2ly.cloud/link" };
// Its free seats, published beside the releases ("" : nowhere yet, nothing is fetched).
const HOME_SEATS = "";
// "还有 N 个空位" for a box, filled in once the figure arrives (nothing if it does not).
function seatLine(box) {
  if (!HOME_SEATS) return;
  invoke("seats", { url: HOME_SEATS }).then((v) => {
    if (!v || typeof v.free !== "number") return;
    box.className = "hint " + (v.free > 0 ? "status-ok" : "status-warn");
    box.textContent = v.free > 0 ? t("seat.free", { n: v.free, total: v.total }) : t("seat.full");
  }).catch(() => {});
}
// The company's notice board (notices.json beside seats.json): what the administrator
// posted, and a line the server adds itself while it has a free seat. A small bell in
// the side bar; a dot on it until the newest notice has been opened.
const HOME_NOTICES = "";
let notices = [];
const noticeId = (n) => (n.kind === "seats" ? `seats-${n.free}` : n.id);
function noticeText(n) {
  if (n.kind === "seats") return t("notice.seats", { n: n.free, total: n.total });
  return (n.text && (n.text[prefs.lang] || n.text.zh)) || "";
}
function drawNoticeBtn() {
  const btn = E("noticebtn"); if (!btn) return;
  btn.hidden = !notices.length;
  const seen = new Set(prefs.seenNotices || []);
  E("ndot").hidden = !notices.some((n) => !seen.has(noticeId(n)));
}
function pollNotices() {
  if (!HOME_NOTICES) return;
  invoke("seats", { url: HOME_NOTICES }).then((v) => {
    if (!v || !Array.isArray(v.notices)) return;
    notices = v.notices.filter((n) => n && (n.kind === "seats" || (n.text && n.text.zh)));
    drawNoticeBtn();
  }).catch(() => {});
}
function showNotices() {
  const box = el("div", "notices");
  if (!notices.length) box.append(el("div", "hint", t("notice.none")));
  for (const n of notices) {
    const d = el("div", n.kind === "seats" ? "seats" : "");
    const when = el("span", "when"); when.textContent = n.kind === "seats" ? t("notice.now") : new Date(n.at * 1000).toLocaleDateString();
    d.append(when, document.createTextNode(noticeText(n)));
    box.append(d);
  }
  prefs.seenNotices = notices.map(noticeId); savePrefs(); drawNoticeBtn();
  dialog(t("notice.title"), box, [[t("dlg.ok"), "primary", true]]);
}
const STAT_FIELDS = ["tokens", "time", "requests", "input", "output", "cacheRead", "cacheWrite", "cost"];
const BAR_FIELDS = ["turns", "steps", "tokens", "cost"];
const ACTIONS = ["newSession", "find", "settings", "toggleSide", "togglePanel", "zoomIn", "zoomOut", "zoomReset", "help"];
const KEY_DEFAULTS = { newSession: "Mod+KeyN", find: "Mod+KeyF", settings: "Mod+Comma", toggleSide: "Mod+KeyB", togglePanel: "Mod+KeyJ", zoomIn: "Mod+Equal", zoomOut: "Mod+Minus", zoomReset: "Mod+Digit0", help: "Mod+Slash" };
// A new install speaks the computer's language (zh, fr, else en).
const systemLang = () => { const l = (navigator.language || "").toLowerCase(); return l.startsWith("zh") ? "zh" : l.startsWith("fr") ? "fr" : "en"; };
const defaults = () => ({
  lang: systemLang(), theme: "system", keepRunning: false, autoConnect: true, quotaNearComposer: false,
  connections: [{ id: "c1", name: "C2 Cloud", url: HOME_SERVER.u, pin: HOME_SERVER.p, root: "" }],
  active: "c1", wait: 15, connected: false,
  consent: "skip", net: true,
  notify: { enabled: true, sound: true, chime: true, done: true, failed: true, approval: true, question: true, connection: true, quota: true },
  view: "standard",
  stats: { enabled: false, fields: { tokens: true, time: true, requests: true } },
  sessionBar: { enabled: false, fields: { turns: true, steps: true, tokens: true, cost: true } },
  shortcuts: { enabled: true, keys: {} },
  model: "", effort: "", zoom: 1, autoUpdate: true, pinned: [], editor: "vscode",
  mcp: [],
  folders: [], lastFolder: "",
  panel: false, panelWidth: 400,
  snippets: [], // saved prompts: { n: name, v: text }, inserted by typing ;name
  codeWrap: false, // long code lines wrap instead of scrolling sideways
  hooks: false, // run the project's Claude Code hooks (.claude/settings.json) here
  schedules: [], // { id, n, v, folder, at: "HH:MM", days: "daily"|"weekdays", on, last: "YYYY-MM-DD", seen, owed, run }
});
function loadPrefs() {
  const read = (k) => { try { return localStorage.getItem(k); } catch { return null; } };
  let p;
  try { p = JSON.parse(read("c2ly-prefs") || "null"); } catch { p = null; }
  const d = defaults();
  if (!p) {
    // First run of this version: take over what the earlier window remembered.
    p = d;
    try {
      const c = JSON.parse(read("c2ly-conn") || "null");
      if (c) { Object.assign(p.connections[0], { url: c.url || p.connections[0].url, pin: c.pin || DEFAULT_PIN, root: c.root || "" }); p.connected = !!c.auto; }
    } catch {}
    p.consent = read("c2ly-consent") || "skip";
    p.net = read("c2ly-net") !== "off";
    p.model = read("c2ly-model") || ""; p.effort = read("c2ly-effort") || "";
  }
  for (const [k, v] of Object.entries(d)) if (p[k] === undefined) p[k] = v;
  for (const k of ["notify", "stats", "sessionBar", "shortcuts"]) p[k] = { ...d[k], ...p[k] };
  return p;
}
let prefs = loadPrefs();
// (A test version kept the whole address of a proxy there, with who signs in to it.)
if ("proxyOk" in prefs) { delete prefs.proxyOk; savePrefs(); }
// C2 Cloud's own look (the website's) for whoever never chose one.
// It follows the system's light and dark (light by day, dark at night where macOS
// switches by itself); the title bar's sun and moon switch it at once.
if (!prefs.look) { prefs.look = "cloud"; prefs.theme = "system"; savePrefs(); }
// Earlier versions had one project folder per connection: it becomes the first folder.
(() => {
  const c = (prefs.connections || []).find((x) => x.id === prefs.active);
  if (c && c.root && !prefs.folders.includes(c.root)) prefs.folders.unshift(c.root);
  if (!prefs.lastFolder && !prefs.noFolder && prefs.folders.length) prefs.lastFolder = prefs.folders[0];
})();
const prefsStored = () => { try { return JSON.parse(localStorage.getItem("c2ly-prefs")) || {}; } catch { return {}; } };
function savePrefs(p = prefs) {
  const put = (x) => { try { localStorage.setItem("c2ly-prefs", JSON.stringify(x)); return true; } catch { return false; } };
  // (`histTo` only saves asking the server again: nothing else goes unsaved for want of its room.)
  if (!put(p) && !(p.histTo && put({ ...p, histTo: undefined }))) return false;
  if (typeof histStored === "function") histStored();
  return true;
}
const activeConn = () => prefs.connections.find((c) => c.id === prefs.active) || prefs.connections[0];

// Whose a connection is. It signs in with a key of its own (its profile) to one server: a new
// invite gives it another key, and with it maybe another employee. The employee each of them
// turned out to be is remembered with the connection (`c.me`, by key and server), for what this
// computer keeps to be found while the server is out of reach.
const idKey = (c) => (c.profile || "") + "|" + (c.url || "");
const knownMe = (c) => (c && c.me && c.me[idKey(c)]) || "";
const whoNow = () => prefs.active + "\n" + idKey(activeConn());
/** Under whose name things are kept: the employee's, once the server has named them for this key
 *  and address; before that, whoever will sign in with these. */
const ownerAt = (c, key) => (c.me || {})[key] || "?" + key;
const ownerOf = (c) => ownerAt(c, idKey(c));
// (Kept by the connection's name alone before.)
if (prefs.me) {
  for (const c of prefs.connections) if (prefs.me[c.id] && !c.invite && !c.pending && c.prevProfile === undefined) c.me = { [idKey(c)]: prefs.me[c.id] };
  delete prefs.me; savePrefs();
}
/** Whose the conversation on the screen, the lists and the box are: a connection's, with a key. */
let shownWho = whoNow(), shownOwner = ownerOf(activeConn());
const connKey = () => shownOwner;
/** What is kept under one name is the other's from now on: the same employee, whom the server has
 *  now named, or who has a new number. */
function ownerIs(from, to) {
  if (!from || from === to) return;
  const named = (box) => (box && box.endsWith(" " + from) ? box.slice(0, -from.length) + to : box);
  for (const all of [unacked, sentLog]) for (const u of all.values()) { if (u.conn === from) u.conn = to; u.box = named(u.box); }
  for (const s of sending.values()) s.draft = named(s.draft);
  for (const g of prefs.localGone || []) if (g.conn === from) g.conn = to;
  if (typeof deleting !== "undefined") for (const d of deleting) if (d.conn === from) d.conn = to;
  if (typeof histMoved === "function") { histMoved(from, to); shellMoved(named); }
  if (typeof planBy !== "undefined") for (const k of Object.keys(planBy)) if (named(k) !== k) { planBy[named(k)] = planBy[k]; delete planBy[k]; }
  for (const box of [...goneBoxes]) if (named(box) !== box) { goneBoxes.delete(box); goneBoxes.add(named(box)); }
  for (const sc of prefs.schedules || []) for (const o of [sc.owed, ...runsOf(sc)]) if (o) { if (o.who === from) o.who = to; if (o.conn === from) o.conn = to; }
  if (shownOwner === from) shownOwner = to;
  // (Before it was known whose it is: written since; a former number's words are the older ones.)
  renameBoxes([...new Set([...Object.keys(drafts), ...Object.keys(draftEdits), ...kept.map((x) => x.box), draftFor || ""])].map((box) => [box, named(box)]), from.startsWith("?"));
}
/** This connection has become another employee's, and the next start has to know, also when there
 *  is no room for the settings: then those stored name nobody for it any more. Whose it was is said
 *  in place of that (`ex`, which is shorter, so there is room for it), while what was kept before
 *  there were names still has to be given to them. */
function ownerStored(c) {
  if (savePrefs()) return;
  const d = prefsStored(), x = (d.connections || []).find((o) => o.id === c.id);
  if (!x) return;
  const was = d.me && d.me[x.id] ? [d.me[x.id]] : [...new Set(Object.values(x.me || {}))];
  if (!d.byOwner && was.length === 1) x.ex = was[0];
  delete x.me; delete x.no; if (d.me) { delete d.me[x.id]; if (!Object.keys(d.me).length) delete d.me; }
  if (!savePrefs(d)) { delete x.ex; savePrefs(d); } // (nobody's, rather than still theirs)
}
/** The page finds a line that is in use already. What it was begun with is written down since then;
 *  else (another front end of the window's) it can only be what the settings say. The settings may
 *  have been changed under it, and the page was drawn by them: it is the line's employee's now. */
function lineGoesOn() {
  if (!prefs.lineOf) prefs.lineOf = { id: activeConn().id, key: idKey(activeConn()) };
  const key = lineKey();
  if (key && shownOwner !== ownerAt(activeConn(), key)) useAccount(prefs.active, key);
}
/** The key and address the line in use was begun with: the settings may be changed since. */
const lineKey = () => (prefs.lineOf && prefs.lineOf.id === activeConn().id ? prefs.lineOf.key : "");
/** The same server at another address: the same employee, and what is on its way to it as well. */
function readdress(c, url, pin) {
  const was = idKey(c), me = knownMe(c), owner = ownerOf(c), shown = c === activeConn() && shownWho === whoNow();
  c.url = url; if (pin !== undefined) c.pin = pin;
  const now = idKey(c); if (now === was) return;
  if (me) { delete c.me[was]; c.me[now] = me; }
  if (c.no?.[was]) { c.no[now] = c.no[was]; delete c.no[was]; }
  if (prefs.lineOf && prefs.lineOf.id === c.id && prefs.lineOf.key === was) prefs.lineOf.key = now;
  if (shown) shownWho = whoNow();
  ownerIs(owner, ownerOf(c));
}

// The theme color, chosen by the owner (none: the theme's own). It is written with as well as
// filled with, so it is made darker by day and lighter at night until it reads on every ground;
// the text on it is black or white, whichever reads better.
const ACCENTS = ["#e5702a", "#2563eb", "#7c3aed", "#0d9488", "#16a34a", "#db2777", "#dc2626", "#64748b"];
const rgbOf = (c) => [1, 3, 5].map((i) => parseInt(c.slice(i, i + 2), 16));
function lumOf(c) {
  const [r, g, b] = rgbOf(c).map((v) => v / 255).map((v) => (v <= 0.03928 ? v / 12.92 : ((v + 0.055) / 1.055) ** 2.4));
  return 0.2126 * r + 0.7152 * g + 0.0722 * b;
}
const contrastOf = (a, b) => { const [x, y] = [lumOf(a), lumOf(b)].sort((p, q) => q - p); return (x + 0.05) / (y + 0.05); };
/** The chosen color as it can be read by day or at night: the hardest ground is the chosen row by day, one's own message at night. */
function readable(c, day) {
  const p = paletteNow(), ground = day ? (p ? p.sel : "#ebebeb") : p ? p.userbg : "#2e2e2e", to = day ? 0 : 255;
  for (let k = 0; k <= 20; k++) {
    const mixed = "#" + rgbOf(c).map((v) => Math.round(v + (to - v) * k / 20).toString(16).padStart(2, "0")).join("");
    if (contrastOf(mixed, ground) >= 4.5) return mixed;
  }
  return day ? "#000000" : "#ffffff";
}
function applyAccent() {
  const r = document.documentElement.style, own = /^#[0-9a-f]{6}$/i.test(prefs.accent || "") ? prefs.accent : "";
  applyPalette(); // its own accent, or the page's
  if (!own) return;
  const c = readable(own, isDay());
  r.setProperty("--accent", c);
  r.setProperty("--accentfg", contrastOf(c, "#1b1a18") > contrastOf(c, "#ffffff") ? "#1b1a18" : "#ffffff");
}
// Glass (after Pi Studio): on macOS the window lets the desktop show through, blurred by
// the system; the page's own surfaces go translucent by as much as the owner chose.
// Messages and the composer stay solid: reading comes first.
function applyGlass() {
  // The starry look brings its own sky behind the translucent surfaces, on every system.
  const starry = prefs.look === "starry";
  document.body.classList.toggle("starry", starry);
  document.body.classList.toggle("cloud", prefs.look === "cloud");
  const on = starry || (isMac && !!prefs.glass);
  document.body.classList.toggle("glass", on);
  document.documentElement.style.setProperty("--glassop", Math.max(40, Math.min(100, +prefs.glassOp || 78)) + "%");
}
// Looks: a whole style in one click; each switch below can still be changed on its own.
const LOOKS = {
  cloud: { rail: false, tabsOn: false, projList: false, accent: "" },
  official: { rail: false, tabsOn: false, projList: false, accent: "", glass: false },
  workbench: { rail: true, tabsOn: true, projList: true, accent: "#2563eb", glass: false },
  starry: { rail: true, tabsOn: true, projList: true, accent: "#60a5fa", theme: "dark" },
};
function setLook(name) {
  // The starry look is dark; leaving it gives back the theme chosen before. (The cloud
  // look has a light and a dark side, and keeps the theme chosen.)
  const dark = (n) => n === "starry";
  if (dark(name) && !dark(prefs.look)) prefs.themeBefore = prefs.theme;
  if (!dark(name) && dark(prefs.look) && prefs.themeBefore) { prefs.theme = prefs.themeBefore; delete prefs.themeBefore; }
  prefs.look = name; Object.assign(prefs, LOOKS[name] || {}); savePrefs();
  applyLook(); drawRail(); drawList();
}
// Light or dark as it is now (the setting, or the system's for "system"): the body
// wears "daylight" when light, which the cloud look reads; the title bar button shows the
// other one, the one a click goes to.
const darkSystem = window.matchMedia ? window.matchMedia("(prefers-color-scheme: dark)") : null;
function isDay() { return prefs.theme === "light" || (prefs.theme === "system" && !(darkSystem && darkSystem.matches)); }
function drawDay() {
  const day = isDay();
  document.body.classList.toggle("daylight", day);
  const b = document.getElementById("daybtn");
  if (b) {
    b.innerHTML = day
      ? "<svg class='ic' viewBox='0 0 24 24' aria-hidden='true'><path d='M20 14.5A8 8 0 0 1 9.5 4a8 8 0 1 0 10.5 10.5z'/></svg>"
      : "<svg class='ic' viewBox='0 0 24 24' aria-hidden='true'><circle cx='12' cy='12' r='4'/><path d='M12 2.5v2M12 19.5v2M2.5 12h2M19.5 12h2M5.3 5.3l1.4 1.4M17.3 17.3l1.4 1.4M5.3 18.7l1.4-1.4M17.3 6.7l1.4-1.4'/></svg>";
    b.title = t(day ? "theme.toNight" : "theme.toDay");
  }
}
darkSystem?.addEventListener?.("change", () => { if (prefs.theme === "system") { drawDay(); applyAccent(); } });
document.getElementById("daybtn")?.addEventListener("click", () => {
  prefs.theme = isDay() ? "dark" : "light"; savePrefs(); applyLook();
  if (typeof settingsOpen !== "undefined" && settingsOpen) renderSettings();
});
// The language chosen elsewhere (the privacy notice on a first start).
function setLanguage(l) { prefs.lang = l; savePrefs(); applyLook(); try { drawList(); drawQuota(); } catch {} }
/** The whole view is zoomed by the web view itself, as a browser does it: places, sizes and the
    window's height all stay in one measure, and the foot of the page stays in the window.
    (In an editor's side bar the editor zooms, and nothing here is to zoom the app's own window.) */
const zoomNow = () => Math.min(2, Math.max(0.6, +prefs.zoom || 1));
let zoomed = 0, zoomAsk = 0; // what it was asked for last, and which asking that was
function zoomPage() {
  const factor = zoomNow();
  if (window.__C2_REMOTE || factor === zoomed) return;
  zoomed = factor;
  const ask = ++zoomAsk; // (an older one that failed says nothing about the one asked for since)
  invoke("zoom_page", { factor }).catch((e) => { if (ask === zoomAsk) zoomed = 0; console.warn("zoom:", e); });
}
function applyLook() {
  setLang(prefs.lang);
  document.documentElement.dataset.theme = prefs.theme;
  drawDay();
  applyAccent();
  applyGlass();
  zoomPage();
  document.body.classList.toggle("wrapcode", !!prefs.codeWrap);
  applyI18n();
  modelNames();
}
applyLook();

// ---- connection ----------------------------------------------------------------
let online = false, everOnline = false, paused = false, running = false;
const logLines = [];
// What a problem report carries besides the connection log: the latest events from the
// server and any script error, newest last.
const recent = [];
// (Not `remember`: cli.js, loaded after this file, has a function of that name for the
// composer's history, and it was the one called here: events went into the ↑ history,
// each with a write to localStorage, and problem reports carried no recent events.)
function logRecent(kind, text) {
  recent.push(new Date().toISOString().slice(11, 19) + " " + kind + " " + String(text).slice(0, 1500));
  if (recent.length > 300) recent.shift();
}
window.addEventListener("error", (e) => logRecent("script-error", `${e.message} @ ${e.filename}:${e.lineno}`));
window.addEventListener("unhandledrejection", (e) => logRecent("script-error", String(e.reason && (e.reason.stack || e.reason))));
// Log lines never show where the server is.
const hideServer = (s) => String(s).replace(/wss?:\/\/[^\s"')]+/g, t("conn.server")).replace(/\b\d{1,3}(?:\.\d{1,3}){3}(?::\d+)?\b/g, t("conn.server"));
let showServer = false;
function line(text) {
  text = hideServer(text);
  logLines.push(text);
  if (logLines.length > 500) logLines.shift();
  const box = E("connlog");
  if (box) { box.textContent = logLines.join("\n"); box.scrollTop = box.scrollHeight; }
}
/** macOS asks whether this program may read the key it signs in with (after each update): its window
 *  may be behind others, and nothing goes on until it is answered. Said for as long as it is so. */
function keyWait(on) {
  const was = document.getElementById("keywait");
  if (!on) { was?.remove(); return; }
  if (was) return;
  const n = el("div", "keywait", escHtml(t("conn.keyWait"))); n.id = "keywait"; n.setAttribute("role", "status");
  document.body.appendChild(n);
}
function setStatus(state) {
  const dot = E("dot"), label = E("statelabel");
  const map = { online: ["ok", "app.online"], connecting: ["warn", "app.connecting"], offline: ["warn", "app.reconnecting"], key: ["warn", "app.keyWait"],
                error: ["err", "app.error"], paused: ["", "app.paused"], stopped: ["", "app.stopped"] };
  const waits = proxyWait && (state === "error" || state === "connecting");
  const [cls, key] = waits ? ["warn", "app.proxyWait"] : map[state] || ["", "app.offline"];
  dot.className = "dot" + (cls ? " " + cls : "");
  label.dataset.i18n = key; label.textContent = t(key);
  label.title = state === "error" || waits ? connWhy : "";
  // Once connected, the empty start page becomes the greeting of a new conversation.
  try { if (state === "online" && !current && msgs.querySelector(".empty") && !msgs.querySelector(".empty h2")) resetChat("chat.newEmpty"); } catch {}
  keyWait(state === "key");
  const wasOnline = online;
  online = state === "online";
  lineCut(); // (a new line too: what was under way came over the one before)
  leadOffline();
  if (online) {
    everOnline = true;
    invoke("control", { msg: { t: "chat_list" } }).catch(() => {});
    invoke("control", { msg: { t: "shop_get" } }).catch(() => {}); // plans, for the sidebar's renew link
    invoke("control", { msg: { t: "limit_resets" } }).catch(() => {}); // free resets Anthropic granted
    if (typeof vaultOnline === "function") vaultOnline(); // whether their files are encrypted, and locked
    if (typeof billingOnline === "function") billingOnline(); // the subscription and support tickets
    if (typeof cqOnline === "function") cqOnline(); // steps that wait for a yes to the company quota
    if (typeof agentsOnline === "function") agentsOnline(); // how a sign-in the line broke under stands
    if (todayKey() !== storeGet("loginCheckDay") || !askedModelNames) { askedModelNames = true; storeSet("loginCheckDay", todayKey()); invoke("control", { msg: { t: "account_get" } }).catch(() => {}); } // the sign-in's end, once a day
    if (current) loadHistory(current);
    if (settingsOpen) renderSettingsSoft();
  }
  if (wasOnline && !online && (state === "offline" || state === "error")) notify("connection", t("ntf.connBody"));
  if (settingsOpen && currentTab === "connection") renderSettingsSoft();
}
// A redraw the connection's state asks for waits while a text field of the settings is
// being typed in: a link that keeps failing (a wrong proxy) redrew the page on every
// retry and wiped what was typed, so the bad value could never be removed.
var proxyFails = 0; // failures through the proxy in a row (the status handler)
var proxyGiven = null; // the proxy the settings named when this link was begun
var proxyVia = ""; // the one the link just opened goes through, by its address; none: straight
var proxyWait = false; // waiting for one that worked before
listen("c2ly-proxy", (e) => { proxyVia = String(e.payload || ""); });
var settingsStale = false; // var: a status may arrive before this line has run
function typingInSettings() {
  const a = document.activeElement, pane = document.getElementById("spane");
  return !!(a && pane && pane.contains(a) && (a.tagName === "TEXTAREA" || (a.tagName === "INPUT" && !/^(checkbox|radio|button|submit|range|color|file)$/i.test(a.type))));
}
function renderSettingsSoft() {
  if (typingInSettings()) { settingsStale = true; return; }
  renderSettings();
}
document.addEventListener("focusout", () => {
  if (!settingsStale) return;
  setTimeout(() => { if (!settingsStale || typingInSettings()) return; settingsStale = false; if (settingsOpen) renderSettings(); }, 0);
});
// The Claude sign-in's end (the refresh token's, from the server): days left, or null.
function loginDaysLeft(a) {
  if (!a || !a.logged_in || !a.login_expires_at) return null;
  return Math.floor((a.login_expires_at * 1000 - Date.now()) / 86400000);
}
const todayKey = () => dayKey(new Date());
function storeGet(k) { try { return localStorage.getItem(k); } catch { return null; } }
function storeSet(k, v) { try { localStorage.setItem(k, v); } catch {} }
// From ten days before the sign-in ends: a note in the conversation, once a day.
function loginReminder(a) {
  const left = loginDaysLeft(a);
  if (left === null || left > 10 || storeGet("loginNoteDay") === todayKey()) return;
  storeSet("loginNoteDay", todayKey());
  add(el("div", "note", escHtml(left < 0 ? t("acct.loginGone") : t("acct.loginSoon", { n: left }))));
}
// An invite as the administrator sends it: "c2ly1." + base64url(JSON {u, p, c}).
// Returns its parts, null for a bare code, false for one that is cut or garbled.
// An invite: the long `c2ly1.` text (server address, fingerprint and code), or just a
// short code such as K7QM-3XPA, which the company's server issues. Returns {u, p, c},
// false if it is garbled, null if it is neither.
function parseInvite(text) {
  const short = /^([A-Za-z0-9]{4})-?([A-Za-z0-9]{4})$/.exec(text);
  if (short) return { u: HOME_SERVER.u, p: HOME_SERVER.p, a: HOME_SERVER.a, c: (short[1] + "-" + short[2]).toUpperCase() };
  if (!text.startsWith("c2ly1.")) return null;
  try {
    const b = text.slice(6).replace(/-/g, "+").replace(/_/g, "/");
    const bin = atob(b + "=".repeat((4 - (b.length % 4)) % 4));
    const v = JSON.parse(new TextDecoder().decode(Uint8Array.from(bin, (ch) => ch.charCodeAt(0))));
    return v && typeof v.u === "string" && typeof v.c === "string" && /^wss?:\/\//.test(v.u) ? v : false;
  } catch { return false; }
}
// The connection in use, as it was started: the settings may say another by now. And the one a
// terminal's pairing code was asked for on.
let lineAt = null, pairAt = null;
async function connect() {
  const c = activeConn();
  // Nobody has signed in here yet: what is in the box is written by the one who is about to.
  if (shownWho !== whoNow() && !joined(c) && shownWho.startsWith(c.id + "\n") && connKey().startsWith("?")) { ownerIs(connKey(), ownerOf(c)); shownWho = whoNow(); }
  // The screen stays only while it is surely the same employee's. A new invite, another key or
  // another server may bring someone else, who must not see what the former one had open.
  if (typeof useAccount === "function" && (shownWho !== whoNow() || (c.invite && joined(c)))) {
    const tab = settingsOpen ? currentTab : null;
    if (c.invite && c.me) delete c.me[idKey(c)];
    if (c.invite && c.no) delete c.no[idKey(c)];
    useAccount(prefs.active);
    if (tab) openSettings(tab);
  }
  lastUsage = null; drawQuota(); // the figures come again for this connection's account
  if (!c.url || c.url === "wss://") { line(t("conn.needInvite")); if (settingsOpen) renderSettings(); return; }
  const lineWas = prefs.lineOf;
  try {
    // Joining with a seat card: the name the new employee goes by goes with it.
    if (c.invite && typeof isCardKey === "function" && isCardKey(c.invite)) await invoke("set_member_name", { name: c.joinName || "" }).catch(() => {});
    const at = { url: c.url.trim(), pin: (c.pin || "").trim(), alt: c.alt || (c.url === HOME_SERVER.u ? HOME_SERVER.a : "") };
    proxyGiven = (prefs.proxy || "").trim(); proxyVia = "";
    prefs.lineOf = { id: c.id, key: idKey(c) };
    const startedAt = await invoke("start", { url: at.url, invite: c.invite || "", root: (c.root || "").trim(), pin: at.pin, wait: Number(prefs.wait) || 15, profile: c.profile || "", alt: at.alt, proxy: proxyGiven });
    lineAt = { ...at, now: at.url }; running = true; paused = false; prefs.connected = true;
    if (startedAt) c.startedAt = startedAt;
    syncFolders(); // its own folder is there from the first start on
    if (typeof panelSync === "function") panelSync(); // works in another folder: at once, before any list has come
    if (c.invite) c.pending = c.invite;
    delete c.invite; delete c.inviteText; savePrefs();
  } catch (err) {
    line("start: " + err);
    if (/already running/.test(String(err))) { running = true; prefs.lineOf = lineWas || prefs.lineOf; } // so Disconnect is offered
  }
  if (settingsOpen) renderSettingsSoft();
}
// Why the link is down, in the owner's words (shown beside the state).
let connWhy = "", justJoined = false;
const joined = (c) => !!(c && (c.joined || (c.invites || []).length || (prefs.connected && !c.invite && !c.pending && !c.needInvite)));
function whyText(detail) {
  const d = String(detail || "").replace(/^server rejected the device: /, "").replace(/^server refused login: /, "");
  if (/could not be reached|reach the server|timed out|refused|reset|dns|resolve|connection/i.test(d) && !/device|account|invite|card/.test(d)) return t("conn.whyNet");
  return serverText(d);
}
async function disconnect() {
  prefs.connected = false; savePrefs();
  try { await invoke("stop"); } catch {}
  lineAt = null; running = false; setStatus("stopped");
}
listen("c2ly-log", (e) => line(String(e.payload)));
// Why the server refused an invite, in the owner's words (the server says which).
function inviteWhy(detail) {
  let m;
  if ((m = /already used on (\S+), by employee (.+)$/.exec(detail || ""))) return t("inv.usedBy", { d: m[1], n: m[2] });
  if (/replaced by a newer one/.test(detail || "")) return t("inv.replaced");
  if ((m = /already used on (\S+)/.exec(detail || ""))) return t("inv.used", { d: m[1] });
  if (/no such invite/.test(detail || "")) return t("inv.unknown");
  if (/invite expired on/.test(detail || "")) return serverText(detail.replace(/^.*?(this invite expired)/, "$1"));
  // An activation key's refusal says which (not valid, used, revoked, out of date, no seat).
  const rest = (detail || "").replace(/^.*?unknown device — /, "");
  if (/card key|no free seat|renews an existing account|too many codes/.test(rest)) return serverText(rest);
  return t("inv.refused");
}

// The main server's answer to another server's short code carries that server's whole
// invite: switch this connection to it, keep the identity being registered, retry.
function movedTo(c, detail) {
  const m = /another server: (c2ly1\.[A-Za-z0-9_-]+)/.exec(detail || "");
  const v = m && parseInvite(m[1]);
  if (!v || v.u === c.url) return false;
  c.url = v.u; c.pin = v.p || ""; c.alt = v.a || ""; c.invite = v.c; delete c.pending; savePrefs();
  line(t("inv.moved"));
  disconnect().then(connect);
  return true;
}

listen("c2ly-status", (e) => {
  const [state, detail] = String(e.payload).split("|");
  if (detail) line(detail);
  if (state === "stopped") running = false;
  const c = activeConn();
  // A new address the server gave: kept once it has worked; after three failures to
  // reach it (not refusals of the login), the address that worked before comes back.
  if (state === "online" && c.prevUrl) { delete c.prevUrl; delete c.prevPin; delete c.newFails; savePrefs(); }
  if (state === "error" && c.prevUrl && /could not be reached|reach the server|timed out|refused|reset|dns|resolve/i.test(detail || "")) {
    c.newFails = (c.newFails || 0) + 1;
    if (c.newFails >= 3) {
      readdress(c, c.prevUrl, c.prevPin || c.pin); delete c.prevUrl; delete c.prevPin; delete c.newFails; savePrefs();
      disconnect().then(connect);
      return;
    }
    savePrefs();
  }
  if (typeof termLineGone === "function") termLineGone(); // attached again when it is known whose the line is
  if (state === "online") {
    lineKnown = false; if (typeof cardsNewLine === "function") cardsNewLine();
    connWhy = "";
    if (!c.joined) { c.joined = true; savePrefs(); justJoined = true; askedModelNames = false; } // (`setStatus` asks for the account)
  }
  if (state === "error") connWhy = whyText(detail);
  // A proxy that does not work (wrong address, port, account, or the proxy down): the
  // link retried through it forever. After three failures in a row, stop, say so and
  // open the connection settings, where the proxy is corrected or emptied. The very one a link
  // went through before (`proxyAt`: its host and port, nothing of who signs in to it) is only
  // down for now (a proxy program that starts later or starts again): the link goes on trying,
  // and that is said beside the state. Not when it refuses outright (an account, a rule), nor
  // when it is not known which proxy it was.
  proxyWait = proxyWait && (state === "error" || state === "connecting");
  if (state === "online") {
    proxyFails = 0;
    // (The settings may have been changed since this link was begun: they are not what worked.)
    if (proxyVia && proxyGiven === (prefs.proxy || "").trim() && prefs.proxyAt !== proxyVia) { prefs.proxyAt = proxyVia; savePrefs(); }
  }
  if (state === "error") proxyWait = false;
  if (state === "error" && /the proxy|proxy's port/.test(detail || "") && running) {
    const at = [...detail.matchAll(/the proxy (\S+) (?:could not be reached|closed the connection|refused the connection)/g)].map((m) => m[1]);
    const down = proxyWait = at.length > 0 && at.every((x) => x === prefs.proxyAt) && !/proxy's port|refused the connection:\s+\S+\s+4(?!08|29)\d\d/.test(detail);
    proxyFails = down ? 0 : proxyFails + 1;
    connWhy = t(down ? "conn.proxyDown" : "conn.proxyBad");
    if (proxyFails >= 3) {
      proxyFails = 0;
      disconnect();
      line(t("conn.proxyBad"));
      openSettings("connection");
      tell(t("conn.proxyBad"));
      return;
    }
  }
  // Refusals that retrying cannot help: stop, and say why with what to do.
  if (state === "error" && /signed in on another computer/.test(detail || "") && running) {
    // The account's other computer took its turn: this one stays signed in. It stops
    // here (no retry, which would take the turn back), connects again when the app
    // next opens, or at once from the button.
    invoke("stop").catch(() => {});
    running = false; setStatus("stopped");
    askConfirm(t("conn.otherPc"), t("conn.otherPcGo")).then((ok) => { if (ok && !running) connect(); });
  } else if (state === "error" && /device is disabled|has been blocked|moved to another computer|signed out/.test(detail || "") && running) {
    disconnect();
    tell(connWhy || serverText(detail));
  }
  if (state === "online" && c.needInvite) { delete c.needInvite; savePrefs(); }
  if (state === "online" && (c.pending || c.prevProfile !== undefined || c.from !== undefined)) {
    // The identity is registered: remember its invite, forget the one before.
    if (c.pending) c.invites = [...(c.invites || []), c.pending].slice(-10);
    delete c.pending; delete c.prevProfile; delete c.from; savePrefs();
  } else if (state === "error" && /unknown device — this invite is for another server/.test(detail || "") && movedTo(c, detail)) {
    // The short code is another company server's: the main server named it; go there.
    return;
  } else if (state === "error" && /unknown device/.test(detail || "") && !joined(c) && c.from === undefined && typeof firstKey === "function") {
    // Never joined: the key is asked again, with why it was not taken.
    disconnect();
    firstKey(/invite is required/.test(detail || "") ? "" : inviteWhy(detail));
    return;
  } else if (state === "error" && /invite is required to register/.test(detail || "") && c.from === undefined) {
    // The server no longer knows this computer (its registration was removed or lost):
    // retrying cannot help. Stop, and ask for a new invite right where it is pasted.
    const first = !c.needInvite;
    c.needInvite = true; savePrefs();
    disconnect();
    if (first) {
      line(t("conn.lost"));
      openSettings("connection");
      tell(t("conn.lost"));
    } else if (settingsOpen) renderSettings();
    return;
  } else if (state === "error" && /unknown device/.test(detail || "") && c.from !== undefined) {
    // A just-added account the server would not register: drop it, go back.
    const from = c.from;
    prefs.connections = prefs.connections.filter((x) => x !== c);
    savePrefs();
    const why = inviteWhy(detail) + " " + t("sw.backTo");
    line(why);
    tell(why);
    switchAccount(prefs.connections.some((x) => x.id === from) ? from : prefs.connections[0].id);
  } else if (state === "error" && /unknown device/.test(detail || "") && c.profile) {
    // A fresh identity the server would not register (the invite was used or is
    // wrong): go back to the identity this connection had, and say why.
    c.profile = c.prevProfile ?? "";
    delete c.prevProfile; delete c.pending; savePrefs(); drawAccount();
    const why = inviteWhy(detail) + " " + t("conn.backTo");
    line(why);
    if (settingsOpen) { settingsError = why; }
    disconnect().then(connect);
  }
  setStatus(state);
});

// The employee this connection signs in as, by the name the console gave them: that is
// the account's name in the switcher, not whatever was typed when it was added.
listen("c2ly-member", (e) => {
  if (!running) return; // (of a link that is over: maybe another account's)
  let v; try { v = JSON.parse(String(e.payload)); } catch { return; }
  const c = activeConn();
  if (!v.name || c.name === v.name) return;
  c.name = v.name; savePrefs();
  const hello = msgs.querySelector(".empty h2");
  if (hello) hello.textContent = greeting();
  if (typeof drawAccount === "function") drawAccount();
  if (settingsOpen) renderSettings();
});

// The server's public address: an app that reached it some other way (an old address
// that forwards here) moves to it from the next connection.
/** Another address typed in: the second way in was the former server's (kept, should that be
 *  typed again), and so was the address to go back to. */
function addressTyped(c, url) {
  const old = (c.url || "").trim(), was = c.altWas;
  if (url === old) return;
  if (c.alt) c.altWas = { url: old, alt: c.alt };
  c.alt = was?.url === url ? was.alt : "";
  c.url = url; delete c.prevUrl; delete c.prevPin; delete c.newFails;
}
/** One line of the connection's settings. */
function connField(c, box, label, ph, prop) {
  const l = el("label"); l.textContent = t(label);
  const i = el("input"); i.type = "text"; i.value = c[prop] || ""; if (ph) i.placeholder = t(ph); i.spellcheck = false;
  i.addEventListener("change", () => { const v = i.value.trim(); if (prop === "url") addressTyped(c, v); c[prop] = v; savePrefs(); syncFolders(); drawFolder(); });
  box.append(l, i);
}
listen("c2ly-endpoint", (e) => {
  if (!running) return;
  let v; try { v = JSON.parse(String(e.payload)); } catch { return; }
  const c = activeConn();
  if (!v.url || !/^wss?:\/\//.test(v.url)) return;
  const alt = typeof v.alt === "string" && /^wss:\/\//.test(v.alt);
  if (lineAt) {
    if (alt) lineAt.alt = v.alt;
    // Another address was typed in meanwhile: what this server says of itself is not that one's.
    if (c.url.trim() !== lineAt.now) return;
    lineAt.now = v.url;
  }
  // The second way in (443) the server says it has: kept for the next connection.
  if (alt && c.alt !== v.alt) { c.alt = v.alt; savePrefs(); }
  if (c.url === v.url) return;
  line(t("conn.moved"));
  // The old address is kept until the new one has worked once (see c2ly-status): a
  // wrong one would otherwise leave the app unable to come back.
  if (!c.prevUrl) { c.prevUrl = c.url; c.prevPin = c.pin; c.newFails = 0; }
  readdress(c, v.url, v.pin || undefined);
  savePrefs();
});

// The network came back, or the computer woke (a 10 s timer that fired much later):
// the tunnel checks its link at once instead of noticing a dead one up to 45 s later,
// and a reconnect goes now instead of after its backoff.
{
  const back = () => invoke("network_back").catch(() => {});
  addEventListener("online", back);
  let tickAt = Date.now();
  setInterval(() => { const now = Date.now(); if (now - tickAt > 30000) back(); tickAt = now; }, 10000);
}

// ---- permissions -----------------------------------------------------------------
let adminNet = true;
invoke("set_consent", { mode: prefs.consent }).catch((err) => line("permissions: " + err));
invoke("set_hooks", { on: !!prefs.hooks }).catch(() => {});
invoke("set_network", { allowed: prefs.net }).catch((err) => line("network: " + err));
invoke("set_consent_deny", { on: !!prefs.denyAsk }).catch(() => {});
invoke("set_writes_in_folder", { on: !!prefs.writesInFolder }).catch(() => {});
invoke("set_desktop", { on: hasDesktop && prefs.desktop !== false }).catch(() => {});
invoke("set_keep_running", { on: prefs.keepRunning }).catch(() => {});
invoke("set_mcp", { servers: mcpOn() }).catch((err) => line("mcp: " + err));
listen("c2ly-policy", (e) => { adminNet = JSON.parse(String(e.payload)).network; if (settingsOpen && currentTab === "permissions") renderSettings(); });

// ---- notifications -----------------------------------------------------------------
function notify(kind, body) {
  const n = prefs.notify;
  if (!n.enabled || !n[kind] || document.hasFocus()) return;
  // A finished or failed task already rang its own chime.
  const rang = n.chime && (kind === "done" || kind === "failed");
  invoke("notify", { title: "C2 Cloud", body, sound: !!n.sound && !rang }).catch(() => {});
}
// A short chime when a conversation ends, window in front or not: rising for done,
// falling for failed. Made here, so no sound file ships and the system's volume applies.
let audio = null, chimedAt = 0;
function chime(failed) {
  // A failure is followed by the conversation going idle: one sound, not two.
  if (!prefs.notify.chime || Date.now() - chimedAt < 3000) return;
  chimedAt = Date.now();
  try {
    audio = audio || new (window.AudioContext || window.webkitAudioContext)();
    if (audio.state === "suspended") audio.resume();
    const at = audio.currentTime + 0.02;
    (failed ? [659.25, 440] : [659.25, 987.77]).forEach((f, i) => {
      const o = audio.createOscillator(), g = audio.createGain(), s = at + i * 0.14;
      o.type = "sine"; o.frequency.value = f;
      g.gain.setValueAtTime(0, s);
      g.gain.linearRampToValueAtTime(0.18, s + 0.015);
      g.gain.exponentialRampToValueAtTime(0.001, s + 0.45);
      o.connect(g).connect(audio.destination);
      o.start(s); o.stop(s + 0.5);
    });
  } catch {}
}

// ---- consent questions ----------------------------------------------------------------
// The cards on show by question, so one whose call is over can be taken away.
const askCards = new Map();
function askGone(e) {
  const off = askCards.get(e.payload.id);
  if (off) off();
}
function askCard(e) {
  const q = e.payload;
  const desk = String(q.tool || "").startsWith("desktop_");
  const what = t(q.tool === "exec" ? "ask.exec" : desk ? "ask.desktop" : "ask.write");
  const card = el("div", "ask", "<b></b><code></code><div class='row'><button type='button'></button><button type='button' class='danger'></button><span class='left'></span></div>");
  card.querySelector("b").textContent = t("ask.title", { what });
  card.querySelector("code").textContent = q.summary;
  const [yes, no] = card.querySelectorAll("button");
  yes.textContent = t("ask.allow"); no.textContent = t("ask.deny");
  // The mouse and keyboard ask at every step: one yes may cover the next ten minutes.
  let lasting = null;
  if (desk && !window.__C2_REMOTE) {
    lasting = el("button", "", "");
    lasting.type = "button"; lasting.textContent = t("ask.desktop10");
    yes.after(lasting);
  }
  if (window.__C2_REMOTE) {
    // Over the bridge (VS Code): only the C2 Cloud window may allow an action on this computer.
    yes.remove(); no.remove();
    card.querySelector(".left").textContent = t("ask.inWindow");
    E("asks").appendChild(card);
    askCards.set(q.id, () => { askCards.delete(q.id); card.remove(); });
    setTimeout(() => askGone(e), 120000);
    return;
  }
  let left = 120;
  const tick = setInterval(() => { left -= 1; card.querySelector(".left").textContent = t("ask.left", { s: left }); if (left <= 0) done(false); }, 1000);
  const off = () => { askCards.delete(q.id); clearInterval(tick); card.remove(); };
  askCards.set(q.id, off);
  const done = (allow, minutes) => {
    off();
    invoke("consent_reply", { id: q.id, allow, minutes: minutes || null }).catch(() => {});
    line(t(allow ? "ask.allowed" : "ask.denied", { tool: q.tool, s: q.summary }));
  };
  yes.addEventListener("click", () => done(true));
  if (lasting) lasting.addEventListener("click", () => done(true, 10));
  no.addEventListener("click", () => done(false));
  E("asks").appendChild(card);
  notify("approval", t("ntf.approvalBody", { what }));
}
listen("c2ly-consent", askCard);
listen("c2ly-consent-gone", askGone);

// ---- Claude at the controls ------------------------------------------------------------
// While Claude uses the mouse and keyboard, a bar says so with a button that takes them
// back at once (the switch in Settings → Permissions goes off).
let deskBar = null, deskTimer = null;
listen("c2ly-desktop", (e) => {
  const p = e.payload || {};
  if (!deskBar) {
    deskBar = el("div", "ask deskbar", "<b></b> <span></span><div class='row'><button type='button' class='danger'></button></div>");
    deskBar.querySelector("b").textContent = t("desk.bar");
    const stop = deskBar.querySelector("button");
    stop.textContent = t("desk.stop");
    stop.addEventListener("click", async () => {
      prefs.desktop = false; savePrefs();
      await invoke("set_desktop", { on: false }).catch(() => {});
      clearTimeout(deskTimer); deskBar.remove(); deskBar = null;
      line(t("desk.stopped"));
      if (settingsOpen && currentTab === "permissions") renderSettings();
    });
    E("asks").prepend(deskBar);
  }
  deskBar.querySelector("span").textContent = p.what || "";
  clearTimeout(deskTimer);
  deskTimer = setTimeout(() => { if (deskBar) { deskBar.remove(); deskBar = null; } }, 20000);
});

// ---- update notice ----------------------------------------------------------------
// A verified, newer release: "update and restart", or by itself when the app is not in
// use (no conversation working, nothing typed) after a short countdown that can be
// cancelled. The app downloads it, checks it against the signed manifest, swaps itself
// and starts again.
let updTimer = null, updOf = "";
async function applyUpdate() {
  clearInterval(updTimer); updTimer = null; E("updlater").hidden = true;
  E("updnow").disabled = true; E("updres").className = "hint"; E("updres").textContent = t("upd.working");
  try { await invoke("apply_update"); }
  catch (err) { E("updnow").disabled = false; E("updres").className = "hint status-err"; E("updres").textContent = t("upd.failed", { err: String(err) }); }
}
listen("c2ly-update", (e) => {
  const u = JSON.parse(String(e.payload));
  E("updtitle").textContent = t("upd.ready", { v: u.version, cur: u.current });
  E("updnotes").textContent = u.notes || "";
  E("update").classList.add("show");
  // (Said again as a release is completed: there may be one for this computer only later, or none any more.)
  E("updnow").hidden = !u.artifact;
  if (!u.artifact) {
    clearInterval(updTimer); updTimer = null; E("updlater").hidden = true;
    E("updres").textContent = t("upd.none", { p: u.platform }); return;
  }
  // (Another version than the one counted down to: its notice is read first too.)
  const of = u.version + " " + JSON.stringify(u.artifact);
  if (updTimer && of !== updOf) { clearInterval(updTimer); updTimer = null; E("updlater").hidden = true; }
  updOf = of;
  if (!updTimer && !E("updnow").disabled) E("updres").textContent = "";
  const busy = appBusy();
  if (prefs.autoUpdate && !busy && !updTimer) {
    let left = 30;
    E("updlater").hidden = false;
    E("updres").textContent = t("upd.auto", { s: left });
    updTimer = setInterval(() => {
      left -= 1;
      if (appBusy()) { clearInterval(updTimer); updTimer = null; E("updlater").hidden = true; E("updres").textContent = ""; return; }
      if (left <= 0) applyUpdate(); else E("updres").textContent = t("upd.auto", { s: left });
    }, 1000);
  }
});
E("updnow").addEventListener("click", applyUpdate);
E("updlater").addEventListener("click", () => { clearInterval(updTimer); updTimer = null; E("updlater").hidden = true; E("updres").textContent = t("upd.cancelled"); });

// ---- usage and quota ----------------------------------------------------------------
let lastUsage = null;
const tk = (n) => n >= 1e6 ? (n / 1e6).toFixed(2) + "M" : n >= 1e3 ? (n / 1e3).toFixed(1) + "k" : String(n || 0);
const usd = (c) => "$" + ((c || 0) < 1 ? (c || 0).toFixed(4) : c.toFixed(2));
const secs = (ms) => ms >= 60000 ? Math.floor(ms / 60000) + "m" + Math.round((ms % 60000) / 1000) + "s" : (ms / 1000).toFixed(1) + "s";
// Another length than Claude's two, such as 30 days: in days or hours where it is whole ones.
const qspan = (n) => { const m = +(/^window_(\d+)m$/.exec(n) || [])[1]; return m ? t(m % 1440 ? m % 60 ? "quota.minutes" : "quota.hours" : m === 1440 ? "quota.day" : "quota.days", { n: m % 1440 ? m % 60 ? m : m / 60 : m / 1440 }) : null; };
const qshort = (n) => n === "five_hour" ? t("quota.short5") : n === "seven_day" ? t("quota.shortWeek") : qspan(n);
const qname = (n) => qspan(n) ? qspan(n) : n === "five_hour" ? t("quota.five") : n === "seven_day" ? t("quota.week")
  : n === "seven_day_overage_included" ? t("quota.fable")
  : n === "seven_day_oauth_apps" ? null : t("quota.weekModel", { m: n.replace(/^seven_day_/, "") });
// The account's number and until when this account is valid, above the quota:
// a warning in its last three days.
function expiryLine(u) {
  const no = u && u.label ? `<div class='hint'>${escHtml(t("account.no", { n: u.label }))}</div>` : "";
  return no + validityLine(u);
}
// Something is under way that a restart for an update would cut.
function appBusy() {
  return sessions.some((c) => c.running) || !!E("input").value.trim() || !E("termview").hidden
    || [uploads, ...[...besides.values()].map((x) => x.ups)].some((l) => l.some(stillGoing)) || ex.busy || im.busy || lb.busy || lb.restoring
    || (typeof tkDraft === "object" && !!(tkDraft.subject || tkDraft.text)) || unacked.size > 0;
}
function validityLine(u) {
  const e = u && u.expires_at;
  // No end yet but points to spend: say so, and offer the first month.
  if (!e && u && u.points > 0) return `<div class='hint'>${escHtml(t("points.left", { n: u.points }))} <a href='#' class='pointslink'>${escHtml(t("points.redeem"))}</a></div>`;
  if (!e) return "";
  const now = Date.now() / 1000;
  const when = new Date(e * 1000).toLocaleString(locale(), { month: "2-digit", day: "2-digit", hour: "2-digit", minute: "2-digit" });
  const cls = e <= now ? "status-err" : e - now < 7 * 86400 ? "status-warn" : "";
  const key = e <= now ? "card.expired" : e - now < 7 * 86400 ? "card.soon" : "card.until";
  // What is left: days, then (under two days) hours and minutes.
  const s = e - now;
  const left = s <= 0 ? "" : " · " + (s >= 2 * 86400 ? t("card.leftd", { n: Math.round(s / 86400) }) : t("card.lefthm", { h: Math.floor(s / 3600), m: Math.floor((s % 3600) / 60) }));
  // Renewing (Settings → Subscription), near and after the end; the shop link as before.
  const renew = (cloudOn() && e - now < 7 * 86400) ? ` <a href='#' class='sublink'>${escHtml(t("sub.renew"))}</a>` : (shop && shop.plans.length ? ` <a href='#' class='shoplink'>${escHtml(t("shop.renew"))}</a>` : "");
  // Points: one becomes the next month, only once this one has ended.
  if (u.points != null) {
    const pts = `<div class='hint'>${escHtml(t(u.points > 0 ? "points.left" : "points.none", { n: u.points }))}${u.auto_renew ? " · " + escHtml(t("points.auto")) : ""}</div>`;
    const go = e <= now && u.points > 0 ? ` <a href='#' class='pointslink'>${escHtml(t("points.redeem"))}</a>` : "";
    return `<div class='hint expiry ${cls}'>${escHtml(t(key, { t: when }) + left)}${go}${renew}</div>${pts}`;
  }
  return `<div class='hint expiry ${cls}'>${escHtml(t(key, { t: when }) + left)}${e - now < 7 * 86400 ? ` <a href='#' class='cardlink'>${escHtml(t("card.enter"))}</a>` : ""}${renew}</div>`;
}
// ---- limit resets: the free resets Anthropic grants a subscription ("Limit resets" in
// Claude's own app), shown under the quota with a button to use one --------------------
let resets = null, resetBusy = false;
setInterval(() => { if (online) invoke("control", { msg: { t: "limit_resets" } }).catch(() => {}); }, 15 * 60 * 1000);
function drawResets() {
  const box = E("resets");
  const g = (resets && resets.grants) || [];
  box.hidden = !g.length;
  if (!g.length) return;
  const day = (s) => { const d = new Date(s); return isNaN(d) ? "" : d.toLocaleDateString(locale(), { month: "long", day: "numeric" }); };
  box.innerHTML = `<div class='hint'><b>${escHtml(t("resets.title"))}</b></div>` + g.map((r, i) => {
    const until = r.ends_at ? t("resets.until", { d: day(r.ends_at) }) : "";
    const left = r.total > 1 ? t("resets.left", { n: r.left, total: r.total }) : "";
    const can = r.left > 0 && !r.paused && (r.usable_now || !r.needs_limit);
    return `<div class='rrow'><div class='grow'><div>${escHtml(r.label || t("resets.one"))}</div><div class='hint'>${escHtml([until, left].filter(Boolean).join(" · "))}</div></div>` +
      `<button type='button' data-i='${i}' ${can && !resetBusy ? "" : "disabled"} title='${escHtml(can ? "" : t("resets.notNow"))}'>${escHtml(t("resets.use"))}</button></div>`;
  }).join("");
  box.querySelectorAll("button[data-i]").forEach((b) => b.addEventListener("click", async () => {
    const r = g[+b.dataset.i];
    if (!r || await dialog(t("resets.askTitle"), el("div", "", escHtml(t("resets.askBody", { n: r.label || t("resets.one") }))), [[t("sw.cancel"), "", false], [t("resets.use"), "primary", true]]) !== true) return;
    resetBusy = true; drawResets();
    invoke("control", { msg: { t: "limit_reset_use", grant_id: r.id } }).catch(() => { resetBusy = false; drawResets(); });
  }));
}
function onResets(text, failed) {
  resetBusy = false;
  if (failed) { if (resets) drawResets(); return; }
  try { resets = JSON.parse(text); } catch { return; }
  const used = resets.used && resets.used.result;
  if (used) {
    add(el("div", used === "reset" ? "note" : "note err", escHtml(t(used === "reset" ? "resets.done" : "resets.no." + (["already_used", "not_limited", "cooldown", "ineligible"].includes(used) ? used : "other")))));
  }
  drawResets();
}
// ---- this computer's backups of the employee's conversations ----------------------------
// Always on: once a day (and on demand) the
// server sends a copy of their conversations in parts, written there; the newest
// `backupKeep` copies stay. A copy can be sent back to bring lost conversations back.
// `run` counts the copies asked for; `id` is the name the one under way was asked for by, `dir`
// the folder it goes to; `got` is what has arrived of it, until all its parts are here.
const lb = { busy: false, restoring: false, asked: null, said: null, error: "", chain: Promise.resolve(), run: 0, id: "", dir: "", got: null, list: [] };
/** What the server answers names what was asked for (an older one does not: then it is taken for
 * the one under way). Of another one, given up by now or asked for elsewhere, nothing counts. */
const ofAnother = (id, mine) => id != null && id !== mine;
/** An error that says whose it is ({id, error}), or its words alone. */
function namedError(text) {
  try { const v = JSON.parse(text); if (v && typeof v === "object" && "error" in v) return v; } catch {}
  return { error: text };
}
const b64size = (s) => Math.floor(s.replace(/=+$/, "").length * 3 / 4);
/** Now, as this computer's own clock and calendar have it: {day: "2026-12-29", time: "11:55"}. */
function clockHere(d = new Date()) {
  const p = (n) => String(n).padStart(2, "0");
  return { day: `${d.getFullYear()}-${p(d.getMonth() + 1)}-${p(d.getDate())}`, time: `${p(d.getHours())}:${p(d.getMinutes())}` };
}
const today = () => clockHere().day.replace(/-/g, "");
/** When a copy was made, by its name (c2-backup-YYYYMMDD-HHMMSS.tgz): the server names it in UTC. */
function copyTime(name) {
  const m = name.match(/(\d{4})(\d{2})(\d{2})-(\d{2})(\d{2})(\d{2})/);
  if (!m) return name;
  const at = clockHere(new Date(Date.UTC(+m[1], m[2] - 1, +m[3], +m[4], +m[5], +m[6])));
  return at.day + " " + at.time;
}
/** The day of an account's last copy here: another account on this computer has its own. */
const backupDay = (acct) => (prefs.backupDays || {})[acct] || "";
/** Where an account's copies go: the folder the customer chose while it can be reached, else the
 * app's own, made when it is not there. Nobody has to choose one for copies to be made.
 * {dir, own: the app's own, away: one was chosen that cannot be reached now}. */
const backupFolder = (acct) => invoke("backup_folder", { account: acct, chosen: prefs.backupDir || null });
function maybeBackup(force) {
  // (Only once it is known whose line it is: asked for before, it would wait, and a line that broke
  // meanwhile would have it asked for twice.)
  const acct = localAccount();
  // (Files encrypted with the customer's own key: the server gives no plain copy of them.)
  if (!force && typeof vaultOn === "function" && vaultOn()) return;
  // (Today's went to the app's own folder for want of the chosen one: made again there once that is back.)
  const done = !force && backupDay(acct) === today();
  if (!lineUp() || !acct || lb.busy || done && !(prefs.backupAway || []).includes(acct)) return;
  const run = ++lb.run;
  Object.assign(lb, { busy: true, error: "", got: null, id: newId("b"), dir: "", chosen: prefs.backupDir, acct, away: false, auto: !force });
  backupFolder(acct).then(({ dir, away }) => {
    if (run !== lb.run) return; // (given up meanwhile: the line broke, or another account)
    if (done && away) return backupOver("");
    Object.assign(lb, { dir, away });
    return invoke("control", { msg: { t: "local_backup", id: lb.id } });
  }).catch((e) => { if (run === lb.run) backupOver(serverText(String(e))); });
  if (settingsOpen && currentTab === "backup") renderSettingsSoft();
}
/** The copy under way comes to nothing: the next may be made, and what was written of it goes.
 * `quiet`: the open settings are left as they are (the account is being left, half put away yet). */
function backupOver(why, quiet) {
  const got = lb.got, was = lb.busy;
  lb.run++; lb.busy = false; lb.got = null; lb.error = why;
  // After the writes already asked for: the next copy may have the same name.
  if (got && !got.whole) { got.over = true; lb.chain = lb.chain.then(() => invoke("backup_remove", { dir: got.dir, name: got.name, part: true })).catch(() => {}); }
  if (!quiet && (why || was) && settingsOpen && currentTab === "backup") renderSettingsSoft(); // (the button says it is under way)
}
/** The line it was coming over is gone, and the rest with it (all here already: only the disk is waited for). */
function backupCut() { if (lb.busy && !(lb.got && lb.got.whole)) backupOver(t("lb.cut")); }
function lineCut() { backupCut(); restoreCut(); exportCut(); waitsOver(t("set.cut")); }
setInterval(() => maybeBackup(false), 30 * 60 * 1000);
function onBackupChunk(text) {
  let c; try { c = JSON.parse(text); } catch { return; }
  // Of one that was given up; or one that does not say whose it is, as very old servers do: it may
  // be the former account's, and would be written among this one's copies.
  if (!lb.busy || c.id !== lb.id) return;
  if (c.seq === 0 && !lb.got) lb.got = { dir: lb.dir, name: c.name, next: 0, bytes: 0, whole: false, over: false };
  const got = lb.got, turn = acctTurn;
  if (!got || got.name !== c.name || got.next !== c.seq) {
    backupOver(t("lb.gap")); // (it would wait for ever for the part that is missing)
    return;
  }
  got.next++; got.bytes += b64size(c.data);
  if (c.last && c.size != null && c.size !== got.bytes) { backupOver(t("lb.gap")); return; }
  got.whole = !!c.last;
  const { dir, name } = got;
  lb.chain = lb.chain.then(async () => {
    if (got.over) return;
    await invoke("backup_append", { dir, name, data: c.data, first: c.seq === 0 });
    if (c.last) await backupDone(name, await invoke("backup_finish", { dir, name }), turn, got);
  }).catch((e) => {
    got.over = true; got.whole = false;
    if (got === lb.got) backupOver(String(e)); else return invoke("backup_remove", { dir, name, part: true }).catch(() => {});
  });
}
/** Today's is made: of the account it was asked for (it may have a new number since), and in which
 * folder; not when another folder was chosen meanwhile. */
function backupNoted() {
  if (lb.chosen !== prefs.backupDir) return;
  prefs.backupDays = { ...prefs.backupDays, [lb.acct]: today() };
  prefs.backupAway = [...(prefs.backupAway || []).filter((a) => a !== lb.acct), ...(lb.away ? [lb.acct] : [])];
  savePrefs();
}
/** `turn`: the account it is of (another may be in use by the time it is written). `got`: that
 * copy; it is tidied where it was written, and says nothing of a folder chosen since. */
async function backupDone(name, size, turn = acctTurn, got = null) {
  const dir = got ? got.dir : lb.dir;
  if (turn === acctTurn && got === lb.got) { lb.busy = false; backupNoted(); }
  if (name) {
    // Only the newest ones stay, as many as the owner chose (at least one).
    const keep = Math.max(1, Math.min(30, +prefs.backupKeep || 7));
    const all = await invoke("backup_list", { dir }).catch(() => []);
    for (const b of all.slice(keep)) await invoke("backup_remove", { dir, name: b.name, part: false }).catch(() => {});
    if (turn === acctTurn) invoke("control", { msg: { t: "local_backup_done", name, size } }).catch(() => {});
  }
  if (settingsOpen && currentTab === "backup") renderSettingsSoft();
}
/** The server has nothing to back up yet. */
function backupEmpty(text) {
  let v = {}; try { v = JSON.parse(text); } catch {}
  if (lb.busy && !lb.got && v.id === lb.id) backupDone(null, 0);
}
function backupError(text) {
  const v = namedError(text);
  // (Asked for by itself before it was known that the files are encrypted: nothing the customer did.)
  const why = lb.auto && /encrypted with your own key/.test(String(v.error)) ? "" : serverText(v.error);
  if (lb.busy && !ofAnother(v.id, lb.id)) backupOver(why); // (at worst made again in half an hour)
}
async function restoreBackup(name, dir = prefs.backupDir) { // (all of it from the folder it was shown in)
  const turn = acctTurn, left = () => turn !== acctTurn; // into the account it was asked for in
  if (await dialog(t("lb.restoreTitle"), el("div", "", escHtml(t("lb.restoreBody"))), [[t("sw.cancel"), "", false], [t("lb.restore"), "primary", true]]) !== true) return;
  if (left()) return;
  if (!lineUp()) { restoreOver(t("cc.offline")); return; }
  const asked = lb.asked = { id: newId("r"), whole: false }, over = () => lb.asked !== asked;
  lb.restoring = true; lb.said = null; renderSettings();
  try {
    let offset = 0, seq = 0;
    for (;;) {
      const [data, last] = await invoke("backup_read", { dir, name, offset, len: 512 * 1024 });
      if (over()) return;
      asked.whole = last;
      await invoke("control", { msg: { t: "local_restore_chunk", id: asked.id, seq, data, last, named: true } });
      if (last) break;
      offset += 512 * 1024; seq++;
    }
  } catch (e) { if (!over()) restoreOver(serverText(String(e))); }
}
/** No restore is under way any more, and why. `asked`: kept when its result is still to be learnt. */
function restoreOver(why, err = true, asked = null) {
  lb.restoring = false; lb.asked = asked; lb.said = { why, err };
  if (settingsOpen && currentTab === "backup") renderSettings();
}
/** The line is gone. With all of the copy sent, the server may well finish without it: asked on the next one. */
function restoreCut() { if (lb.restoring) { if (lb.asked.whole) restoreOver(t("lb.rwait"), true, lb.asked); else restoreOver(t("lb.rcut")); } }
function askRestore() { if (online && lb.asked && !lb.restoring) invoke("control", { msg: { t: "local_restore_state", id: lb.asked.id } }).catch(() => {}); }
function onRestoreState(text) {
  let v; try { v = JSON.parse(text); } catch { return; }
  if (!lb.asked || lb.restoring || v.id !== lb.asked.id) return;
  if (v.running) { clearTimeout(lb.again); lb.again = setTimeout(askRestore, 3000); return; }
  if (v.done) onRestoreDone(JSON.stringify(v.done)); else restoreOver(v.error ? serverText(v.error) : t("lb.rlost"));
}
function onRestoreDone(text) {
  let r = {}; try { r = JSON.parse(text); } catch {}
  // (One that was given up here may still have been done there: its conversations are looked for.)
  if (!lb.asked || ofAnother(r.id, lb.asked.id)) { invoke("control", { msg: { t: "chat_list" } }).catch(() => {}); return; }
  const said = t("lb.restored", { d: r.restored ?? 0, k: r.present ?? 0 });
  restoreOver(said, false); // (there too: the page of the conversation is read anew after a break)
  add(el("div", "note", escHtml(said)));
  invoke("control", { msg: { t: "chat_list" } }).catch(() => {});
}
/** The server refused a part of it, or could not put it back: that one, and no other. */
function onRestoreError(text) {
  const v = namedError(text);
  if (lb.asked && !ofAnother(v.id, lb.asked.id)) restoreOver(serverText(v.error));
}
// A sign-in waits and the person comes back from the browser having clicked "Copy code":
// the code is taken from the clipboard and sent, without pasting. Only a code-shaped
// clipboard is ever returned by the Rust side.
let codeTaken = "";
window.addEventListener("focus", async () => {
  if (!account || !account.login_url || acctBusy) return;
  const c = await invoke("clipboard_code").catch(() => null);
  if (!c || c === codeTaken) return;
  codeTaken = c; acctBusy = true; settingsError = ""; cloudCode = "";
  send({ t: "account_code", code: c });
  if (settingsOpen) renderSettings();
});
// An export file brought back by the customer (server: import_part), sent in parts.
const im = { busy: false, note: "" };
async function importMine() {
  if (im.busy) return;
  const turn = acctTurn, left = () => turn !== acctTurn; // into the account it was asked for in
  const paths = await invoke("pick_files").catch(() => []);
  const path = paths && paths[0];
  if (!path) return;
  const st = await invoke("file_stat", { path }).catch(() => null);
  if (!st || !/\.(tgz|gz)$/i.test(st.name)) { im.note = t("im.notExport"); renderSettings(); return; }
  if (await dialog(t("im.askTitle"), el("div", "", escHtml(t("im.askBody", { f: st.name }))), [[t("sw.cancel"), "", false], [t("im.go"), "primary", true]]) !== true) return;
  if (left()) return;
  Object.assign(im, { busy: true, note: t("im.sending", { p: 0 }) }); renderSettings();
  const id = "i" + Date.now().toString(36);
  const part = 512 * 1024;
  try {
    for (let offset = 0, seq = 0; ; offset += part, seq++) {
      const data = await invoke("file_read", { path, offset, len: part });
      if (left()) return;
      const last = offset + part >= st.size;
      await new Promise((resolve, reject) => {
        // An answer that does not come (the link dropped) ends the import, said; the
        // last part waits longer: the import itself runs before it is answered.
        const timer = setTimeout(() => reject(new Error(t("im.noAnswer"))), last ? 15 * 60 * 1000 : 60 * 1000);
        imWait = { id, seq, resolve: () => { clearTimeout(timer); resolve(); }, reject: (e) => { clearTimeout(timer); reject(e); } };
        invoke("control", { msg: { t: "import_chunk", id, seq, data, last } }).catch(imWait.reject);
      });
      if (last) break;
      im.note = t("im.sending", { p: Math.min(99, Math.round(100 * (offset + part) / st.size)) });
      if (settingsOpen && currentTab === "backup") renderSettings();
    }
  } catch (e) { if (left()) return; Object.assign(im, { busy: false, note: t("im.failed", { e: serverText(String(e && e.message || e)) }) }); }
  if (left()) return;
  imWait = null;
  if (settingsOpen && currentTab === "backup") renderSettings();
}
let imWait = null;
function onImportAnswer(kind, text) {
  let v; try { v = JSON.parse(text); } catch { return; }
  const w = imWait;
  if (kind === "import_part") { if (w && v.id === w.id && v.seq === w.seq) w.resolve(); return; }
  if (kind === "import_error") { if (w) w.reject(new Error(v.error || "")); else { Object.assign(im, { busy: false, note: t("im.failed", { e: serverText(v.error || "") }) }); } return; }
  if (kind === "import_done") {
    if (w) w.resolve();
    const kept = (v.kept || []).length ? " " + t("im.kept", { k: v.kept.join(", ") }) : "";
    const work = v.work && v.work.error ? " " + t("im.workFailed", { e: v.work.error }) : (v.work && v.work.bytes ? " " + t("im.work") : "");
    Object.assign(im, { busy: false, note: t("im.done", { r: v.restored || 0, p: v.present || 0, m: (v.account && v.account.memory) || 0 }) + kept + work });
    if (settingsOpen && currentTab === "backup") renderSettings();
    send({ t: "chat_list" });
  }
}
// The account's own export, received in parts.
// `old`: parts of one that was given up may still come on this line from a server that does not
// name them (`name` and `size` of the one that comes are all there is to tell them apart).
const ex = { old: false, name: "", size: 0, busy: false, error: "", path: "", id: "", next: 0, bytes: 0, whole: false, chain: Promise.resolve() };
function exportMine() {
  if (ex.busy) return;
  if (ex.old) { ex.error = t("ex.oldOnItsWay"); if (settingsOpen && currentTab === "backup") renderSettings(); return; }
  const id = newId("x");
  Object.assign(ex, { busy: true, error: "", path: "", id, next: 0, bytes: 0, whole: false, unnamed: false, chain: Promise.resolve() });
  invoke("control", { msg: { t: "export_mine", work: !!prefs.exportWork, id } }).catch((e) => { if (ex.id === id) mineExportFailed(e); });
  if (settingsOpen && currentTab === "backup") renderSettings();
}
function mineExportFailed(e) {
  if (!ex.busy) return;
  const id = ex.id;
  Object.assign(ex, { busy: false, error: serverText(String(e)), id: "", old: ex.unnamed && !ex.whole });
  ex.chain = ex.chain.then(() => invoke("download_end", { id, ok: false })).catch(() => {}); // (after a write still going)
  if (settingsOpen && currentTab === "backup") renderSettings();
}
/** The rest of it was to come over the line that is gone. */
function exportCut() { if (ex.busy && !ex.whole) mineExportFailed(t("ex.cut")); ex.old = false; }
function onExportError(text) {
  const v = namedError(text);
  if (v.id == null && !ex.busy) ex.old = false; // (the end of it)
  if (ex.busy && !ofAnother(v.id, ex.id)) mineExportFailed(v.error);
}
function onExportChunk(text) {
  let c; try { c = JSON.parse(text); } catch { return; }
  if (!ex.busy || ofAnother(c.id, ex.id)) { if (c.id == null) ex.old = !c.last; return; } // what still comes of one that was let go
  if (c.id == null && !ex.next && c.seq) return; // (of one from before the line broke)
  if (!c.seq) Object.assign(ex, { name: c.name, size: c.size });
  ex.unnamed = c.id == null;
  if (c.seq !== ex.next || c.name !== ex.name || c.size !== ex.size) { mineExportFailed(t("ex.gap")); return; }
  ex.whole = !!c.last; // (only of its own)
  ex.bytes += b64size(c.data);
  if (c.last && c.size != null && c.size !== ex.bytes) { mineExportFailed(t("ex.gap")); return; }
  const id = ex.id, mine = (f) => () => ex.id === id ? f() : null;
  ex.next++;
  ex.chain = ex.chain
    .then(mine(() => c.seq === 0 ? invoke("download_begin", { id, name: c.name }) : null))
    .then(mine(() => invoke("download_write", { id, data: c.data })))
    .then(mine(() => c.last ? invoke("download_end", { id, ok: true }).then((path) => {
      if (ex.id !== id) return; // (another account is in use now)
      Object.assign(ex, { busy: false, path, id: "" });
      if (settingsOpen && currentTab === "backup") renderSettings();
    }) : null))
    .catch((e) => { if (ex.id === id) mineExportFailed(e); });
}
function backupTab(p) {
  if (typeof localSection === "function") localSection(p);
  p.appendChild(heading("set.backup"));
  p.appendChild(el("div", "hint", escHtml(t("lb.hint"))));
  const pick = el("button", "", ""); pick.type = "button"; pick.textContent = t("lb.change");
  pick.addEventListener("click", async () => { const d = await invoke("pick_folder").catch(() => null); if (d) { if (d !== prefs.backupDir) delete prefs.backupDays; prefs.backupDir = d; savePrefs(); renderSettings(); maybeBackup(false); } });
  const acct = localAccount(), where = row(t("lb.folder"), "…", pick);
  p.appendChild(where);
  const keep = el("input"); keep.type = "number"; keep.min = 1; keep.max = 30; keep.value = prefs.backupKeep || 7; keep.style.width = "70px";
  keep.addEventListener("change", () => { prefs.backupKeep = Math.max(1, Math.min(30, Math.round(+keep.value || 7))); keep.value = prefs.backupKeep; savePrefs(); });
  p.appendChild(row(t("lb.keep"), t("lb.keepD"), keep));
  const now = el("button", "primary", ""); now.type = "button"; now.textContent = t(lb.busy ? "lb.working" : "lb.now"); now.disabled = lb.busy || !lineUp();
  now.addEventListener("click", () => maybeBackup(true));
  if (!online) p.appendChild(el("div", "note", escHtml(t("cc.offline"))));
  p.appendChild(row(t("lb.nowT"), backupDay(acct) ? t("lb.last", { d: backupDay(acct).replace(/(\d{4})(\d{2})(\d{2})/, "$1-$2-$3") }) : t("lb.never"), now));
  if (lb.error) p.appendChild(el("div", "note err", escHtml(lb.error)));
  if (lb.said) p.appendChild(el("div", "note" + (lb.said.err ? " err" : ""), escHtml(lb.said.why)));
  // All of the account's own data in one file (conversations, memory, instructions,
  // settings; never the Claude sign-in), saved in the Downloads folder.
  const exb = el("button", "", ""); exb.type = "button"; exb.textContent = t(ex.busy ? "ex.working" : "ex.go"); exb.disabled = ex.busy || !lineUp();
  exb.addEventListener("click", exportMine);
  p.appendChild(row(t("ex.title"), t("ex.hint"), exb));
  if (ex.error) p.appendChild(el("div", "note err", escHtml(ex.error)));
  if (ex.path) {
    const show = el("button", "", ""); show.type = "button"; show.textContent = t("ex.show");
    show.addEventListener("click", () => invoke("download_show", { path: ex.path }).catch(() => {}));
    p.appendChild(row(t("ex.saved"), ex.path, show));
  }
  // The work folder too, when asked (up to 1 GB; over that it is left out and said).
  const wk = el("input"); wk.type = "checkbox"; wk.checked = !!prefs.exportWork;
  wk.addEventListener("change", () => { prefs.exportWork = wk.checked; savePrefs(); });
  p.appendChild(row(t("ex.work"), t("ex.workD"), wk));
  // An export file brought back: conversations, memory, instructions and settings are
  // added to this account (never a sign-in; instructions of its own are kept).
  const imb = el("button", "", ""); imb.type = "button"; imb.textContent = t(im.busy ? "im.working" : "im.go"); imb.disabled = im.busy || !lineUp();
  imb.addEventListener("click", importMine);
  p.appendChild(row(t("im.title"), im.note || t("im.hint"), imb));
  const list = el("div", "", "");
  p.appendChild(list);
  if (!acct) { where.remove(); return; } // (not connected yet: whose copies is not known)
  backupFolder(acct).then(async ({ dir, own, away }) => {
    const said = where.querySelector("small");
    said.textContent = dir + (away ? " · " + t("lb.away", { d: prefs.backupDir }) : "");
    // Copies from before each account had a folder of its own lie in the chosen one itself.
    const at = async (from) => (await invoke("backup_list", { dir: from }).catch(() => [])).map((b) => ({ ...b, from }));
    // And from before a folder was chosen, or while it could not be reached, in the app's own.
    const all = (await Promise.all([...new Set([dir, own, prefs.backupDir].filter(Boolean))].map(at))).flat().sort((a, b) => (a.name < b.name ? 1 : a.name > b.name ? -1 : 0));
    if (!all.length) { list.appendChild(el("div", "hint", escHtml(t("lb.empty")))); return; }
    for (const b of all) {
      const r = el("button", "", ""); r.type = "button"; r.textContent = t(lb.restoring ? "lb.restoring" : "lb.restore"); r.disabled = lb.restoring || !lineUp();
      r.addEventListener("click", () => restoreBackup(b.name, b.from));
      list.appendChild(row(copyTime(b.name), (b.size / 1048576).toFixed(1) + " MB", r));
    }
  }).catch(() => {});
}
// ChatGPT's or Gemini's own quota, for a conversation with it: what the customer has left
// of their own plan there, as the assistant last told the server (`agents[].usage`).
function agentQuota() {
  const who = typeof convAgent === "function" ? convAgent() : "claude";
  if (who === "claude") return null;
  const a = typeof agentsState !== "undefined" && agentsState ? agentsState.agents.find((x) => x.id === who) : null;
  const u = a && a.usage;
  const groups = new Set(((u && u.windows) || []).map((w) => w.group || ""));
  const rows = ((u && u.windows) || []).map((w) => ({
    name: w.name, utilization: w.used_pct, resets_at: w.resets_at,
    label: (groups.size > 1 && w.group ? w.group + " · " : "") + (qname(w.name) || w.name),
  }));
  return { who, rows, at: u && u.at, plan: u && u.plan, signed: !!(a && a.signed_in) };
}
/** The day of the week says when only within a week. */
const quotaWhen = (s) => new Date(s * 1000).toLocaleString(locale(), s * 1000 - Date.now() < 6.5 * 86400000 ? { weekday: "short", hour: "2-digit", minute: "2-digit" } : { month: "short", day: "numeric" });
function drawQuota() {
  const u = lastUsage;
  const aq = agentQuota();
  if (aq) return drawAgentQuota(u, aq);
  const rows = ((u && u.quota) || []).filter((w) => qname(w.name));
  if (!rows.length) {
    // No figures for this account yet (none before its first message): say so rather
    // than keep another account's.
    E("quota").innerHTML = expiryLine(u) + escHtml(t("quota.wait"));
    E("quickquota").textContent = ""; E("quickquota").classList.remove("show");
    return;
  }
  const when = quotaWhen;
  // A window past its reset starts again from nothing: Claude reports the new figure
  // with the next request, so until then it shows as reset rather than the old one.
  const now = Date.now() / 1000;
  const isReset = (w) => w.resets_at && w.resets_at <= now;
  const used = (w) => (isReset(w) ? 0 : w.utilization);
  E("quota").innerHTML = expiryLine(u) + rows.map((w) => {
    const pct = Math.max(0, Math.min(100, Math.round(used(w))));
    const cls = pct >= 90 ? "high" : pct >= 70 ? "mid" : "";
    return `<div class='qrow'><div class='top'><span>${escHtml(qname(w.name))}</span><b>${pct}%</b></div>` +
      `<div class='bar'><i class='${cls}' style='width:${pct}%'></i></div><div class='hint'>${isReset(w) ? escHtml(t("quota.wasReset")) : w.resets_at ? escHtml(t("quota.resets", { t: when(w.resets_at) })) : ""}</div>` +
      (w.name === "five_hour" && u.forecast && !isReset(w) ? `<div class='hint pace'>${escHtml(t("quota.pace", { t: when(u.forecast) }))}</div>`
        : w.name === "five_hour" && u.forecast_pct != null && !isReset(w) ? `<div class='hint'>${escHtml(t("quota.paceAt", { p: Math.round(u.forecast_pct) }))}</div>` : "") +
      weekPace(w, used(w), when) + `</div>`;
  }).join("") + (u.quota_at ? `<div class='hint'>${escHtml(t("quota.asOf", { t: new Date(u.quota_at * 1000).toLocaleTimeString([], { hour: "2-digit", minute: "2-digit" }) }))}</div>` : "");
  const short = rows.filter((w) => qshort(w.name))
    .map((w) => qshort(w.name) + " " + Math.round(used(w)) + "%").join(" · ");
  E("quickquota").textContent = short;
  E("quickquota").classList.toggle("show", prefs.quotaNearComposer && !!short);
  quotaAlerts("Claude", rows.filter((w) => !isReset(w)).map((w) => ({ ...w, label: qname(w.name) })), when);
}
function drawAgentQuota(u, aq) {
  const head = `<div class='hint qwho'>${escHtml(t("quota.of", { n: agentName(aq.who) + (aq.plan ? " " + aq.plan.replace(/^./, (c) => c.toUpperCase()) : "") }))}</div>`;
  if (!aq.rows.length) {
    E("quota").innerHTML = expiryLine(u) + head + escHtml(t(aq.signed ? "quota.agentWait" : "quota.agentSignIn"));
    E("quickquota").textContent = ""; E("quickquota").classList.remove("show");
    return;
  }
  const when = quotaWhen, now = Date.now() / 1000;
  const isReset = (w) => w.resets_at && w.resets_at <= now;
  const used = (w) => (isReset(w) ? 0 : w.utilization);
  E("quota").innerHTML = expiryLine(u) + head + aq.rows.map((w) => {
    const pct = Math.max(0, Math.min(100, Math.round(used(w))));
    const cls = pct >= 90 ? "high" : pct >= 70 ? "mid" : "";
    return `<div class='qrow'><div class='top'><span>${escHtml(w.label)}</span><b>${pct}%</b></div>` +
      `<div class='bar'><i class='${cls}' style='width:${pct}%'></i></div><div class='hint'>${isReset(w) ? escHtml(t("quota.wasReset")) : w.resets_at ? escHtml(t("quota.resets", { t: when(w.resets_at) })) : ""}</div>` +
      weekPace(w, used(w), when) + `</div>`;
  }).join("") + (aq.at ? `<div class='hint'>${escHtml(t("quota.asOf", { t: new Date(aq.at * 1000).toLocaleTimeString([], { hour: "2-digit", minute: "2-digit" }) }))}</div>` : "");
  // Near the composer: the first group's windows (Gemini's own models first).
  const first = aq.rows.filter((w, i, all) => (w.label.split(" · ").length < 2 || w.label.split(" · ")[0] === all[0].label.split(" · ")[0]));
  const short = first.filter((w) => qshort(w.name))
    .map((w) => qshort(w.name) + " " + Math.round(used(w)) + "%").join(" · ");
  E("quickquota").textContent = short;
  E("quickquota").classList.toggle("show", prefs.quotaNearComposer && !!short);
  quotaAlerts(agentName(aq.who), aq.rows.filter((w) => !isReset(w)), when);
}
// A weekly window used faster than the week goes by: when it runs out at the pace so far,
// if before it resets. Said only once a tenth of the week has gone, so one busy morning
// does not sound the alarm.
function weekPace(w, usedPct, when) {
  const WEEK = 7 * 86400, now = Date.now() / 1000;
  if (!/^seven_day/.test(w.name) || w.name === "seven_day_oauth_apps" || !w.resets_at || w.resets_at <= now) return "";
  const start = w.resets_at - WEEK, gone = (now - start) / WEEK;
  if (gone < 0.1 || gone > 1 || usedPct < 5) return "";
  const runsOut = start + (now - start) * 100 / usedPct;
  if (runsOut >= w.resets_at) return "";
  return `<div class='hint pace'>${escHtml(t("quota.weekFast", { e: Math.round(gone * 100), u: Math.round(usedPct), t: when(Math.max(now, runsOut)) }))}</div>`;
}
// A system notification when a window passes 80% and again at 95%: once
// per window and level (remembered across restarts), on again after the window resets.
const QUOTA_ALERT_KEY = "c2ly-quota-alerts";
function quotaAlerts(who, rows, when) {
  let told = {};
  try { told = JSON.parse(localStorage.getItem(QUOTA_ALERT_KEY) || "{}") || {}; } catch {}
  const now = Date.now() / 1000, me = (lastUsage && lastUsage.me) || "";
  let changed = false;
  for (const [k, v] of Object.entries(told)) if (!(v.until > now)) { delete told[k]; changed = true; }
  for (const w of rows) {
    if (!(w.name === "five_hour" || (/^seven_day/.test(w.name) && w.name !== "seven_day_oauth_apps") || qspan(w.name)) || !w.resets_at) continue;
    const level = w.utilization >= 95 ? 2 : w.utilization >= 80 ? 1 : 0;
    const key = [me, who, w.name, w.label || "", w.resets_at].join("|");
    if (!level || (told[key] && told[key].level >= level)) continue;
    told[key] = { level, until: w.resets_at }; changed = true;
    notify("quota", t("ntf.quotaBody", { n: who + " " + (w.label || qname(w.name) || w.name), p: Math.round(w.utilization), t: when(w.resets_at) }));
  }
  if (changed) try { localStorage.setItem(QUOTA_ALERT_KEY, JSON.stringify(told)); } catch {}
}
// A window may pass its reset while nothing new comes in: look again every minute.
setInterval(() => { if (lastUsage) drawQuota(); }, 60_000);
/** Whose the line is by what the server has just said on it: "same" (as before, or the first word
 *  of it), "other", or "" while that is not known. */
function whoseLine(u) {
  const key = lineKey(); if (!key) return "";
  // (C2 Cloud names the employee, unless it could not look them up; another server never does.)
  if (!u.me) return u.cloud ? "" : "same";
  const was = (activeConn().me || {})[key];
  return !was || was === u.me || (u.former || []).includes(was) ? "same" : "other";
}
/** The server has someone else behind this key now (the computer was given to another employee):
 *  nothing of the former one stays, and all is asked again. */
function someoneElse(u) {
  const c = activeConn();
  c.me = { ...c.me, [lineKey()]: u.me };
  if (c.no) delete c.no[lineKey()];
  useAccount(prefs.active); ownerStored(c);
  disconnect().then(connect);
}
listen("c2ly-usage", (e) => {
  if (!running) return; // a late word of a link that is over, maybe another employee's
  const u = JSON.parse(String(e.payload)), whose = whoseLine(u);
  if (whose === "other") { someoneElse(u); return; }
  // The page was still another's than the line is (see `lineGoesOn`): put away before anything goes.
  if (whose && ![u.me, "?" + lineKey(), ownerAt(activeConn(), lineKey()), ...(u.former || [])].includes(shownOwner)) {
    useAccount(prefs.active, lineKey()); invoke("control", { msg: { t: "chat_list" } }).catch(() => {});
    if (typeof cqOnline === "function") cqOnline();
  }
  lastUsage = u;
  if (whose === "same") acctNumber(u.label);
  if (typeof noteAccount === "function") noteAccount();
  // From here on it is known whose line this is: what waited for it goes.
  if (online && !lineKnown && whose) { lineKnown = true; resendUnacked(); wakeOnlineWaiters(); askRestore(); maybeBackup(); if (settingsOpen && currentTab === "backup") renderSettingsSoft(); readDue(); reportTitles(); tellGone(); if (typeof termReattach === "function") termReattach(); if (typeof cqDraw === "function") cqDraw(); }
  if (typeof localSync === "function") localSync();
  E("attachbtn").title = t(convCloud() ? "up.add" : "attach.add");
  drawPlaceChip();
  E("locked").classList.toggle("show", !!lastUsage.locked);
  E("lockwhy").textContent = serverText(lastUsage.locked || "");
  // An account that ran out: the way to renew, right there.
  let rb = E("lockrenew");
  if (!rb) { rb = el("button", "primary", ""); rb.id = "lockrenew"; rb.type = "button"; rb.addEventListener("click", () => openSettings("subscription")); E("locked").appendChild(rb); }
  rb.textContent = t("sub.renew"); rb.hidden = !/expired/.test(lastUsage.locked || "");
  drawQuota();
  remindExpiry(lastUsage);
  if (settingsOpen && currentTab === "usage") renderSettings();
});

// The account ends within three days: say so once a day, in the window and (when it is
// not in front) as a system notification, with the way to renew.
function remindExpiry(u) {
  const e = u && u.expires_at, now = Date.now() / 1000;
  if (!e || e <= now || e - now > 3 * 86400) return;
  const key = "c2ly.expRemind." + (u.label || "");
  const today = new Date().toDateString();
  try { if (localStorage.getItem(key) === today) return; localStorage.setItem(key, today); } catch { return; }
  const when = new Date(e * 1000).toLocaleString(locale(), { month: "2-digit", day: "2-digit", hour: "2-digit", minute: "2-digit" });
  const text = t("exp.remind", { t: when, n: Math.max(1, Math.round((e - now) / 86400)) }); // rounded as in expiryLine: the two are seen together
  if (!document.hasFocus()) invoke("notify", { title: "C2 Cloud", body: text, sound: false }).catch(() => {});
  dialog(text, null, [[t("exp.later"), "ghost", false], [t("sub.renew"), "primary", true]]).then((go) => { if (go) openSettings("subscription"); });
}

// ---- conversations ----------------------------------------------------------------
let current = null, wantNew = false, sessions = [];
let newFor = null; // the id of the message whose new conversation is waited for (wantNew)
let newKnown = false; // whether the server it went to says which message a new conversation is for
const madeFor = new Map(); // a new conversation, and the id of the message it was made for
let turn = null; // the turn being drawn: {group, streaming, thinking, lastTool, steps, stats}
let convStats = { turns: 0, steps: 0, tokens: 0, cost: 0 };
// The conversation's context (the latest request's whole prompt) next to the composer:
// every turn re-sends it all, so past a point a fresh conversation costs much less.
const CTX_WARN = 80_000, CTX_HIGH = 130_000;
function drawContext(n) {
  const c = E("ctxchip"); if (!c) return;
  c.hidden = !n; if (!n) return;
  // Short: what went up and down, and how large the context is.
  const io = convStats.up || convStats.down ? "↑" + tk(convStats.up || 0) + " ↓" + tk(convStats.down || 0) + " · " : "";
  c.textContent = io + "ctx " + tk(n);
  c.className = "ctxchip" + (n >= CTX_HIGH ? " high" : n >= CTX_WARN ? " warn" : "");
  c.title = t("ctx.chip", { n: tk(n) }) + " — " + t(n >= CTX_HIGH ? "ctx.high" : n >= CTX_WARN ? "ctx.warn" : "ctx.ok");
  if (prefs.panel && typeof ptab !== "undefined" && ptab === "info") drawPanel();
}
const msgs = E("msgs");

function md(text) {
  const parts = linkCode(text.replace(/\u0002/g, "").split(/```/));
  return parts.map((part, i) => {
    if (i % 2) {
      const lang = (part.match(/^([\w+#-]*)\n/) || [])[1] || "";
      return "<pre" + (lang ? " data-lang='" + escHtml(lang.toLowerCase()) + "'" : "") + "><code>" + highlight(part.replace(/^[\w+#-]*\n/, "").replace(/\n$/, ""), lang.toLowerCase()) + "</code></pre>";
    }
    if (i > 0) part = part.replace(/^\n/, "");
    if (i < parts.length - 1) part = part.replace(/\n$/, "");
    return tables(part);
  }).join("");
}
// Whether the character there is written with a \ before it, as one that means nothing.
const literal = (s, at) => { let n = 0; while (s[at - 1 - n] === "\\") n++; return n % 2 === 1; };
// In a link, code is only how its text looks: the link says where it goes, also one written in a
// way that is not drawn as a link here. Such code is marked (\u0002) before the text is taken
// apart line by line: a link's text may go over several. When in doubt it leads nowhere.
// (A reference, `[name]` with a `[name]: where` elsewhere: told by the code in the name alone, not
// by comparing names, which would have to be read the same way in both places.)
function linkCode(parts) {
  const name = (c) => c.slice(1, -1).trim().toLowerCase(), defined = new Set();
  // Every bracket that closes: with the code in it, from the outermost one it is in on (when none is
  // open, from the paragraph's first), and what comes right after it. Read twice, as either may be
  // meant: with \[ and \] as brackets like the others, and as plain characters.
  const brackets = (p, each) => {
    for (const plain of [false, true]) {
      let codes = [], open = [], first = -1;
      for (const m of p.matchAll(/`[^`\n]+`|\n[ \t\r]*(?=\n)|[[\]]/g)) {
        const at = m.index, w = m[0];
        if (w[0] === "`") codes.push([at, w]);
        else if (w[0] === "\n") { codes = []; open = []; first = -1; }
        else if (plain && literal(p, at)) continue;
        else if (w === "[") { open.push(at); if (first < 0) first = at; }
        else if (first >= 0) {
          const from = open.length ? open[0] : first;
          each(codes.filter(([c]) => c > from), p[at + 1] || "");
          open.pop();
        }
      }
    }
  };
  const texts = parts.filter((_, i) => !(i % 2));
  for (const p of texts) brackets(p, (own, next) => { if (next === ":") for (const [, c] of own) defined.add(name(c)); });
  return parts.map((p, i) => {
    if (i % 2) return p;
    const shown = new Set();
    brackets(p, (own, next) => { for (const [c, w] of own) if (next === "(" || next === "[" || defined.has(name(w))) shown.add(c); });
    return shown.size ? p.replace(/`[^`\n]+`/g, (c, at) => (shown.has(at) ? "`\u0002" + c.slice(1) : c)) : p;
  });
}
// Inline marks: code first (nothing inside it is touched), then links, bold, italics.
function inline(s) {
  const codes = [];
  let h = escHtml(s).replace(/[\u0000\u0001]/g, "").replace(/`([^`\n]+)`/g, (_, c) => {
    const at = c[0] === "\u0002" ? "\u0001" : "\u0000"; // (in a link: linkCode)
    codes.push(c.replace("\u0002", "")); return at + (codes.length - 1) + at;
  }).replace(/\u0002/g, "");
  // (`<a path with spaces>`, a title after it, brackets in it: the plain way of writing them.)
  h = h.replace(/\]\([ \t]*(?:&lt;([^\n]*?)&gt;|((?:[^\s()]|\([^\s()]*\))+))(?:[ \t]+(?:&quot;[^\n]*?&quot;|&#39;[^\n]*?&#39;))?[ \t]*\)/g,
      (_, a, b) => "](" + (a ?? b).replace(/[\s()]/g, (c) => ({ "(": "%28", ")": "%29" })[c] || "%20") + ")")
    // (No bracket in its text, nor one written \[: which target is of which text is then not for
    // this to say, and none of it is a link.)
    .replace(/\[((?:[^[\]\\\n]|\\(?![[\]]))+)\]\((https?:\/\/[^\s)'"<>\u0000\u0001]+)\)/g, (all, t, u, at, of) => (literal(of, at) ? all : `<a class='ext' href='#' data-href='${u}'>${t}</a>`))
    .replace(/\[((?:[^[\]\\\n]|\\(?![[\]]))+)\]\(((?:file:\/\/)?[^\s)'"<>\u0000\u0001]+)\)/g, (all, t, u, at, of) => (literal(of, at) ? all : fileLink(t, u)))
    .replace(/(^|[\s(（])(https?:\/\/(?:[^\s<>'"&)）]|&amp;)+[^\s<>'"&)）.,;:!?。，])/g, (_, b, u) => `${b}<a class='ext' href='#' data-href='${u}'>${u}</a>`)
    .replace(/~~([^~\n]+)~~/g, "<s>$1</s>")
    .replace(/\*\*([^*\n]+)\*\*/g, "<b>$1</b>")
    .replace(/(^|[^\w*])\*([^*\s][^*\n]*?)\*(?![\w*])/g, "$1<i>$2</i>");
  return h.replace(/\u0001(\d+)\u0001/g, (_, n) => "<code>" + codes[n] + "</code>").replace(/\u0000(\d+)\u0000/g, (_, n) => (isPath(codes[n]) ? `<code class='fp' data-rel='${codes[n]}'>` : "<code>") + codes[n] + "</code>");
}
// A markdown link to a file (`[sorted.txt](/Users/me/app/sorted.txt)`, `file:///…` or a
// path of the project): its name, opened like a path of the project when it is in the
// shown folder; otherwise just its name, the whole path on hover.
function fileLink(text, url) {
  // Its name as it is, every character of it: another one may be another file.
  let p = url.replace(/^file:\/\//, "").replace(/&(lt|gt|quot|#39|amp);/g, (_, c) => ({ lt: "<", gt: ">", quot: '"', "#39": "'", amp: "&" })[c]);
  try { p = decodeURIComponent(p); } catch {}
  if (/[\u0000-\u001f]/.test(p)) return `<span>${text}</span>`;
  if (/^\/[A-Za-z]:[\\/]/.test(p)) p = p.slice(1);
  const root = (typeof filesRoot === "function" ? filesRoot() : "").replace(/[\\/]+$/, "");
  // (Windows: the letter of the drive is written both ways.)
  const norm = (x) => x.replace(/\\/g, "/").replace(/^[a-z]:/, (d) => d.toUpperCase());
  let rel = "", of = "";
  if (root && norm(p).startsWith(norm(root) + "/")) { rel = norm(p).slice(norm(root).length + 1); of = ` data-root='${escHtml(root)}'`; }
  else if (isPath(p)) rel = p;
  if (rel && isPath(rel)) return `<code class='fp' data-rel='${rel}'${of} title='${escHtml(p)}'>${text}</code>`;
  return `<span title='${escHtml(p)}'>${text}</span>`;
}
// The editors a file can open in; the owner's choice is prefs.editor (VS Code by default).
const EDITORS = [["vscode", "VS Code"], ["cursor", "Cursor"], ["windsurf", "Windsurf"], ["jetbrains", "JetBrains"], ["system", ""]];
const editorName = () => (EDITORS.find(([k]) => k === (prefs.editor || "vscode")) || EDITORS[0])[1] || t("ed.system");
// Open a file of the shown folder in the owner's editor (at a line); says why not. `exact`: this
// file and no other, not a name to look for in the tree.
function openInEditor(rel, line, editor = prefs.editor || "vscode", root = filesRoot(), exact = false) {
  const m = String(rel).match(/^(.*?)(?::(\d+))?(?::\d+)?$/);
  if (!root) { noFolderNote(); return; }
  const e = editor === (prefs.editor || "vscode") ? editorName() : t("ed.system");
  invoke("open_in_editor", { editor, root, rel: m[1], line: line || (m[2] ? +m[2] : null), exact })
    .catch((err) => add(el("div", "note err", escHtml(t("ed.failed", { e, err: String(err) })))));
}
// Made to be looked at, not read: a page, a picture. Opened with what this computer opens it with.
const VIEWED = /\.(html?|svg|png|jpe?g|gif|webp|pdf)$/i;
// A relative file path of the project (`src/main.rs`, `build/make.sh:12`): opened in
// the panel when clicked, in the editor with ⌘/Ctrl held. A folder part or a known
// extension tells it from other code.
const PATH_EXT = /\.(rs|js|ts|tsx|jsx|mjs|py|md|json|toml|yaml|yml|html|css|scss|sh|cs|cpp|cc|c|h|hpp|java|go|rb|txt|csv|xml|sql|swift|kt|m|mm|php|vue|svelte|lock|env|cfg|ini|conf|plist|gradle|unity|prefab|asset|meta|htm|svg|png|jpe?g|gif|webp|pdf)$/i;
function isPath(s) {
  const m = s.match(/^([\w.@+-]+(?:\/[\w.@+-]+)*)(?::\d+(?::\d+)?)?$/);
  if (!m || /^https?:/.test(s) || s.startsWith("/") || s.startsWith("~") || s.startsWith(".")) return false;
  return m[1].includes("/") ? !/^\d+(\.\d+)*$/.test(m[1]) : PATH_EXT.test(m[1]);
}
// Links in Claude's answers open in the browser, not in the app.
document.addEventListener("click", (e) => {
  const f = e.target.closest && e.target.closest(".fp");
  if (f && typeof openPanelFile === "function") {
    e.preventDefault();
    if (!(e.metaKey || e.ctrlKey)) openPanelFile(f.dataset.rel, f.dataset.root);
    else if (!ofAnotherFolder(f.dataset.root, f.dataset.rel)) openInEditor(f.dataset.rel, null, undefined, undefined, !!f.dataset.root);
    return;
  }
  const a = e.target.closest && e.target.closest("a.ext");
  if (!a) return;
  e.preventDefault();
  invoke("open_url", { url: a.dataset.href }).catch(() => {});
});
// Open or close every step list and step of the conversation at once: closed when any
// is open, else all open.
E("stepsbtn").addEventListener("click", () => {
  const all = [...msgs.querySelectorAll("details.steps, details.tool, details.think")];
  if (!all.length) return;
  const open = !all.some((d) => d.open);
  all.forEach((d) => { d.open = open; });
});
// A picture in the conversation opens full size over the window; a click or Esc closes it.
const lightbox = el("div", "lightbox", "<img alt=''>"); lightbox.hidden = true; document.body.appendChild(lightbox);
msgs.addEventListener("click", (e) => {
  const img = e.target.closest && e.target.closest("img");
  if (!img || !img.src) return;
  lightbox.querySelector("img").src = img.src; lightbox.hidden = false;
});
lightbox.addEventListener("click", () => { lightbox.hidden = true; });
document.addEventListener("keydown", (e) => { if (e.key === "Escape" && !lightbox.hidden) lightbox.hidden = true; });
// A step's picture, below the step (a click opens it full size).
function showToolImage(d, src) {
  if (d.dataset.img) return;
  d.dataset.img = "1";
  const img = el("img", "toolimg"); img.alt = ""; img.src = src;
  d.after(img); keepBottom();
}
// A read_bytes step from the history: its file, if this computer has it.
async function localToolImage(d) {
  const m = /^read_bytes\((.*)\)$/s.exec(d.querySelector("pre").textContent.split("\n")[0] || "");
  let p = ""; try { p = JSON.parse(m ? m[1] : "{}").path || ""; } catch {}
  if (!p) return;
  const root = typeof shownFolder === "function" ? shownFolder() : "";
  const abs = /^([a-zA-Z]:[\\/]|[\\/])/.test(p) ? p : root ? root.replace(/[\\/]+$/, "") + (root.includes("\\") ? "\\" : "/") + p : "";
  if (!abs) return;
  try { const a = await invoke("read_attachment", { path: abs }); showToolImage(d, "data:" + a.media_type + ";base64," + a.data); } catch {}
}
// Light syntax colouring for code blocks: comments, strings, numbers, keywords.
const KEYWORDS = new Set(("as async await break case catch class const continue def default del do elif else enum export extends false " +
  "final finally fn for foreach from func function go if impl import in interface is let match mod mut new nil none not null or " +
  "package pass private protected pub public raise return self static struct super switch this throw throws trait true try type " +
  "typeof use using var void where while with yield and echo fi then esac done select insert update delete create table into values " +
  "join on group by order limit namespace override virtual readonly int float double bool string char long short unsigned").split(" "));
function highlight(code, lang) {
  if (code.length > 20000) return escHtml(code);
  const hash = /^(py|python|sh|bash|zsh|shell|yaml|yml|toml|rb|ruby|r|perl|ps1|powershell|dockerfile|makefile|conf|ini)$/.test(lang);
  const sql = /^(sql|lua)$/.test(lang);
  const re = new RegExp([
    "(\\/\\*[\\s\\S]*?\\*\\/" + (hash ? "|#[^\\n]*" : "|\\/\\/[^\\n]*") + (sql ? "|--[^\\n]*" : "") + ")",
    "(\"(?:\\\\.|[^\"\\\\\\n])*\"|'(?:\\\\.|[^'\\\\\\n])*'|`(?:\\\\.|[^`\\\\])*`)",
    "(\\b\\d[\\d_]*(?:\\.\\d+)?(?:e[+-]?\\d+)?\\b|\\b0x[\\da-f]+\\b)",
    "([A-Za-z_][\\w]*)",
  ].join("|"), "gi");
  let out = "", last = 0, m;
  while ((m = re.exec(code))) {
    out += escHtml(code.slice(last, m.index));
    const [w, c, s, n, id] = m;
    if (c) out += "<span class='tk-c'>" + escHtml(w) + "</span>";
    else if (s) out += "<span class='tk-s'>" + escHtml(w) + "</span>";
    else if (n) out += "<span class='tk-n'>" + escHtml(w) + "</span>";
    else if (id && KEYWORDS.has(id.toLowerCase()) && (sql || id === id.toLowerCase() || /^(True|False|None|SELECT|FROM|WHERE)$/.test(id))) out += "<span class='tk-k'>" + w + "</span>";
    else out += escHtml(w);
    last = m.index + w.length;
  }
  return out + escHtml(code.slice(last));
}
function tables(text) {
  const lines = text.split("\n"), out = [];
  const cells = (l) => l.trim().replace(/^\|/, "").replace(/\|$/, "").split("|").map((c) => c.trim());
  const isRule = (l) => /^\s*\|?\s*:?-{2,}:?\s*(\|\s*:?-{2,}:?\s*)*\|?\s*$/.test(l);
  for (let i = 0; i < lines.length; i++) {
    if (lines[i].includes("|") && i + 1 < lines.length && isRule(lines[i + 1])) {
      // A table is a block: no blank line before it.
      while (out.length && /^\n?$/.test(out[out.length - 1].replace(/<br>/g, ""))) out.pop();
      if (out.length) out[out.length - 1] = out[out.length - 1].replace(/\n+$/, "");
      let html = "<table class='md'><tr>" + cells(lines[i]).map((c) => "<th>" + inline(c) + "</th>").join("") + "</tr>";
      i += 2;
      while (i < lines.length && lines[i].includes("|") && lines[i].trim()) { html += "<tr>" + cells(lines[i]).map((c) => "<td>" + inline(c) + "</td>").join("") + "</tr>"; i++; }
      i--; out.push(html + "</table>");
    } else {
      // A heading is a bold line; a list item an indented block (no newline after it).
      if (/^\s*([-*_])(\s*\1){2,}\s*$/.test(lines[i])) { out.push("<hr>"); continue; }
      const q = lines[i].match(/^>\s?(.*)$/);
      if (q) { out.push("<span class='quote'>" + inline(q[1]) + "</span>"); continue; }
      const h = lines[i].match(/^#{1,6}\s+(.*)$/);
      // A task list item shows its box: "- [ ] …", "- [x] …".
      const li = lines[i].replace(/^(\s*[-*+]\s+)\[([ xX])\]\s/, (_, a, x) => a + (x === " " ? "☐ " : "☑ ")).match(/^(\s*)(?:[-*+]|(\d+)[.)])\s+(.*)$/);
      if (li) out.push(`<span class='li${li[2] ? " n" : ""}' data-n='${li[2] ? li[2] + "." : ""}' style='margin-left:${Math.min(4, Math.floor(li[1].length / 2)) * 1.2}em'>${inline(li[3])}</span>`);
      else out.push((h ? "<b class='h'>" + inline(h[1]) + "</b>" : inline(lines[i])) + (i < lines.length - 1 ? "\n" : ""));
    }
  }
  return out.join("").replace(/<\/table>\n?/g, "</table>");
}
const atBottom = () => msgs.scrollHeight - msgs.scrollTop - msgs.clientHeight < 80;
// Following: the view keeps to the bottom while new content arrives, until the owner
// scrolls up. Decided from their scrolling, never from a height measured before an
// append — Markdown re-rendering, code blocks, tables and images grow a message after it
// is in place, and measuring first lost the bottom whenever one grew by more than a few
// lines. Every change of the content re-pins while following.
let follow = true;
const keepBottom = () => { if (follow) msgs.scrollTop = msgs.scrollHeight; };
// Scrolled up: a button back to the bottom, which says so when something new arrived.
const toBottom = E("tobottom");
function updateToBottom(fresh) {
  const far = msgs.scrollHeight - msgs.scrollTop - msgs.clientHeight > 200;
  toBottom.hidden = !far || E("chatview").classList.contains("fresh");
  if (!far) toBottom.classList.remove("new");
  else if (fresh) toBottom.classList.add("new");
  toBottom.textContent = toBottom.classList.contains("new") ? t("chat.newBelow") : "↓";
}
msgs.addEventListener("scroll", () => { follow = atBottom(); updateToBottom(false); });
new MutationObserver(() => { keepBottom(); updateToBottom(true); }).observe(msgs, { childList: true, subtree: true, characterData: true });
msgs.addEventListener("load", keepBottom, true); // images and media that grow after they are in place
new ResizeObserver(keepBottom).observe(msgs); // the window or the composer changed size
toBottom.addEventListener("click", () => { follow = true; msgs.scrollTo({ top: msgs.scrollHeight, behavior: "smooth" }); });
// While older history is drawn it goes into this detached box, then moves to the top.
let sink = null;
const mcpOffSaid = new Set(); // local MCP servers already said to be off, this run
let oldestId = null; // the first loaded entry of the open conversation, for paging back
// ---- find in the conversation (Cmd+F) ----------------------------------------------
// Matches are wrapped in <mark>; Enter / Shift+Enter step through them, Esc closes.
let findHits = [], findIdx = -1, findTimer = null;
function clearFind() {
  for (const m of msgs.querySelectorAll("mark.hit")) m.replaceWith(document.createTextNode(m.textContent));
  msgs.normalize();
  findHits = []; findIdx = -1; E("findn").textContent = "";
}
function runFind() {
  clearFind();
  const q = E("findq").value.trim().toLowerCase();
  if (!q) return;
  const walker = document.createTreeWalker(msgs, NodeFilter.SHOW_TEXT);
  const nodes = []; let n;
  while ((n = walker.nextNode())) if (n.nodeValue.toLowerCase().includes(q) && !n.parentElement.closest("button")) nodes.push(n);
  for (const node of nodes) {
    const text = node.nodeValue, low = text.toLowerCase(), frag = document.createDocumentFragment();
    let i = 0, at;
    while ((at = low.indexOf(q, i)) >= 0) {
      frag.appendChild(document.createTextNode(text.slice(i, at)));
      const m = el("mark", "hit", ""); m.textContent = text.slice(at, at + q.length);
      frag.appendChild(m); findHits.push(m); i = at + q.length;
    }
    frag.appendChild(document.createTextNode(text.slice(i)));
    node.replaceWith(frag);
  }
  if (findHits.length) stepFind(1); else E("findn").textContent = t("find.none");
}
function stepFind(d) {
  if (!findHits.length) return;
  findHits[findIdx]?.classList.remove("cur");
  findIdx = (findIdx + d + findHits.length) % findHits.length;
  const h = findHits[findIdx]; h.classList.add("cur");
  for (let p = h.closest("details"); p; p = p.parentElement?.closest("details")) p.open = true;
  h.scrollIntoView({ block: "center" });
  E("findn").textContent = (findIdx + 1) + "/" + findHits.length;
}
function openFind() { E("findbar").hidden = false; const q = E("findq"); q.focus(); q.select(); if (q.value) runFind(); }
function closeFind() { clearFind(); E("findbar").hidden = true; E("input").focus(); }
E("findq").addEventListener("input", () => { clearTimeout(findTimer); findTimer = setTimeout(runFind, 150); });
E("findq").addEventListener("keydown", (ev) => {
  if (ev.key === "Enter") { ev.preventDefault(); stepFind(ev.shiftKey ? -1 : 1); }
  else if (ev.key === "Escape") { ev.preventDefault(); closeFind(); }
});
E("findprev").addEventListener("click", () => stepFind(-1));
E("findnext").addEventListener("click", () => stepFind(1));
E("findclose").addEventListener("click", closeFind);

// ---- quote a selection into the composer ------------------------------------------
// Select text in a message: a small button offers to put it, as a quote, before the
// next question.
const quoteBtn = E("quotebtn");
let quoteText = "";
function showQuote() {
  const sel = getSelection(), s = sel ? sel.toString().trim() : "";
  if (!s || !sel.anchorNode || !msgs.contains(sel.anchorNode)) { quoteBtn.hidden = true; return; }
  quoteText = s;
  const r = sel.getRangeAt(0).getBoundingClientRect();
  quoteBtn.hidden = false;
  quoteBtn.style.left = Math.max(8, Math.min(innerWidth - 120, r.left + r.width / 2 - 40)) + "px";
  quoteBtn.style.top = Math.max(8, r.top - 36) + "px";
}
msgs.addEventListener("mouseup", () => setTimeout(showQuote, 10));
msgs.addEventListener("scroll", () => { quoteBtn.hidden = true; });
document.addEventListener("mousedown", (e) => { if (e.target !== quoteBtn) quoteBtn.hidden = true; });
quoteBtn.addEventListener("click", () => {
  const i = E("input");
  i.value = "> " + quoteText.split("\n").join("\n> ") + "\n\n" + i.value;
  i.dispatchEvent(new Event("input")); i.focus();
  getSelection()?.removeAllRanges(); quoteBtn.hidden = true;
});

// ---- the sidebar's width, dragged at its edge -----------------------------------------
if (prefs.sideWidth) E("side").style.width = prefs.sideWidth + "px";
E("sgrip").addEventListener("mousedown", (ev) => {
  ev.preventDefault();
  const startX = ev.clientX, startW = E("side").offsetWidth;
  const move = (e) => { E("side").style.width = Math.max(200, Math.min(480, startW + e.clientX - startX)) + "px"; };
  const up = () => { document.removeEventListener("mousemove", move); document.removeEventListener("mouseup", up); prefs.sideWidth = E("side").offsetWidth; savePrefs(); };
  document.addEventListener("mousemove", move); document.addEventListener("mouseup", up);
});

let renderAt = 0; // the time of the history record being drawn; 0 live
const whenText = (s) => { const d = new Date(s * 1000), now = new Date(); const t = d.toLocaleTimeString([], { hour: "2-digit", minute: "2-digit" }); return d.toDateString() === now.toDateString() ? t : d.toLocaleDateString() + " " + t; };
function add(node) {
  // The time, shown on hover (its own element: a native tooltip would sit on the buttons).
  if (node.classList && node.classList.contains("m")) { const w = el("time", "when", ""); w.textContent = whenText(renderAt || Date.now() / 1000); node.appendChild(w); }
  if (sink) { sink.appendChild(node); return node; }
  E("chatview").classList.remove("fresh");
  msgs.querySelector(".empty")?.remove();
  msgs.appendChild(node);
  placeLive();
  keepBottom();
  return node;
}
function toolLine(raw) {
  const m = raw.match(/^([\w-]+)\((.*)\)$/s);
  if (!m) return raw;
  if (m[1].includes("__")) { const [srv, tool] = m[1].split("__"); return "MCP " + srv + "：" + tool; }
  let a = {}; try { a = JSON.parse(m[2]); } catch {}
  const p = a.path || "";
  switch (m[1]) {
    case "fs_read": return a.offset ? t("tool.readFrom", { p, n: a.offset }) : t("tool.read", { p });
    case "fs_edit": return t("tool.edit", { p });
    case "fs_write": return t("tool.write", { p });
    case "fs_search": return p ? t("tool.searchIn", { q: a.pattern || "", p }) : t("tool.search", { q: a.pattern || "" });
    case "fs_glob": return p ? t("tool.globIn", { q: a.pattern || "", p }) : t("tool.glob", { q: a.pattern || "" });
    case "fs_list": return t("tool.list", { p: p || "." });
    case "exec": return t(a.background ? "tool.runBg" : "tool.run", { c: a.command || [a.cmd].concat(a.args || []).join(" ") });
    case "read_bytes": return t("tool.view", { p });
    case "browser_open": return t("tool.browserOpen", { u: a.url || "" });
    case "browser_read": return t(a.scroll ? "tool.browserScroll" : "tool.browserRead");
    case "browser_click": return t("tool.browserClick", { n: a.ref });
    case "browser_type": return t("tool.browserType", { n: a.ref, s: String(a.text || "").slice(0, 40) });
    case "browser_screenshot": return t("tool.browserShot");
    case "browser_close": return t("tool.browserClose");
    case "screen_capture": return t("tool.screen");
    case "desktop_apps": return t("tool.dApps");
    case "desktop_read": return a.app ? t("tool.dReadApp", { a: a.app }) : t("tool.dRead");
    case "desktop_click":
      if (a.ref != null) return t("tool.dClickRef", { n: a.ref });
      return t(a.button === "right" ? "tool.dRight" : a.double ? "tool.dDouble" : "tool.dClick", { x: Math.round(a.x || 0), y: Math.round(a.y || 0) });
    case "desktop_type": return t("tool.dType", { s: String(a.text || "").slice(0, 40) });
    case "desktop_key": return t("tool.dKey", { k: a.keys || "" });
    case "desktop_scroll": return t("tool.dScroll");
    case "desktop_focus": return t("tool.dFocus", { a: a.app || "" });
    case "desktop_clipboard": return t(a.text != null ? "tool.dClipSet" : "tool.dClipGet");
    case "job_output": return t("tool.job", { n: a.job });
    case "job_kill": return t("tool.jobKill", { n: a.job });
    default: return m[1];
  }
}
const firstLine = (s) => (s.split("\n").map((l) => l.replace(/[*`#>]/g, "").trim()).find(Boolean) || "");
const agentCards = new Map(); // subagent id -> its card, until it answers
const stepCards = new Map(); // a step of Claude Code's own tools (C2 Cloud): id -> its card, until it ends

// The lines that differ between two texts, with a little of what surrounds them, as
// Claude Code shows an edit: removed lines, then added ones.
// (Not `diffLines`: panel.js, loaded after this file, has a function of that name over
// arrays of lines, and the later one would be the one called here.)
function stepDiff(before, after, context = 3) {
  const a = before === "" ? [] : before.split("\n"), b = after === "" ? [] : after.split("\n");
  let head = 0; while (head < a.length && head < b.length && a[head] === b[head]) head++;
  let tail = 0; while (tail < a.length - head && tail < b.length - head && a[a.length - 1 - tail] === b[b.length - 1 - tail]) tail++;
  const out = [];
  for (const l of a.slice(Math.max(0, head - context), head)) out.push([" ", l]);
  for (const l of a.slice(head, a.length - tail)) out.push(["-", l]);
  for (const l of b.slice(head, b.length - tail)) out.push(["+", l]);
  for (const l of a.slice(a.length - tail, a.length - tail + context)) out.push([" ", l]);
  return out;
}
function diffNode(before, after) {
  const box = el("div", "ccdiff", "");
  for (const [sign, line] of stepDiff(before, after)) {
    const row = el("div", sign === "+" ? "add" : sign === "-" ? "del" : "ctx", "");
    row.textContent = sign + " " + line;
    box.appendChild(row);
  }
  return box;
}
// A step of Claude Code's own tools, worded and laid out as Claude Code's interface does:
// the tool and its argument, and under it what came of it.
function stepCard(v) {
  const d = el("details", "tool cc run", "<summary><span class='ccn'></span><span class='cca'></span><span class='ccsum'></span></summary><div class='ccbody'></div>");
  // The name ends where the arguments begin (after "(MCP)" for a plugin's tool).
  const title = String(v.title || v.name || ""), mcp = title.indexOf(" (MCP)("), cut = mcp >= 0 ? mcp + 6 : title.indexOf("(");
  d.querySelector(".ccn").textContent = cut > 0 ? title.slice(0, cut) : title;
  d.querySelector(".cca").textContent = cut > 0 ? title.slice(cut) : "";
  const n = v.name || "";
  d.dataset.k = n === "Bash" ? "run" : /^(Read|Glob|Grep|LS)$/.test(n) ? "read" : /^(Write|Edit|MultiEdit|NotebookEdit)$/.test(n) ? "edit"
    : /^Web/.test(n) ? "web" : n.startsWith("mcp__") ? "mcp" : "";
  // A file written beneath the work folder can be fetched from the card once the step is over.
  if (d.dataset.k === "edit" && v.path && !/^[\/~]/.test(v.path) && !v.path.split("/").includes("..")) d.dataset.path = v.path;
  const body = d.querySelector(".ccbody");
  if (v.command) { const c = el("pre", "cccmd", ""); c.textContent = "$ " + v.command; body.appendChild(c); }
  if (typeof v.new === "string") body.appendChild(diffNode(typeof v.old === "string" ? v.old : "", v.new));
  if (v.input) { const i = el("pre", "", ""); i.textContent = v.input; body.appendChild(i); }
  return d;
}
function stepEnd(d, v) {
  d.classList.remove("run", "live");
  if (v.error) d.classList.add("err");
  const text = String(v.text || ""), total = v.lines || 0;
  // Under the title: the sentence Claude Code would say, or the first lines of the output.
  let under = v.summary || "";
  if (!under && text) {
    const first = text.split("\n").slice(0, 3).map((l) => l.length > 160 ? l.slice(0, 160) + "…" : l);
    under = first.join("\n") + (total > first.length ? "\n… +" + (total - first.length) + " lines" : "");
  }
  if (!under) under = v.error ? "failed" : "(no output)";
  d.querySelector(".ccsum").textContent = under;
  if (!v.error && d.dataset.path && !d.querySelector("summary button.dl")) d.querySelector("summary").insertBefore(dlButton(d.dataset.path), d.querySelector(".ccsum"));
  // An edit that went through is told by its diff; what the tool answered adds nothing.
  const told = !v.error && d.querySelector(".ccdiff");
  if (text && text !== under && !told) {
    const out = el("pre", "ccout", ""); const shown = text.split("\n").length;
    out.textContent = text + (total > shown ? "\n… +" + (total - shown) + " lines" : "");
    d.querySelector(".ccbody").appendChild(out);
  }
}
// The answers of another assistant called in this conversation, by its conversation.
const guestCards = new Map();
/** A called assistant that asks something does so in its own conversation: that is said here too,
 * where the user called it, with the way there. */
function guestNeeds() {
  for (const [id, card] of guestCards) {
    const c = sessions.find((s) => s.id === id), needs = !!(c && c.waiting);
    if (card.classList.contains("needs") === needs) continue;
    card.classList.toggle("needs", needs);
    const said = card.querySelector(".who")?.lastChild, open = card.querySelector(".gopen");
    if (said) said.textContent = " · " + t(needs ? "guest.needs" : "guest.working");
    if (open) open.textContent = t(needs ? "guest.answer" : "guest.open");
  }
}
// Once a turn: who answers, where more than one assistant may (C2 Cloud).
function whoFor() {
  if (!turn || turn.who || typeof agentsOn !== "function" || !agentsOn()) return;
  turn.who = true; add(whoLine(convAgent()));
}
// `on`: said into a turn at work, whose steps go on; `step`: the one of them that waits for its answer.
function newTurn(step, on) { closeTurn(null, step, on); turn = { over: false, group: null, streaming: null, thinking: null, lastTool: step || null, steps: 0, started: Date.now(), edits: new Map(), asked: new Map(), writes: false }; }
// What a turn changed, counted as its steps come: file → lines added and removed.
function noteEdit(path, added, removed) {
  if (!turn || !path) return;
  const e = turn.edits.get(path) || { a: 0, r: 0 };
  e.a += added || 0; e.r += removed || 0; turn.edits.set(path, e);
}
// An edit is counted once it is done, in the turn it was asked in: one that was refused, that
// failed, or that was still waiting for the user's answer when the turn ended, changed nothing.
// Claude Code's own steps (C2 Cloud) are known by their id.
function editDone(v) {
  const e = turn && turn.asked.get(v.id);
  if (!e) return;
  turn.asked.delete(v.id);
  if (!v.error) noteEdit(e.path, e.added, e.removed);
}
// The tools on this computer: the results carry no id and come in any order, but that of an edit
// says which file it was: "edited a.js (1 replaced)", "wrote 12 bytes to a.js" (and, for Claude's
// memory, "edited a.md (1 replacement(s))", "wrote a.md (12 bytes)").
function editedPath(text) {
  const m = text.match(/^edited (.+?) \(\d+ replace(?:d|ment\(s\))\)/) || text.match(/^wrote \d+ bytes to (.+?)(?: \[PostToolUse hook\] .*)?$/) || text.match(/^wrote (.+) \(\d+ bytes\)$/);
  return m ? m[1] : "";
}
// After the turn, one line: "Changed 2 files +82 −179 ›", opening the panel's Changes.
function changesCard(edits) {
  let a = 0, r = 0; for (const e of edits.values()) { a += e.a; r += e.r; }
  const c = el("button", "turnchanges", "<span class='w'></span> <span class='plus'></span> <span class='minus'></span> <span class='go'>›</span>");
  c.type = "button";
  c.querySelector(".w").textContent = t("sum.changed", { n: edits.size });
  c.querySelector(".plus").textContent = a ? "+" + a : "";
  c.querySelector(".minus").textContent = r ? "−" + r : "";
  c.title = [...edits.keys()].join("\n");
  c.addEventListener("click", () => { ptab = "changes"; setPanel(true); drawPanel(); });
  return c;
}
// Steps (tool calls, thoughts) between two replies share one fold.
function group() {
  if (!turn) newTurn();
  if (!turn.group) {
    const g = el("details", "steps", "<summary></summary><div class='list'></div>");
    g.open = true;
    if (prefs.view === "expanded") g.querySelector("summary").style.display = "none";
    turn.group = add(g);
  }
  return turn.group;
}
// What comes next in the conversation stands after the steps so far, not inside their fold.
// (A step still under way keeps its place there: its answer goes to it.)
function closeTurnGroup() { if (turn) turn.group = null; }
// The steps of a turn in one line, by what they did: "ran 3 commands · read 5 times ·
// edited 2 times" (others counted as steps).
function stepsLine(g) {
  const c = { run: 0, read: 0, edit: 0, web: 0, mcp: 0, agent: 0, other: 0 };
  g.querySelectorAll(".list > details.tool").forEach((d) => {
    const k = d.classList.contains("agent") ? "agent" : d.dataset.k;
    c[k in c ? k : "other"]++;
  });
  const parts = Object.keys(c).filter((k) => c[k]).map((k) => t("sum." + k, { n: c[k] }));
  return parts.length ? parts.join(" · ") : t("chat.thinking"); // nothing done: only thoughts in it
}
function updateGroup() {
  if (!turn || !turn.group) return;
  turn.group.querySelector("summary").textContent = stepsLine(turn.group);
}
// The turn has ended (stopped, cut off, done): what comes next is not said into it. (A late
// answer of its last step still finds that.)
function turnOver() { if (turn) turn.over = true; }
function closeTurn(stats, step, on) {
  if (!turn) return;
  if (turn.lastTool && turn.lastTool !== step) turn.lastTool.classList.remove("live");
  if (turn.edits && turn.edits.size && !turn.cardDone) { turn.cardDone = true; add(changesCard(turn.edits)); }
  if (typeof cloudFilesChanged === "function") cloudFilesChanged();
  // A step whose end never came (the turn was stopped, the process ended) is no longer running.
  if (!on) {
    for (const d of stepCards.values()) d.classList.remove("run", "live");
    stepCards.clear();
  }
  if (prefs.view === "standard") {
    (sink || msgs).querySelectorAll("details.steps").forEach((g) => {
      if (g.dataset.closed || (on && g.querySelector(".live"))) return;
      g.dataset.closed = "1"; g.open = false;
      g.querySelector("summary").textContent = stepsLine(g) + (stats && stats.ms ? " · " + t("sum.took", { s: secs(stats.ms) }) : "");
    });
  }
  turn = null;
}
// Copy buttons, as in Claude's apps: one for a whole message (its markdown as written)
// and one on each code block.
function copyButton(get) {
  const b = el("button", "cpy", ""); b.type = "button"; b.title = t("msg.copy"); b.textContent = t("msg.copy");
  b.addEventListener("click", (e) => {
    e.stopPropagation();
    navigator.clipboard?.writeText(get()).then(() => { b.textContent = t("msg.copied"); setTimeout(() => { b.textContent = t("msg.copy"); }, 1500); }).catch(() => {});
  });
  return b;
}
// A long message of the user's shows its start, with a button to see it all.
function foldable(b) {
  const body = el("div", "fold", "");
  body.append(...[...b.childNodes].filter((n) => n.nodeType === 3));
  b.appendChild(body);
  b.classList.add("folded");
  const more = el("button", "unfold", ""); more.type = "button"; more.textContent = t("msg.more");
  more.addEventListener("click", () => { const f = b.classList.toggle("folded"); more.textContent = t(f ? "msg.more" : "msg.less"); });
  b.appendChild(more);
}
// Read a message aloud with the computer's own voices (nothing leaves the computer);
// the same button stops it. The voice follows the text: Chinese when it has Chinese
// characters, else the app's language.
let speaking = null;
function speakable(m) {
  if (!window.speechSynthesis || typeof SpeechSynthesisUtterance === "undefined") return;
  const b = el("button", "cpy whole spk", ""); b.type = "button"; b.textContent = t("msg.speak");
  b.addEventListener("click", () => {
    if (speaking?.btn === b) { speechSynthesis.cancel(); return; }
    speechSynthesis.cancel();
    const text = (m.dataset.raw || m.innerText).replace(/```[\s\S]*?```/g, " ").replace(/[*_`#>|~]/g, "").replace(/\[([^\]]+)\]\([^)]*\)/g, "$1");
    if (!text.trim()) return;
    const u = new SpeechSynthesisUtterance(text);
    u.lang = /[\u3040-\u30ff\u3400-\u9fff]/.test(text) ? "zh-CN" : ({ zh: "zh-CN", fr: "fr-FR", en: "en-US" })[prefs.lang] || "en-US";
    const want = u.lang.slice(0, 2);
    const v = speechSynthesis.getVoices().find((v) => v.lang.replace("_", "-").toLowerCase().startsWith(want) && v.localService) ||
      speechSynthesis.getVoices().find((v) => v.lang.replace("_", "-").toLowerCase().startsWith(want));
    if (v) u.voice = v;
    u.onend = u.onerror = () => { if (speaking?.btn === b) speaking = null; b.textContent = t("msg.speak"); };
    speaking = { btn: b }; b.textContent = t("msg.stop");
    speechSynthesis.speak(u);
  });
  m.appendChild(b);
}
function copyable(m) {
  m.querySelectorAll("pre").forEach((pre) => { pre.classList.add("hascpy"); pre.appendChild(copyButton(() => (pre.querySelector("code") || pre).innerText.replace(/\n?$/, "\n"))); });
  m.appendChild(copyButton(() => m.dataset.raw || m.innerText)).classList.add("whole");
}
// Where a rewind from the next user message resumes: Claude Code's id of the last
// message of the previous turn; null at the very start; undefined when not known.
let lastMark;
let rewindFrom = null; // { session, at } while the composer holds a message to redo
// `since` (ms): when that message was sent; the files can go back to how they were then.
// `kept`: the text is a rewrite taken up again; else it is the old message as it was.
function startRewind(session, at, text, since, focus = true, kept = false) {
  const n = since && typeof changesSince === "function" ? changesSince(session, since).length : 0;
  rewindFrom = { session, at, since, was: kept ? null : text };
  const i = E("input"); i.value = text; i.dispatchEvent(new Event("input")); if (focus) i.focus();
  E("rwfiles").hidden = E("rwonly").hidden = !n;
  E("rwfiles").querySelector("input").checked = true;
  E("rwfiles").querySelector("span").textContent = t("ckpt.also", { n });
  E("rewind").hidden = false;
}
function cancelRewind() { rewindFrom = null; E("rewind").hidden = true; }
/** Its conversation is left while an earlier message is being written anew: what was written is
 * kept there as that, not as a draft that would be added at the end of it, or sent elsewhere. */
function leaveRewind() {
  const r = rewindFrom; if (!r) return;
  if (typeof histLeave === "function") histLeave();
  cancelRewind();
  const i = E("input"), text = i.value.trim(); if (!text) return;
  if (r.was === null || text !== String(r.was).trim()) keepUnsent(draftFor, text, r, draftFor);
  i.value = ""; i.style.height = "auto"; keepDraft();
}
E("rwcancel").addEventListener("click", cancelRewind);
// Only the files go back; the conversation stays as it is.
E("rwonly").addEventListener("click", async () => {
  const r = rewindFrom, box = boxNow(); if (!r) return;
  if (await restoreSince(r.session, r.since) && box === boxNow() && rewindFrom === r) { cancelRewind(); E("input").value = ""; E("input").dispatchEvent(new Event("input")); }
});
// What the server writes to a conversation by itself, so that it goes on: it says so in the event
// before (`auto`, why), and it reads as a note of ours, not as the customer's words. The text is
// never judged: someone may well type the same.
const AUTO = ["tasks", "reset", "restart"];
let autoNext = null;
function autoNote(why, text) {
  const d = document.createElement("details"); d.className = "note";
  const s = document.createElement("summary"); s.textContent = t("auto." + why);
  const p = el("div", "autotext", ""); p.textContent = text;
  d.append(s, p); return d;
}
/** The owner's words in their bubble, the files named in them as chips. */
function saidIn(b, text) {
  const [body, files] = splitFiles(text);
  if (body) b.appendChild(document.createTextNode(body));
  if (files.length) b.appendChild(fileChips(files));
  b.dataset.raw = text;
  if (text.split("\n").length > 12 || text.length > 1200) foldable(b);
}
function render(kind, text) {
  // Claude Code's marker for a turn cut off earlier (kept in old histories): not shown.
  if ((kind === "error" || kind === "text") && /^\s*\[Request interrupted by user/.test(text || "")) return;
  if (!renderAt && current) idleFor = { id: current, at: Date.now(), said: false }; // said now: the hour counts from here
  const auto = kind === "user" ? autoNext : null;
  // (That the word itself could not be kept is told between the two.)
  if (kind !== "error" || !/^part of this conversation could not be saved on the server/.test(text)) autoNext = kind === "auto" && AUTO.includes(text) ? text : null;
  switch (kind) {
    case "user": {
      if (typeof cloudTurn === "function") cloudTurn();
      if (!sink) liveSince = renderAt ? renderAt * 1000 : Date.now(); // the working row counts from here
      // Said while a step is under way: what that answers still belongs to it, above.
      const on = !!turn && !turn.over;
      newTurn(on ? turn.lastTool : null, on); convStats.turns++;
      if (auto) { add(autoNote(auto, text)); return; }
      const b = add(el("div", "m user", ""));
      // Live, the images just sent show in the bubble; from history, a note says how many.
      if (sentImages.length && !sink && !renderAt) {
        const imgs = el("div", "imgs");
        sentImages.forEach((u) => { const i = document.createElement("img"); i.src = u; imgs.appendChild(i); });
        b.appendChild(imgs); sentImages = [];
      }
      if (text) {
        saidIn(b, text);
        copyable(b);
        // Start again from here: the text goes back into the composer; sending forks a
        // new conversation that remembers up to the end of the previous turn (`at`), as
        // Claude's apps do when a message is edited. Not where that point is unknown
        // (the first message of a page of older history).
        const at = lastMark, since = Math.floor((renderAt || Date.now() / 1000) * 1000);
        if (at !== undefined && current) {
          const sess = current;
          const ed = el("button", "cpy whole edit", ""); ed.type = "button"; ed.textContent = t("msg.redo");
          ed.addEventListener("click", () => startRewind(sess, at, text, since));
          b.appendChild(ed);
        }
      }
      else if (!b.childNodes.length) b.remove();
      return;
    }
    case "attach":
      if (!msgs.lastElementChild?.querySelector?.(".imgs")) add(el("div", "attachnote", escHtml(t("attach.note", { n: text }))));
      return;
    case "delta":
      if (!turn) newTurn();
      turn.group = null;
      if (!turn.streaming) { whoFor(); turn.streaming = add(el("div", "m ai", "")); }
      turn.streaming.dataset.raw = (turn.streaming.dataset.raw || "") + text;
      turn.streaming.innerHTML = md(turn.streaming.dataset.raw);
      keepBottom();
      return;
    case "text":
      if (!turn) newTurn();
      if (!turn.streaming) whoFor();
      const m = turn.streaming || add(el("div", "m ai", ""));
      m.innerHTML = md(text); m.dataset.raw = text; copyable(m); speakable(m);
      turn.streaming = null; turn.group = null;
      return;
    case "thinking_delta": {
      const g = group().querySelector(".list");
      if (!turn.thinking) {
        turn.thinking = el("details", "think", "<summary></summary><pre></pre>");
        turn.thinking.querySelector("summary").textContent = t("chat.thinking") + "…";
        g.appendChild(turn.thinking);
        markLive(turn.thinking);
      }
      const pre = turn.thinking.querySelector("pre");
      pre.textContent += text;
      return;
    }
    case "thinking": {
      const g = group().querySelector(".list");
      const d = turn.thinking || g.appendChild(el("details", "think", "<summary></summary><pre></pre>"));
      d.querySelector("pre").textContent = text;
      d.querySelector("summary").textContent = t("chat.thinking") + (prefs.view === "expanded" ? "：" + firstLine(text).slice(0, 120) : "");
      d.classList.remove("live");
      turn.thinking = null;
      return;
    }
    case "tool_call": {
      const d = el("details", "tool", "<summary></summary><pre></pre>");
      const tn = (text.match(/^([\w-]+)\(/) || [])[1] || "";
      d.dataset.k = /^fs_(read|list|search)$|^read_bytes$/.test(tn) ? "read" : /^fs_(edit|write)$/.test(tn) ? "edit"
        : /^(exec|job_)/.test(tn) ? "run" : /^browser_/.test(tn) ? "web" : (tn === "screen_capture" || /^desktop_/.test(tn)) ? "screen" : tn.includes("__") ? "mcp" : "";
      d.querySelector("summary").textContent = toolLine(text);
      if (/^fs_(edit|write)\(/.test(text) && !sink) {
        // Its diff, and the undo, are in the panel's Changes tab.
        const go = el("button", "seediff"); go.type = "button"; go.textContent = t("tool.seeDiff");
        go.addEventListener("click", (ev) => { ev.preventDefault(); ev.stopPropagation(); ptab = "changes"; setPanel(true); });
        d.querySelector("summary").appendChild(go);
      }
      d.querySelector("pre").textContent = text;
      group().querySelector(".list").appendChild(d);
      if (d.dataset.k === "edit") turn.writes = true;
      turn.lastTool = d; turn.steps++; convStats.steps++;
      markLive(d);
      updateGroup();
      keepBottom();
      return;
    }
    case "step": {
      let v = {}; try { v = JSON.parse(text); } catch {}
      if (typeof cloudStep === "function") cloudStep(v, renderAt);
      const d = stepCard(v);
      group().querySelector(".list").appendChild(d);
      if (v.id) stepCards.set(v.id, d);
      if (/^(Write|Edit|MultiEdit|NotebookEdit)$/.test(v.name || "")) { if (v.id) turn.asked.set(v.id, v); else noteEdit(v.path, v.added, v.removed); }
      turn.steps++; convStats.steps++;
      updateGroup();
      keepBottom();
      return;
    }
    case "step_done": {
      let v = {}; try { v = JSON.parse(text); } catch {}
      if (typeof cloudStepDone === "function") cloudStepDone(v, !renderAt);
      editDone(v);
      const d = stepCards.get(v.id);
      if (!d) return;
      stepCards.delete(v.id);
      stepEnd(d, v);
      keepBottom();
      return;
    }
    case "todos": {
      let v = {}; try { v = JSON.parse(text); } catch {}
      drawTodos(Array.isArray(v.todos) ? v.todos : []);
      return;
    }
    case "web_search": {
      let v = {}; try { v = JSON.parse(text); } catch {}
      const d = el("details", "tool", "<summary></summary>");
      d.dataset.k = "web";
      d.querySelector("summary").textContent = t("tool.webSearch", { q: v.query || "" });
      group().querySelector(".list").appendChild(d);
      turn.steps++; convStats.steps++;
      updateGroup();
      return;
    }
    // A subagent: one card among the steps, with what it says while it works and its answer.
    case "agent": {
      let a = {}; try { a = JSON.parse(text); } catch {}
      const d = el("details", "tool agent run", "<summary></summary><div class='alog'><pre class='aprompt'></pre></div>");
      d.querySelector("summary").textContent = t("agent.line", { d: a.description || a.type || "" });
      d.querySelector(".aprompt").textContent = a.prompt || "";
      group().querySelector(".list").appendChild(d);
      agentCards.set(a.id, d); turn.steps++; convStats.steps++;
      updateGroup();
      return;
    }
    case "guest": {
      // Another assistant called by name in this conversation (@ChatGPT …): its answer,
      // under its name; while it works, a line that opens its own conversation.
      let g = {}; try { g = JSON.parse(text); } catch {}
      closeTurn(); turn = null;
      let card = g.child && guestCards.get(g.child);
      if (!card) {
        card = add(el("div", "m ai guest", ""));
        if (g.child) guestCards.set(g.child, card);
      }
      card.textContent = "";
      card.appendChild(whoLine(g.agent || "", g.state === "running" ? t("guest.working") : ""));
      if (g.state === "done") {
        const body = el("div", "gbody", md(g.text || "")); card.appendChild(body);
        card.dataset.raw = g.text || ""; copyable(card); guestCards.delete(g.child);
      } else if (g.state === "failed") {
        card.appendChild(el("div", "note err", escHtml(serverText(g.error || "")))); guestCards.delete(g.child);
      }
      if (g.child && g.state !== "failed") {
        const o = el("button", "cpy whole gopen", ""); o.type = "button"; o.textContent = t("guest.open");
        o.addEventListener("click", () => openConv(g.child));
        card.appendChild(o);
      }
      card.classList.toggle("live", g.state === "running"); card.classList.remove("needs");
      guestNeeds();
      return;
    }
    case "agent_text": case "agent_done": {
      let a = {}; try { a = JSON.parse(text); } catch {}
      const d = agentCards.get(a.id);
      if (!d) return;
      const b = el("div", kind === "agent_done" ? "aresult" : "astep", md(a.text || ""));
      d.querySelector(".alog").appendChild(b);
      if (kind === "agent_done") { d.classList.remove("run"); if (a.error) d.classList.add("err"); agentCards.delete(a.id); }
      return;
    }
    case "tool_image": {
      // The picture a step looked at (read_bytes, a screenshot), shown under the step.
      let im = {}; try { im = JSON.parse(text); } catch {}
      if (turn && turn.lastTool && im.data) showToolImage(turn.lastTool, "data:" + im.media_type + ";base64," + im.data);
      return;
    }
    case "tool_result":
    case "tool_error":
      // A connection that dropped and came back is not the step's fault: say so plainly.
      if (kind === "tool_error" && /the device disconnected during this call/.test(text)) { kind = "tool_result"; text = serverText(text); }
      else if (kind === "tool_result" && turn && turn.writes) noteEdit(editedPath(text), 0, 0);
      // The history keeps no pictures: an image file is read again from this computer.
      if (turn && turn.lastTool && text === "[image]" && !turn.lastTool.dataset.img) localToolImage(turn.lastTool);
      if (turn && turn.lastTool) {
        turn.lastTool.querySelector("pre").textContent += "\n\n" + text;
        if (kind === "tool_error") turn.lastTool.classList.add("err");
        turn.lastTool.classList.remove("live");
        turn.lastTool = null;
      } else add(el("div", "note" + (kind === "tool_error" ? " err" : ""), escHtml(text)));
      return;
    case "stats": {
      let s = {}; try { s = JSON.parse(text); } catch {}
      const tokens = (s.input || 0) + (s.cache_write || 0) + (s.cache_read || 0) + (s.output || 0);
      convStats.tokens += tokens; convStats.cost += s.cost_usd || 0;
      convStats.up = (convStats.up || 0) + (s.input || 0) + (s.cache_write || 0) + (s.cache_read || 0); convStats.down = (convStats.down || 0) + (s.output || 0);
      if (s.context) {
        const was = convStats.context || 0; convStats.context = s.context; drawContext(s.context);
        // Said once per conversation, the first time the context passes the mark.
        if (s.context >= CTX_HIGH && was < CTX_HIGH) {
          const note = add(el("div", "note warn", escHtml(t("ctx.advice", { n: tk(s.context) })) + " "));
          if (!renderAt) note.appendChild(handoffButton());
        }
      }
      if (prefs.stats.enabled) {
        const v = { tokens: tk(tokens), time: s.ms ? secs(s.ms) : null, requests: s.requests, input: tk(s.input), output: tk(s.output),
                    cacheRead: tk(s.cache_read), cacheWrite: tk(s.cache_write), cost: usd(s.cost_usd) };
        const parts = STAT_FIELDS.filter((f) => prefs.stats.fields[f] && v[f] != null).map((f) => t("stat." + f) + " " + v[f]);
        if (parts.length) add(el("div", "statsline", escHtml(parts.join(" · "))));
      }
      closeTurn(s);
      drawBar();
      if (handoff && !renderAt) finishHandoff();
      return;
    }
    case "question": case "plan": case "approve": renderCard(kind, text); return;
    case "file": {
      // A finished file Claude hands over (C2 Cloud): its name, its size, and the button that fetches it.
      let v = {}; try { v = JSON.parse(text); } catch {}
      if (!v.path) return;
      closeTurnGroup();
      const c = el("div", "filecard", FILE_IC + "<span class='fc'><span class='nm'></span><span class='sub'></span></span>");
      c.querySelector(".nm").textContent = v.name || v.path;
      c.querySelector(".sub").textContent = [sz(v.size), v.note].filter(Boolean).join(" · ");
      c.title = v.path;
      c.appendChild(dlButton(v.path));
      add(c); keepBottom();
      if (typeof handedFiles !== "undefined" && current) { handedFiles.push({ conv: current, path: v.path, at: renderAt ? renderAt * 1000 : Date.now(), root: renderAt ? "" : filesRoot() }); if (handedFiles.length > 400) handedFiles.shift(); }
      return;
    }
    case "answer": closeCard(text); return;
    // The steps after it come below it, in a fold of their own: in the one before it, the notes of a
    // long task piled up under all its steps. (A step still at work keeps its place, and its end.)
    case "compaction": if (turn) turn.group = null; add(el("div", "note", escHtml(t("chat.compacted")))); return;
    case "notes_sync": {
      // AGENTS.md / CLAUDE.md made the same on the computer and in the cloud.
      let v = {}; try { v = JSON.parse(text); } catch {}
      const key = { to_cloud: "notes.toCloud", to_computer: "notes.toComputer", conflict: "notes.conflict", failed: "notes.failed" }[v.kind];
      if (key) add(el("div", "note" + (v.kind === "failed" || v.kind === "conflict" ? " err" : ""), escHtml(t(key, { f: v.name || "", c: (v.name || "").replace(".md", ".cloud.md"), e: v.error || "" }))));
      return;
    }
    case "mark": lastMark = text; return;
    case "mcp_off": {
      // A local MCP server that is not running (its editor is closed): once per run of the app.
      let v = {}; try { v = JSON.parse(text); } catch {}
      const n = v.server || "?";
      if (sink || mcpOffSaid.has(n)) return;
      mcpOffSaid.add(n);
      const d = add(el("div", "note", escHtml(t("mcp.off", { n }))));
      d.title = String(v.error || "");
      return;
    }
    // The model the server chose for a request that named none.
    case "auto_model":
      if (text === "haiku") add(el("div", "note", escHtml(t("auto.haiku"))));
      // Fable asked for, but the subscription does not cover it now: the server uses the
      // default model rather than paid usage credits (a message refused is sent again).
      if (text === "fable_off") add(el("div", "note", escHtml(t("auto.fableOff"))));
      if (text === "fable_refused") add(el("div", "note", escHtml(t("auto.fableRefused"))));
      return;
    // The limit per task, reached: the turn was stopped and one click goes on. No sums
    // here (the console has them), and nothing as the limit nears: the employee should
    // not work watching a meter.
    case "turn_warn": return;
    case "turn_cap": {
      turnOver();
      const n = add(el("div", "note", escHtml(t("cap.stop"))));
      if (!sink) {
        const b = el("button", "ghost small retry", ""); b.type = "button"; b.textContent = t("cap.go");
        b.addEventListener("click", () => { b.remove(); const i = E("input"); i.value = t("cap.goText"); sendMsg(); });
        n.appendChild(b);
      }
      return;
    }
    // A server update cut the turn off: it continues by itself once the server is back.
    // Stop (or any message) cancels that.
    case "restarted": {
      turnOver();
      const n = add(el("div", "note", escHtml(t("restart.note"))));
      const turn = resumeTurn; resumeTurn = "";
      if (!sink && current) n.appendChild(resumeOff(current, n, turn));
      return;
    }
    // Said right before either of the two: the turn that is to go on.
    case "resume_turn": resumeTurn = text; return;
    // The Claude limit stopped it: the server sends "continue" once it resets. Stop
    // (or any message) cancels that.
    case "resume_at": {
      turnOver();
      const at = new Date(+text * 1000);
      const same = at.toDateString() === new Date().toDateString();
      const ts = same ? at.toLocaleTimeString(locale(), { hour: "2-digit", minute: "2-digit" }) : at.toLocaleString(locale(), { weekday: "short", hour: "2-digit", minute: "2-digit" });
      const n = add(el("div", "note", escHtml(t("resume.at", { t: ts }))));
      const turn = resumeTurn; resumeTurn = "";
      if (!sink && current) n.appendChild(resumeOff(current, n, turn));
      return;
    }
    case "error": case "budget": case "locked": {
      turnOver();
      errorNote(text, kind === "error" && !sink);
      return;
    }
    default: return;
  }
}
function drawBar() {
  const on = prefs.sessionBar.enabled && current;
  E("sessionbar").classList.toggle("show", !!on);
  if (!on) return;
  const v = { turns: convStats.turns, steps: convStats.steps, tokens: tk(convStats.tokens), cost: usd(convStats.cost) };
  E("sessionbar").textContent = BAR_FIELDS.filter((f) => prefs.sessionBar.fields[f]).map((f) => t("stat." + f) + " " + v[f]).join(" · ");
}
// While the open conversation works: the step under way pulses, and a row under the
// last message counts the time, so a long silent step still shows that work goes on.
let live = null, liveSince = 0, liveTimer = null;
function markLive(node) {
  if (sink) return;
  msgs.querySelectorAll(".live").forEach((n) => n !== node && n.classList.remove("live"));
  node.classList.add("live");
}
function placeLive() {
  if (startBox) {
    if (msgs.lastElementChild !== (live || startBox) || (live && live.previousElementSibling !== startBox)) msgs.appendChild(startBox);
    const n = startBox.querySelector(".starting"); if (n) n.hidden = !!live; // said once: by the working row when it is there
  }
  if (live && msgs.lastElementChild !== live) msgs.appendChild(live);
}
// A message can wait minutes for its assistant to start (a long conversation is read again first).
// Until the assistant has it, it is in no history: the server says what waits, in one piece, live
// (`starting`) and with the history (so_far). Shown after everything else, for as long as it says so.
const starts = new Map(); // conversation → { on, words, at, agent, mine: said by this app alone, before the server did }
let startBox = null, echoNode = null; // (echoNode: the bubble of `echoText`)
function startSaid(session, on, words) {
  const was = starts.get(session);
  if (on || words.length) starts.set(session, { on, words, at: (was && was.on && was.at) || Date.now(), agent: was && was.agent });
  else starts.delete(session);
  if (session !== current) return;
  // The first message of a new conversation, given back before the assistant had it.
  if (echoText != null && was && was.words.includes(echoText) && !words.includes(echoText)) { echoNode?.remove(); echoText = echoNode = null; closeTurn(); }
  drawStart(); drawOnItsWay();
}
/** The assistant has these words now, alone or together with those that waited behind them
 * (flow.rs, let_go): what is drawn from here on is the real one. */
function startHeard(session, text) {
  const s = starts.get(session); if (!s) return;
  const words = s.words.slice(); let all = "";
  for (let i = 0; i < words.length; i++) {
    if (words[i]) all += (all ? "\n\n" : "") + words[i];
    if (all === text) { words.splice(0, i + 1); break; }
  }
  if (words.length) starts.set(session, { ...s, on: false, words }); else starts.delete(session);
}
function drawStart() {
  startBox?.remove(); startBox = null;
  const s = starts.get(current); if (!s) { tickLive(); return; }
  const words = s.words.slice(), i = echoText == null ? -1 : words.indexOf(echoText);
  if (i >= 0) words.splice(i, 1); // its bubble is there already
  if (s.on || words.length) {
    startBox = el("div", "startbox", "");
    for (const x of words) saidIn(startBox.appendChild(el("div", "m user", "")), x || "📎");
    if (s.on) startBox.appendChild(el("div", "note starting", escHtml(t("chat.starting", { n: agentShown() }))));
    E("chatview").classList.remove("fresh"); msgs.querySelector(".empty")?.remove();
  }
  if (s.on) liveSince = s.at;
  tickLive(); placeLive(); keepBottom();
}
// "Claude is working…", or ChatGPT, or Gemini: whoever works in the open conversation.
// (A new conversation that is still waited for: the one its message went to. The choice for the next one is back at Claude.)
const agentShown = () => (typeof convAgent === "function" ? agentName((!current && newFor && (sentLog.get(newFor) || {}).agent) || convAgent()) : "Claude");
const workingText = () => t((starts.get(current) || {}).on ? "chat.starting" : "chat.working", { n: agentShown() });
function tickLive() {
  if (live) live.querySelector(".t").textContent = workingText() + " " + secs(Math.floor((Date.now() - liveSince) / 1000) * 1000).replace(/\.0s$/, "s");
}
function setWorking(on) {
  if (on && !live) {
    live = el("div", "liverow", "<span class='dots'><i></i><i></i><i></i></span><span class='t'></span>");
    const s = starts.get(current); liveSince = (s && s.on && s.at) || (turn && turn.started) || Date.now();
    tickLive(); liveTimer = setInterval(tickLive, 1000);
    msgs.querySelector(".empty")?.remove();
    placeLive();
    keepBottom();
  } else if (!on && live) {
    clearInterval(liveTimer); liveTimer = null; live.remove(); live = null;
    // ChatGPT or Gemini finished: how much of the plan is used now (the server asks it).
    if (typeof convAgent === "function" && convAgent() !== "claude" && typeof agentsRefresh === "function") agentsRefresh();
    msgs.querySelectorAll(".live").forEach((n) => n.classList.remove("live"));
    placeLive();
  }
  E("working").textContent = workingText();
  E("working").classList.toggle("show", on);
  E("halt").disabled = !on;
  E("halt").classList.toggle("show", on);
  E("send").classList.toggle("hide", on);
}
// Sidebar: the employee's own conversations, then each shared project's, foldable;
// the search box filters both.
let filter = "", closedGroups = new Set(), doneNew = new Set();
// More than one assistant on offer: each conversation shows its assistant's mark.
const multiAgent = () => typeof agentsOn === "function" && agentsOn();
function convRow(c) {
  const waiting = c.waiting || leadNeeds(c.id), runs = c.running || leadRuns(c.id); // its steps speak through it
  const own = !c.project_id; // a shared project's conversations are not one person's to put away
  const busy = typeof moving !== "undefined" && (c.id === moving || c.id === returning);
  const d = el("div", "conv" + (c.id === current ? " cur" : "") + (c.archived ? " arc" : "") + (c.local ? " local" : "") + (busy ? " moving" : ""),
    "<span class='t'></span>" + (waiting ? "<span class='needs'></span>" : runs ? "<span class='run'></span>" : doneNew.has(c.id) ? "<span class='fresh'>✓</span>" : "") + (c.local || busy ? "<span class='loc'></span>" : "") + (c.agent && !multiAgent() ? "<span class='agtag'></span>" : "") + (own ? "<button class='more' type='button'>⋯</button>" : ""));
  d.querySelector(".t").textContent = c.title || t("conv.untitled");
  if (multiAgent()) d.prepend(avatar(c.agent || "claude", true));
  else if (c.agent) d.querySelector(".agtag").textContent = typeof agentName === "function" ? agentName(c.agent) : c.agent;
  if (waiting) d.querySelector(".needs").textContent = t("conv.needs." + waiting);
  leadFolder(d, c);
  d.title = (c.folder ? baseName(c.folder) + " · " : "") + new Date(c.updated_at * 1000).toLocaleString() + (c.device ? " · " + t("conv.on", { d: c.device }) : "") + (c.local ? " · " + t("local.mark") : "");
  if (filter && hitsFor === filter && hits[c.id]) d.appendChild(el("small", "snip", escHtml(hits[c.id])));
  d.addEventListener("click", () => { closeSettings(); openConv(c.id); });
  if (own) {
    const menu = (ev) => { ev.preventDefault(); ev.stopPropagation(); convMenu(c, ev.clientX, ev.clientY); };
    d.querySelector(".more").addEventListener("click", menu);
    d.addEventListener("contextmenu", menu);
  }
  return d;
}
// A conversation's menu: export, archive (or restore) and delete.
function convMenu(c, x, y) {
  closeConvMenu();
  const m = el("div", "cmenu", "");
  const item = (label, cls, fn) => { const i = el("div", cls, ""); i.textContent = label; i.addEventListener("click", (e) => { e.stopPropagation(); closeConvMenu(); fn(); }); m.appendChild(i); };
  const place = () => { document.body.appendChild(m); m.style.left = Math.min(x, innerWidth - m.offsetWidth - 8) + "px"; m.style.top = Math.min(y, innerHeight - m.offsetHeight - 8) + "px"; };
  if (c.local) {
    // Kept on this computer: it can be exported, go back to the server, or be deleted here, where the only copy is.
    // Its title, archive and category are the server's to keep (organize.js).
    if (canOrganize(c)) {
      item(t("conv.rename"), "", () => renameConv(c));
      item(t("cat.move"), "", () => sortMenu(c, x, y));
    }
    item(t("export.menu"), "", () => exportConv(c.id));
    item(t("local.sendBack"), "", async () => { if (online) { await ensureOnServer(c.id); if (c.id === current) openConv(c.id); } else tell(t("err.notConnected")); });
    if (canOrganize(c)) item(t(c.archived ? "conv.unarchive" : "conv.archive"), "", () => archiveConv(c));
    item(t("conv.delete"), "bad", async () => {
      if (!(await askConfirm(t("local.deleteAsk", { n: c.title || t("conv.untitled") }), t("conv.deleteBtn"), true))) return;
      await deleteLocal(c);
    });
    return place();
  }
  if (cloudOn() && !c.running) item(t("local.moveHere"), "", () => moveConv(c.id, "hand"));
  item(t("conv.rename"), "", () => renameConv(c));
  if (organized()) item(t("cat.move"), "", () => sortMenu(c, x, y));
  item(t("export.menu"), "", () => exportConv(c.id));
  if (cloudOn()) item(t("share.menu"), "", () => invoke("control", { msg: { t: "chat_share", session: c.id, on: true } }).catch(() => {}));
  const pinned = prefs.pinned.includes(c.id);
  item(t(pinned ? "conv.unpin" : "conv.pin"), "", () => {
    prefs.pinned = pinned ? prefs.pinned.filter((x) => x !== c.id) : [c.id, ...prefs.pinned];
    savePrefs(); drawList();
  });
  item(t(c.archived ? "conv.unarchive" : "conv.archive"), "", () => archiveConv(c));
  item(t("conv.delete"), "bad", async () => {
    if (c.running) return tell(t("conv.deleteRunning"));
    if (!(await askConfirm(t("conv.deleteAsk", { n: c.title || t("conv.untitled") }), t("conv.deleteBtn"), true))) return;
    if (await orgSend({ t: "chat_delete", session: c.id }) && c.id === current) newConversation();
  });
  document.body.appendChild(m);
  m.style.left = Math.min(x, innerWidth - m.offsetWidth - 8) + "px";
  m.style.top = Math.min(y, innerHeight - m.offsetHeight - 8) + "px";
}
function closeConvMenu() { document.querySelectorAll(".cmenu").forEach((m) => m.remove()); }
document.addEventListener("click", closeConvMenu);
document.addEventListener("keydown", (e) => { if (e.key === "Escape") closeConvMenu(); });
let showArchived = false;
E("arcsec").addEventListener("click", () => { showArchived = !showArchived; drawList(); });
// What the side bar lists: the server's conversations, and those kept only on this computer.
const listed = () => (typeof allConvs === "function" ? allConvs() : sessions);
// Projects (after Pi Studio): the folders the conversations work in, and the cloud,
// each with its count; one picked shows only its conversations.
function projOf(c) {
  if (cloudOn() && !c.local && !c.on_computer) return "cloud";
  return c.folder || "";
}
function drawProjects(all) {
  E("projhead").hidden = E("projpick").hidden = prefs.projList === false;
  if (prefs.projList === false) { prefs.proj = ""; return; }
  const counts = new Map();
  for (const c of all) { const k = projOf(c); counts.set(k, (counts.get(k) || 0) + 1); }
  const box = E("projpick"); box.replaceChildren();
  const pick = prefs.proj || "";
  if (pick && !counts.has(pick)) prefs.proj = "";
  E("projn").textContent = counts.size ? String(counts.size) : "";
  const item = (key, label, n, icon) => {
    const b = el("button", "proj" + ((prefs.proj || "") === key ? " cur" : ""), `<span class='pi'>${icon}</span><span class='t'></span><span class='n'></span>`);
    b.type = "button"; b.querySelector(".t").textContent = label; b.querySelector(".n").textContent = n;
    b.title = key && key !== "cloud" ? key : label;
    b.addEventListener("click", () => { prefs.proj = (prefs.proj || "") === key ? "" : key; savePrefs(); drawList(); });
    box.appendChild(b);
  };
  item("", t("proj.all"), all.length, "◎");
  const keys = [...counts.keys()].sort((x, y) => (x === "cloud" ? -1 : y === "cloud" ? 1 : baseName(x || "~").localeCompare(baseName(y || "~"))));
  for (const k of keys) item(k, k === "cloud" ? t("proj.cloud") : k ? baseName(k) : t("proj.none"), counts.get(k), k === "cloud" ? "☁" : "▢");
}
function drawList() {
  drawTabs();
  const rows = leadFold(listed());
  const every = rows.filter((c) => !c.archived && !c.project_id);
  drawProjects(every);
  drawCategories(every);
  const inProj = (c) => !prefs.proj || projOf(c) === prefs.proj;
  const found = (c) => (c.title || "").toLowerCase().includes(filter) || (hitsFor === filter && hits[c.id]);
  const matching = rows.filter((c) => inProj(c) && inCategory(c) && (!filter || found(c) || leadSteps(c.id).some(found)));
  const put = (box, c) => leadPut(box, c, filter ? found : null);
  const shown = matching.filter((c) => !c.archived);
  const mine = shown.filter((c) => !c.project_id);
  const box = E("convlist");
  box.innerHTML = mine.length ? "" : `<div class='hint' style='padding:4px 10px'>${escHtml(t(filter ? "side.noMatch" : "conv.none"))}</div>`;
  // Grouped by when they were last used, newest first.
  const day0 = new Date(); day0.setHours(0, 0, 0, 0);
  const t0 = day0.getTime() / 1000, D = 86400;
  const when = (c) => c.updated_at >= t0 ? "today" : c.updated_at >= t0 - D ? "yesterday" : c.updated_at >= t0 - 7 * D ? "week" : c.updated_at >= t0 - 30 * D ? "month" : "older";
  // Pinned ones on top, in the order they were pinned; then by day.
  const pins = prefs.pinned.map((id) => mine.find((c) => c.id === id)).filter(Boolean);
  if (pins.length) {
    box.appendChild(el("div", "day", escHtml(t("side.pinned"))));
    pins.forEach((c) => put(box, c));
  }
  const byDay = new Map();
  for (const c of [...mine].filter((c) => !pins.includes(c)).sort((a, b) => b.updated_at - a.updated_at)) {
    const k = when(c);
    if (!byDay.has(k)) byDay.set(k, []);
    byDay.get(k).push(c);
  }
  for (const [k, items] of byDay) {
    box.appendChild(el("div", "day", escHtml(t("side." + k))));
    items.forEach((c) => put(box, c));
  }
  const groups = new Map();
  for (const c of shown.filter((c) => c.project_id)) {
    if (!groups.has(c.project_id)) groups.set(c.project_id, { name: c.project || c.project_id, items: [] });
    groups.get(c.project_id).items.push(c);
  }
  const pl = E("projlist"); pl.innerHTML = "";
  E("projsec").hidden = groups.size === 0;
  for (const [id, g] of groups) {
    const box = el("div", "group" + (closedGroups.has(id) ? " closed" : ""), "<div class='ghead'><span class='caret'></span><span class='t'></span></div><div class='gbody'></div>");
    box.querySelector(".caret").textContent = closedGroups.has(id) ? "▸" : "▾";
    box.querySelector(".ghead .t").textContent = "★ " + g.name;
    box.querySelector(".ghead").addEventListener("click", () => { closedGroups.has(id) ? closedGroups.delete(id) : closedGroups.add(id); drawList(); });
    g.items.forEach((c) => put(box.querySelector(".gbody"), c));
    pl.appendChild(box);
  }
  // The archive: folded away at the bottom, opened by its heading.
  const arc = matching.filter((c) => c.archived);
  E("arcsec").hidden = arc.length === 0;
  E("arcn").textContent = arc.length ? ` (${arc.length})` : "";
  E("arcsec").querySelector(".caret").textContent = showArchived ? "▾" : "▸";
  const al = E("arclist"); al.innerHTML = ""; al.hidden = !showArchived;
  if (showArchived) arc.forEach((c) => put(al, c));
  try { drawPlaceChip(); } catch {} // (defined further down: not yet at the very first draw)
  const cur = listed().find((c) => c.id === current);
  setWorking(!!(cur && cur.running));
  E("convtitle").textContent = cur ? cur.title || t("conv.untitled") : t("conv.newShort");
  drawTitle(cur);
  E("exportbtn").hidden = !cur; E("stepsbtn").hidden = !cur;
  E("convmeta").textContent = cur ? [cur.project ? "★ " + cur.project : "", cur.device ? t("conv.on", { d: cur.device }) : ""].filter(Boolean).join(" · ") : "";
  drawFolder();
}
E("convtitle").addEventListener("click", titlePressed);
E("convtitle").addEventListener("keydown", (e) => { if (e.key === "Enter" || e.key === " ") { e.preventDefault(); titlePressed(); } });
E("catnew").addEventListener("click", () => newCategory());
E("searchbtn").addEventListener("click", () => { const s = E("convsearch"); s.hidden = !s.hidden; if (!s.hidden) s.focus(); else { s.value = ""; filter = ""; drawList(); } });
let hits = {}, hitsFor = "", hitTimer = null; // session id -> snippet, for the search box's text
// The server searches what it holds; the conversations kept on this computer are searched
// here (offline too), and both answers for the same text make one set of hits.
let localHits = { q: "", map: {} };
async function searchLocal(q) {
  const who = () => (typeof localAccount === "function" ? localAccount() : ""), account = who(), turn = acctTurn;
  const found = account ? await invoke("conv_search", { account, q }).catch(() => []) : [];
  if (q !== filter || turn !== acctTurn || account !== who()) return; // the same words, asked for by another account
  localHits = { q, map: {} };
  for (const h of found) localHits.map[h.id] = h.snippet;
  if (hitsFor !== q) { hits = {}; hitsFor = q; }
  Object.assign(hits, localHits.map);
  drawList();
}
function onHits(v) {
  if (!filter || v.q !== filter) return;
  hits = {}; for (const h of v.hits) hits[h.session] = h.snippet;
  if (localHits.q === v.q) Object.assign(hits, localHits.map);
  hitsFor = v.q; drawList();
}
/** Another account: what was searched for and found is the former one's, and so is what a problem
 *  report would carry. */
function searchForget() {
  clearTimeout(hitTimer); filter = ""; hits = {}; hitsFor = ""; localHits = { q: "", map: {} };
  E("convsearch").value = "";
  recent.length = logLines.length = 0;
}
E("convsearch").addEventListener("input", () => {
  filter = E("convsearch").value.trim().toLowerCase();
  clearTimeout(hitTimer);
  if (filter.length < 2) { hits = {}; hitsFor = ""; }
  else hitTimer = setTimeout(() => {
    if (typeof localConvs !== "undefined" && localConvs.length) searchLocal(filter);
    if (online) invoke("control", { msg: { t: "chat_search", q: filter } }).catch(() => {});
  }, 250);
  drawList();
});
E("collapse").addEventListener("click", () => { E("side").classList.add("hidden"); E("expand").hidden = !E("rail").hidden; drawRail(); });
E("expand").addEventListener("click", () => { E("side").classList.remove("hidden"); E("expand").hidden = true; drawRail(); });
// The rail (after Pi Studio): conversations, files, search, plugins; settings and the
// sidebar's fold at the bottom. It stays when the sidebar is folded.
function sideShown(on) {
  E("side").classList.toggle("hidden", !on); E("expand").hidden = on || !E("rail").hidden; drawRail();
}
function drawRail() {
  const r = E("rail"); r.hidden = prefs.rail === false;
  document.body.classList.toggle("withrail", !r.hidden);
  if (!r.hidden) E("expand").hidden = true;
  else E("expand").hidden = !E("side").classList.contains("hidden");
  const folded = E("side").classList.contains("hidden");
  E("r-side").querySelector("path").setAttribute("d", folded ? "M9.5 6l6 6-6 6" : "M14.5 6l-6 6 6 6");
  E("r-side").title = t(folded ? "side.expand" : "side.collapse");
  E("r-chats").classList.toggle("on", !folded && !settingsOpen);
  E("r-settings").classList.toggle("on", !!settingsOpen);
}
E("r-chats").addEventListener("click", () => { if (settingsOpen) closeSettings(); sideShown(true); });
E("r-files").addEventListener("click", () => { ptab = "files"; setPanel(true); drawPanel(); });
E("r-search").addEventListener("click", () => { sideShown(true); const s = E("convsearch"); s.hidden = false; s.focus(); });
E("r-plugins").addEventListener("click", () => openSettings(cloudOn() ? "plugins" : "mcp"));
E("r-settings").addEventListener("click", () => { settingsOpen ? closeSettings() : openSettings(); drawRail(); });
E("r-side").addEventListener("click", () => sideShown(E("side").classList.contains("hidden")));
setTimeout(drawRail); // after the settings' state below is declared
E("newconv2").addEventListener("click", () => newConversation());
// Project folders: each conversation works in one of the folders the owner added here;
// the chip by the message box shows it and switches it (for a new conversation, or
// for this one from its next message). The device accepts only folders on this list.
// Which folder is the shown one: place.js.
const baseName = (p) => (p || "").replace(/[\\/]+$/, "").split(/[\\/]/).pop() || p;
function syncFolders() {
  const all = [...new Set([...prefs.folders, activeConn().root || ownFolder, activeConn().startedAt].filter(Boolean))];
  invoke("set_folders", { folders: all }).catch(() => {});
}
function drawFolder() {
  const f = shownFolder();
  E("foldername").textContent = f ? baseName(f) : t("folder.none");
  E("folderchip").title = f || t("folder.none");
  if (typeof panelSync === "function") panelSync();
  if (typeof drawPlanChip === "function") drawPlanChip();
}
function useFolder(path) {
  prefs.folders = [path, ...prefs.folders.filter((x) => x !== path)].slice(0, 12);
  if (current) pendingFolder = path; else { prefs.lastFolder = path; prefs.noFolder = false; }
  savePrefs(); syncFolders(); drawFolder();
}
async function pickFolder() {
  const box = boxNow();
  try { const p = await invoke("pick_folder"); if (p && box === boxNow()) useFolder(p); } catch (err) { line("folder: " + err); }
}
// ---- moving to a new computer -------------------------------------------------------
function showTransfer(text, title = "move.codeTitle", steps = "move.steps") {
  let v = {}; try { v = JSON.parse(text); } catch {}
  document.querySelector(".dlgback")?.remove();
  const until = v.until ? new Date(v.until * 1000).toLocaleTimeString([], { hour: "2-digit", minute: "2-digit" }) : "";
  const back = el("div", "dlgback", `<div class="dlg"><b></b><div class="movecode"></div><div class="hint"></div>
    <div class="row"><span class="grow"></span><button type="button" class="ghost"></button><button type="button" class="primary">OK</button></div></div>`);
  back.querySelector("b").textContent = t(title);
  back.querySelector(".movecode").textContent = v.code || "";
  back.querySelector(".hint").textContent = t(steps, { t: until });
  const [copy, ok] = back.querySelectorAll("button");
  copy.textContent = t("move.copy");
  copy.addEventListener("click", () => navigator.clipboard?.writeText(v.code || "").then(() => { copy.textContent = t("move.copied"); }).catch(() => {}));
  ok.addEventListener("click", () => back.remove());
  document.body.appendChild(back);
}

// The phone version's pairing code as a QR code (the server draws it), good for ten
// minutes; the link is there too for a phone that cannot scan.
function showPhonePair(text) {
  let v = {}; try { v = JSON.parse(text); } catch {}
  document.querySelector(".dlgback")?.remove();
  const until = v.expires_at ? new Date(v.expires_at * 1000).toLocaleTimeString([], { hour: "2-digit", minute: "2-digit" }) : "";
  const back = el("div", "dlgback", `<div class="dlg"><b></b><div class="phoneqr"></div><div class="hint"></div>
    <div class="row"><span class="grow"></span><button type="button" class="ghost"></button><button type="button" class="primary">OK</button></div></div>`);
  back.querySelector("b").textContent = t("phone.title");
  back.querySelector(".phoneqr").innerHTML = String(v.svg || "").replace(/^<\?xml[^>]*>\s*/, "");
  back.querySelector(".hint").textContent = t("phone.steps", { t: until });
  const [copy, ok] = back.querySelectorAll("button");
  copy.textContent = t("phone.copy");
  copy.addEventListener("click", () => navigator.clipboard?.writeText(v.url || "").then(() => { copy.textContent = t("move.copied"); }).catch(() => {}));
  ok.addEventListener("click", () => back.remove());
  document.body.appendChild(back);
}

// How `c2ly-client`, which comes with the app, is typed on this computer. An older app has none
// beside it (the plain name then), and one opened where it was downloaded has no lasting place.
async function clientCommand() {
  const r = await invoke("client_command").catch(() => null);
  return r?.move ? { why: t("comp.moveFirst") } : r?.error ? { why: t("comp.failed", { err: r.error }) } : { cmd: r?.cmd || "c2ly-client" };
}

/** What `pair` is given: the code with where it is good for. A server that does not know its own
 *  address gives the bare code: the address is then that of the connection it was asked for on
 *  (`at`; null when that is not known). Null: nothing can be said for certain. */
function pairWith(v, at) {
  const whole = v.text ? parseInvite(v.text) : at && { u: at.url, p: at.pin || null, c: v.code };
  if (!whole) return v.text || null;
  // The second way in, unless the server named it itself.
  if (whole.a || !at || at.url !== whole.u || !/^wss?:\/\//.test(at.alt)) { if (v.text) return v.text; }
  else whole.a = at.alt;
  return "c2ly1." + btoa(String.fromCharCode(...new TextEncoder().encode(JSON.stringify(whole)))).replace(/\+/g, "-").replace(/\//g, "_").replace(/=+$/, "");
}

/** A command to copy: the line itself, and its button. */
function commandLine(cmd) {
  const line = el("div", "cmdline", "<code></code>"), copy = el("button", "ghost small"); copy.type = "button";
  line.querySelector("code").textContent = cmd;
  copy.textContent = t("comp.copyCmd");
  copy.addEventListener("click", () => navigator.clipboard?.writeText(cmd).then(() => { copy.textContent = t("move.copied"); }).catch(() => {}));
  line.appendChild(copy);
  return line;
}

// One-time terminal companion pairing code (valid 10 min, never logged).
async function showCompanionPair(text) {
  let v = {}; try { v = JSON.parse(text); } catch {}
  const at = pairAt, { cmd: me, why } = await clientCommand();
  // Asked for on a connection that is not the one in use any more: it is not to be mistaken for this one's.
  const code = at === lineAt ? pairWith(v, at) : null;
  document.querySelector(".dlgback")?.remove();
  const until = v.until ? new Date(v.until * 1000).toLocaleTimeString([], { hour: "2-digit", minute: "2-digit" }) : "";
  const back = el("div", "dlgback", `<div class="dlg"><b></b><div class="hint"></div>
    <div class="row"><span class="grow"></span><button type="button" class="primary">OK</button></div></div>`);
  back.querySelector("b").textContent = t("comp.codeTitle");
  const say = back.querySelector(".hint"), row = back.querySelector(".row");
  if (me && !code) say.textContent = t("comp.again");
  else if (me) {
    say.textContent = t("comp.steps", { t: until }) + (/Windows/.test(navigator.userAgent) ? " " + t("comp.powershell") : "");
    row.before(commandLine(me + " pair " + code), el("div", "hint", escHtml(t("comp.then"))), commandLine(me + " term"));
  } else say.textContent = why;
  row.querySelector("button").addEventListener("click", () => { back.remove(); send({ t: "companion_list" }); });
  document.body.appendChild(back);
}

// ---- problem reports ---------------------------------------------------------------
let reportDlg = null;
// The app's own dialogs: the webview's prompt() does nothing in Tauri, and alert()
// and confirm() look foreign. Each returns a promise, as the natives would block.
function dialog(title, body, buttons) {
  document.querySelector(".dlgback")?.remove();
  const back = el("div", "dlgback", `<div class="dlg"><b></b><div class="dlgbody"></div><div class="row"><span class="grow"></span></div></div>`);
  back.querySelector("b").textContent = title;
  if (body) back.querySelector(".dlgbody").append(body);
  return new Promise((res) => {
    const row = back.querySelector(".row");
    // Asked of one account, it is not answered for another (it may be to delete something).
    const acct = acctTurn, close = (v) => { back.remove(); res(acct === acctTurn ? v : null); };
    for (const [label, cls, value] of buttons) {
      const b = el("button", cls, ""); b.type = "button"; b.textContent = label;
      b.addEventListener("click", () => close(value));
      row.appendChild(b);
    }
    back.addEventListener("keydown", (ev) => { if (ev.key === "Escape") close(null); });
    document.body.appendChild(back);
    (back.querySelector("input, textarea") || back.querySelector("button.primary") || back.querySelector("button")).focus();
  });
}
function askText(title, value) {
  const inp = el("input"); inp.type = "text"; inp.value = value || ""; inp.style.width = "100%";
  const p = dialog(title, inp, [[t("sw.cancel"), "ghost", null], [t("dlg.ok"), "primary", true]]);
  inp.addEventListener("keydown", (ev) => { if (ev.key === "Enter") { ev.preventDefault(); inp.closest(".dlg").querySelector("button.primary").click(); } });
  inp.select();
  return p.then((ok) => (ok ? inp.value : null));
}
const askConfirm = (text, okLabel, danger) => dialog(text, null, [[t("sw.cancel"), "ghost", false], [okLabel || t("dlg.ok"), danger ? "danger" : "primary", true]]).then(Boolean);
const tell = (text) => dialog(text, null, [[t("dlg.ok"), "primary", true]]);

async function reportDialog() {
  document.querySelector(".dlgback")?.remove();
  const back = el("div", "dlgback", `<div class="dlg"><b></b><div class="hint"></div><textarea rows="5"></textarea>
    <label class="row hint"><input type="checkbox" checked> <span></span></label><div class="dlgerr hint status-err"></div>
    <div class="row"><span class="grow"></span><button type="button" class="ghost"></button><button type="button" class="primary"></button></div></div>`);
  const area = back.querySelector("textarea"), box = back.querySelector("input"), err = back.querySelector(".dlgerr");
  const [cancel, go] = back.querySelectorAll("button");
  back.querySelector("b").textContent = t("report.title"); back.querySelector(".hint").textContent = t("report.hint");
  area.placeholder = t("report.ph"); back.querySelector("label span").textContent = t("report.withLog");
  cancel.textContent = t("sw.cancel"); go.textContent = t("report.send");
  const close = () => { back.remove(); reportDlg = null; };
  cancel.addEventListener("click", close);
  back.addEventListener("keydown", (ev) => { if (ev.key === "Escape") close(); });
  go.addEventListener("click", async () => {
    const text = area.value.trim();
    if (!text) { err.textContent = t("report.empty"); return; }
    if (!online) { err.textContent = t("cc.offline"); return; }
    go.disabled = true; err.textContent = "";
    let version = "";
    try { version = await window.__TAURI__.app.getVersion(); } catch {}
    const log = box.checked ? [
      `C2 Cloud ${version} · ${navigator.userAgent} · ${prefs.lang} · ${new Date().toISOString()}`,
      `state: ${E("statelabel").textContent} · conversation ${current || "(new)"} · folder ${shownFolder() ? "set" : "none"}`,
      "--- connection log ---", ...logLines.slice(-200),
      "--- recent events ---", ...recent,
    ].join("\n").slice(-350000) : "";
    invoke("control", { msg: { t: "report", text, log, version, os: navigator.userAgent } })
      .catch((e) => { err.textContent = serverText(String(e)); go.disabled = false; });
  });
  // (The line it went over is gone: what was written stays, to be sent again.)
  back.cut = (why) => { if (go.disabled) { go.disabled = false; err.textContent = why; } };
  document.body.appendChild(back); area.focus(); reportDlg = back;
}
function reportSent(n) {
  if (!reportDlg) return;
  reportDlg.querySelector(".dlg").innerHTML = `<b>${escHtml(t("report.thanks", { n }))}</b><div class="hint">${escHtml(t("report.thanksHint"))}</div>
    <div class="row"><span class="grow"></span><button type="button" class="primary">OK</button></div>`;
  reportDlg.querySelector("button").addEventListener("click", () => { reportDlg.remove(); reportDlg = null; });
}

function closeMenu() { document.querySelector(".menu")?.remove(); }
E("folderchip").addEventListener("click", (ev) => {
  ev.stopPropagation();
  if (document.querySelector(".menu")) return closeMenu();
  const m = el("div", "menu");
  for (const f of prefs.folders) {
    const b = el("button", f === shownFolder() ? "cur" : ""); b.type = "button";
    b.innerHTML = "<span></span><small></small>";
    b.querySelector("span").textContent = "📁 " + baseName(f); b.querySelector("small").textContent = f;
    b.addEventListener("click", () => { closeMenu(); useFolder(f); });
    m.appendChild(b);
  }
  // A new conversation without a folder, as before any folder was added.
  if (!current && prefs.folders.length) {
    const none = el("button", newWithoutFolder() ? "cur" : ""); none.type = "button";
    none.innerHTML = "<span></span><small></small>";
    none.querySelector("span").textContent = "💬 " + t("folder.without"); none.querySelector("small").textContent = t("folder.withoutD");
    none.addEventListener("click", () => { closeMenu(); prefs.noFolder = true; savePrefs(); drawFolder(); });
    m.appendChild(none);
  }
  const pick = el("button", "pick"); pick.type = "button"; pick.textContent = t("folder.pick");
  pick.addEventListener("click", () => { closeMenu(); pickFolder(); });
  m.appendChild(pick);
  // A conversation of its own in a fresh Git worktree of this folder's repository.
  const from = shownFolder();
  if (from) {
    const wt = el("button", "pick"); wt.type = "button"; wt.textContent = t("wt.new");
    wt.addEventListener("click", async () => {
      closeMenu();
      try {
        const path = await invoke("new_worktree", { root: from });
        newConversation(); useFolder(path);
        add(el("div", "note", escHtml(t("wt.made", { p: path }))));
      } catch (err) { add(el("div", "note err", escHtml(t("wt.failed", { err: String(err) })))); }
    });
    m.appendChild(wt);
  }
  E("folderchip").parentElement.appendChild(m);
});
document.addEventListener("click", (ev) => { if (!ev.target.closest?.(".menu")) closeMenu(); });
syncFolders();
invoke("default_folder").then((f) => { ownFolder = f || ""; syncFolders(); if (typeof panelSync === "function") panelSync(); }).catch(() => {});
E("noticebtn")?.addEventListener("click", showNotices);
pollNotices(); setInterval(pollNotices, 10 * 60 * 1000);
// The version, from the app itself.
window.__TAURI__.app?.getVersion?.().then((v) => { E("version").textContent = "C2 Cloud " + v; }).catch(() => {});
let versionClicks = 0;
document.querySelector(".version").addEventListener("click", () => {
  if (++versionClicks >= 5) { showServer = true; versionClicks = 0; openSettings("connection"); }
});
// The message box grows with what is typed.
E("input").addEventListener("input", () => { const i = E("input"); i.style.height = "auto"; i.style.height = Math.min(i.scrollHeight, 240) + "px"; });
function greeting() {
  const h = new Date().getHours();
  const key = h >= 5 && h < 12 ? "greet.morning" : h >= 12 && h < 18 ? "greet.afternoon" : "greet.evening";
  return t(key, { n: activeConn().name || "" }).replace(/[，,]\s*$/, "");
}
// Ready-made tasks for a new conversation (C2 Cloud): a tap puts the words in the box,
// the parts in 【】 are for the customer to fill in.
const TEMPLATES = {"zh": [["写周报", "帮我写一份本周工作周报。我这周做了：【在这里列出要点】。按“完成 / 进行中 / 下周计划 / 需要协助”分段，语气简洁专业。"], ["修网站问题", "我的网站有个问题：【描述看到的现象，附上网址或项目文件夹】。请先找出原因，告诉我打算怎么改，等我同意后再动手。"], ["做一个网页", "帮我做一个单页网站，用来【用途，比如个人作品集 / 活动报名】。要好看，手机上也好用，做完告诉我怎么预览。"], ["分析表格", "我上传了一个表格【文件名】。请读懂它，告诉我关键数字和趋势，画几张图，把结果存成一个文件给我。"], ["整理文件", "帮我整理【文件夹】里的文件：按类型和日期归类，重名或重复的告诉我，不要删除任何东西。先给我看整理计划。"], ["审查代码", "请审查这个项目最近的改动：找出 bug、安全问题和可以简化的地方，按严重程度排序。先不要改代码。"]], "fr": [["Rapport de la semaine", "Rédige mon rapport d’activité de la semaine. Cette semaine j’ai fait : 【listez les points】. En parties « Fait / En cours / Semaine prochaine / Besoin d’aide », ton concis et professionnel."], ["Réparer mon site", "Mon site a un problème : 【décrivez ce que vous voyez, avec l’adresse ou le dossier du projet】. Trouve d’abord la cause, dis-moi ce que tu comptes changer et attends mon accord."], ["Faire une page web", "Fais-moi un site d’une page pour 【usage : portfolio, inscription à un événement…】. Joli, agréable sur téléphone ; dis-moi ensuite comment le voir."], ["Analyser un tableau", "J’ai envoyé un tableau 【nom du fichier】. Lis-le, donne-moi les chiffres clés et les tendances, fais quelques graphiques et enregistre le résultat dans un fichier."], ["Ranger des fichiers", "Range les fichiers de 【dossier】 par type et par date ; signale les doublons, ne supprime rien. Montre-moi d’abord ton plan."], ["Relire du code", "Relis les derniers changements de ce projet : bugs, problèmes de sécurité, simplifications possibles, du plus grave au moins grave. Ne modifie pas encore le code."]], "en": [["Weekly report", "Write my weekly work report. This week I did: 【list the points】. In sections “Done / In progress / Next week / Need help”, concise and professional."], ["Fix my website", "My website has a problem: 【describe what you see, with the address or the project folder】. Find the cause first, tell me what you plan to change, and wait for my OK."], ["Make a web page", "Make me a one-page website for 【purpose: portfolio, event sign-up…】. Good-looking and easy on a phone; then tell me how to preview it."], ["Analyse a spreadsheet", "I uploaded a spreadsheet 【file name】. Read it, tell me the key figures and trends, draw a few charts and save the result in a file for me."], ["Tidy up files", "Tidy the files in 【folder】 by type and date; point out duplicates and delete nothing. Show me the plan first."], ["Review code", "Review this project’s recent changes: bugs, security problems and what could be simpler, most serious first. Do not change the code yet."]]};
function templates() {
  const box = el("div", "tpls", "");
  for (const [name, text] of TEMPLATES[LANG] || TEMPLATES.en) {
    const b = el("button", "tpl", ""); b.type = "button"; b.textContent = name; b.title = text;
    b.addEventListener("click", () => {
      const i = E("input"); i.value = text; i.dispatchEvent(new Event("input")); i.focus();
      const at = text.indexOf("【"); if (at >= 0) i.setSelectionRange(at, text.indexOf("】", at) + 1);
    });
    box.appendChild(b);
  }
  return box;
}
function resetChat(emptyKey) {
  if (typeof cqCards === "function") cqCards();
  handoff = null; guestCards.clear(); autoNext = null;
  turn = null; convStats = { turns: 0, steps: 0, tokens: 0, cost: 0 }; lastMark = undefined; drawContext(0);
  findHits = []; findIdx = -1; if (!E("findbar").hidden) E("findn").textContent = "";
  live?.remove(); startBox = echoNode = null;
  if (emptyKey === "chat.newEmpty" && convCloud()) emptyKey = "chat.newEmptyCloud";
  msgs.innerHTML = emptyKey ? `<div class='empty'><div class='mark'>C2<i></i></div><h2>${escHtml(greeting())}</h2><p>${escHtml(t(emptyKey))}</p></div>` : "";
  if (emptyKey && cloudOn()) msgs.querySelector(".empty")?.appendChild(templates());
  E("chatview").classList.toggle("fresh", !!emptyKey);
  drawTodos([]);
  drawBar();
}
// Claude's task list (TodoWrite), above the composer while work is left, as in Claude's apps.
function drawTodos(list) {
  const box = E("todos");
  const left = list.filter((x) => x.status !== "completed").length;
  box.hidden = !list.length || !left;
  if (box.hidden) return;
  const now = list.find((x) => x.status === "in_progress");
  box.querySelector("summary").textContent = t("todo.head", { done: list.length - left, n: list.length }) + (now ? " · " + (now.activeForm || now.content) : "");
  const ol = box.querySelector("ol"); ol.innerHTML = "";
  for (const x of list) {
    const li = el("li", x.status || "pending", "");
    li.textContent = x.content || "";
    ol.appendChild(li);
  }
}
/** The open conversation whose beginning is to be read when it is known whose the line is, however
 *  late that comes. (An older page that was asked for meanwhile goes with it: all is drawn anew.) */
let histDue = null;
function readDue() {
  const due = histDue; histDue = null;
  if (due && due.id === current) loadHistory(due.id);
}
function loadHistory(id, before) {
  if (typeof isLocal === "function" && isLocal(id)) {
    if (histDue && histDue.id === id) histDue = null; // (it was waited for from the server before)
    if (!before) openLocal(id); return;
  }
  if (typeof vaultHolds === "function" && vaultHolds("lockedView")) return; // read when it is unlocked (ownkey.js)
  // Not known yet whose the line is: read once that is, and once only (`readDue`).
  if (online && !lineKnown) {
    const due = histDue = { id };
    setTimeout(() => { if (histDue === due && online && current === id) add(el("div", "note err", escHtml(t("chat.loadFailed", { err: serverText(NOT_SAID) })))); }, 15000);
    return;
  }
  const acct = acctTurn;
  // `live`: a page to show, not one of an export; the most recent one comes in its place among the
  // events: what was heard before it is in it.
  invoke("control", { msg: { t: "chat_history", session: id, before: before || null, live: true } })
    .catch((err) => { if (acct !== acctTurn || current !== id) return; moreAgain(); add(el("div", "note err", escHtml(t("chat.loadFailed", { err: serverText(String(err)) })))); });
}
function moreAgain() { const b = msgs.querySelector("button.more"); if (b) { b.disabled = false; b.textContent = t("chat.more"); } }
// The button at the top of a long conversation that loads the page before.
function moreButton() {
  const b = el("button", "ghost small more"); b.type = "button"; b.textContent = t("chat.more");
  b.addEventListener("click", () => { b.disabled = true; b.textContent = t("chat.loading"); loadHistory(current, oldestId); });
  return b;
}
// ---- moving on to a new conversation with a summary -------------------------------
// Every turn sends the whole conversation again, so a long one costs more with each
// message, and all of it once more after an hour away (the provider's cache has let go
// of it by then). One click asks Claude for a handover summary in the conversation that
// knows the work, then opens a new conversation with that summary in the composer: the
// user reads it, changes what they want, and sends.
let handoff = null;                 // { session } while the summary is being written
const IDLE_MS = 60 * 60 * 1000;     // after this long without a turn, the next one pays for all of it again
function handoffButton() {
  const b = el("button", "notebtn"); b.type = "button"; b.textContent = t("handoff.go");
  b.addEventListener("click", startHandoff);
  return b;
}
async function startHandoff() {
  if (!current || handoff) return;
  if (sessions.some((s) => s.id === current && s.running)) { add(el("div", "note", escHtml(t("handoff.busy")))); return; }
  if (typeof vaultHolds === "function" && vaultHolds("notNow")) return;
  const id = current;
  if (typeof ensureOnServer === "function" && !(await ensureOnServer(id))) return;
  if (current !== id) return; // another one was opened meanwhile: the summary was wanted of the first
  handoff = { session: id };
  try {
    await invoke("control", { msg: { t: "chat_send", session: id, text: t("handoff.prompt"), model: prefs.model || null, effort: prefs.effort || null, images: [], folder: null, plan: false } });
    follow = true; keepBottom();
  } catch (err) { handoff = null; add(el("div", "note err", escHtml(t("chat.notSent", { err: serverText(String(err)) })))); }
}
// The turn that wrote the summary is over: the summary goes to a new conversation's composer.
function finishHandoff() {
  const h = handoff; handoff = null;
  if (!h || h.session !== current) return;
  const last = [...msgs.querySelectorAll(".m.ai")].pop();
  const summary = last ? String(last.dataset.raw || "").trim() : "";
  if (!summary) return;
  newConversation();
  const i = E("input");
  i.value = t("handoff.intro") + "\n\n" + summary;
  i.style.height = "auto"; i.style.height = Math.min(i.scrollHeight, 240) + "px";
  keepDraft(); drawBang();
  add(el("div", "note", escHtml(t("handoff.ready"))));
}
// A long conversation opened again after a while: said once, with the way out.
// Also for a conversation left open on screen: the window may stay on it for hours, and
// the note must be there before the next message is typed, not after it is paid for.
let idleFor = null;                 // { id, at (ms of the last thing said), said }
function idleNote(events) {
  const lastAt = events.length ? events[events.length - 1].at : 0;
  idleFor = current && lastAt ? { id: current, at: lastAt * 1000, said: false } : null;
  idleCheck();
}
function idleCheck() {
  const f = idleFor, n = convStats.context || 0;
  if (!f || f.said || f.id !== current || n < CTX_WARN || Date.now() - f.at < IDLE_MS) return;
  if (sessions.some((s) => s.id === current && s.running)) return;
  f.said = true;
  const hours = Math.max(1, Math.round((Date.now() - f.at) / 3600000));
  const note = el("div", "note warn idle", escHtml(t("handoff.idle", { n: tk(n), h: hours })) + " ");
  note.appendChild(handoffButton());
  add(note);
}
setInterval(idleCheck, 5 * 60 * 1000);
// A read-only link to a conversation (C2 Cloud): shown with Copy and End.
async function onShare(session, url) {
  if (!url) { tell(t("share.ended")); return; }
  const inp = el("input"); inp.type = "text"; inp.readOnly = true; inp.value = url; inp.style.width = "100%";
  const box = el("div", ""); box.append(el("p", "hint", escHtml(t("share.d"))), inp);
  setTimeout(() => inp.select(), 0);
  const pick = await dialog(t("share.title"), box, [[t("share.end"), "danger", "end"], [t("share.copy"), "primary", "copy"]]);
  if (pick === "copy") { try { await navigator.clipboard.writeText(url); } catch { inp.select(); document.execCommand("copy"); } }
  if (pick === "end") invoke("control", { msg: { t: "chat_share", session, on: false } }).catch(() => {});
}
// One view at a time: the terminal goes on by itself while another is shown.
function openConv(id) { if (typeof closeTerminalView === "function") closeTerminalView(); leaveRewind(); setWorking(false); switchDraft(id); current = id; doneNew.delete(id); wantNew = false; newFor = null; pendingFolder = null; resetChat(null); tabsAdd(id); drawList(); loadHistory(id); }
// Tabs (after Pi Studio): the conversations open at hand, eight at most, kept between
// starts. A click switches; × closes (the conversation stays in the list).
const TABS_MAX = 8;
function tabsAdd(id) {
  if (!id) return;
  prefs.tabs = prefs.tabs || [];
  // An open tab stays where it is; a new one goes next to the one in use.
  if (prefs.tabs.includes(id)) { prefs.tabLast = id; savePrefs(); return; }
  const at = Math.max(0, (prefs.tabs || []).indexOf(prefs.tabLast));
  prefs.tabs.splice(prefs.tabs.length ? at + 1 : 0, 0, id);
  while (prefs.tabs.length > TABS_MAX) prefs.tabs.splice(prefs.tabs.findIndex((x) => x !== id), 1);
  prefs.tabLast = id; savePrefs();
}
function tabsClose(id) {
  const list = prefs.tabs || [], i = list.indexOf(id);
  if (i < 0) return;
  list.splice(i, 1); savePrefs();
  if (current === id) { const next = list[Math.min(i, list.length - 1)]; if (next) openConv(next); else newConversation(); }
  else drawTabs();
}
function drawTabs() {
  const box = E("tabstrip"); if (!box) return;
  const all = typeof allConvs === "function" ? allConvs() : sessions;
  const known = new Map(all.map((c) => [c.id, c]));
  if (all.length) prefs.tabs = (prefs.tabs || []).filter((id) => known.has(id));
  const list = prefs.tabs || [];
  box.hidden = prefs.tabsOn === false || list.length < 2 && !(list.length === 1 && list[0] !== current);
  if (box.hidden) return;
  box.replaceChildren();
  for (const id of list) {
    const c = known.get(id) || {};
    const tb = el("div", "tab" + (id === current ? " cur" : "") + (c.running ? " run" : ""), "<span class='dot'></span><span class='t'></span><button type='button' class='x'>×</button>");
    tb.querySelector(".t").textContent = c.title || t("conv.untitled");
    tb.title = c.title || "";
    tb.addEventListener("click", () => { if (id !== current) { if (settingsOpen) closeSettings(); openConv(id); } });
    tb.addEventListener("auxclick", (e) => { if (e.button === 1) tabsClose(id); });
    tb.querySelector(".x").title = t("tab.close");
    tb.querySelector(".x").addEventListener("click", (e) => { e.stopPropagation(); tabsClose(id); });
    box.appendChild(tb);
  }
  box.querySelector(".tab.cur")?.scrollIntoView({ block: "nearest", inline: "nearest" });
}
function newConversation() { if (typeof closeTerminalView === "function") closeTerminalView(); leaveRewind(); switchDraft(""); closeSettings(); current = null; wantNew = false; newFor = null; resetChat("chat.newEmpty"); drawList(); E("input").focus(); }
E("newconv").addEventListener("click", newConversation);
// Images to send with the next message: pasted, dropped or picked; shown as thumbnails.
let pending = [];   // { media_type, data (base64), url (for the thumbnail) }
// What is beside a box that is not open: its pictures and files wait there with its words (`drafts`)
// and go with nothing that is written elsewhere. `pending` and `uploads` are the open box's.
const besides = new Map(); // box -> { pics, ups }
const stillGoing = (u) => u.state === "waiting" || u.state === "sending";
const besideOf = (box) => besides.get(box) || besides.set(box, { pics: [], ups: [] }).get(box);
/** Another box is open now: what was beside the one before (`was`) stays with that one. */
function besideSwitch(was) {
  if (was === draftFor) return;
  const ups = uploads.filter((u) => !u.panel), here = { pics: pending, ups };
  uploads = uploads.filter((u) => u.panel); pending = [];
  if (was === null) putBeside(draftFor, here);
  else if (goneBoxes.has(was)) ups.forEach(cancelUp);
  else if (ups.length || here.pics.length) besides.set(was, here);
  const mine = besides.get(draftFor); besides.delete(draftFor);
  if (mine) putBeside(draftFor, mine); else drawAttachments();
}
/** These belong to that box, open or not. */
function putBeside(box, x) {
  if (box === draftFor) { pending = pending.concat(x.pics); uploads = uploads.concat(x.ups); drawAttachments(); return; }
  if (goneBoxes.has(box)) { x.ups.forEach(cancelUp); return; }
  const at = besideOf(box); at.pics.push(...x.pics); at.ups.push(...x.ups);
}
/** A box goes by another name (`moveDraft`), with what is beside it and what is being read for it. */
function besideMoved(from, to) {
  for (const one of attaching) if (one.box === from) one.box = to;
  for (const box of to === draftFor ? [from, to] : [from]) { const x = besides.get(box); if (x) { besides.delete(box); putBeside(to, x); } }
}
/** They have gone, or are kept elsewhere: out of whichever box they are beside. */
function besideGone(pics, ups = []) {
  pending = pending.filter((p) => !pics.includes(p)); uploads = uploads.filter((u) => !ups.includes(u));
  for (const [box, x] of besides) { x.pics = x.pics.filter((p) => !pics.includes(p)); x.ups = x.ups.filter((u) => !ups.includes(u)); if (!x.pics.length && !x.ups.length) besides.delete(box); }
  drawAttachments();
}
let sentImages = [];  // the thumbnails of the message just sent, for its bubble
const IMAGE_TYPES = ["image/png", "image/jpeg", "image/gif", "image/webp"];
function drawAttachments() {
  const box = E("attachments"); box.innerHTML = "";
  pending.forEach((a, i) => {
    const th = el("div", "thumb", "<img alt=''><button type='button'>×</button>");
    th.querySelector("img").src = a.url;
    th.querySelector("button").addEventListener("click", () => { pending.splice(i, 1); drawAttachments(); });
    box.appendChild(th);
  });
  uploads.filter((up) => !up.panel).forEach((up) => box.appendChild(uploadChip(up)));
}
// A file on its way to the container: its name, how far it is, Retry once it failed, ×.
function uploadChip(up) {
  up.node = el("div", "filechip", FILE_IC + "<span class='nm'></span><span class='st'></span><button type='button' class='retry'></button><button type='button' class='x'>×</button>");
  up.node.querySelector(".nm").textContent = up.name;
  up.node.querySelector(".retry").textContent = t("dl.retry");
  up.node.querySelector(".retry").addEventListener("click", () => retryUpload(up));
  up.node.querySelector(".x").addEventListener("click", () => dropUpload(up));
  drawUpload(up);
  return up.node;
}

// ---- files for the cloud container ---------------------------------------------------
// In C2 Cloud a conversation runs in the owner's container on the server, so a file of
// this computer is sent there (in parts, each answered before the next goes) and the
// message names where it landed. Only files the user dropped or picked can be read.
const FILES_MARK = "[uploaded files]"; // the server's files::MARK
const UP_CHUNK = 512 * 1024;
const FILE_IC = "<svg class='ic' viewBox='0 0 24 24' aria-hidden='true'><path d='M14 3H7a2 2 0 0 0-2 2v14a2 2 0 0 0 2 2h10a2 2 0 0 0 2-2V8z'/><path d='M14 3v5h5'/></svg>";
let uploads = [];      // { id, path, name, size, sent, state: waiting|sending|done|error, remote, error, node, panel }
                       // panel: sent from the Files page, for the container only: never part of a message
let sendWhenDone = null; // a send that waits for its files to arrive: {box, typed, edits, redo, images, files, to}
let upChain = Promise.resolve(); // one file at a time
const upWait = {};     // upload id → the answer the part just sent is waiting for
// Where the next new conversation runs: this computer, every time. The cloud is chosen
// for one conversation at a time from the chip and is never remembered: conversations
// are local by default. Older apps kept it in prefs.place.
let newPlace = "computer";
if (prefs.place) { delete prefs.place; savePrefs(); }
const cloudOn = () => !!((lastUsage && lastUsage.cloud) || (account && account.cloud));
// C2 Cloud: where the open conversation runs; for a new one, what the chip by the box says.
// A conversation on the computer works as in C2: files are named by their path there.
function onComputer() {
  if (!cloudOn()) return false;
  if (!current) return newPlace !== "cloud"; // new conversations: this computer unless the cloud is chosen for this one
  // Also one kept on this computer for now: it goes on where it ran.
  const c = listed().find((s) => s.id === current);
  return !!(c && c.on_computer);
}
function convCloud() { return cloudOn() && !onComputer(); }
const CLOUD_IC = "M7 18a4.5 4.5 0 0 1-.5-9 6 6 0 0 1 11.6 1.5A4 4 0 0 1 17 18z";
const PC_IC = "M4 5h16v10H4zM9 19h6M12 15v4";
function drawPlaceChip() {
  drawPermMode();
  if (typeof drawAgentChip === "function") drawAgentChip();
  if (typeof drawLeadChip === "function") drawLeadChip();
  const b = E("placechip"); if (!b) return;
  b.hidden = !cloudOn();
  if (b.hidden) return;
  const pc = onComputer();
  E("placeic").setAttribute("d", pc ? PC_IC : CLOUD_IC);
  E("placet").textContent = t(pc ? "place.computer" : "place.cloud");
  b.title = t(current ? (pc ? "place.fixedComputer" : "place.fixedCloud") : (pc ? "place.newComputer" : "place.newCloud"));
  b.classList.toggle("fixed", !!current);
  // The new-conversation page says where the work will run.
  const p = !current && msgs.querySelector(".empty > p");
  if (p && [t("chat.newEmpty"), t("chat.newEmptyCloud")].includes(p.textContent)) p.textContent = t(pc ? "chat.newEmpty" : "chat.newEmptyCloud");
}
// Where a new conversation runs, chosen from a menu that says what each place gives:
// this computer (its power, files and programs) or the customer's own cloud workspace
// (goes on with the computer off). A started conversation keeps its place.
{
  const chip = E("placechip"), wrap = el("span", "selwrap");
  chip.insertAdjacentElement("afterend", wrap); wrap.append(chip);
  chip.addEventListener("click", (ev) => {
    ev.stopPropagation();
    if (current) return tell(t(onComputer() ? "place.fixedComputer" : "place.fixedCloud"));
    if (wrap.querySelector(".menu")) return closeMenu();
    closeMenu();
    const m = el("div", "menu sel described");
    m.appendChild(el("div", "mhead", escHtml(t("place.head"))));
    const pc = onComputer();
    for (const [v, ic, name, tag, d] of [["computer", PC_IC, "place.computer", "place.computerTag", "place.computerD"], ["cloud", CLOUD_IC, "place.cloud", "place.cloudTag", "place.cloudD"]]) {
      const on = (v === "computer") === pc;
      const b = el("button", on ? "cur" : ""); b.type = "button";
      const nm = el("span", "mname", "");
      const top = el("span", "mtop", ""); top.append(svgIcon(ic), el("span", "", escHtml(t(name))), el("span", "mtag", escHtml(t(tag))));
      nm.append(top, el("small", "mdesc", escHtml(t(d))));
      b.append(nm, el("span", "tick", on ? "✓" : ""));
      b.addEventListener("click", () => { closeMenu(); closePopup(); newPlace = v; drawPlaceChip(); }); // (the "/" list was of the other place)
      m.appendChild(b);
    }
    wrap.appendChild(m);
    const over = m.getBoundingClientRect().right - (innerWidth - 8);
    if (over > 0) m.style.left = `${-over}px`;
  });
}
const sz = (n) => n >= 2 ** 30 ? (n / 2 ** 30).toFixed(1) + " GB" : n >= 2 ** 20 ? (n / 2 ** 20).toFixed(1) + " MB" : n >= 1024 ? Math.round(n / 1024) + " KB" : (n || 0) + " B";
function splitFiles(text) {
  const i = text.lastIndexOf("\n" + FILES_MARK + " ");
  const at = i >= 0 ? i + 1 : text.startsWith(FILES_MARK + " ") ? 0 : -1;
  if (at < 0 || text.indexOf("\n", at) >= 0) return [text, []];
  return [text.slice(0, at).trimEnd(), text.slice(at + FILES_MARK.length + 1).split(" | ").map((x) => x.trim()).filter(Boolean)];
}
function fileChips(paths) {
  const box = el("div", "files");
  paths.forEach((p) => {
    const c = el("span", "filechip", FILE_IC + "<span class='nm'></span>");
    c.querySelector(".nm").textContent = p.slice(p.lastIndexOf("/") + 1); c.title = p;
    box.appendChild(c);
  });
  return box;
}
function drawUpload(up) {
  if (!up.node) return;
  up.node.classList.toggle("err", up.state === "error");
  up.node.classList.toggle("done", up.state === "done");
  up.node.title = up.state === "error" ? up.error : up.state === "done" ? up.remote : up.path;
  up.node.querySelector(".retry").hidden = up.state !== "error";
  up.node.querySelector(".st").textContent =
    up.state === "done" ? sz(up.size) + " ✓" : up.state === "error" ? t("up.failed") : up.state === "waiting" ? t("up.waiting")
      : (up.size ? Math.floor((up.sent / up.size) * 100) : 0) + "% · " + sz(up.size);
}
function cancelUp(up) {
  const live = stillGoing(up);
  up.state = "cancelled";
  if (live) invoke("control", { msg: { t: "file_cancel", id: up.id } }).catch(() => {});
}
function dropUpload(up) {
  cancelUp(up);
  uploads = uploads.filter((u) => u !== up);
  if (up.panel) up.node?.remove(); else drawAttachments();
  uploadsSettled();
}
// From the start again, under the same id: the server drops what it had of it.
function retryUpload(up) {
  if (up.state !== "error" || !uploads.includes(up)) return;
  up.state = "waiting"; up.sent = 0; up.error = ""; drawUpload(up);
  upChain = upChain.then(() => runUpload(up));
}
// The message's files are all there (or one failed): a send that waited for them goes now.
// A failed file holds the message back, so it never leaves without a file it was to name.
function uploadsSettled() {
  if (!sendWhenDone) return;
  const mine = sendWhenDone.box === boxNow() ? uploads.filter((u) => !u.panel) : sendWhenDone.files;
  if (mine.some((u) => u.state === "waiting" || u.state === "sending")) return;
  const w = sendWhenDone; sendWhenDone = null;
  if (mine.some((u) => u.state === "error")) { add(el("div", "note err", escHtml(t("up.sendHeld")))); return; }
  if (w.box !== boxNow()) { add(el("div", "note err", escHtml(t("up.leftUnsent")))); return; } // written in another one: it waits there
  if (asPressed(w, mine)) sendMsg(); else add(el("div", "note err", escHtml(t("up.changed"))));
}
/** Whether everything is as it was when Send was pressed: the words, what they are to do and for
 * whom, the pictures and the files. Whatever is different waits for its writer to press again. */
function asPressed(w, files) {
  const same = (a, b) => a.length === b.length && a.every((x, i) => x === b[i]);
  return !readingHere() && w.edits === boxEdits && E("input").value.trim() === w.typed && rewindFrom === w.redo
    && w.to === sendTo() && same(w.images, pending) && same(w.files, files);
}
/** Who is to answer the next message, and where a new conversation runs (the box says which one). */
const sendTo = () => [newPlace, typeof newAgent !== "undefined" ? newAgent : "", typeof replyId === "function" ? replyId() : ""].join("|");
function onFileAnswer(kind, text) {
  let a; try { a = JSON.parse(text); } catch { return; }
  const q = fileWait[a.id];
  if (q) {
    if (kind === "file_error") q.reject(Object.assign(new Error(a.error || ""), { refused: true }));
    else if (kind === q.kind && (q.offset == null || a.offset === q.offset)) q.resolve(a);
    return;
  }
  const w = upWait[a.id]; if (!w) return;
  if (kind === "file_error") w.reject(Object.assign(new Error(a.error || ""), { refused: true }));
  else if (kind === "file_done" || a.seq === w.seq) w.resolve({ kind, ...a });
}
/** The link is up, and the server has said whose it is: what is this account's may go over it. */
const lineUp = () => online && lineKnown;
// Resolves true once that is so (at once if it is), false after `ms`.
const onlineWaiters = [];
function whenOnline(ms) {
  if (lineUp()) return Promise.resolve(true);
  return new Promise((resolve) => {
    const w = { resolve, timer: setTimeout(() => { onlineWaiters.splice(onlineWaiters.indexOf(w), 1); resolve(false); }, ms) };
    onlineWaiters.push(w);
  });
}
function wakeOnlineWaiters() {
  for (const w of onlineWaiters.splice(0)) { clearTimeout(w.timer); w.resolve(true); }
}
// Send one part and wait for its answer. A connection that drops loses the answer, not
// the file: the same part goes again (the server writes it once) until it is answered.
async function sendPart(msg, wanted) {
  for (let tries = 0; ; tries++) {
    if (!wanted()) throw Object.assign(new Error("not wanted any more"), { refused: true });
    let timer;
    try {
      const answer = new Promise((resolve, reject) => {
        upWait[msg.id] = { seq: msg.seq, resolve, reject };
        timer = setTimeout(() => reject(new Error("no answer from the server")), 30000);
      });
      answer.catch(() => {}); // awaited below; never an unhandled rejection
      await invoke("control", { msg });
      return await answer;
    } catch (e) {
      // Offline: the part waits for the link (the server keeps a half-sent file ten
      // minutes) instead of failing; tries count only answers missed while online.
      if (!lineUp() && !(e && e.refused)) { if (!(await whenOnline(9 * 60 * 1000))) throw e; tries--; continue; }
      if ((e && e.refused) || tries >= 7) throw e;
      await new Promise((r) => setTimeout(r, 3000));
    } finally { clearTimeout(timer); delete upWait[msg.id]; }
  }
}
function b64bytes(b64) { const bin = atob(b64); const out = new Uint8Array(bin.length); for (let i = 0; i < bin.length; i++) out[i] = bin.charCodeAt(i); return out; }
async function sha256hex(bytes) { return [...new Uint8Array(await crypto.subtle.digest("SHA-256", bytes))].map((x) => x.toString(16).padStart(2, "0")).join(""); }
async function runUpload(up) {
  if (up.state !== "waiting") return;
  up.state = "sending"; drawUpload(up);
  try {
    for (let offset = 0, seq = 0; ; seq++) {
      const data = await invoke("file_read", { path: up.path, offset, len: UP_CHUNK });
      if (up.state !== "sending") return;
      const bytes = b64bytes(data), last = offset + bytes.length >= up.size;
      const msg = { t: "file_put", id: up.id, seq, data, sum: await sha256hex(bytes), last };
      if (seq === 0) { msg.name = up.name; msg.size = up.size; }
      const a = await sendPart(msg, () => up.state === "sending");
      if (up.state !== "sending") return;
      offset += bytes.length; up.sent = offset;
      if (a.kind === "file_done") {
        up.state = "done"; up.remote = a.path; up.name = a.name;
        if (up.panel) uploads = uploads.filter((u) => u !== up); // it shows in the tree now
        if (typeof cloudFilesChanged === "function") cloudFilesChanged();
        break;
      }
      if (last) throw new Error("the file is not the size it was said to be");
      drawUpload(up);
    }
  } catch (e) {
    if (up.state !== "sending") return;
    up.state = "error"; up.error = serverText(String((e && e.message) || e));
    if (up.panel || uploads.includes(up)) add(el("div", "note err", escHtml(up.name + ": " + up.error))); // (in another box it says so there)
  }
  if (up.node) up.node.querySelector(".nm").textContent = up.name;
  drawUpload(up);
  uploadsSettled();
}
// `panel`: picked on the Files page, for the container alone (not named in the next message).
// `one`: what it is read for (`attach`), whose box may be another than the open one by now.
async function uploadPath(path, panel, acct = acctTurn, one = { box: draftFor }) {
  if (acct !== acctTurn) return;
  let info;
  try { info = await invoke("file_stat", { path }); if (acct !== acctTurn) return; }
  catch (e) { add(el("div", "note err", escHtml(serverText(String(e))))); return; }
  const up = { id: "f" + Date.now().toString(36) + Math.random().toString(36).slice(2, 8), path, name: info.name, size: info.size, sent: 0, state: "waiting", panel: !!panel };
  if (panel) { uploads.push(up); drawPanel(); } else putBeside(one.box, { pics: [], ups: [up] });
  if (up.state === "cancelled") return; // (its conversation is gone)
  upChain = upChain.then(() => runUpload(up));
}
// ---- files out of the cloud container ---------------------------------------------
// The app asks for a folder's listing or for a file part by part; each part is checked
// against its SHA-256 and written by the Rust side under a name of its own in the
// Downloads folder (the page names the file, never the folder).
const fileWait = {};   // request id → the answer a listing or a part is waiting for
const downloads = {};  // path in the container → { state: getting|done|error, got, size, local, error }
const newId = (p) => p + Date.now().toString(36) + Math.random().toString(36).slice(2, 8);
// One request, one answer. A connection that drops loses the answer, not the download:
// the same request goes again (the server keeps nothing between two of them).
// `acct`: whose container it is about. What takes several requests gives the one it began with.
async function cloudAsk(msg, kind, acct = acctTurn, again = 7) {
  for (let tries = 0; ; tries++) {
    if (acct !== acctTurn) throw Object.assign(new Error("another account is in use now"), { refused: true });
    let timer;
    try {
      const answer = new Promise((resolve, reject) => {
        fileWait[msg.id] = { kind, offset: msg.offset, resolve, reject };
        timer = setTimeout(() => reject(new Error("no answer from the server")), 30000);
      });
      answer.catch(() => {});
      await invoke("control", { msg });
      const a = await answer;
      if (acct === acctTurn) return a; // else refused above, at the next turn
    } catch (e) {
      // Offline: the part waits for the link (the server keeps a half-sent file ten
      // minutes) instead of failing; tries count only answers missed while online.
      if (!lineUp() && !(e && e.refused)) { if (!(await whenOnline(9 * 60 * 1000))) throw e; tries--; continue; }
      if ((e && e.refused) || tries >= again) throw e;
      await new Promise((r) => setTimeout(r, 3000));
    } finally { clearTimeout(timer); delete fileWait[msg.id]; }
  }
}
const cloudList = (path, acct) => cloudAsk({ t: "file_list", id: newId("l"), path }, "file_list", acct);
const cloudRemove = (path, acct) => cloudAsk({ t: "file_remove", id: newId("r"), path }, "file_removed", acct);
// The start of a file of the container, for the panel to show: its first part (512 KB at
// most), checked like a download's, with the whole file's size.
async function cloudPeek(path) {
  const a = await cloudAsk({ t: "file_get", id: newId("p"), path, offset: 0 }, "file_data");
  const bytes = b64bytes(a.data);
  if (await sha256hex(bytes) !== a.sum) throw new Error("a part arrived damaged; open the file again");
  return { bytes, size: a.size, whole: !!a.last, data: a.data };
}
async function downloadCloud(path, acct = acctTurn) {
  if (acct !== acctTurn) return;
  if (downloads[path] && downloads[path].state === "getting") return;
  const d = downloads[path] = { state: "getting", got: 0, size: 0 }, id = newId("d");
  drawDownloads();
  let begun = false;
  try {
    await invoke("download_begin", { id, name: path.slice(path.lastIndexOf("/") + 1) }); begun = true;
    let size = null, at = null;
    for (let offset = 0; ;) {
      const a = await cloudAsk({ t: "file_get", id, path, offset }, "file_data", acct);
      const bytes = b64bytes(a.data);
      if (await sha256hex(bytes) !== a.sum) throw new Error("a part arrived damaged; download the file again");
      if (size !== null && (a.size !== size || a.at !== at)) throw new Error("the file changed while it was being read; download it again");
      size = a.size; at = a.at;
      await invoke("download_write", { id, data: a.data });
      offset += bytes.length; d.got = offset; d.size = size;
      if (a.last) break;
      if (!bytes.length) throw new Error("the file changed while it was being read; download it again");
      drawDownloads();
    }
    d.local = await invoke("download_end", { id, ok: true }); d.state = "done";
  } catch (e) {
    if (begun) invoke("download_end", { id, ok: false }).catch(() => {});
    if (acct !== acctTurn) return;
    d.state = "error"; d.error = serverText(String((e && e.message) || e));
    add(el("div", "note err", escHtml(path.slice(path.lastIndexOf("/") + 1) + ": " + d.error)));
  }
  drawDownloads();
}
const DL_IC = "<svg class='ic' viewBox='0 0 24 24' aria-hidden='true'><path d='M12 4v11M7 11l5 5 5-5M5 20h14'/></svg>";
// The button that fetches one file of the container; once fetched it shows the file in its folder.
function dlButton(path) {
  const b = el("button", "dl", DL_IC + "<span class='st'></span>"), acct = acctTurn; b.type = "button"; b.dataset.dl = path;
  b.addEventListener("click", (ev) => {
    ev.preventDefault(); ev.stopPropagation();
    const d = downloads[path];
    if (d && d.state === "done" && d.local) invoke("download_show", { path: d.local }).catch(() => {});
    else downloadCloud(path, acct);
  });
  drawDownload(b);
  return b;
}
function drawDownload(b) {
  const d = downloads[b.dataset.dl], s = d ? d.state : "";
  b.classList.toggle("going", s === "getting"); b.classList.toggle("done", s === "done"); b.classList.toggle("err", s === "error");
  b.querySelector(".st").textContent = s === "getting" ? (d.size ? Math.floor((d.got / d.size) * 100) + "%" : "…")
    : s === "done" ? "✓ " + t("dl.show") : s === "error" ? t("dl.retry") : t("dl.get");
  b.title = s === "done" ? d.local : s === "error" ? d.error : b.dataset.dl;
}
function drawDownloads() { document.querySelectorAll("button.dl[data-dl]").forEach(drawDownload); }

// A file of this computer, dropped or picked: an image goes with the message; anything
// else is sent to the cloud container, or (C2 on this computer) named with @ to be read.
// What was picked, dropped or pasted and is still being read (a moment, on this computer): until
// it is in the list nothing is sent, and no conversation opens by itself and takes it along.
const attaching = new Set();
// It belongs to the box that is open now, and goes there also when another is open by the end of it.
async function attach(work) {
  const one = { box: draftFor ?? draftKey(current), cloud: convCloud() }; attaching.add(one);
  try { await work(one); } catch {} finally { attaching.delete(one); }
}
let picking = 0; // the window for picking files is open
const readingHere = () => [...attaching].some((one) => one.box === draftFor);
function takePaths(paths, acct) { return attach(async (one) => { for (const p of paths) await takePath(p, acct, one); }); }
const PICTURES_MAX = 6;
function addPicture(p, box = draftFor) {
  if ((box === draftFor ? pending : besides.get(box)?.pics || []).length >= PICTURES_MAX) { add(el("div", "note err", escHtml(t("attach.tooMany", { n: PICTURES_MAX })))); return; }
  putBeside(box, { pics: [p], ups: [] });
}
/** The same of a box that need not be open: a picture or file there, or one that is being read for it. */
const besideWaits = (box) => box === draftFor ? readingHere() || withFiles() : besides.has(box) || [...attaching].some((one) => one.box === box);
/** Whether something is in the box beside its words, or on its way in or out. */
const boxInUse = () => !!sendWhenDone || sending.size > 0 || readingHere() || picking > 0 || withFiles();
async function takePath(p, acct = acctTurn, one = { box: draftFor, cloud: convCloud() }) {
  if (acct !== acctTurn) return;
  if (/\.(png|jpe?g|gif|webp)$/i.test(p)) { // (one too many is said, never sent as a file instead)
    try { const a = await invoke("read_attachment", { path: p }); if (acct !== acctTurn) return; addPicture({ ...a, url: "data:" + a.media_type + ";base64," + a.data }, one.box); return; }
    catch (err) {
      if (acct !== acctTurn) return;
      if (!one.cloud) { add(el("div", "note err", escHtml(t("attach.tooBig")))); return; }
      if (/larger than/.test(String(err))) add(el("div", "note", escHtml(t("attach.asFile"))));
    }
  }
  if (one.cloud) return uploadPath(p, false, acct, one);
  if (one.box !== draftFor) { add(el("div", "note err", escHtml(t("attach.movedOn")))); return; } // (named in its words, which are put away)
  const talking = newWithoutFolder(), had = await workRoot();
  if (had === null || acct !== acctTurn) return; // another conversation is open now
  if (!had && !talking) { noFolderNote(); return; }
  const root = had.replace(/[\\/]+$/, "");
  const rel = root && (p === root || p.startsWith(root + "/") || p.startsWith(root + "\\")) ? p.slice(root.length + 1).replace(/\\/g, "/") : p;
  const inp = E("input"); const sep = inp.value && !/\s$/.test(inp.value) ? " " : "";
  inp.value += sep + "@" + (rel || ".") + " "; inp.dispatchEvent(new Event("input")); inp.focus();
}
function addImageFile(file) {
  if (!IMAGE_TYPES.includes(file.type)) return;
  if (file.size > 5 * 1024 * 1024) { add(el("div", "note err", escHtml(t("attach.tooBig")))); return; }
  const r = new FileReader(), acct = acctTurn;
  attach((one) => new Promise((ok) => {
    r.onload = () => {
      if (acct !== acctTurn) return;
      const url = String(r.result);
      addPicture({ media_type: file.type, data: url.slice(url.indexOf(",") + 1), url }, one.box);
    };
    r.onerror = () => { if (acct === acctTurn) add(el("div", "note err", escHtml(t("attach.unread")))); };
    r.onloadend = ok; r.readAsDataURL(file);
  }));
}
E("input").addEventListener("paste", (ev) => {
  const files = [...(ev.clipboardData?.items || [])].filter((i) => i.kind === "file").map((i) => i.getAsFile()).filter(Boolean);
  if (files.some((f) => IMAGE_TYPES.includes(f.type))) { ev.preventDefault(); files.forEach(addImageFile); }
});
const composer = document.querySelector(".composer");
composer.addEventListener("dragover", (ev) => { ev.preventDefault(); composer.classList.add("drop"); });
composer.addEventListener("dragleave", () => composer.classList.remove("drop"));
composer.addEventListener("drop", (ev) => { ev.preventDefault(); composer.classList.remove("drop"); [...(ev.dataTransfer?.files || [])].forEach(addImageFile); });
/** What is picked in a window belongs to the box it was opened from: with another conversation or
 * account open by then it goes into neither. */
function pickedFor(box) {
  if (box === boxNow()) return true;
  add(el("div", "note err", escHtml(t("attach.movedOn")))); return false;
}
let pickBox = null, pickOpen = false; // the page's own window for pictures: the box it is for, and whether it is open
function pickClosed() { if (pickOpen) { pickOpen = false; picking--; } }
E("attachbtn").addEventListener("click", async () => {
  const box = boxNow(), acct = acctTurn;
  if (!convCloud()) {
    pickClosed(); pickBox = box; pickOpen = true; picking++;
    E("attachfile").click(); return;
  }
  picking++;
  let paths; try { paths = await invoke("pick_files"); } finally { picking--; }
  if (paths.length && pickedFor(box)) await takePaths(paths, acct);
});
E("attachfile").addEventListener("change", () => {
  const files = [...E("attachfile").files]; E("attachfile").value = "";
  if (files.length && pickedFor(pickBox)) files.forEach(addImageFile);
  pickClosed(); // (after they are being read: nothing opens in between)
});
E("attachfile").addEventListener("cancel", pickClosed);
// An older web view does not say that it was closed with nothing picked; the window has the focus again.
window.addEventListener("focus", () => { if (pickOpen) setTimeout(pickClosed, 1000); });

// ---- the composer's popup: / commands, @ files -------------------------------------
const SLASH = [["/compact", "slash.compact"], ["/handoff", "slash.handoff"], ["/clear", "slash.clear"], ["/new", "slash.clear"], ["/cost", "slash.cost"], ["/context", "slash.context"], ["/plan", "slash.plan"],
  ["/model", "slash.model"], ["/mcp", "slash.mcp"], ["/memory", "slash.memory"], ["/bug", "slash.bug"], ["/help", "slash.help"]];
let popup = null, popItems = [], popIdx = 0, popKind = "", popFor = "";
const fileLists = new Map(); // folder -> its files (relative paths), crawled once per run
async function crawl(root) {
  if (fileLists.has(root)) return fileLists.get(root);
  const out = []; const queue = [""]; let n = 0;
  while (queue.length && out.length < 3000 && n++ < 400) {
    const rel = queue.shift();
    let entries = []; try { entries = await invoke("list_dir", { root, rel }); } catch { continue; }
    for (const [name, dir] of entries) {
      const p = rel ? rel + "/" + name : name;
      if (dir) { if (p.split("/").length <= 5) queue.push(p); } else out.push(p);
    }
  }
  fileLists.set(root, out);
  return out;
}
// The same for a cloud conversation: the files of the container's work folder, asked
// from the server a folder at a time (a few at once), kept for half a minute. Folders
// that hold what nobody names by hand are not walked into.
const CLOUD_SKIP = /^(node_modules|target|dist|build|venv|__pycache__|vendor)$/;
let cloudFiles = null; // { at, list } or the promise of it
async function crawlCloud() {
  if (cloudFiles && (cloudFiles.then || Date.now() - cloudFiles.at < 30_000)) return (await cloudFiles).list;
  const acct = acctTurn;
  const job = (async () => {
    const out = []; let queue = [""], asked = 0;
    while (queue.length && out.length < 3000 && asked < 80) {
      const now = queue.splice(0, 4); asked += now.length;
      const got = await Promise.all(now.map((rel) => cloudList(rel, acct).then((v) => [rel, v.entries], () => [rel, []])));
      for (const [rel, entries] of got) for (const e of entries) {
        const p = rel ? rel + "/" + e.name : e.name;
        if (!e.dir) out.push(p);
        else if (p.split("/").length <= 5 && !CLOUD_SKIP.test(e.name)) queue.push(p);
      }
    }
    return { at: Date.now(), list: out };
  })();
  cloudFiles = job;
  let got = null;
  try { got = await job; } catch {}
  if (acct !== acctTurn) return []; // the former account's names
  cloudFiles = got;
  return got ? got.list : [];
}
// What "/" offers in a cloud conversation beside the app's own commands: the skills and commands
// Claude Code finds in the container, asked from the server and kept for half a minute. The list
// that is there is shown at once, and drawn again when a newer one comes.
// (Asked once: a server that does not know the question never answers, and the next "/" asks anew.)
let cloudSkills = null; // { at, list, asking }
function skillsInCloud() {
  if (!cloudSkills || (!cloudSkills.asking && Date.now() - cloudSkills.at >= 30_000)) {
    const acct = acctTurn, mine = cloudSkills = { at: Date.now(), list: cloudSkills ? cloudSkills.list : [], asking: true };
    cloudAsk({ t: "skill_list", id: newId("k") }, "skill_list", acct, 0).then((v) => v.skills || [], () => mine.list).then((list) => {
      Object.assign(mine, { at: Date.now(), list, asking: false });
      if (acct === acctTurn && popWant === "slash" && convCloud()) updatePopup();
    });
  }
  return cloudSkills.list;
}
/** Whether Claude answers the next message: the others do not know its commands. */
const claudeNext = () => (typeof convAgent !== "function" || convAgent() === "claude") && ((typeof replyId === "function" && replyId()) || "claude") === "claude";
// The kind that is being typed, also while nothing matches yet; "" once it was closed (Esc, sent,
// the box left), so that a list that comes late does not open it again.
let popWant = "";
function dropPopup() { if (popup) { popup.remove(); popup = null; } popItems = []; }
function closePopup() { popWant = ""; dropPopup(); }
// The word the caret is in, if it starts with / (at the very start) or @.
function popWord() {
  const i = E("input"); const v = i.value, at = i.selectionStart;
  const start = Math.max(v.lastIndexOf(" ", at - 1), v.lastIndexOf("\n", at - 1)) + 1;
  const w = v.slice(start, at);
  if (w.startsWith("@")) return { start, w, kind: "at" };
  if (w.startsWith(";") && prefs.snippets.length) return { start, w, kind: "snip" };
  if (start === 0 && w.startsWith("/") && !v.slice(at).trim()) return { start, w, kind: "slash" };
  return null;
}
async function updatePopup() {
  const pw = popWord();
  if (!pw) return closePopup();
  popWant = pw.kind;
  const box = boxNow(), late = () => box !== boxNow() || popWant !== pw.kind || popWord()?.w !== pw.w; // typed on, closed or left meanwhile
  let items;
  if (pw.kind === "slash") {
    items = SLASH.filter(([c]) => c.startsWith(pw.w.toLowerCase())).map(([c, k]) => ({ v: c + " ", n: c, d: t(k) }));
    // (In the cloud the line goes as it is typed: Claude Code knows them by these names.)
    const own = convCloud() ? (claudeNext() ? skillsInCloud().filter((c) => !SLASH.some(([n]) => n === "/" + c.name)) : []) : await customCommands(shownFolder());
    if (late()) return;
    items = items.concat(own.filter((c) => ("/" + c.name).toLowerCase().startsWith(pw.w.toLowerCase()))
      .map((c) => ({ v: "/" + c.name + " ", n: "/" + c.name, d: (c.kind === "skill" ? t("cmd.skill") : t("cmd.custom")) + (c.desc ? " · " + c.desc : "") })));
  } else if (pw.kind === "snip") {
    const q = pw.w.slice(1).toLowerCase();
    items = prefs.snippets.filter((sn) => sn.n.toLowerCase().includes(q)).slice(0, 12)
      .map((sn) => ({ v: sn.v, n: sn.n, d: sn.v.replace(/\s+/g, " ").slice(0, 60) }));
  } else {
    const cloud = convCloud(), root = cloud ? "" : await workRoot();
    if (root === null || late()) return;
    if (!cloud && !root) return closePopup();
    const q = pw.w.slice(1).toLowerCase();
    const files = cloud ? await crawlCloud() : await crawl(root);
    if (late()) return;
    const score = (p) => { const l = p.toLowerCase(), b = l.split("/").pop(); return b.startsWith(q) ? 0 : b.includes(q) ? 1 : l.includes(q) ? 2 : -1; };
    items = files.map((p) => [score(p), p]).filter(([sc]) => sc >= 0).sort((a, b) => a[0] - b[0] || a[1].length - b[1].length).slice(0, 12)
      .map(([, p]) => ({ v: "@" + p + " ", n: p.split("/").pop(), d: p }));
    if (!items.length && q) items = [{ v: null, n: t("at.none"), d: "" }];
  }
  if (!items.length) return dropPopup();
  // Drawn again for the same word, the chosen one stays chosen.
  const kept = popup && popKind === pw.kind && popFor === pw.w ? items.findIndex((it) => it.n === (popItems[popIdx] || {}).n) : 0;
  popKind = pw.kind; popItems = items; popIdx = Math.max(0, kept); popFor = pw.w;
  if (!popup) { popup = el("div", "menu popup"); E("input").parentElement.appendChild(popup); }
  popup.innerHTML = "";
  items.forEach((it, i) => {
    const b = el("button", i === popIdx ? "cur" : ""); b.type = "button"; b.innerHTML = "<span></span><small></small>";
    b.querySelector("span").textContent = it.n; b.querySelector("small").textContent = it.d;
    b.addEventListener("mousedown", (ev) => { ev.preventDefault(); pickPopup(i); });
    popup.appendChild(b);
  });
}
function pickPopup(i) {
  const it = popItems[i]; const pw = popWord();
  closePopup();
  if (!it || it.v == null || !pw) return;
  const inp = E("input"); const v = inp.value;
  inp.value = v.slice(0, pw.start) + it.v + v.slice(inp.selectionStart);
  inp.selectionStart = inp.selectionEnd = pw.start + it.v.length;
  inp.focus(); inp.dispatchEvent(new Event("input"));
}
let draftTimer = null;
E("input").addEventListener("input", () => { updatePopup(); clearTimeout(draftTimer); draftTimer = setTimeout(keepDraft, 400); });
// Esc stops Claude, as in Claude Code (↑ and the input history: cli.js).
E("input").addEventListener("keydown", (ev) => {
  if (popup || imeBusy(ev)) return;
  const i = E("input");
  if (ev.key === "Escape") popWant = "";
  if (ev.key === "Escape" && E("halt").classList.contains("show")) { ev.preventDefault(); E("halt").click(); }
});
E("input").addEventListener("blur", () => setTimeout(closePopup, 150));
E("input").addEventListener("keydown", (ev) => {
  if (!popup || imeBusy(ev)) return;
  if (ev.key === "ArrowDown" || ev.key === "ArrowUp") {
    popIdx = (popIdx + (ev.key === "ArrowDown" ? 1 : popItems.length - 1)) % popItems.length;
    popup.querySelectorAll("button").forEach((b, i) => b.classList.toggle("cur", i === popIdx));
    // The list scrolls with the keys, so the chosen one stays in sight.
    const cur = popup.querySelector("button.cur"); if (cur) cur.scrollIntoView({ block: "nearest" });
  } else if (ev.key === "Enter" && popKind === "slash" && popItems.some((it) => it.n.toLowerCase() === (popWord() || {}).w?.toLowerCase())) {
    // The command is already typed in full: Enter sends it rather than completing it again.
    closePopup(); return;
  } else if (ev.key === "Enter" || ev.key === "Tab") pickPopup(popIdx);
  else if (ev.key === "Escape") closePopup();
  else return;
  ev.preventDefault(); ev.stopImmediatePropagation();
}, true);
// Files dropped on the window (the app gets their paths): see takePath.
listen("tauri://drag-drop", async (e) => {
  const paths = (e.payload && e.payload.paths) || [], acct = acctTurn; // one account for the whole lot
  composer.classList.remove("drop");
  await takePaths(paths, acct);
});
listen("tauri://drag-enter", () => composer.classList.add("drop"));
listen("tauri://drag-leave", () => composer.classList.remove("drop"));
// Commands the app answers itself; the rest (/compact) go to Claude Code.
function handleSlash(text) {
  const [cmd, ...rest] = text.split(/\s+/), arg = rest.join(" ").toLowerCase();
  if (cmd === "/clear" || cmd === "/new") { newConversation(); return true; }
  if (cmd === "/handoff") { if (current) startHandoff(); else add(el("div", "note", escHtml(t("handoff.none")))); return true; }
  if (cmd === "/plan") { planBy[draftKey(current)] = !planOn(); drawPlanChip(); add(el("div", "note", escHtml(t(planOn() ? "plan.chipOn" : "plan.chipOff")))); return true; }
  if (cmd === "/model") {
    const ok = ["", "opus", "sonnet", "haiku", "fable"];
    if (ok.includes(arg) || arg === "default") { prefs.model = arg === "default" ? "" : arg; E("model").value = prefs.model; savePrefs(); }
    add(el("div", "note", escHtml(t("slash.modelNow", { m: prefs.model || t("model.default") }))));
    return true;
  }
  if (cmd === "/mcp") { openSettings("mcp"); return true; }
  if (cmd === "/memory") { openSettings("instructions"); return true; }
  if (cmd === "/bug") { reportDialog(); return true; }
  if (cmd === "/help") { add(el("div", "note", SLASH.map(([c, k]) => escHtml(c + "  " + t(k))).join("<br>"))); return true; }
  if (cmd === "/context") { add(el("div", "note", escHtml(contextNote()))); return true; }
  if (cmd === "/cost") {
    add(el("div", "note", escHtml(t("cost.note", { turns: convStats.turns, steps: convStats.steps, tokens: tk(convStats.tokens), cost: usd(convStats.cost) }))));
    return true;
  }
  return false;
}

let echoText = null; // the first message of a new conversation, drawn before the server echoes it
let boxEdits = 0; // up by one with every change its writer makes in the box
function boxEdited() { boxEdits++; if (draftFor !== null) draftEdits[draftFor] = boxEdits; }
E("input").addEventListener("input", boxEdited);
let rewindSent = false; // the conversation being created is a rewind: its start is not the beginning
// Unsent drafts, one per conversation (and one for a new one), kept across restarts. What was not
// sent and could not go back into its box is kept by the box it was written in, apart from what is
// written there ({box, text, rewind}), until it is taken up again or thrown away.
// Both are stored in one piece, what is kept under "~", by its box in few characters (so that a
// draft put beside another takes hardly more room than it had): a write is done whole or not at all, so a
// text that goes from one to the other is at every moment in one of them on the disk. (An earlier
// version stored what is kept by itself, under KEPT_KEY.)
// Each text has a number while the app runs, from box to box, into one and beside it: what is
// stored is told by that, and not by its words, which may be another one's as well.
// The pictures of what is kept are stored apart (PICS_KEY), only in the room the words leave. What
// has some says so with its words: `pics`, the number they are stored under and nothing else ever
// was, and `n`, how many there were. So they never come to another text, and a restart knows how
// many are gone. Both are left out when the words have no room otherwise.
const DRAFTS_KEY = "c2ly-drafts", KEPT_KEY = "c2ly-unsent";
let drafts = {}; try { drafts = JSON.parse(localStorage.getItem(DRAFTS_KEY) || "{}") || {}; } catch {}
const packKept = (k, pics = true) => k.reduce((all, x) => { (all[x.box] ||= []).push(x.rewind || (pics && x.pics) ? { text: x.text, ...(x.rewind && { rewind: x.rewind }), ...(pics && x.pics && { pics: x.pics, n: x.n }) } : x.text); return all; }, {});
const unpackKept = (all) => Object.entries(all || {}).flatMap(([box, l]) => l.map((x) => (typeof x === "string" ? { box, text: x, rewind: null } : { box, rewind: null, ...x })));
let kept = unpackKept(drafts["~"]); delete drafts["~"];
const keptApart = []; // (those that were stored in the one piece already, before the other went, are there once)
try { const had = kept.map((x) => x.box + "\n" + x.text); for (const x of JSON.parse(localStorage.getItem(KEPT_KEY) || "[]") || []) { const i = had.indexOf(x.box + "\n" + x.text); if (i < 0) keptApart.push(x); else had.splice(i, 1); } } catch {}
kept.push(...keptApart);
let textNo = 0, picsNo = Math.max(0, ...kept.map((x) => x.pics || 0));
const draftNo = {}; // the number of the draft in each box
/** All there is to store, by its number. */
function textsNow() {
  const all = new Map();
  for (const box of Object.keys(draftNo)) if (!(box in drafts)) delete draftNo[box];
  for (const [box, text] of Object.entries(drafts)) all.set((draftNo[box] ||= ++textNo), { box, text });
  for (const x of kept) {
    if (!x.pics && (x.images || x.lost)) { x.pics = picsNo = Math.max(Date.now(), picsNo + 1); x.n = (x.images || []).length + (x.lost || 0); }
    all.set((x.no ||= ++textNo), { box: x.box, text: x.text, rewind: x.rewind || null, ...(x.pics && { pics: x.pics, n: x.n }), beside: true });
  }
  return all;
}
let onDisk = textsNow(); // as they are stored
const PICS_KEY = "c2ly-unsent-pics", KEPT_PICS_ROOM = 1500000; // characters, all of them together
let picsSaid = true; // whether `pics` is stored with the words
let picsOn = "[]", picsFull = ""; // which are stored ([[pics, index…]…], the newest first); what had no room
{
  let all = {}; try { all = JSON.parse(localStorage.getItem(PICS_KEY) || "{}") || {}; } catch {}
  picsOn = JSON.stringify(Object.entries(all).map(([no, l]) => [+no, ...l.keys()]).sort((a, b) => b[0] - a[0]));
  for (const x of kept) {
    if (x.pics in all) x.images = all[x.pics];
    if (x.pics) x.lost = x.n - (x.images || []).length;
    for (const p of x.images || []) p.url = "data:" + p.media_type + ";base64," + p.data;
  }
}
const draftEdits = {}; // what `boxEdits` was when each was last written in
let draftFor = null; // (none has been opened yet)
savePics(); // (those of a text that went when the app was closed go too)
function keepDraft() {
  const v = E("input").value;
  if (draftFor === null) { if (!v.trim()) return; draftFor = draftKey(current); }
  if (v.trim() && !goneBoxes.has(draftFor)) drafts[draftFor] = v; else delete drafts[draftFor];
  saveDrafts();
}
function packed(all, pics = true) {
  const d = {}, k = []; for (const x of all.values()) if (!x.beside) d[x.box] = x.text; else if (x.text || pics) k.push(x);
  return JSON.stringify(k.length ? { ...d, "~": packKept(k, pics) } : d);
}
function putBoxes(all) {
  const write = (pics) => { try { localStorage.setItem(DRAFTS_KEY, packed(all, pics)); picsSaid = pics; return true; } catch { return false; } };
  const put = () => {
    if (write(true)) return true;
    if (picsOn !== "[]") { localStorage.removeItem(PICS_KEY); picsOn = "[]"; if (write(true)) return true; } // words before pictures
    return write(false);
  };
  let ok = put();
  const apart = localStorage.getItem(KEPT_KEY);
  if (apart !== null) {
    localStorage.removeItem(KEPT_KEY); // it is in the one piece now, or its room is needed for that
    if (!ok && !(ok = put())) try { localStorage.setItem(KEPT_KEY, apart); } catch { for (const x of keptApart) onDisk.delete(x.no); }
  }
  if (ok) onDisk = all;
  return ok;
}
/** Stores all of it. Without room for all: each change by itself, those that take least first, and
 *  the others stay stored as they were, in the box where they were. */
function storeDrafts() {
  const now = textsNow(); if (putBoxes(now)) return true;
  let done = new Set();
  const was = () => onDisk, same = (a, b) => JSON.stringify(a) === JSON.stringify(b);
  const mixed = (set, old = was()) => new Map([...now].map(([no, x]) => [no, set.has(no) ? x : old.get(no)]).filter(([, x]) => x));
  // (A box holds one draft: one that comes into it, only with the one that leaves it.)
  const withIt = (no) => {
    const set = new Set(done);
    for (let n = no; n !== undefined && !set.has(n);) { set.add(n); const x = now.get(n); n = x.beside ? undefined : [...was()].find(([m, y]) => m !== n && now.has(m) && !y.beside && y.box === x.box)?.[0]; }
    return set;
  };
  putBoxes(mixed(done)); // what is gone makes room
  const each = [...now.keys()].filter((no) => !same(now.get(no), was().get(no))).map(withIt).map((set) => [packed(mixed(set), false).length, set]).sort((a, b) => a[0] - b[0]);
  for (const [, set] of each) { const all = new Set([...done, ...set]); if (all.size > done.size && putBoxes(mixed(all))) done = all; }
  return false;
}
/** Stores the pictures there is room for, the newest first: what has just come back is wanted most.
 *  The others are here only until the app is closed (`unsaved`: how many of each). */
function savePics() {
  let room = KEPT_PICS_ROOM;
  const want = kept.filter((x) => x.images && picsSaid && onDisk.get(x.no)?.pics === x.pics).sort((a, b) => b.pics - a.pics)
    .map((x) => [x, x.images.filter((p) => p.data.length <= room && ((room -= p.data.length), true))]).filter(([, l]) => l.length);
  const names = (some) => JSON.stringify(some.map(([x, l]) => [x.pics, ...l.map((p) => x.images.indexOf(p))]));
  const put = (some) => {
    try {
      if (some.length) localStorage.setItem(PICS_KEY, JSON.stringify(Object.fromEntries(some.map(([x, l]) => [x.pics, l.map(({ media_type, data }) => ({ media_type, data }))]))));
      else localStorage.removeItem(PICS_KEY);
    } catch { return false; }
    picsOn = names(some); return true;
  };
  // (Not tried again at every letter written: only when there is less of the words, or another picture.)
  const words = (localStorage.getItem(DRAFTS_KEY) || "").length, full = JSON.parse(picsFull || "[]");
  if (names(want) !== picsOn && !(full[0] === names(want) && full[1] === picsOn && full[2] <= words)) {
    picsFull = "";
    if (!put(want)) {
      put([]);
      const some = []; // (each by itself: a large one leaves its room to the next)
      for (const [x, l] of want) { const at = some.push([x, []]) - 1; for (const p of l) { some[at][1].push(p); if (!put(some)) some[at][1].pop(); } if (!some[at][1].length) some.pop(); }
      picsFull = JSON.stringify([names(want), picsOn, words]);
    }
  }
  const on = new Map(JSON.parse(picsOn).map(([no, ...l]) => [no, l.length])); let other = false, elsewhere = 0;
  for (const x of kept) if (x.images) {
    const out = x.images.length - (on.get(x.pics) || 0), was = x.unsaved || 0; if (out === was) continue;
    x.unsaved = out; other = true; if (out > was && x.box !== draftFor) elsewhere += out - was;
  }
  if (other) drawKept(); // (it says so of the box that is open)
  if (elsewhere) add(el("div", "note err kept", escHtml(t("kept.picsNow", { n: elsewhere }))));
}
/** Whether the words of that one are stored: as what it is, or still where it was. */
const isStored = (no, x) => onDisk.get(no)?.text === x.text;
/** No room for them: said once, and tried again until there is. */
let draftsWait = 0, draftsTold = false, keptTold = false;
function saveDrafts() {
  clearTimeout(draftsWait); draftsWait = 0;
  if (!storeDrafts()) draftsWait = setTimeout(saveDrafts, 10000);
  savePics();
  owedDone();
  const lost = [...textsNow()].filter(([no, x]) => !isStored(no, x)), draft = lost.some(([, x]) => !x.beside), beside = lost.some(([, x]) => x.beside);
  if (draft && !draftsTold) add(el("div", "note err kept", escHtml(t("kept.draftOnlyNow"))));
  if (beside && !keptTold) add(el("div", "note err kept", escHtml(t("kept.onlyNow"))));
  draftsTold = draft; keptTold = beside;
}
/** Boxes that have another name from now on ([from, to]). Written down with it (`prefs.owed`) for
 *  as long as something is stored under the former name: a restart goes on with it. */
function renameBoxes(pairs, newer = false) {
  pairs = pairs.filter(([from, to]) => from !== to);
  const owed = [...(prefs.owed || []).map(([from, to]) => [from, pairs.find((p) => p[0] === to)?.[1] ?? to]), ...pairs].filter(([from, to]) => from !== to);
  if (owed.length) prefs.owed = owed;
  for (const [from, to] of pairs) moveDraft(from, to, newer);
  owedDone();
}
function owedDone() {
  if (!prefs.owed) return;
  const boxes = new Set([...onDisk.values()].map((x) => x.box)), left = prefs.owed.filter(([from]) => boxes.has(from));
  if (left.length) prefs.owed = left; else delete prefs.owed;
  if (savePrefs()) return;
  // No room to say whose they are, and they are stored under the name that whoever signs in with
  // this key next goes by at first, who may be another employee: not stored at all, then.
  const said = (prefsStored().owed || []).map(String), open = left.filter((x) => / \?/.test(x[0]) && !/ \?/.test(x[1]) && !said.includes(String(x))).map(([from]) => from);
  if (open.length) putBoxes(new Map([...onDisk].filter(([, x]) => !open.includes(x.box))));
}
/** A box is a conversation's (or the new one's) and the employee's who writes in it (see
 *  `connKey`): a conversation of a shared project is open to several. */
const boxOf = (id, who) => (id || "new") + " " + who;
const newDraft = (who) => boxOf("", who);
const draftKey = (id) => boxOf(id, connKey());
/** What was written in one box is another's from now on. Two texts are never made one: what is on
 *  the screen, else the newer (`newer`: that of `from`), is the draft there, and the other is kept
 *  beside it. */
function moveDraft(from, to, newer = false) {
  if (from === to) return;
  const here = draftFor === from || draftFor === to; if (here) keepDraft();
  textsNow(); // (each has its number)
  const was = drafts[from], had = drafts[to], shown = here ? drafts[draftFor] : newer ? was || had : had || was;
  // An empty box that is open takes what is there; not while something else is on its way out of it.
  const takes = here && !shown && boxFree() && !withFiles() && !sending.size;
  const draft = shown || (takes ? was || had : ""), two = [[had, draftNo[to]], [was, draftNo[from]]].filter(([x]) => x);
  // (The same words twice are one: the one that is stored.)
  const it = draft ? two.filter(([x]) => x === draft).sort((a, b) => isStored(b[1], { text: draft }) - isStored(a[1], { text: draft }))[0] : null;
  const beside = two.filter(([x]) => x !== draft);
  if (draftEdits[from] !== undefined) { draftEdits[to] = Math.max(draftEdits[to] || 0, draftEdits[from]); delete draftEdits[from]; }
  for (const box of [from, to]) { delete drafts[box]; delete draftNo[box]; } if (draft) { drafts[to] = draft; draftNo[to] = it[1]; }
  if (draftFor === from) draftFor = to;
  kept = [...kept.map((x) => (x.box === from ? { ...x, box: to } : x)), ...beside.map(([text, no]) => ({ box: to, text, rewind: null, no }))];
  drawKept(); saveDrafts();
  besideMoved(from, to);
  if (takes && draft) intoBox(draft, null, false);
}
function switchDraft(id) {
  boxTurn++; closePopup();
  if (typeof histLeave === "function") histLeave(); // what is being written, not what was looked at
  keepDraft();
  const was = draftFor;
  draftFor = draftKey(id); besideSwitch(was);
  const i = E("input"); i.value = drafts[draftFor] || ""; i.style.height = "auto";
  if (i.value) i.style.height = Math.min(i.scrollHeight, 240) + "px";
  drawKept();
}
// A conversation that its owner deletes takes along what was written in it and not sent: once the
// server says which it has deleted for this computer (an older one does not: then it stays). That
// one is no longer in the list says nothing, the list has the latest ones only.
const goneBoxes = new Set(); // nothing is kept for these any more, whatever comes late
function convsGone(ids, who = connKey()) {
  for (const id of ids) {
    const box = boxOf(id, who); goneBoxes.add(box);
    // What is on its way there goes no more, and does not come back.
    for (const all of [unacked, sentLog]) for (const [no, u] of all) if (u.box === box) { u.back = "gone"; if (unacked.delete(no)) notWaited(no); }
    if (box !== draftFor && besides.has(box)) { besides.get(box).ups.forEach(cancelUp); besides.delete(box); }
    if (box !== draftFor) { delete drafts[box]; delete draftNo[box]; delete draftEdits[box]; } // (else as it is left: keepDraft)
  }
  saveKept(kept.filter((x) => !goneBoxes.has(x.box)));
}
/** One that is in the list is there (put back from a backup under its old name). */
function convsHere() { for (const c of sessions) goneBoxes.delete(boxOf(c.id, connKey())); }
// Messages sent and not yet heard of by the server ({msg, typed, at} by id): a link that
// died without a word takes what is written to it; these go again once connected (the
// server takes an id once), and the text comes back to the box if they never arrive.
const unacked = new Map();
// Not answered at once: the link may be dead without knowing it; check it then.
function probeSoon(id) { setTimeout(() => { if (unacked.has(id)) invoke("probe_link").catch(() => {}); }, 3000); }
function messageId() { return "m" + Date.now().toString(36) + Math.random().toString(36).slice(2, 8); }
const UNACKED_GIVE_UP_MS = 3 * 60 * 1000;
// Each entry belongs to the employee who wrote it (`conn`), and goes again only on a line the
// server has said is theirs (`lineKnown`: the figures came on it, with the employee's number; the
// key may be another's by now). One that begins a new conversation goes again only to a server
// that takes it once, also when it was heard and its conversation not.
let lineKnown = false;
function resendUnacked() {
  tooLate(); // the computer may have slept: what is over is not sent once more
  if (!lineKnown) return;
  const here = connKey(), sure = !!(lastUsage && lastUsage.rewind_ids);
  for (const [id, u] of unacked) {
    if (u.conn !== here || (u.begins && !sure)) continue;
    const s = sentLog.get(id); if (s) s.again = true;
    invoke("control", { msg: u.msg }).catch(() => {});
  }
}
function tooLate() {
  const now = Date.now();
  for (const [id, u] of unacked) {
    // (`first`: a task's message, sent again under its id. The server knows that only for so long.)
    if (now - u.at >= UNACKED_GIVE_UP_MS || (u.first && Math.abs(now - u.first) >= SCHED_SAME_MS)) giveBack(id);
  }
}
setInterval(tooLate, 5000);
// Sent some seconds ago and not heard of yet: said above the box, with the words. Without it they
// are nowhere to be seen until the server answers or they come back.
const ON_ITS_WAY_MS = 3000;
function drawOnItsWay() {
  const now = Date.now(), here = connKey();
  const mine = [...unacked.values()].filter((u) => u.box === draftFor && u.conn === here && !u.heard && now - u.at >= ON_ITS_WAY_MS
    && !((starts.get(current) || {}).words || []).includes(u.msg.text)); // (those are shown in the conversation)
  const old = document.getElementById("onway");
  if (!mine.length) { if (old) old.remove(); return; }
  const x = mine[0].typed || "📎", text = t("onway.text", { n: mine.length, text: x.length > 60 ? x.slice(0, 60) + "…" : x });
  if (old) { if (old.textContent !== text) old.textContent = text; return; }
  const bar = el("div", "rewind onway", ""); bar.id = "onway"; bar.textContent = text;
  E("rewind").after(bar);
}
setInterval(() => { if (unacked.size || document.getElementById("onway")) drawOnItsWay(); }, 1000);
/** The new conversation of this message is not coming (or not from here): nothing waits for it.
 * What a later message waits for is left alone. */
function notWaited(id) { if (newFor === id && id) { wantNew = false; newFor = null; echoText = null; rewindSent = false; } }

// (Kept by the connection alone before, and once for all of them: given to the employee it is
// known by, once, and to nobody when it is about to be, or may have become, another's.)
const surelyOne = (c) => !!knownMe(c) && !c.invite && !c.needInvite && !c.pending && c.prevProfile === undefined && new Set(Object.values(c.me)).size === 1;
{ const owed = prefs.owed; delete prefs.owed; if (owed) renameBoxes(owed); }
if (!prefs.byOwner) {
  // (As they were then: one may have become another's since, and no more be stored of it than that.)
  const were = prefs.connections.map((c) => c.ex ? { ...c, me: { [idKey(c)]: c.ex } } : c);
  for (const c of prefs.connections) delete c.ex;
  const pairs = were.filter(surelyOne).map((c) => ["new " + c.id, newDraft(ownerOf(c))]);
  if (were.length === 1 && surelyOne(were[0])) {
    const me = ownerOf(were[0]);
    pairs.push(["", newDraft(me)]);
    // (The one history of before: it goes there in cli.js. None: the room is for the rest.)
    try { if (localStorage.getItem("c2ly-history")) prefs.histFor = me; } catch {}
    // (A conversation's by its number alone.)
    for (const id of new Set([...Object.keys(drafts), ...kept.map((x) => x.box)])) if (id && !/ /.test(id)) pairs.push([id, boxOf(id, me)]);
  }
  for (const g of prefs.localGone || []) { const c = were.find((x) => x.id === g.conn); if (c) g.conn = surelyOne(c) ? ownerOf(c) : ""; }
  prefs.localGone = (prefs.localGone || []).filter((g) => g.conn);
  prefs.byOwner = 1; renameBoxes(pairs); savePrefs(); // (stored with what is still owed of it, or not at all)
}
function saveKept(all) { kept = all; drawKept(); saveDrafts(); return kept.every((x) => isStored(x.no, x)); }
/** Whether its words are stored, as this or still as the draft they were (`from`: it was the draft
 *  of that box until now, and is it no more). `images` stay with it, `lost` more are gone. */
function keepUnsent(box, text, rewind, from = null, images = [], lost = 0) {
  if (goneBoxes.has(box)) return true;
  const x = { box, text, rewind: rewind ? { session: rewind.session, at: rewind.at, since: rewind.since } : null, ...(images.length && { images }), ...(lost && { lost }) };
  if (from !== null && drafts[from]) { textsNow(); x.no = draftNo[from]; delete drafts[from]; delete draftNo[from]; }
  return saveKept([...kept, x]);
}
/** Its words, and what there is of its pictures. */
function keptText(x, words = x.text) {
  const n = (x.images || []).length;
  return [words, n && t("kept.pics", { n }), x.unsaved && t("kept.picsNow", { n: x.unsaved }), x.lost && t("kept.picsLost", { n: x.lost })].filter(Boolean).join(" · ");
}
function drawKept() {
  document.querySelector("#keptbar")?.remove();
  const mine = kept.filter((x) => x.box === draftFor); if (!mine.length) return;
  const x = mine[0], bar = el("div", "rewind", "<span></span>"); bar.id = "keptbar";
  bar.querySelector("span").textContent = t(x.rewind ? "kept.rewrite" : "kept.message", { n: mine.length, text: keptText(x, x.text.length > 60 ? x.text.slice(0, 60) + "…" : x.text) });
  const button = (k, f) => { const b = el("button", ""); b.type = "button"; b.textContent = t(k); b.addEventListener("click", f); bar.appendChild(b); };
  if (x.text || x.images) button(x.rewind ? "kept.goOn" : "kept.toBox", () => {
    if (x.box !== draftFor || !boxFree() || (x.images && withFiles())) { tell(t("kept.full")); return; } // what is being written stays
    kept = kept.filter((y) => y !== x); draftNo[draftFor] = x.no; intoBox(x.text, x.rewind, true, x.images); drawKept(); // (stored once, as the draft it is now)
    if (x.lost) add(el("div", "note err kept", escHtml(t("kept.picsLost", { n: x.lost })))); // the bar that said so is gone
  });
  button("kept.drop", async () => { if (await askConfirm(t("kept.dropAsk", { text: keptText(x) }), t("kept.drop"), true)) saveKept(kept.filter((y) => y !== x)); });
  E("rewind").after(bar);
}
// (A send that waits for its files is to take along what was there when it was pressed.)
const boxFree = () => !E("input").value.trim() && !rewindFrom && !sendWhenDone;
/** Words into the open box, to be looked at and sent again: as what they were. */
function intoBox(text, rewind, focus, images = []) {
  boxEdited();
  if (images.length) { pending = pending.concat(images); drawAttachments(); }
  if (rewind) startRewind(rewind.session, rewind.at, text, rewind.since, focus, true);
  else { const i = E("input"); i.value = text; i.style.height = "auto"; i.style.height = Math.min(i.scrollHeight, 240) + "px"; if (focus) i.focus(); }
  keepDraft();
}
// What was sent, by id ({typed, box, conn, rewind, images}): an answer that comes later is for that one,
// whatever was sent since. `box` becomes the new conversation's once it is known.
const sentLog = new Map();
let lastHere = null; // the last of them
function noteSent(id, u) {
  sentLog.set(id, u); lastHere = u;
  // Pictures are large. A message may still be refused after it was accepted (its conversation could
  // not be started): the last few keep theirs, and of the others it is only known how many there were.
  let n = 0;
  for (const [k, x] of [...sentLog].reverse()) if (x.images && x.images.length && !unacked.has(k) && ++n > 5) { x.lost = x.images.length; delete x.images; }
  if (sentLog.size > 200) for (const k of sentLog.keys()) if (k !== id && !unacked.has(k)) { sentLog.delete(k); break; }
}
/** Pictures or files are beside the box: old words put there would go along with them. */
const withFiles = () => pending.length > 0 || readingHere() || uploads.some((u) => !u.panel);
/** Whether the box still holds this message as it was sent: not the same words written again. */
const inBox = (id, u) => !!u && sending.has(id) && u.edits === boxEdits && !sendWhenDone && !rewindFrom && E("input").value.trim() === u.typed;
/** It was not sent: its words go back to where they were written, whichever conversation or
 * account is open by now, and are never sent again by themselves. Into the box when that is open
 * and free, else kept beside it. `why` is said first. */
function backToBox(id, u, why = "") {
  const mine = u.conn === connKey(); // (it is of no concern to another employee)
  const say = (k) => { if (mine) add(el("div", "note err kept", escHtml((why ? why + " " : "") + t(k)))); };
  if (u.back || goneBoxes.has(u.box)) return; // once
  u.back = "kept";
  if (schedIds.has(id)) return; // a task keeps its own words, and is owed (scheduleNot)
  const pics = u.images || [];
  if (!u.typed && !pics.length && !u.lost) { say("chat.notSentBare"); return; }
  // (Not into the box while a new conversation is about to open in its place.)
  // (The box may still hold them, when the answer is quicker than the end of the sending.)
  // (Pictures in the box are nowhere else: with them it is kept beside it, where they are stored.)
  if (mine && !pics.length && !u.lost && u.box === draftFor && !newFor && ((boxFree() && !withFiles()) || inBox(id, u))) { u.back = "box"; intoBox(u.typed, u.rewind, false); say("chat.notSentBox"); return; }
  keepUnsent(u.box, u.typed, u.rewind, null, pics, u.lost);
  say(u.box === draftFor ? "chat.notSentKept" : "chat.notSentThere");
}
/** It did not leave this computer (`from`: the box it was in; why, is said apart). Still in its box
 * as it was, it stays there as what it was; else what was written since stays, and it is kept beside. */
function notGone(id, from) {
  const u = sentLog.get(id); unacked.delete(id);
  if (!u || u.back) return;
  u.back = "box";
  if (schedIds.has(id)) return; // runSchedule takes its words away again
  if (u.box === draftFor && inBox(id, u)) { if (u.rewind) startRewind(u.rewind.session, u.rewind.at, u.typed, u.rewind.since, false, true); return; }
  const there = from !== draftFor && draftIs(from, u); // left with it still in there
  // Its box is left: its pictures go with it, not to what is written now.
  const pics = u.box === draftFor ? [] : u.images || [];
  if (there && !u.rewind && !pics.length) return;
  if (pics.length) besideGone(pics);
  if (u.typed || pics.length) keepUnsent(u.box, u.typed, u.rewind, there ? from : null, pics);
}
/** Whether that draft is this message as it was sent, and was not written again since. */
const draftIs = (box, u) => (draftEdits[box] || 0) <= u.edits && (drafts[box] || "").trim() === u.typed;
/** The server did not take it on after all; why, is said apart (`error`). */
function refusedMsg(id) {
  const u = sentLog.get(id) || unacked.get(id);
  unacked.delete(id); notWaited(id);
  if (u) backToBox(id, u);
  scheduleNot(id, "refused");
}
/** An error in the conversation that is open. After a turn that failed, the last message written
 * here may be put into the box again: that one, and nothing is sent without its writer. */
function errorNote(text, live) {
  // (What was picked and is not had, but it answers: nothing failed, and nothing is to be sent again.)
  const answers = /; (?:it answers with \S+|it has not said which one it answers with)$/.test(text);
  const n = add(el("div", answers ? "note" : "note err", escHtml(serverText(text)))), u = lastHere;
  if (answers || !live || renderAt || !u || u.back || !u.typed || u.box !== draftFor || u.conn !== connKey() || /^Your message was not sent/.test(text)) return;
  const b = el("button", "ghost small retry", ""); b.type = "button"; b.textContent = t("msg.again");
  b.addEventListener("click", () => {
    if (u.back) { b.remove(); return; } // it has come back by itself
    if (u.box !== draftFor || !boxFree() || (u.images?.length && withFiles())) { tell(t("kept.full")); return; }
    b.remove(); intoBox(u.typed, null, true, u.images);
  });
  n.appendChild(b);
}
/** A message that did not arrive in time. */
function giveBack(id, why = "") {
  const u = unacked.get(id); if (!u) return;
  unacked.delete(id); notWaited(id);
  if (u.heard) return; // it has come: only its conversation was not heard of
  backToBox(id, sentLog.get(id) || u, why);
  if (why) scheduleNot(id, "locked"); // (refused at the door; without a word it is not known, and asked again)
}
/** Whose box it is: the account, and the conversation or the new one that is being written. */
let boxTurn = 0; // up by one with every change of conversation
// Up by one with every change of account: whatever waited over it belongs to the former one, and
// does nothing any more. (A connection's name is not enough: one may come back to it.)
let acctTurn = 0;
/** Another account comes into use: what the former one had under way or had chosen ends here. */
function accountLeft() {
  acctTurn++; boxTurn++; closePopup();
  for (const u of [uploads, ...[...besides.values()].map((x) => x.ups)].flat()) u.state = "cancelled";
  besides.clear(); uploads = []; pending = []; pendingFolder = null; sendWhenDone = null; handoff = null; attaching.clear();
  for (const k of Object.keys(downloads)) delete downloads[k];
  cloudFiles = null; cloudSkills = null;
  if (reportDlg) { reportDlg.remove(); reportDlg = null; }
  // A copy of the one's conversations or files that is being made, or put back, is not the other's.
  backupOver("", true);
  if (lb.restoring || lb.asked) restoreOver(t("lb.rleft")); else lb.said = null;
  if (imWait) imWait.reject(new Error("another account is in use now")); imWait = null; Object.assign(im, { busy: false, note: "" });
  if (ex.busy) mineExportFailed(""); Object.assign(ex, { error: "", path: "", old: false });
  waitsOver("");
  // Nor are the one's settings the other's: each is asked for again when it is looked at. (They
  // stayed, so that the one's instructions could be read, and saved, under the other's name.)
  instText = instDraft = memState = ccValues = plugins = cloud = shop = account = companions = null; ccTyped = {}; plugQ = ""; cancels.clear(); askedModelNames = false;
  settingsError = instNotice = acctNotice = cloudCode = "";
  if (typeof cloudForget === "function") cloudForget();
  // What was sent waits under its employee's name; nothing on the next one's page is taken for it.
  wantNew = false; newFor = null; echoText = null; rewindSent = false; sentImages = []; lastHere = null; starts.clear();
  refineUndo = null; E("refineundo").hidden = true;
  if (typeof shellForget === "function") shellForget();
  drawAttachments();
}
/** The same when part of it may have been said already while the line was down: what is written in
 * it is read from the server, or it would stand at "starting" for ever. */
function openMadeLate(session) { echoText = null; if (lastHere && lastHere === sentLog.get(newFor)) sentImages = []; if (openMade(session)) loadHistory(session); }
/** The new conversation that was waited for is there. It opens by itself, but not over another one
 * in which something is being written, sent or attached: then it is only said, with the way to it. */
function openMade(session) {
  const s = sentLog.get(newFor), own = sending.has(newFor), still = inBox(newFor, s), text = E("input").value.trim();
  if (s) { s.box = boxOf(session, s.conn); s.rewind = null; }
  folderCreated(session);
  const busy = (text && !still) || readingHere() || picking || rewindFrom || [...sending.keys()].some((x) => x !== newFor)
    || uploads.some((u) => !u.panel) || pending.some((p) => !(own && s && (s.images || []).includes(p)));
  if (current && busy) {
    notWaited(newFor); wantNew = false; newFor = null;
    const n = add(el("div", "note", escHtml(t("chat.newReady")))), b = el("button", "ghost small", ""); b.type = "button"; b.textContent = t("chat.newOpen");
    b.addEventListener("click", () => openConv(session)); n.appendChild(b);
    return false;
  }
  if (current) boxTurn++;
  if (still) { E("input").value = ""; pendingFolder = null; }
  planBy[draftKey(session)] = planBy[draftKey("")]; planBy[draftKey("")] = false; current = session; wantNew = false; newFor = null; resetChat(null); tabsAdd(session);
  // What is in the box, and is typed from now on, belongs to the new conversation.
  for (const one of attaching) if (one.box === draftFor) one.box = draftKey(session); // (also what is being read for it)
  textsNow(); { const no = draftNo[draftFor]; delete drafts[draftFor]; delete draftNo[draftFor]; draftFor = draftKey(session); if (!drafts[draftFor]) draftNo[draftFor] = no; } keepDraft(); drawKept();
  // The first message shows at once; Claude's process (and the device's MCP servers)
  // can take a while to start, so a note says so until the first event arrives.
  if (lastMark === undefined && !rewindSent) lastMark = null; // a fresh conversation: nothing before its first message
  rewindSent = false;
  if (echoText != null) {
    render("user", echoText); echoNode = msgs.querySelector(".m.user");
    const was = starts.get(session); // (the server may have said it before the conversation was there)
    starts.set(session, { ...(was || { on: true, words: [], at: Date.now(), mine: true }), agent: s && s.agent });
    drawStart();
  }
  return true;
}
const boxNow = () => String(boxTurn);
const sending = new Map(); // the messages on their way out of the box: id → what it held, and whose draft it was
async function sendMsg(ev, id = messageId()) {
  // Pressed again while the same words are still on their way out: once is enough.
  const held = boxNow() + "\n" + boxEdits; if ([...sending.values()].some((s) => s.held === held)) return;
  sending.set(id, { held, draft: draftFor });
  try {
    return await sendNow(id);
  } finally { sending.delete(id); }
}
async function sendNow(id) {
  const from = current; // before anything waits: it is this conversation that is written to
  const inCloud = convCloud(); // (and where a new one begins, as it was shown when this was pressed)
  const box = boxNow(), acct = acctTurn, at = sending.get(id), images0 = pending.slice();
  const agent = typeof convAgent === "function" ? convAgent() : "claude"; // (a new conversation is not in the list yet)
  const typed = E("input").value.trim(), edits = boxEdits;
  // Being read: a moment, and it is pressed again with everything in sight.
  if (readingHere()) { sendWhenDone = null; add(el("div", "note", escHtml(t("up.reading")))); return; }
  // Files still on their way: the message goes by itself once they are there (uploadsSettled).
  if (uploads.some((u) => !u.panel && (u.state === "waiting" || u.state === "sending"))) {
    if (!sendWhenDone) add(el("div", "note", escHtml(t("up.wait"))));
    sendWhenDone = { box, typed, edits, redo: rewindFrom, images: images0, files: uploads.filter((u) => !u.panel), to: sendTo() };
    return;
  }
  sendWhenDone = null;
  const ups = uploads.filter((u) => !u.panel && u.state === "done");
  if (!typed && !pending.length && !ups.length) return;
  closePopup();
  const clear = () => { E("input").value = ""; E("input").style.height = "auto"; drawBang(); keepDraft(); };
  if (bangOn()) {
    remember(typed);
    if (!(await runBang(typed.slice(1)))) return;
    if (box === boxNow()) clear(); else if ((drafts[at.draft] || "").trim() === typed) delete drafts[at.draft];
    return true; // done, with nothing to send
  }
  if (!pending.length && !ups.length && handleSlash(typed)) { remember(typed); clear(); return true; }
  // Their files are locked: nothing is sent, the words stay in the box, and it is said why.
  if (typeof vaultHolds === "function" && vaultHolds()) return;
  // Another one was opened meanwhile, or another account is in use: the draft stays where it was
  // written, and that is said, or it would be taken for sent.
  // (A conversation may also have opened by itself, and put away what was to be written anew.)
  const redo = rewindFrom;
  const left = () => {
    if (acct !== acctTurn) return true; // (what another employee wrote is of no concern to this one)
    if (box === boxNow() && rewindFrom === redo) return false;
    if (redo) { add(el("div", "note err", escHtml(t("chat.notSentThere")))); return true; }
    add(el("div", "note err", escHtml(t("chat.leftUnsent", { n: from ? listed().find((c) => c.id === from)?.title || "…" : t("slash.clear") }))));
    return true;
  };
  // The line has just come up, and the server has not said yet whose it is.
  const ours = async () => {
    if (!online || lineKnown || (await whenOnline(15000)) || !online) return !left();
    if (!left()) add(el("div", "note err", escHtml(t("chat.notSent", { err: serverText(NOT_SAID) }))));
    return false;
  };
  // In the cloud the line goes as it is typed: Claude Code finds the command there. What this
  // computer has under the same name is another project's, and stays here.
  const own = pending.length || ups.length || inCloud ? null : await expandCustom(typed);
  if (left() || !(await ours())) return;
  const said = own ?? typed;
  // Files that went to the cloud container: the message ends with where they are.
  let text = said + (ups.length ? (said ? "\n\n" : "") + FILES_MARK + " " + ups.map((u) => u.remote).join(" | ") : "");
  // A conversation kept on this computer goes back to the server first.
  if (typeof ensureOnServer === "function" && !(await ensureOnServer(rewindFrom ? rewindFrom.session : from))) return;
  if (left() || !(await ours())) return;
  const known = !!(lastUsage && lastUsage.rewind_ids);
  // Where it belongs: the empty page it was begun on may have become its conversation meanwhile.
  const made = current, home = () => (made ? draftKey(made) : at.draft || draftKey(from));
  try {
    // Files first, as the owner asked; a refusal or a failure stops the send.
    if (rewindFrom && !E("rwfiles").hidden && E("rwfiles").querySelector("input").checked) {
      if (!(await restoreSince(rewindFrom.session, rewindFrom.since)) || left()) return;
    }
    // (A command is one only at the very start: what `!` commands said goes with the next message.)
    if (!inCloud || !/^\/[^\s/]+(\s|$)/.test(text)) text = takeShellNotes(at.draft) + text;
    if (!current) { wantNew = true; newFor = id; newKnown = known; echoText = text; rewindSent = false; }
    const images = images0.map(({ media_type, data }) => ({ media_type, data }));
    sentImages = images0.map((a) => a.url);
    const folder = pendingFolder || (!current && !prefs.noFolder ? prefs.lastFolder || activeConn().root || null : null);
    if (rewindFrom) {
      const r = rewindFrom;
      cancelRewind();
      wantNew = true; newFor = id; newKnown = known; echoText = text; rewindSent = true;
      folderSent(null, listed().find((c) => c.id === r.session)?.folder); // the new one works where the old one did
      // A server that does not know the id would do it twice: there it is not sent again.
      const msg = { t: "chat_rewind", id: known ? id : undefined, session: r.session, at: r.at || undefined, text, model: prefs.model || null, effort: prefs.effort || null, images, plan: planOn() };
      noteSent(id, { typed, box: home(), conn: connKey(), rewind: r, images: images0, edits, agent });
      if (known) unacked.set(id, { msg, typed, at: Date.now(), conn: connKey(), box: home(), begins: true, rewind: r });
      await invoke("control", { msg }).catch((e) => { folderNotSent(null); notGone(id, at.draft); throw e; });
      probeSoon(id);
    } else {
      const agentNew = !current && typeof newAgent !== "undefined" && newAgent !== "claude" ? newAgent : null;
      // Claude's model and effort go to Claude only; another assistant gets its own picks.
      const who = typeof convAgent === "function" ? convAgent() || "claude" : "claude";
      const other = who !== "claude" ? who : null;
      // Another assistant picked to answer this one: "@Name …" (unless already typed).
      const to = current && typeof replyId === "function" ? replyId() : null;
      if (to && !/^\s*[@＠]/.test(text)) text = "@" + agentName(to) + " " + text;
      if (to) { replyTo = null; drawAgentChip(); }
      const msg = { t: "chat_send", session: current, text, model: other ? agentPick("model", other) : prefs.model || null, effort: other ? agentPick("effort", other) : prefs.effort || null, images, folder, plan: planOn(), place: !current && cloudOn() ? (inCloud ? "cloud" : "computer") : null, ask: cloudOn() ? !!prefs.askFirst : null, agent: agentNew, id };
      noteSent(id, { typed, box: home(), conn: connKey(), images: images0, edits, agent });
      unacked.set(id, { msg, typed, at: Date.now(), conn: connKey(), box: home(), begins: !current && known, first: schedFirst(id) });
      folderSent(from, folder);
      await invoke("control", { msg }).catch((e) => { folderNotSent(from); notGone(id, at.draft); throw e; });
      if (!current) { newPlace = "computer"; if (typeof newAgent !== "undefined") newAgent = "claude"; } // the next new conversation starts on this computer, with Claude, again
      probeSoon(id);
    }
    follow = true; keepBottom(); // a sent message always brings its answer into view
    if (typed) remember(typed, sentLog.get(id)?.conn);
    // What went is taken away, and only that: the box may be another conversation's by now, or
    // another account's, with words, pictures and a folder of its own.
    const back = sentLog.get(id)?.back === "box"; // refused already, and its words are in the box again
    if (box === boxNow()) {
      pendingFolder = null;
      if (!back && boxEdits === edits && E("input").value.trim() === typed) { E("input").value = ""; E("input").style.height = "auto"; }
    }
    if (!back && at.draft !== draftFor && draftIs(at.draft, { typed, edits })) { delete drafts[at.draft]; saveDrafts(); }
    besideGone(images0, ups); keepDraft(); drawBang();
  } catch (err) { notWaited(id); if (acct === acctTurn) add(el("div", "note err", escHtml(t("chat.notSent", { err: serverText(String(err)) })))); }
}
E("send").addEventListener("click", sendMsg);

// ---- refine: the draft restated by a quick model, read by the owner before it goes ----
// Only on a click, never on its own. The result lands in the input box; the draft it
// replaced is kept for "undo" (or Escape). If the owner typed on meanwhile, their text
// wins and the result is dropped.
let refining = null;   // the draft sent for refining, while we wait
let refineUndo = null; // the draft the last result replaced
function setInput(v) { boxEdited(); const i = E("input"); i.value = v; i.style.height = "auto"; i.style.height = Math.min(i.scrollHeight, 240) + "px"; keepDraft(); }
function refineBusy(on) { refining = on ? E("input").value.trim() : null; E("refine").disabled = on; E("refine").classList.toggle("busy", on); E("refine").querySelector("span").textContent = t(on ? "refine.busy" : "refine.btn"); }
function refineNote(text, err) { const n = el("div", "note" + (err ? " err" : "") + " refinenote", escHtml(text)); add(n); setTimeout(() => n.remove(), 6000); }
async function refineDraft() {
  const text = E("input").value.trim();
  if (!text || refining) return;
  closePopup();
  refineBusy(true);
  try { await invoke("control", { msg: { t: "chat_refine", session: current, text } }); }
  catch (err) { refineBusy(false); refineNote(t("refine.failed", { err: serverText(String(err)) }), true); }
}
function onRefined(raw) {
  const sent = refining;
  refineBusy(false);
  if (!sent) return;
  let r; try { r = JSON.parse(raw); } catch { return; }
  if (r.verdict === "failed") { refineNote(t("refine.failed", { err: serverText(r.text || "") }), true); return; }
  if (E("input").value.trim() !== sent) return; // the owner typed on: theirs stays
  if (r.verdict === "clear") { refineNote(t("refine.clear")); return; }
  refineUndo = sent; setInput(r.text); E("refineundo").hidden = false;
  const i = E("input"); i.focus();
  if (r.verdict === "missing") { refineNote(t("refine.missing")); const at = r.text.indexOf("["), to = r.text.indexOf("]", at); if (at >= 0 && to > at) i.setSelectionRange(at, to + 1); }
  else i.setSelectionRange(r.text.length, r.text.length);
}
function undoRefine() { if (refineUndo === null) return; setInput(refineUndo); refineUndo = null; E("refineundo").hidden = true; E("input").focus(); }
E("refine").addEventListener("click", refineDraft);
E("refineundo").addEventListener("click", undoRefine);
E("input").addEventListener("input", () => { if (refineUndo !== null && E("input").value.trim() === "") { refineUndo = null; E("refineundo").hidden = true; } });
E("input").addEventListener("keydown", (ev) => { if (ev.key === "Escape" && refineUndo !== null) { ev.preventDefault(); undoRefine(); } });
// Whether an Enter belongs to the input method (it picks a candidate) rather than to us.
// isComposing alone is not enough: some Windows input methods end the composition just
// before the Enter's keydown, or report it only as key code 229.
let imeOn = false, imeEnd = 0;
document.addEventListener("compositionstart", () => { imeOn = true; }, true);
document.addEventListener("compositionend", () => { imeOn = false; imeEnd = performance.now(); }, true);
function imeBusy(ev) { return ev.isComposing || imeOn || ev.keyCode === 229 || performance.now() - imeEnd < 80; }
E("input").addEventListener("keydown", (ev) => { if (ev.key === "Enter" && !ev.shiftKey && !imeBusy(ev)) { ev.preventDefault(); sendMsg(); } });
// A stop that did not get through is said, not sent later: by then it could end another turn.
function stopNotSent(e) { if (!(e && e.refused)) tell(t("chat.stopNotSent", { err: serverText(String(e)) })); }
// A line that is dead takes what is sent for a while yet, until that is noticed: when it breaks so
// soon after a stop, nobody knows whether that got through, and what was said of it is taken back.
const STOP_KNOWN_MS = 60 * 1000;
// Written down at the press: the line may break before the computer has answered.
let stopsSent = []; // { session, at, back }
const stopNew = (s) => Date.now() - s.at < STOP_KNOWN_MS;
function stopSent(session, back) { const it = { session, at: Date.now(), back }; stopsSent = [...stopsSent.filter(stopNew), it]; return it; }
/** What became of it is known, or was said. Whether that was still open. */
function stopKnown(it) { const open = stopsSent.includes(it); stopsSent = stopsSent.filter((s) => s !== it); return open; }
function stopsCut(why) {
  const lost = why ? stopsSent.filter(stopNew) : [];
  stopsSent = [];
  for (const s of lost) if (s.back) s.back();
  if (lost.length) tell(t("chat.stopUnsure"));
}
/** "Do not go on by itself", in the note that says so: for that turn alone, whatever the
 *  conversation is at when it is pressed (one from before turns had names: "-"). Only one that got
 *  through says cancelled; not reached, it can be pressed again. */
let resumeTurn = "";
const cancels = new Map(); // "conversation|turn" -> { it, done, back } of one the server has not answered yet
const CANCEL_WAIT_MS = 20 * 1000;
/** The server has dealt with the stop of that turn. */
function onStopped(session, turn) { const c = cancels.get(session + "|" + (turn || "-")); if (c) c.done(); }
/** The server could not do a stop: what was to be cancelled is not. Whether the error is one's. */
function stopsRefused(session, text) {
  if (!/^(the stop could not be |it was stopped, but the stop could not be |a stop names )/.test(text)) return false;
  for (const [key, c] of [...cancels]) if (key.startsWith(session + "|")) c.back();
  return true;
}
function resumeOff(s, n, turn) {
  const b = el("button", "ghost small retry", ""); b.type = "button"; b.textContent = t("resume.cancel");
  b.addEventListener("click", async () => {
    b.disabled = true;
    // Cancelled once the server says so, and not when it has only left here; the same answer may
    // come after a break too, for the app says a stop again until it is heard.
    const key = s + "|" + (turn || "-"), acct = acctTurn;
    // (Pressed again since: the button and `key` are the later one's.)
    const mine = () => cancels.get(key)?.it === it;
    const back = () => { stopKnown(it); if (mine()) b.disabled = false; };
    const done = () => { stopKnown(it); cancels.delete(key); b.remove(); n.appendChild(el("span", "", " " + escHtml(t("resume.cancelled")))); };
    const it = stopSent(s, back); cancels.set(key, { it, done, back });
    try { await invoke("control", { msg: { t: "chat_stop", session: s, turn: turn || "-" } }); }
    catch (e) { const open = stopKnown(it); if (acct !== acctTurn) return; if (mine()) { cancels.delete(key); b.disabled = false; } if (open) stopNotSent(e); return; }
    setTimeout(() => { if (stopsSent.includes(it)) { back(); tell(t("chat.stopUnsure")); } }, CANCEL_WAIT_MS);
  });
  return b;
}
// Stop ends this computer's part first, line or no line; the server hears of it now, or
// from the app once it is reached again.
async function haltTurn(s) {
  // Said over the line there is at this moment, or not at all: what is there later may be another turn.
  // (One the server names is told again once it is reached.)
  const it = stopSent(s), acct = acctTurn;
  const r = await invoke("stop_here", { session: s, all: false }).catch((e) => { if (stopKnown(it) && acct === acctTurn) stopNotSent(e); return null; });
  if (!r) return;
  if (!r.told || r.known) stopKnown(it); // (told, and not known which: the line may yet break under it)
  if (!r.told && acct === acctTurn && s === current) add(el("div", "note", escHtml(t(r.known ? "stop.here" : "stop.onlyHere"))));
}
E("halt").addEventListener("click", () => { if (current) haltTurn(current); });
// Our own drop-downs: the <select> keeps the value (slash commands and the settings
// read and set it) and stays hidden; a button shows the choice and opens the app's
// own menu instead of the system's list. `chip` for the composer's chips, else a
// field-sized box, opening downward where there is room.
function ownSelect(sel, chip) {
  const wrap = el("span", "selwrap" + (chip ? "" : " selfield"));
  const btn = el("button", chip ? "chip selchip" : "selbox"); btn.type = "button"; btn.title = sel.title;
  const label = el("span"); btn.append(label, svgIcon("M6 9l6 6 6-6"));
  const sync = () => { label.textContent = sel.selectedOptions[0]?.textContent || ""; btn.title = sel.title; btn.disabled = sel.disabled; };
  sel.insertAdjacentElement("afterend", wrap); wrap.append(sel, btn); sel.hidden = true; sync();
  sel.addEventListener("change", sync); sel.addEventListener("sync", sync);
  new MutationObserver(sync).observe(sel, { childList: true, characterData: true, subtree: true, attributes: true });
  btn.addEventListener("click", (ev) => {
    ev.stopPropagation();
    if (wrap.querySelector(".menu")) { closeMenu(); return; }
    closeMenu();
    const m = el("div", "menu sel" + (sel.dataset.head ? " described" : ""));
    if (sel.dataset.head) m.appendChild(el("div", "mhead", escHtml(t(sel.dataset.head))));
    for (const o of sel.options) {
      const b = el("button", o.value === sel.value ? "cur" : ""); b.type = "button";
      const name = el("span", "mname", escHtml(o.textContent));
      if (o.dataset.d) name.appendChild(el("small", "mdesc", escHtml(t(o.dataset.d))));
      b.append(name, el("span", "tick", o.value === sel.value ? "✓" : ""));
      b.addEventListener("click", () => { closeMenu(); if (sel.value !== o.value) { sel.value = o.value; sel.dispatchEvent(new Event("change")); } });
      m.appendChild(b);
    }
    const r = btn.getBoundingClientRect();
    if (!chip && r.bottom + 34 * sel.options.length + 20 < innerHeight) m.classList.add("down");
    wrap.appendChild(m);
    // Kept inside the window (a wide menu opened from a chip near the right edge).
    const over = m.getBoundingClientRect().right - (innerWidth - 8);
    if (over > 0) m.style.left = `${(parseFloat(getComputedStyle(m).left) || 0) - over}px`;
  });
  return wrap;
}
const svgIcon = (d) => { const s = document.createElementNS("http://www.w3.org/2000/svg", "svg"); s.setAttribute("viewBox", "0 0 24 24"); s.classList.add("ic"); const p = document.createElementNS("http://www.w3.org/2000/svg", "path"); p.setAttribute("d", d); s.append(p); return s; };
// The version behind each model name ("Opus 5.6"), as the server last said; asked again
// each time the app is started (the server may have a newer Claude Code since).
var askedModelNames = false;
function modelNames() {
  let names = {};
  try { names = JSON.parse(storeGet("claudeModels")) || {}; } catch {}
  for (const o of E("model").options) {
    // The family alone when the server names no version: none of an earlier list stays.
    const family = { opus: "Opus", sonnet: "Sonnet", haiku: "Haiku", fable: "Fable" }[o.value];
    if (family) o.textContent = o.textContent.replace(new RegExp(`^${family}( [0-9.]+)?`), names[o.value] || family);
  }
}
function keepModelNames(a) {
  if (!a || !a.claude_models || !Object.keys(a.claude_models).length) return;
  storeSet("claudeModels", JSON.stringify(a.claude_models));
  modelNames();
}
E("model").value = prefs.model; E("effort").value = prefs.effort;
modelNames();
ownSelect(E("model"), true); ownSelect(E("effort"), true);
E("model").addEventListener("change", () => { prefs.model = E("model").value; savePrefs(); });
E("effort").addEventListener("change", () => { prefs.effort = E("effort").value; savePrefs(); });

// Manual or automatic, as in Claude's own app: manual asks before Claude changes
// anything (in the container: askFirst; on the computer: before commands at least),
// automatic runs without asking. The safety guard refuses dangerous commands either way.
function permModeNow() { return (cloudOn() ? !!prefs.askFirst : prefs.consent !== "skip") ? "manual" : "auto"; }
function drawPermMode() { E("permmode").value = permModeNow(); E("permmode").dispatchEvent(new Event("sync")); }
async function setPermMode(v) {
  prefs.askFirst = v === "manual";
  const consent = v === "auto" ? "skip" : prefs.consent === "skip" ? "exec" : prefs.consent;
  try { await invoke("set_consent", { mode: consent }); prefs.consent = consent; } catch (err) { line("permissions: " + err); }
  savePrefs(); drawPermMode();
  if (settingsOpen && currentTab === "permissions") renderSettings();
}
ownSelect(E("permmode"), true);
E("permmode").addEventListener("change", () => setPermMode(E("permmode").value));
// After this script has run (cloudOn reads globals declared further down), and again
// whenever the place chip is redrawn (the account, cloud or not, has come in).
setTimeout(drawPermMode, 0);

let lastTitle = "";
listen("c2ly-chat", (e) => {
  const v = JSON.parse(String(e.payload));
  if (v.t === "transcript") { if (typeof transcriptPart === "function") transcriptPart(v); return; }
  if (v.t === "stopped") { onStopped(v.session, v.turn); return; }
  if (v.t === "event" && /^chat_export_(on|error)$/.test(v.kind)) { if (typeof exportWord === "function") exportWord(v.kind, v.text); return; }
  // (An error of the conversation is the export's only for a server that does not name it, and
  // never while something else that was asked there waits for its answer.)
  if (v.t === "event" && v.kind === "error" && v.session) {
    const other = stopsRefused(v.session, v.text) || (typeof answerWaits === "function" && answerWaits(v.session));
    if (!other && typeof exportRefused === "function" && exportRefused(v.session, v.text)) return;
  }
  // Parts of files and of conversations are the customer's content: handled here, before
  // anything is copied into the log a problem report carries.
  if (v.t === "event" && /^conv_/.test(v.kind)) { if (typeof onConvAnswer === "function") onConvAnswer(v.kind, v.text); return; }
  if (v.t === "event" && /^(file_(part|done|error|list|data|removed)|skill_list)$/.test(v.kind)) { onFileAnswer(v.kind, v.text); return; }
  if (v.t === "event" && /^undo_(done|error)$/.test(v.kind)) { if (typeof onUndoAnswer === "function") onUndoAnswer(v.kind, v.text); return; }
  // The terminal mode: what it draws is the customer's screen, handled before any log.
  if (v.t === "event" && /^term_/.test(v.kind)) { if (typeof onTerm === "function") onTerm(v.kind, v.text); return; }
  if (v.t === "event" && v.kind === "error" && !v.session && typeof agentErr === "function" && agentErr(v.text)) return;
  if (v.t === "event" && v.kind === "share") { onShare(v.session, v.text); return; }
  if (v.t === "event" && v.kind === "shell_done") { if (typeof onShellDone === "function") onShellDone(v.text); return; }
  if (v.t === "event" && !v.session && (v.kind === "vault" || v.kind === "vault_error")) { if (typeof onVault === "function") onVault(v.kind, v.text); return; }
  // The subscription, invoices and support tickets: they carry secret links, so they go
  // to their own code before anything is copied into the log a problem report carries.
  if (v.t === "event" && !v.session && /^(sub|inv|tk)_/.test(v.kind)) { if (typeof onBilling === "function") onBilling(v.kind, v.text); return; }
  // The company quota: what the customer has and spent is not for that log either.
  if (v.t === "event" && /^company_quota/.test(v.kind)) {
    if (typeof onCompanyQuota !== "function") return;
    if (v.kind === "company_quota_offer") onCompanyQuotaOffer(v.text, v.session); else onCompanyQuota(v.text, v.kind === "company_quota_error");
    return;
  }
  // Terminal companion pairing code is one-time secret: never copy into recent log.
  if (v.t === "event" && !v.session && v.kind === "companion_pair") { showCompanionPair(v.text); return; }
  // What was searched for and found is of the conversations too: only how much it was is noted.
  if (v.t === "chat_search_hits") { logRecent(v.t, v.hits.length + " found"); onHits(v); return; }
  if (v.t !== "history" && v.t !== "sessions") logRecent(v.t === "event" ? "event:" + v.kind : v.t, v.t === "event" ? (v.session || "").slice(0, 8) + " " + v.text : JSON.stringify(v));
  if (v.kind === "report_ok") { reportSent(v.text); return; }
  if (v.kind === "accepted") {
    // For one that begins a conversation twice: that it has come, and then with the new one.
    const u = unacked.get(v.text), made = !!v.session && (!u || v.session !== u.msg.session);
    if (u && u.begins && !made) { u.heard = true; return; }
    if (!u || !u.begins) leadAccepted(u);
    if (u || made) scheduleStarted(v.text);
    unacked.delete(v.text);
    if (made) {
      madeFor.set(v.session, v.text);
      // What it was sent for is in there from now on, also when it is refused only then.
      const s = sentLog.get(v.text); if (s) { s.box = boxOf(v.session, s.conn); s.rewind = null; }
    }
    return;
  }
  // Not taken after all (the reason comes apart): nothing is waited for, nor sent again.
  if (v.kind === "refused") { refusedMsg(v.text); return; }
  if (v.kind === "error" && scheduleWhy(v)) return;
  if (leadEvent(v)) return;
  if (v.kind === "acct_button") { try { const b = JSON.parse(v.text); if (account) account.ask_button = b.text || ""; } catch {} if (settingsOpen && (currentTab === "account" || currentTab === "subscription")) renderSettings(); return; }
  if (v.kind === "account_ask_ok") { acctAskBusy = false; acctAskNote = t("acct.askSent"); if (settingsOpen) renderSettings(); return; }
  if (v.kind === "error" && !v.session && acctAskBusy) { acctAskBusy = false; if (settingsOpen) renderSettings(); }
  if (v.kind === "refined") { onRefined(v.text); return; }
  if (v.kind === "transfer_code") { showTransfer(v.text); return; }
  if (v.kind === "login_code") { showTransfer(v.text, "code.newTitle", "code.steps"); return; }
  if (v.kind === "mobile_pair") { showPhonePair(v.text); return; }
  if (v.kind === "companion_list") { try { companions = JSON.parse(v.text).companions || []; } catch { companions = []; } if (settingsOpen && currentTab === "account") renderSettings(); return; }
  if (v.kind === "lbackup_chunk") { onBackupChunk(v.text); return; }
  if (v.kind === "export_chunk") { onExportChunk(v.text); return; }
  if (/^import_(part|done|error)$/.test(v.kind)) { onImportAnswer(v.kind, v.text); return; }
  if (v.kind === "export_error") { onExportError(v.text); return; }
  if (v.kind === "lbackup_empty") { backupEmpty(v.text); return; }
  if (v.kind === "lbackup_error") { backupError(v.text); return; }
  if (v.kind === "lrestore_done") { onRestoreDone(v.text); return; }
  if (v.kind === "lrestore_error") { onRestoreError(v.text); return; }
  if (v.kind === "lrestore_state") { onRestoreState(v.text); return; }
  if (v.kind === "limit_resets") { onResets(v.text); return; }
  if (v.kind === "limit_resets_error") { onResets(v.text, true); return; }
  if (v.kind === "shop") { try { shop = JSON.parse(v.text); } catch {} shopBusy = false; if (settingsOpen && currentTab === "account") renderSettings(); return; }
  if (v.t === "sessions") {
    // Finished while another conversation was open: marked done until it is opened.
    const steps = (v.lead && v.lead.steps) || {}; // the panel tells of those
    for (const c of v.sessions) if (!c.running && c.id !== current && !steps[c.id] && sessions.some((o) => o.id === c.id && o.running)) doneNew.add(c.id);
    sessions = v.sessions; convsHere(); guestNeeds(); cardsListed(); foldersListed(); organizeHeard(v.organize); leadHeard(v.lead); drawList(); if (typeof localSync === "function") localSync(); reportTitles(); tellGone();
    // The line broke between the word which conversation is the one waited for and the word that
    // it is there: the list has it.
    const lost = newFor && [...madeFor].find(([s, id]) => id === newFor && sessions.some((c) => c.id === s));
    if (lost) { madeFor.delete(lost[0]); openMadeLate(lost[0]); }
    return; }
  // (Of whom this line is, is known from its figures on: before that nothing is thrown away.)
  if (v.t === "deleted") { if (lineKnown) convsGone(v.sessions.filter((id) => !isLocal(id))); return; }
  if (v.t === "history") {
    if (!v.live && typeof exportPage === "function" && exportPage(v)) return;
    if (v.session !== current) return;
    if (v.before) {
      // An older page: draw it apart, then put it on top, keeping the view where it was.
      msgs.querySelector("button.more")?.remove();
      const keepTurn = turn, keepAuto = autoNext; turn = null; autoNext = null; lastMark = undefined;
      sink = document.createElement("div");
      for (const r of v.events) { renderAt = r.at; render(r.kind, r.text); }
      renderAt = 0;
      closeTurn();
      const box = sink; sink = null; turn = keepTurn; autoNext = keepAuto;
      box.querySelectorAll(".qcard").forEach((c) => { c.dataset.older = "1"; });
      const from = msgs.scrollHeight;
      msgs.prepend(...box.childNodes);
      if (v.more) msgs.prepend(moreButton());
      olderCards();
      msgs.scrollTop += msgs.scrollHeight - from;
    } else {
      const put = keepCards(v.session), { thinking, text, starting, waiting = [] } = v.so_far || {};
      const waits = starting || waiting.length > 0;
      resetChat(v.events.length ? null : "chat.nothing");
      if (!v.more) lastMark = null; // the whole conversation: its start is known
      for (const r of v.events) { renderAt = r.at; render(r.kind, r.text); }
      renderAt = 0;
      // Opened, or connected again, while a step is under way: its answer is still to come.
      const on = sessions.some((c) => c.id === current && c.running), step = on && turn && !turn.over ? turn.lastTool : null;
      closeTurn(null, step, !!step);
      if (step) newTurn(step);
      echoText = null; // the bubble it was drawn in is gone: the message is in the history, or is still to be heard
      // The reply being written, as far as it is.
      if (thinking) render("thinking_delta", thinking);
      if (text) render("delta", text);
      tickLive();
      put();
      const known = sessions.find((c) => c.id === current); cardsUnsure = known ? null : current;
      if (known && !known.running) expireCards(true);
      if (v.more) msgs.prepend(moreButton());
      if (!thinking && !text && !waits) idleNote(v.events);
      placeLive();
      startSaid(v.session, !!starting, waiting);
      follow = true; keepBottom();
    }
    if (v.events.length) oldestId = v.events[0].id;
    return;
  }
  if (v.t === "agents") { if (typeof onAgents === "function") onAgents(v.state); return; }
  if (v.t === "settings") { ccValues = v.values; ccSaving = false; if (settingsOpen && currentTab === "claude") renderSettings(); return; }
  if (v.t === "instructions") { instText = v.text; instNotice = instSaving ? t("set.saved") : ""; instSaving = false; if (settingsOpen && currentTab === "instructions") renderSettings(); return; }
  if (v.t === "card") { cardResult(v); return; }
  if (v.t === "memory") { memState = v.state; memBusy = ""; if (settingsOpen && currentTab === "instructions") renderSettings(); return; }
  if (v.t === "plugins") { plugins = v.state; plugBusy = ""; if (settingsOpen && currentTab === "plugins") renderSettings(); return; }
  if (v.t === "cloud") { cloud = v.state; cloudBusy = false; if (settingsOpen && currentTab === "account") renderSettings(); return; }
  if (v.t === "account") {
    account = v.state; acctBusy = false; loginReminder(account); keepModelNames(account);
    if (account && account.cloud && typeof agentsState !== "undefined" && !agentsState) agentsRefresh();
    // Just joined, Claude not signed in yet: straight to where that is done.
    if (justJoined && account && account.cloud && !account.logged_in) { justJoined = false; tell(t("join.signIn")); openSettings("account"); }
    justJoined = false; if (settingsOpen && (currentTab === "account" || currentTab === "subscription")) renderSettings(); return; }
  if (v.kind === "created") {
    lastTitle = v.text;
    // Which message it is for, when the server says so: only the one waited for here is opened.
    const by = madeFor.get(v.session); madeFor.delete(v.session);
    if (by ? by === newFor : !(newFor && newKnown) && (wantNew || !current)) { if (by && (sentLog.get(by) || {}).again) openMadeLate(v.session); else openMade(v.session); }
    invoke("control", { msg: { t: "chat_list" } }).catch(() => {});
    return;
  }
  if (v.session === current && v.kind !== "created") {
    const s = starts.get(current);
    if (v.kind === "user") startHeard(current, v.text); else if (s && s.mine && v.kind !== "starting") starts.delete(current);
    if (v.kind === "user" && echoText != null) {
      const same = v.text === echoText;
      if (!same && v.text.startsWith(echoText + "\n\n")) echoNode?.remove(); // read together with the next: one bubble for both
      echoText = echoNode = null;
      if (same) { drawStart(); return; }
    }
    if (s && v.kind !== "starting") drawStart();
  }
  if (v.kind === "starting") { const x = JSON.parse(v.text); startSaid(v.session, x.on, x.words); return; }
  if (v.kind === "plan" && v.text === "off") { planBy[draftKey(v.session)] = false; drawPlanChip(); return; }
  if ((v.kind === "question" || v.kind === "plan") && v.session) {
    const c = sessions.find((s) => s.id === v.session);
    notify("question", t("ntf.questionBody", { t: (c && c.title) || lastTitle }));
  }
  if (v.kind === "status") {
    if (v.text === "idle" && v.session === current) turnOver();
    if (v.text === "idle") stopsSent = stopsSent.filter((s) => s.back || s.session !== v.session);
    const c = sessions.find((s) => s.id === v.session);
    const was = c && c.running;
    if (c) c.running = v.text === "running";
    drawList();
    const over = was && v.text === "idle" && !leadMainOf(v.session); // a step's end is its task's business
    if (over) chime(false);
    if (over) notify("done", t("ntf.doneBody", { t: (c && c.title) || lastTitle }));
    if (v.session === current && v.text === "idle") expireCards();
    return;
  }
  if (v.kind === "deleted_all") {
    const [n, k] = v.text.split(" ").map(Number);
    acctNotice = t("acct.deletedAll", { n }) + (k ? " " + t("acct.deletedKept", { k }) : "");
    if (current && !sessions.some((s) => s.id === current && s.running)) { leaveRewind(); switchDraft(""); current = null; resetChat(null); }
    if (settingsOpen && currentTab === "account") renderSettings();
    return;
  }
  if (v.kind === "queued") {
    if (!v.session || v.session === current) add(el("div", "note", escHtml(t("chat.queued"))));
    return;
  }
  if (v.kind === "error") {
    if (organizeRefused(v)) return;
    if (v.session && typeof answersRefused === "function") answersRefused(v.session);
    if (v.session && v.session === current) render("error", v.text);
    else if (!v.session && account && account.login_url && /did not accept this code|no sign-in is waiting|sign-in ended without a token|did not show a link|could not read it|sign-in failed|did not finish|does not say it is signed in/.test(v.text)) {
      // The sign-in in the container is over: its link is no good any more. A refused
      // code starts a new one at once, with the reason said above it.
      settingsError = serverText(v.text); account.login_url = null; cloudCode = "";
      if (/did not accept this code|no sign-in is waiting/.test(v.text)) { acctBusy = true; send({ t: "account_login" }); } else acctBusy = false;
      if (settingsOpen) renderSettings();
    }
    else if (!v.session) { if (settingsOpen) { settingsError = serverText(v.text); renderSettings(); } else add(el("div", "note err", escHtml(serverText(v.text)))); acctBusy = false; cloudBusy = false; plugBusy = ""; if (memBusy) { memBusy = ""; if (!memState) memState = { files: [] }; } ccSaving = false; shopBusy = false; instSaving = false; }
    if (v.session && v.text !== "stopped by the user") chime(true);
    if (v.text !== "stopped by the user") notify("failed", t("ntf.failedBody", { t: serverText(v.text).slice(0, 120) }));
    return;
  }
  if (v.session === current) render(v.kind, v.text);
});

// ---- settings ----------------------------------------------------------------
const TABS = ["general", "connection", "permissions", "mcp", "notify", "display", "shortcuts", "snippets", "schedules", "claude", "plugins", "instructions", "account", "security", "subscription", "company_quota", "support", "backup", "usage"];
let settingsOpen = false, currentTab = "general", settingsError = "", acctNotice = "";
let ccValues = null, ccSaving = false, ccTyped = {};
let instText = null, instNotice = "", instSaving = false, instDraft = null;
let cloud = null, cloudBusy = false, cloudCode = "";
let plugins = null, plugBusy = "", plugQ = ""; // C2 Cloud: my plugins and the directory ({installed, found, total, q, notice})
let account = null, acctBusy = false, acctAskBusy = false, acctAskNote = "";
let shop = null, shopBusy = false; // the company's plans and my orders ({plans, orders})
let companions = null; // terminal companion devices ([{device_id, label, created_at, last_seen, online}])
for (const tab of TABS) {
  const b = el("button", "", "");
  b.type = "button"; b.dataset.tab = tab; b.dataset.i18n = "set." + tab; b.textContent = t("set." + tab);
  b.addEventListener("click", () => { if (tab !== currentTab && typeof vaultAway === "function") vaultAway(); currentTab = tab; settingsError = ""; renderSettings(); });
  E("snav").appendChild(b);
}
function openSettings(tab) {
  if (tab && tab !== currentTab && typeof vaultAway === "function") vaultAway();
  if (typeof closeTerminalView === "function") closeTerminalView(); settingsOpen = true; if (tab) currentTab = tab;
  E("settingsview").classList.add("show"); E("chatview").classList.add("hide");
  renderSettings();
  drawRail();
}
function closeSettings() { if (typeof vaultAway === "function") vaultAway(); settingsOpen = false; E("settingsview").classList.remove("show"); E("chatview").classList.remove("hide"); drawRail(); }
E("opensettings").addEventListener("click", () => (settingsOpen ? closeSettings() : openSettings()));
E("closesettings").addEventListener("click", closeSettings);
const send = (msg) => invoke("control", { msg }).catch((err) => { settingsLetGo(""); settingsError = serverText(String(err)); renderSettings(); });
/** No word comes any more on what the settings wait for: their buttons can be used again. `why`: said
 * when something was being changed, for nobody knows here whether it was. A first reading of the
 * memory files stays marked as asked for, or the page would ask again at every redraw. */
function settingsLetGo(why) {
  const saving = acctBusy || acctAskBusy || cloudBusy || shopBusy || ccSaving || instSaving || (plugBusy && plugBusy !== "list") || (memBusy && memBusy !== "get");
  if (instSaving) instDraft = instDraft ?? instText; // (what they wrote, over the older text that comes back)
  acctBusy = acctAskBusy = cloudBusy = shopBusy = ccSaving = instSaving = false; plugBusy = "";
  if (memBusy !== "get") memBusy = "";
  if (saving && why) { settingsError = why; if (settingsOpen) renderSettingsSoft(); }
}
/** The same for all that waits for the server's word and has no clock of its own: the line it was
 * asked over is gone (`why`), or another account comes into use (none: nothing is said). */
function waitsOver(why) {
  if (memBusy === "get") memBusy = ""; // asked for again on the new line
  settingsLetGo(why); stopsCut(why);
  if (refining) { refineBusy(false); if (why) refineNote(t("refine.failed", { err: t("line.cut") }), true); }
  if (typeof exportsOver === "function") exportsOver(why && t("ex.cut"));
  if (typeof billingCut === "function") billingCut(why);
  if (typeof cqCut === "function") cqCut();
  if (typeof cardCut === "function") cardCut(why);
  if (reportDlg && reportDlg.cut) reportDlg.cut(why); // (gone already for another account)
  if (imWait && why) imWait.reject(new Error(t("im.noAnswer")));
  moreAgain();
  if (!why && typeof agentsForget === "function") agentsForget();
}

// One row: title, detail, and a control.
function row(title, detail, control) {
  const r = el("div", "setting", "<div class='what'><b></b><small></small></div>");
  r.querySelector("b").textContent = title;
  if (detail) r.querySelector("small").textContent = detail; else r.querySelector("small").remove();
  if (control) r.appendChild(control);
  return r;
}
function select(options, value, onChange) {
  const s = el("select");
  for (const [v, label] of options) { const o = el("option"); o.value = v; o.textContent = label; s.appendChild(o); }
  s.value = value; s.addEventListener("change", () => onChange(s.value));
  return ownSelect(s, false);
}
function check(value, onChange) {
  const c = el("input"); c.type = "checkbox"; c.checked = !!value;
  c.addEventListener("change", () => onChange(c.checked));
  return c;
}
function heading(key) { const h = el("h2"); h.textContent = t(key); return h; }

function renderSettings() {
  E("snav").querySelectorAll("button[data-tab]").forEach((b) => b.classList.toggle("cur", b.dataset.tab === currentTab));
  const pane = E("spane");
  pane.innerHTML = "";
  if (settingsError) pane.appendChild(el("div", "note err", escHtml(settingsError)));
  ({ general, connection, permissions, mcp: mcpTab, notify: notifyTab, display, shortcuts, snippets: snippetsTab, schedules: schedulesTab, claude, plugins: pluginsTab, instructions, account: accountTab, security: (x) => securityTab(x), subscription: (x) => subscriptionTab(x), company_quota: (x) => companyQuotaTab(x), support: (x) => supportTab(x), backup: backupTab, usage })[currentTab](pane);
  applyI18n(pane);
}

function general(p) {
  p.appendChild(row(t("gen.lang"), "", select([["zh", "中文"], ["fr", "Français"], ["en", "English"]], prefs.lang, (v) => { prefs.lang = v; savePrefs(); applyLook(); drawList(); drawQuota(); renderSettings(); })));
  p.appendChild(row(t("gen.theme"), "", select([["system", t("gen.theme.system")], ["light", t("gen.theme.light")], ["dark", t("gen.theme.dark")]], prefs.theme, (v) => { prefs.theme = v; savePrefs(); applyLook(); })));
  p.appendChild(row(t("gen.editor"), t("gen.editor.hint"), select(EDITORS.map(([k, n]) => [k, n || t("ed.system")]), prefs.editor || "vscode", (v) => { prefs.editor = v; savePrefs(); })));
  if (!window.__C2_REMOTE) vscodeRow(p);
  p.appendChild(row(t("gen.keep"), t("gen.keep.d"), check(prefs.keepRunning, (v) => { prefs.keepRunning = v; savePrefs(); invoke("set_keep_running", { on: v }).catch(() => {}); })));
  p.appendChild(row(t("gen.auto"), t("gen.auto.d"), check(prefs.autoConnect, (v) => { prefs.autoConnect = v; savePrefs(); })));
  const pv = el("button", "", ""); pv.type = "button"; pv.textContent = t("gen.privacy.open");
  pv.addEventListener("click", () => showPrivacy(prefs.lang));
  p.appendChild(row(t("gen.privacy"), t("gen.privacy.d"), pv));
  const rb = el("button", "", ""); rb.type = "button"; rb.textContent = t("report.open");
  rb.addEventListener("click", reportDialog);
  p.appendChild(row(t("report.title"), t("report.d"), rb));
  p.appendChild(row(t("gen.quota"), t("gen.quota.d"), check(prefs.quotaNearComposer, (v) => { prefs.quotaNearComposer = v; savePrefs(); drawQuota(); })));
  if (leadOn()) p.appendChild(row(t("tasks.auto"), t("tasks.auto.d"), check(lead.auto, leadAuto)));
  p.appendChild(row(t("gen.autoUpdate"), t("gen.autoUpdate.d"), check(prefs.autoUpdate, (v) => { prefs.autoUpdate = v; savePrefs(); })));
}

// The VS Code extension this app carries: one button per editor found (VS Code, Cursor,
// Windsurf) installs it there; the app updates it by itself after an app update.
function vscodeRow(p) {
  const box = el("div", "vsx", "");
  p.appendChild(row(t("vsx.title"), t("vsx.d"), box));
  const again = () => { if (settingsOpen && currentTab === "general") renderSettingsSoft(); };
  invoke("vscode_editors").then((r) => {
    const list = ((r && r.editors) || []).filter((e) => e.found || e.installed);
    if (!list.length) { box.textContent = t("vsx.none"); return; }
    for (const e of list) {
      const b = el("button", "", ""); b.type = "button";
      b.textContent = e.current ? t("vsx.done", { e: e.name }) : e.installed ? t("vsx.update", { e: e.name }) : t("vsx.install", { e: e.name });
      b.disabled = !!e.current || !e.found;
      b.addEventListener("click", () => {
        b.disabled = true; b.textContent = t("vsx.busy");
        invoke("vscode_install", { editor: e.key })
          .then(() => { tell(t("vsx.ok", { e: e.name })); again(); })
          .catch((err) => { tell(t("vsx.fail", { e: e.name, err: String(err) === "not found" ? t("vsx.none") : String(err) })); again(); });
      });
      box.appendChild(b);
    }
  }).catch(() => { box.textContent = ""; });
}

function connection(p) {
  p.appendChild(heading("conn.list"));
  const list = el("div", "conns");
  for (const c of prefs.connections) {
    const r = el("div", "connrow" + (c.id === prefs.active ? " cur" : ""), "<span class='n'></span>");
    r.querySelector(".n").textContent = acctTitle(c) + (c.id === prefs.active ? "（" + t("conn.current") + "）" : "");
    const use = el("button", "ghost small"); use.type = "button"; use.textContent = t("conn.use"); use.disabled = c.id === prefs.active;
    use.addEventListener("click", async () => { const was = running; if (was) await disconnect(); useAccount(c.id); if (was) connect(); openSettings("connection"); });
    const ren = el("button", "ghost small"); ren.type = "button"; ren.textContent = t("conn.rename");
    ren.addEventListener("click", async () => { const n = await askText(t("conn.renameAsk"), c.name); if (n && n.trim()) { c.name = n.trim(); savePrefs(); renderSettings(); drawAccount(); } });
    const del = el("button", "danger small"); del.type = "button"; del.textContent = t("conn.delete");
    del.addEventListener("click", async () => {
      if (prefs.connections.length < 2) { tell(t("conn.needOne")); return; }
      if (!(await askConfirm(t("conn.deleteAsk", { n: c.name }), t("conv.deleteBtn"), true))) return;
      if (!(await vaultLeaves(c))) return;
      const inUse = prefs.active === c.id, was = inUse && running;
      if (was) await disconnect();
      prefs.connections = prefs.connections.filter((x) => x !== c);
      if (inUse) { useAccount(prefs.connections[0].id); if (was) connect(); openSettings("connection"); return; }
      savePrefs(); renderSettings();
    });
    r.append(use, ren, del);
    list.appendChild(r);
  }
  p.appendChild(list);
  // Another account always comes in through the add dialog, as a connection of its
  // own: an account already on this computer is never overwritten by a pasted invite.
  const add = el("button", "ghost small"); add.type = "button"; add.textContent = t("sw.add");
  add.addEventListener("click", () => addAccount());
  p.appendChild(add);

  const c = activeConn();
  p.appendChild(heading("conn.current"));
  const g = el("div", "grid");
  const field = (box, label, ph, prop) => connField(c, box, label, ph, prop);
  field(g, "conn.name", null, "name");
  // The invite carries the server's address and fingerprint: pasting it is all an
  // employee does; those stay out of sight under "advanced".
  // Only a connection that has not signed in yet takes an invite here.
  // So does one the server no longer knows.
  const fresh = !c.url || c.url === "wss://" || !!c.invite || !!c.needInvite;
  const il = el("label"); il.textContent = t("conn.invite");
  const inv = el("textarea"); inv.rows = 2; inv.spellcheck = false; inv.placeholder = t("seat.invitePh"); inv.value = c.inviteText || c.invite || "";
  const note = el("div", "hint");
  const seats = el("div", "hint"); seatLine(seats);
  // A seat card joins as a new employee: then the name they go by is asked too.
  const jn = el("input"); jn.type = "text"; jn.placeholder = t("seat.namePh"); jn.value = c.joinName || "";
  jn.addEventListener("change", () => { c.joinName = jn.value.trim(); savePrefs(); });
  const showName = () => { jn.hidden = !(c.invite && isCardKey(c.invite)); };
  const wrap = el("div"); wrap.append(seats, inv, jn, note);
  inv.addEventListener("change", () => {
    const text = inv.value.replace(/\s+/g, "");
    if (isCardKey(text)) {
      // A seat card: the company's server, a fresh identity, the employee's name.
      if (!(c.invites || []).includes(text)) { if (c.prevProfile === undefined) c.prevProfile = c.profile || ""; c.profile = "p" + Date.now(); }
      c.url = HOME_SERVER.u; c.pin = HOME_SERVER.p; c.alt = HOME_SERVER.a; c.invite = text; delete c.inviteText;
      note.className = "hint status-ok"; note.textContent = t("seat.cardOk"); savePrefs(); showName(); jn.focus();
      return;
    }
    const parsed = parseInvite(text);
    if (parsed === false) { note.className = "hint status-err"; note.textContent = t("conn.invite.bad"); return; }
    // A new invite is a new identity on this computer: the connection gets its own
    // device key, so it signs in as the invite's employee, not as whoever this
    // computer signed in as before. The same invite pasted again keeps the identity it
    // registered; the one before is kept until the new one has signed in.
    const code = parsed ? parsed.c : text;
    if (code && !(c.invites || []).includes(code)) {
      if (c.prevProfile === undefined) c.prevProfile = c.profile || "";
      c.profile = "p" + Date.now();
    }
    if (parsed) { c.url = parsed.u; c.pin = parsed.p || ""; c.alt = parsed.a || ""; c.invite = parsed.c; c.inviteText = text; note.className = "hint status-ok"; note.textContent = t("conn.invite.ok"); }
    else { c.invite = text; delete c.inviteText; note.textContent = ""; }
    savePrefs(); showName();
  });
  showName();
  if (fresh) g.append(il, wrap);
  field(g, "conn.root", "conn.root.ph", "root");
  p.appendChild(g);
  // The server's address and fingerprint come with the invite and stay out of sight;
  // an administrator shows them by clicking the version five times.
  if (showServer) {
    const adv = el("details"); const sum = el("summary", "hint"); sum.textContent = t("conn.advanced"); adv.appendChild(sum);
    const ag = el("div", "grid");
    field(ag, "conn.url", null, "url");
    field(ag, "conn.pin", null, "pin");
    adv.appendChild(ag);
    p.appendChild(adv);
  }
  const actions = el("div", "row");
  const go = el("button"); go.type = "button"; go.textContent = t(running ? "conn.disconnect" : "conn.connect");
  go.addEventListener("click", () => (running ? disconnect() : connect()));
  actions.appendChild(go);
  if (running) {
    const pause = el("button", "ghost"); pause.type = "button"; pause.textContent = t(paused ? "conn.resume" : "conn.pause");
    pause.addEventListener("click", async () => { paused = !paused; await invoke(paused ? "pause" : "resume"); renderSettings(); });
    actions.appendChild(pause);
  }
  p.appendChild(actions);
  p.appendChild(el("p", "hint", escHtml(t("conn.hint"))));
  const w = el("input"); w.type = "number"; w.min = 5; w.max = 600; w.value = prefs.wait;
  w.addEventListener("change", () => { prefs.wait = Math.max(5, Math.min(600, Number(w.value) || 15)); savePrefs(); });
  p.appendChild(row(t("conn.wait"), t("conn.wait.d"), w));
  // A company network that lets nothing out but through its proxy.
  const px = el("input"); px.placeholder = "http://proxy.example.com:8080"; px.value = prefs.proxy || ""; px.style.width = "260px";
  px.addEventListener("change", () => { prefs.proxy = px.value.trim(); delete prefs.proxyAt; savePrefs(); line(t("conn.proxySaved")); });
  p.appendChild(row(t("conn.proxy"), t("conn.proxy.d"), px));
  p.appendChild(heading("conn.log"));
  const log = el("section", "log"); log.id = "connlog"; log.textContent = logLines.join("\n");
  p.appendChild(log);
  log.scrollTop = log.scrollHeight;
}

function permissions(p) {
  // C2 Cloud: Claude's actions in the container wait for the owner's yes, when they want that.
  if (cloudOn()) p.appendChild(row(t("perm.askCloud"), t("perm.askCloud.d"), check(!!prefs.askFirst, (v) => { prefs.askFirst = v; savePrefs(); drawPermMode(); })));
  p.appendChild(row(t("perm.mode"), t("perm.mode.d"), select([["skip", t("perm.skip")], ["exec", t("perm.exec")], ["all", t("perm.all")]], prefs.consent,
    async (v) => { try { await invoke("set_consent", { mode: v }); prefs.consent = v; savePrefs(); drawPermMode(); } catch (err) { settingsError = String(err); renderSettings(); } })));
  // Unattended: what would ask is refused at once (only matters when something asks).
  p.appendChild(row(t("perm.deny"), t("perm.deny.d"), check(!!prefs.denyAsk, async (v) => {
    prefs.denyAsk = v; savePrefs(); await invoke("set_consent_deny", { on: v }).catch(() => {}); renderSettings();
  })));
  p.appendChild(row(t("perm.folder"), t("perm.folder.d"), check(!!prefs.writesInFolder, async (v) => {
    prefs.writesInFolder = v; savePrefs(); await invoke("set_writes_in_folder", { on: v }).catch(() => {}); renderSettings();
  })));
  // Claude's hands on this computer: on unless the owner switched it off; each action still asks.
  if (hasDesktop) p.appendChild(row(t("perm.desktop"), t("perm.desktop.d") + " " + t(isMac ? "perm.desktop.mac" : "perm.desktop.win"), check(prefs.desktop !== false, async (v) => {
    prefs.desktop = v; savePrefs(); await invoke("set_desktop", { on: v }).catch(() => {}); renderSettings();
  })));
  const note = !adminNet ? t("perm.netAdmin") : !prefs.net ? t("perm.netMine") : "";
  p.appendChild(row(t("perm.net"), t("perm.net.d") + (note ? " " + note : ""), check(prefs.net, async (v) => {
    prefs.net = v; savePrefs(); await invoke("set_network", { allowed: v }).catch(() => {}); renderSettings();
  })));
  p.appendChild(row(t("perm.hooks"), t("perm.hooks.d"), check(prefs.hooks, async (v) => {
    prefs.hooks = v; savePrefs(); await invoke("set_hooks", { on: v }).catch(() => {});
  })));
  if (!window.__C2_REMOTE) bridgePrograms(p);
}

// Programs paired with the local bridge (the VS Code extension, other front ends): what
// each may do, when it was last used, and a button that removes it (and disconnects it).
function bridgePrograms(p) {
  p.appendChild(heading("bridge.heading"));
  p.appendChild(el("p", "hint", escHtml(t("bridge.intro"))));
  const box = el("div"); p.appendChild(box);
  invoke("bridge_programs").then((list) => {
    if (!list.length) { box.appendChild(el("p", "hint", escHtml(t("bridge.none")))); return; }
    for (const g of list) {
      const del = el("button", "danger small"); del.type = "button"; del.textContent = t("bridge.remove");
      del.addEventListener("click", async () => {
        if (!(await askConfirm(t("bridge.removeAsk", { name: g.name }), t("bridge.remove"), true))) return;
        await invoke("bridge_forget", { id: g.id }).catch(() => {});
        renderSettings();
      });
      const when = g.last ? new Date(g.last * 1000).toLocaleString() : "";
      const what = t(g.scope === "full" ? "bridge.full" : "bridge.normal") + (g.online ? " · " + t("bridge.online") : "") + (when ? " · " + t("bridge.last", { t: when }) : "");
      box.appendChild(row(g.name, what, del));
    }
  }).catch(() => {});
}

// This computer's MCP servers (Unity and the like), offered to Claude through the
// tunnel. A server is a command line that speaks MCP on stdio, or a local http URL.
// As in Claude's own apps they all start when the app opens and stay up; this page
// shows each one's state and can restart one, switch it off, or bring over the servers
// already set up in Claude Desktop / Claude Code.
let mcpState = [], mcpPoll = null, mcpImport = null;
function mcpOn() { return prefs.mcp.filter((s) => !s.off); }
const mcpKey = (n) => String(n || "").replace(/[^A-Za-z0-9_-]/g, "").slice(0, 24);
function mcpTab(p) {
  p.appendChild(el("p", "hint", escHtml(t("mcp.intro"))));
  const refresh = () => invoke("mcp_status").then((st) => { mcpState = st; renderSettings(); }).catch(() => {});
  const save = () => { savePrefs(); invoke("set_mcp", { servers: mcpOn() }).then(refresh).catch((err) => { settingsError = String(err); renderSettings(); }); };
  const byName = Object.fromEntries(mcpState.map((x) => [x.name, x]));
  for (const s of prefs.mcp) {
    const card = el("div", "mcpcard");
    const box = el("div", "mcprow");
    const st = s.off ? null : byName[mcpKey(s.name)];
    const filled = !!(s.command || s.url);
    const state = s.off ? "off" : !filled ? "empty" : !st ? "connecting" : st.state;
    const dot = el("span", "dot " + ({ ready: "ok", connecting: "warn", failed: "err" }[state] || ""));
    const again = el("button", "ghost small"); again.type = "button"; again.textContent = t("mcp.reconnect"); again.disabled = !!s.off || !filled || state === "connecting";
    const name = el("input"); name.type = "text"; name.value = s.name || ""; name.placeholder = t("mcp.name"); name.style.width = "120px"; name.spellcheck = false;
    const how = el("input"); how.type = "text"; how.value = s.command || s.url || ""; how.placeholder = t("mcp.how"); how.style.flex = "1 1 200px"; how.style.minWidth = "160px"; how.spellcheck = false;
    name.addEventListener("change", () => { s.name = name.value.trim(); save(); });
    how.addEventListener("change", () => {
      const v = how.value.trim();
      delete s.command; delete s.url;
      if (/^https?:\/\//.test(v)) s.url = v; else if (v) s.command = v;
      save();
    });
    const on = el("input"); on.type = "checkbox"; on.checked = !s.off; on.title = t("mcp.enabled");
    on.addEventListener("change", () => { if (on.checked) delete s.off; else s.off = true; save(); });
    again.addEventListener("click", async () => {
      again.disabled = true; again.textContent = t("mcp.connecting");
      try { mcpState = await invoke("mcp_reconnect", { name: mcpKey(s.name) }); } catch (_) {}
      renderSettings();
    });
    const del = el("button", "danger small"); del.type = "button"; del.textContent = t("conn.delete");
    del.addEventListener("click", () => { prefs.mcp = prefs.mcp.filter((x) => x !== s); save(); renderSettings(); });
    const acts = el("div", "mcpacts"); acts.append(on, again, del); // wrap as one, never split
    box.append(dot, name, how, acts);
    card.appendChild(box);
    const tools = (st && st.tools) || [];
    let line = t("mcp." + ({ off: "disabled", empty: "unfilled" }[state] || state), { n: tools.length });
    if (s.env && Object.keys(s.env).length) line += " · " + t("mcp.env", { n: Object.keys(s.env).length });
    card.appendChild(el("p", "hint " + (state === "ready" ? "status-ok" : state === "failed" ? "status-err" : ""), escHtml(line)));
    if (state === "ready" && tools.length) card.appendChild(el("p", "hint mcptools", escHtml(tools.slice(0, 40).join(", "))));
    if (state === "failed" && st.error) card.appendChild(el("pre", "mcperr", escHtml(st.error)));
    p.appendChild(card);
  }
  const row2 = el("div", "row");
  const add = el("button", "ghost small"); add.type = "button"; add.textContent = t("mcp.add");
  add.addEventListener("click", () => { prefs.mcp.push({ name: "unity", command: "" }); savePrefs(); renderSettings(); });
  const imp = el("button", "small"); imp.type = "button"; imp.textContent = t("mcp.import");
  imp.addEventListener("click", async () => {
    let r;
    try { r = await invoke("import_mcp"); } catch (err) { settingsError = String(err); renderSettings(); return; }
    const have = new Set(prefs.mcp.map((x) => mcpKey(x.name)));
    const added = (r.servers || []).filter((x) => !have.has(mcpKey(x.name)));
    prefs.mcp.push(...added);
    mcpImport = { added: added.map((x) => x.name), skipped: r.skipped || [], found: r.found || [] };
    save(); renderSettings();
  });
  row2.append(add, imp);
  p.appendChild(row2);
  if (mcpImport) {
    const m = mcpImport;
    const msg = !m.found.length ? t("mcp.noConfig") : m.added.length ? t("mcp.imported", { n: m.added.length, list: m.added.join(", ") }) : t("mcp.importNone");
    p.appendChild(el("p", "hint" + (m.added.length ? " status-ok" : ""), escHtml(msg)));
    if (m.skipped.length) p.appendChild(el("p", "hint", escHtml(t("mcp.skipped", { list: m.skipped.join(", ") }))));
  }
  p.appendChild(el("p", "hint", escHtml(t("mcp.when"))));
  // Follow the servers' state while this page is open (not while the owner is typing).
  if (!mcpPoll) {
    refresh();
    mcpPoll = setInterval(() => {
      if (!settingsOpen || currentTab !== "mcp") { clearInterval(mcpPoll); mcpPoll = null; mcpImport = null; return; }
      invoke("mcp_status").then((st) => {
        if (JSON.stringify(st) === JSON.stringify(mcpState)) return;
        mcpState = st;
        const a = document.activeElement;
        if (!(a && a.tagName === "INPUT" && a.type === "text")) renderSettings();
      }).catch(() => {});
    }, 2000);
  }
}

function notifyTab(p) {
  const n = prefs.notify;
  const set = (k) => (v) => { n[k] = v; savePrefs(); };
  p.appendChild(row(t("ntf.enabled"), t("ntf.enabled.d"), check(n.enabled, set("enabled"))));
  p.appendChild(row(t("ntf.chime"), t("ntf.chime.d"), check(n.chime, (v) => { set("chime")(v); if (v) chime(false); })));
  p.appendChild(row(t("ntf.sound"), "", check(n.sound, set("sound"))));
  for (const k of ["done", "failed", "approval", "question", "connection", "quota"])
    p.appendChild(row(t("ntf." + k), k === "question" ? t("ntf.question.d") : "", check(n[k], set(k))));
}

function display(p) {
  // The look: cloud (the website's), official, workbench (after Pi Studio), starry.
  const looks = el("div", "looks", "");
  for (const k of Object.keys(LOOKS)) {
    const b = el("button", "look look-" + k + (prefs.look === k ? " cur" : ""), "<span class='pv'><i></i><i></i><i></i></span><b></b><small></small>");
    b.type = "button"; b.querySelector("b").textContent = t("look." + k); b.querySelector("small").textContent = t("look." + k + "D");
    b.addEventListener("click", () => { setLook(k); renderSettings(); });
    looks.appendChild(b);
  }
  p.appendChild(heading("look.title"));
  p.appendChild(looks);
  // The palette: all the grounds and the buttons at once (palettes.js).
  if (prefs.look !== "starry") { p.appendChild(heading("pal.title")); p.appendChild(palettePicker()); }
  // The theme color: a few, or any.
  const sw = el("div", "swatches", "");
  for (const c of ["", ...ACCENTS]) {
    const b = el("button", "sw" + ((prefs.accent || "") === c ? " cur" : ""), ""); b.type = "button";
    b.style.background = c || paletteNow()?.accent || "conic-gradient(#e5702a 0 50%, #f0823a 0)"; b.title = c || t("disp.accentDefault");
    b.addEventListener("click", () => { prefs.accent = c; savePrefs(); applyAccent(); renderSettings(); });
    sw.appendChild(b);
  }
  const pick = el("input", "", ""); pick.type = "color"; pick.value = /^#[0-9a-f]{6}$/i.test(prefs.accent || "") ? prefs.accent : "#e5702a"; pick.title = t("disp.accentPick");
  pick.addEventListener("input", () => { prefs.accent = pick.value; applyAccent(); });
  pick.addEventListener("change", () => { prefs.accent = pick.value; savePrefs(); renderSettings(); });
  sw.appendChild(pick);
  p.appendChild(row(t("disp.accent"), t("disp.accentD"), sw));
  p.appendChild(row(t("disp.rail"), t("disp.railD"), check(prefs.rail !== false, (v) => { prefs.rail = v; savePrefs(); drawRail(); })));
  p.appendChild(row(t("disp.tabs"), t("disp.tabsD"), check(prefs.tabsOn !== false, (v) => { prefs.tabsOn = v; savePrefs(); drawTabs(); })));
  p.appendChild(row(t("disp.projList"), t("disp.projListD"), check(prefs.projList !== false, (v) => { prefs.projList = v; savePrefs(); drawList(); })));
  if (isMac && prefs.look !== "starry") {
    p.appendChild(row(t("disp.glass"), t("disp.glassD"), check(!!prefs.glass, (v) => { prefs.glass = v; savePrefs(); applyGlass(); renderSettings(); })));
    if (prefs.glass || prefs.look === "starry") {
      const op = el("input", "", ""); op.type = "range"; op.min = "40"; op.max = "100"; op.value = String(+prefs.glassOp || 78);
      op.addEventListener("input", () => { prefs.glassOp = +op.value; applyGlass(); });
      op.addEventListener("change", () => savePrefs());
      p.appendChild(row(t("disp.glassOp"), t("disp.glassOpD"), op));
    }
  }
  p.appendChild(heading("disp.view"));
  for (const mode of ["standard", "expanded"]) {
    const r = el("input"); r.type = "radio"; r.name = "view"; r.checked = prefs.view === mode;
    r.addEventListener("change", () => { prefs.view = mode; savePrefs(); if (current) openConv(current); });
    p.appendChild(row(t("disp." + mode), t("disp." + mode + ".d"), r));
  }
  p.appendChild(row(t("disp.codeWrap"), t("disp.codeWrap.d"), check(prefs.codeWrap, (v) => { prefs.codeWrap = v; savePrefs(); applyLook(); })));
  p.appendChild(heading("disp.stats"));
  p.appendChild(row(t("disp.stats"), t("disp.stats.d"), check(prefs.stats.enabled, (v) => { prefs.stats.enabled = v; savePrefs(); if (current) openConv(current); renderSettings(); })));
  if (prefs.stats.enabled) for (const f of STAT_FIELDS)
    p.appendChild(row(t("stat." + f), "", check(prefs.stats.fields[f], (v) => { prefs.stats.fields[f] = v; savePrefs(); if (current) openConv(current); })));
  p.appendChild(heading("disp.bar"));
  p.appendChild(row(t("disp.bar"), t("disp.bar.d"), check(prefs.sessionBar.enabled, (v) => { prefs.sessionBar.enabled = v; savePrefs(); drawBar(); renderSettings(); })));
  if (prefs.sessionBar.enabled) for (const f of BAR_FIELDS)
    p.appendChild(row(t("stat." + f), "", check(prefs.sessionBar.fields[f], (v) => { prefs.sessionBar.fields[f] = v; savePrefs(); drawBar(); })));
}

// Keys are stored as "Mod+KeyN": Mod is Command on macOS, Ctrl elsewhere.
const comboOf = (ev) => {
  if (["Shift", "Control", "Alt", "Meta"].includes(ev.key)) return null;
  const mod = isMac ? ev.metaKey : ev.ctrlKey;
  return [mod && "Mod", ev.altKey && "Alt", ev.shiftKey && "Shift", (!isMac && ev.metaKey) && "Meta", ev.code].filter(Boolean).join("+");
};
const showCombo = (c) => !c ? t("sc.none") : c.split("+").map((k) => k === "Mod" ? (isMac ? "⌘" : "Ctrl") : k === "Alt" ? (isMac ? "⌥" : "Alt")
  : k === "Shift" ? (isMac ? "⇧" : "Shift") : k.replace(/^Key|^Digit/, "").replace("Comma", ",").replace("Equal", "=").replace("Minus", "-").replace("Slash", "/").replace("Period", ".").replace("Backquote", "`")
    .replace(/^Arrow(Up|Down|Left|Right)$/, (_, way) => ({ Up: "↑", Down: "↓", Left: "←", Right: "→" })[way])).join(isMac ? "" : "+");
const keyFor = (a) => prefs.shortcuts.keys[a] ?? KEY_DEFAULTS[a];
let recording = null;
function shortcuts(p) {
  p.appendChild(row(t("sc.enabled"), "", check(prefs.shortcuts.enabled, (v) => { prefs.shortcuts.enabled = v; savePrefs(); })));
  for (const a of ACTIONS) {
    const k = el("span", "kbd" + (recording === a ? " rec" : ""));
    k.textContent = recording === a ? t("sc.press") : showCombo(keyFor(a));
    k.addEventListener("click", () => { recording = a; renderSettings(); });
    const wrap = el("span", "row"); wrap.style.marginTop = "0";
    const reset = el("button", "ghost small"); reset.type = "button"; reset.textContent = t("sc.reset");
    reset.addEventListener("click", () => { delete prefs.shortcuts.keys[a]; savePrefs(); renderSettings(); });
    wrap.append(k, reset);
    p.appendChild(row(t("sc." + a), "", wrap));
  }
}
// Every key the app answers to, on one card: the changeable ones as set now, then the
// fixed ones of the composer.
function showShortcuts() {
  const body = el("div", "keys");
  const line = (what, keys) => { const r = el("div", "keyrow"); r.append(el("span", "", escHtml(what)), el("kbd", "", escHtml(keys))); body.appendChild(r); };
  for (const a of ACTIONS) line(t("sc." + a), keyFor(a) ? showCombo(keyFor(a)) : t("sc.none"));
  const mod = navigator.platform.startsWith("Mac") ? "⌘" : "Ctrl";
  line(t("help.send"), "Enter"); line(t("help.newline"), "Shift+Enter"); line(t("help.stop"), "Esc"); line(t("help.last"), "↑");
  line(t("help.slash"), "/"); line(t("help.at"), "@"); line(t("help.snip"), ";"); line(t("help.editor"), mod + " + " + t("help.click"));
  dialog(t("help.title"), body, [[t("dlg.ok"), "primary", true]]);
}
// Scheduled tasks: a prompt sent by itself in a new conversation at a time of day, while
// the app is open. From its time on (or up to two hours after, when the app is opened late)
// a run is owed, and it is until the server has made its conversation: kept with the task, so
// also over a restart of either side. `owed` is { who, day, why, err, said, next, n }: the account
// it was due in (it runs in no other by itself) and the day, what stands in the way, the server's
// own words, whether they were told, when to try again and how often it was.
// `run` is the last try { id, conn, at, day, hand, back, again }: `ok` once it has begun, `again`
// when an earlier one with this id was never heard of, `before` the last one of another account
// that was not heard of either: it is that one's again if this one does not begin. `seen` is the day its time was last dealt with,
// `last` the day it last ran, `made` that day when it ran only for one before.
const SCHED_LATE_MS = 2 * 3600 * 1000;
const SCHED_SAME_MS = 9 * 60 * 1000; // the server knows an id again for ten minutes
const schedIds = new Set(); // the messages sent for tasks since the app was opened
const schedNotes = new Map(); // task → where the settings say how it stands
let schedSaid = null; // the task just refused: the reason comes right after
const dayKey = (d) => `${d.getFullYear()}-${String(d.getMonth() + 1).padStart(2, "0")}-${String(d.getDate()).padStart(2, "0")}`;
const scheduleOff = (sc, d) => sc.days === "weekdays" && (d.getDay() === 0 || d.getDay() === 6);
function scheduleDue(sc, now) {
  if (!sc.on || !sc.v.trim() || !/^\d{1,2}:\d{2}$/.test(sc.at || "")) return false;
  if (scheduleOff(sc, now) || (sc.last === dayKey(now) && sc.made !== sc.last) || sc.seen === dayKey(now)) return false;
  const [h, m] = sc.at.split(":").map(Number);
  const due = new Date(now); due.setHours(h, m, 0, 0);
  return now >= due && now - due < SCHED_LATE_MS;
}
/** Its next time after now. */
function scheduleNext(sc, now) {
  const [h, m] = (sc.at || "").split(":").map(Number);
  for (let d = 0; d < 4; d++) {
    const at = new Date(now); at.setDate(at.getDate() + d); at.setHours(h, m, 0, 0);
    if (at > now && !scheduleOff(sc, at)) return at;
  }
  return null;
}
/** Its tries, and what each has put aside. */
function runsOf(sc) { const all = []; for (let r = sc.run; r; r = r.before) all.push(r, r.owed); return all; }
/** When a task's message went first, also over a restart. */
function schedFirst(id) { const sc = (prefs.schedules || []).find((x) => x.run && x.run.id === id); return sc ? sc.run.at : undefined; }
const tasksOut = new Set(); // those on their way out
const scheduleGoing = (sc) => !!sc.run && (tasksOut.has(sc.run.id) || sending.has(sc.run.id) || unacked.has(sc.run.id));
/** Sent, and never heard of: only the same id may go again, on the same account, while the
 * server still knows it (an old one never does). After that it may be running already, and
 * its owner decides. */
const scheduleLost = (sc, now) => !!sc.run && !sc.run.ok && (!(lastUsage && lastUsage.rewind_ids) || sc.run.conn !== connKey() || Math.abs(now - sc.run.at) >= SCHED_SAME_MS);
/** What keeps any task from beginning now ("" when nothing does). */
function scheduleHeld() {
  if (!lineUp()) return "offline";
  if (typeof vaultShut === "function" && vaultShut()) return "locked";
  // (Also one of its owner's that is on its way, or has not come yet.)
  const here = connKey(), theirs = [...unacked].some(([id, u]) => u.conn === here && !schedIds.has(id));
  return sessions.some((c) => c.running) || wantNew || sending.size > 0 || theirs ? "busy" : "";
}
/** A task's folder is one this computer lets a conversation work in, also when it has left the list since. */
function scheduleFolder(sc) {
  if (sc.folder && !prefs.folders.includes(sc.folder)) { prefs.folders = [sc.folder, ...prefs.folders].slice(0, 12); savePrefs(); syncFolders(); }
  return sc.folder || (prefs.noFolder ? null : prefs.lastFolder || activeConn().root || null);
}
/** A task that begins by itself (`run`: this try). It goes past the window: nothing of the box, of
 * what is open or was chosen there, or of a new conversation that is waited for is touched or taken
 * along; its conversation is in the list. Like any new one it starts on this computer, with Claude. */
async function sendTask(sc, run) {
  const id = run.id, typed = sc.v.trim(); let out = false;
  tasksOut.add(id);
  try {
    const folder = scheduleFolder(sc), text = (await expandCustom(typed, folder || "")) ?? typed;
    // That took a while (the folder is read, and macOS may ask first). Changed, switched off, removed
    // or answered by now, this try is over, and it is not for it to say how.
    if (!sc.on || !prefs.schedules.includes(sc) || sc.run !== run || run.ok || !sc.owed || run.conn !== sc.owed.who) return;
    // Looked at once more as it leaves. Asked again under its id only while the server still knows that.
    const now = Date.now(), held = run.conn !== connKey() ? "account" : run.again && scheduleLost(sc, now) ? "unsure" : scheduleHeld();
    if (held) {
      if (!run.again) { if (run.before) sc.run = run.before; else delete sc.run; } // (nothing has left: no try)
      sc.owed.why = held; savePrefs(); scheduleSaid(); return;
    }
    if (!run.again) { run.at = now; savePrefs(); }
    const msg = { t: "chat_send", session: null, text, model: prefs.model || null, effort: prefs.effort || null, images: [], folder, plan: false, place: cloudOn() ? "computer" : null, ask: cloudOn() ? !!prefs.askFirst : null, agent: null, id };
    // (Not `lastHere`: that is the last one written in the box.)
    const box = boxOf("task", run.conn), u = { msg, typed, at: now, conn: run.conn, box, begins: !!(lastUsage && lastUsage.rewind_ids), first: run.at };
    sentLog.set(id, { typed, box, conn: run.conn, images: [], edits: -1 });
    unacked.set(id, u); out = true;
    await invoke("control", { msg });
    probeSoon(id); return;
  } catch { /* below */ } finally { tasksOut.delete(id); }
  // It did not go. (Answered all the same, or given up meanwhile, that has been dealt with.)
  if (out && !unacked.delete(id)) return;
  const u = sentLog.get(id); if (out && u) u.back = "box";
  if (sc.run === run && !run.ok) scheduleNot(id, "unsent");
}
function scheduleSaid() { for (const [sc, n] of schedNotes) n.textContent = scheduleState(sc); }
function scheduleState(sc) {
  const w = sc.owed && sc.owed.why;
  const owed = w ? t("sched.owed", { why: w === "refused" && sc.owed.err ? serverText(sc.owed.err) : t("sched.why." + w) }) : "";
  return [owed, sc.last ? t("sched.last", { d: sc.last }) : ""].filter(Boolean).join(" · ");
}
function scheduleWaits(sc, why) { if (sc.owed.why !== why) { sc.owed.why = why; savePrefs(); scheduleSaid(); } }
/** Changed by its owner, or stopped: nothing is owed of what it was. */
function scheduleAnew(sc) { delete sc.owed; delete sc.run; savePrefs(); scheduleSaid(); }
async function runSchedule(sc, hand) {
  if (scheduleGoing(sc)) return;
  // Run by hand it goes through the box, and opens. Pictures and files would go along: also those
  // that wait beside the new conversation it begins in.
  if (hand && (boxInUse() || besideWaits(draftKey("")))) { add(el("div", "note", escHtml(t("sched.boxInUse")))); return; }
  const was = sc.run, open = !!was && !was.ok;
  // Written down before it goes: ended in between, the next start asks with the same id. Not
  // written down it does not go: that start would send it once more under another.
  const again = open && !scheduleLost(sc, Date.now());
  const run = again ? { ...was } : { id: messageId(), conn: connKey(), at: Date.now() };
  if (!again && open && was.conn !== run.conn) { run.before = { ...was }; if (was.before && was.before.conn === run.conn) delete run.before.before; }
  Object.assign(run, { again, hand: !!hand, day: !hand && sc.owed ? sc.owed.day : undefined });
  sc.run = run;
  if (!savePrefs()) {
    if (was) sc.run = was; else delete sc.run;
    if (sc.owed && !hand) scheduleWaits(sc, "storage"); else add(el("div", "note err", escHtml(t("sched.notStarted", { n: sc.n, why: t("sched.why.storage") }))));
    return;
  }
  const id = run.id, words = sc.v.trim();
  schedIds.add(id);
  if (!hand) return sendTask(sc, run);
  newConversation();
  // What was begun for a new one is kept beside it.
  if (E("input").value.trim()) { keepDraft(); keepUnsent(draftFor, E("input").value.trim(), null, draftFor); }
  const box = draftFor;
  pendingFolder = scheduleFolder(sc); drawFolder(); // for this one alone, and as when it begins by itself
  E("input").value = sc.v; E("input").dispatchEvent(new Event("input"));
  const done = await sendMsg(null, id), u = sentLog.get(id);
  if (u && !u.back) return; // on its way: `accepted` or `refused` tells
  // It did not go. Its words are the task's: left in the box, they would keep it from trying again.
  if (draftFor === box && E("input").value.trim() === words) { E("input").value = ""; E("input").style.height = "auto"; keepDraft(); }
  else if ((drafts[box] || "").trim() === words) { delete drafts[box]; saveDrafts(); }
  if (draftFor === box && !current) { pendingFolder = null; drawFolder(); }
  if (done) scheduleStarted(id); else scheduleNot(id, typeof vaultShut === "function" && vaultShut() ? "locked" : "unsent");
}
/** It ran today. For a day before this one (`day`), today's own time still comes; run by hand, it does not. */
function scheduleRan(sc, { hand, day }) {
  sc.last = dayKey(new Date());
  if (!hand && day && day !== sc.last) sc.made = sc.last; else delete sc.made;
}
/** The server made its conversation: only now has it run. How it ends there is its own matter. */
function scheduleStarted(id) {
  const sc = prefs.schedules.find((x) => x.run && x.run.id === id && !x.run.ok); if (!sc) return;
  Object.assign(sc.run, { ok: true, owed: sc.owed, last: sc.last, made: sc.made }); // (it may still be refused in there)
  scheduleRan(sc, sc.run); delete sc.owed; savePrefs(); scheduleSaid();
  if (prefs.notify.enabled && !document.hasFocus()) invoke("notify", { title: "C2 Cloud", body: t("sched.started", { n: sc.n }), sound: !!prefs.notify.sound }).catch(() => {});
}
/** It did not begin with this try: still owed, and tried again after 5, 10, 20, 40, then 60 minutes.
 * When an earlier try was never heard of, only the server can say that neither did: else the id stays. */
function scheduleNot(id, why) {
  const sc = prefs.schedules.find((x) => x.run && x.run.id === id); if (!sc) return;
  const run = sc.run; if (run.ok || !run.again || why === "refused") { if (run.before) sc.run = run.before; else delete sc.run; }
  if (run.ok) { sc.last = run.last; if (run.made) sc.made = run.made; else delete sc.made; if (!sc.owed && run.owed) sc.owed = run.owed; }
  const mine = sc.owed && sc.owed.who === run.conn; // (by hand it may have been run in another account)
  if (mine) {
    sc.owed.n++; sc.owed.why = why;
    sc.owed.next = Date.now() + Math.min(60, 5 * 2 ** (sc.owed.n - 1)) * 60 * 1000;
  }
  schedSaid = why === "refused" && mine ? { sc, hand: run.hand, day: run.day, at: Date.now() } : null;
  savePrefs(); scheduleSaid();
}
/** The reason, in the server's words. True when that is all there is to say about it here. */
function scheduleWhy(v) {
  const w = schedSaid; schedSaid = null;
  if (!w || Date.now() - w.at > 10 * 1000 || !w.sc.owed) return false;
  if (/^Your message was not sent \(the conversation was stopped first\)/.test(v.text)) { scheduleRan(w.sc, w); scheduleAnew(w.sc); return false; } // its owner's wish
  // (Given back with its words: those are not repeated.)
  if (/^Your message was not sent/.test(v.text)) w.sc.owed.why = "back"; else w.sc.owed.err = String(v.text).slice(0, 300);
  savePrefs(); scheduleSaid();
  if (w.hand || v.session) return false;
  if (w.sc.owed.said !== v.text) { w.sc.owed.said = String(v.text).slice(0, 300); savePrefs(); add(el("div", "note err", escHtml(t("sched.notStarted", { n: w.sc.n, why: serverText(v.text) })))); }
  return true;
}
function scheduleTick() {
  const now = new Date(); let changed = false;
  for (const sc of prefs.schedules) {
    // So near its next time that one would follow the other: that one is enough. (Not one that is
    // on its way: it was sent in time, however late the answer.)
    if (sc.owed && !scheduleGoing(sc) && !(scheduleNext(sc, now) - now >= SCHED_LATE_MS)) { delete sc.owed; changed = true; }
    if (!scheduleDue(sc, now)) continue;
    // One is owed at most: this one takes the place of an earlier one.
    sc.seen = dayKey(now); sc.owed = { who: connKey(), day: dayKey(now), why: "", next: 0, n: 0 }; changed = true;
    if (sc.run && !scheduleGoing(sc)) delete sc.run;
  }
  if (changed) { savePrefs(); scheduleSaid(); }
  // (A `next` further off than an hour is of a clock that was put back.)
  const ready = prefs.schedules.filter((sc) => sc.owed && !(sc.owed.next > now && sc.owed.next - now <= 3600 * 1000) && !scheduleGoing(sc)
    && (sc.owed.who === connKey() || scheduleWaits(sc, "account")) && (!scheduleLost(sc, now) || scheduleWaits(sc, "unsure")));
  const why = ready.length ? scheduleHeld() : "";
  if (why) for (const sc of ready) scheduleWaits(sc, why);
  else if (ready.length) runSchedule(ready[0]);
}
setInterval(scheduleTick, 30 * 1000);
/** Kept when the field is left, and also when nothing more is written for a moment: someone who
 * sets a time and stays in the field has set it. */
function whenWritten(field, keep) {
  let wait = 0;
  field.addEventListener("change", () => { clearTimeout(wait); keep(); });
  field.addEventListener("input", () => { clearTimeout(wait); if (field.value) wait = setTimeout(keep, 1500); });
}
function schedulesTab(p) {
  schedNotes.clear();
  p.appendChild(heading("set.schedules"));
  p.appendChild(el("p", "hint", escHtml(t("sched.intro"))));
  if (!prefs.schedules.length) p.appendChild(el("p", "hint", escHtml(t("sched.none"))));
  for (const sc of prefs.schedules) {
    const card = el("div", "snipcard");
    const top = el("div", "row"); top.style.marginTop = "0"; top.style.flexWrap = "wrap";
    const on = el("input"); on.type = "checkbox"; on.checked = !!sc.on; on.title = t("sched.on");
    on.addEventListener("change", () => { sc.on = on.checked; scheduleAnew(sc); });
    const name = el("input"); name.type = "text"; name.value = sc.n; name.placeholder = t("sched.name"); name.style.flex = "1 1 140px";
    name.addEventListener("change", () => { sc.n = name.value.trim() || sc.n; savePrefs(); });
    const at = el("input"); at.type = "time"; at.value = sc.at;
    whenWritten(at, () => { if (at.value === sc.at) return; sc.at = at.value; sc.last = ""; sc.seen = ""; delete sc.made; scheduleAnew(sc); });
    const days = select([["daily", t("sched.daily")], ["weekdays", t("sched.weekdays")]], sc.days, (v) => { sc.days = v; scheduleAnew(sc); });
    const folders = [...new Set([sc.folder, ...prefs.folders].filter(Boolean))];
    const folder = select([["", t("sched.anyFolder")], ...folders.map((f) => [f, baseName(f)])], sc.folder || "", (v) => { sc.folder = v; scheduleAnew(sc); });
    const now = el("button", "ghost small"); now.type = "button"; now.textContent = t("sched.now");
    now.addEventListener("click", () => { if (!lineUp()) return; runSchedule(sc, true); });
    const del = el("button", "danger small"); del.type = "button"; del.textContent = t("conn.delete");
    del.addEventListener("click", () => { prefs.schedules = prefs.schedules.filter((x) => x !== sc); savePrefs(); renderSettings(); });
    top.append(on, name, at, days, folder, now, del);
    const ta = el("textarea"); ta.value = sc.v; ta.placeholder = t("sched.text"); ta.rows = 3;
    whenWritten(ta, () => { if (ta.value === sc.v) return; sc.v = ta.value; scheduleAnew(sc); });
    const last = el("small", "hint", escHtml(scheduleState(sc))); schedNotes.set(sc, last);
    card.append(top, ta, last);
    p.appendChild(card);
  }
  const add = el("button", "", ""); add.type = "button"; add.textContent = t("sched.add");
  add.addEventListener("click", () => {
    prefs.schedules.push({ id: "s" + Date.now(), n: t("sched.default"), v: "", folder: shownFolder() || "", at: "09:00", days: "weekdays", on: true, last: "" });
    savePrefs(); renderSettings();
  });
  p.appendChild(el("div", "row")).appendChild(add);
}
// Saved prompts: a name and a text; typing ;name in the composer offers them.
function snippetsTab(p) {
  p.appendChild(heading("set.snippets"));
  p.appendChild(el("p", "hint", escHtml(t("snip.intro"))));
  if (!prefs.snippets.length) p.appendChild(el("p", "hint", escHtml(t("snip.none"))));
  for (const sn of prefs.snippets) {
    const card = el("div", "snipcard");
    const top = el("div", "row"); top.style.marginTop = "0";
    const name = el("input"); name.type = "text"; name.value = sn.n; name.placeholder = t("snip.name"); name.spellcheck = false; name.style.flex = "1";
    name.addEventListener("change", () => { sn.n = name.value.trim().replace(/\s+/g, "-") || sn.n; name.value = sn.n; savePrefs(); });
    const del = el("button", "danger small"); del.type = "button"; del.textContent = t("conn.delete");
    del.addEventListener("click", () => { prefs.snippets = prefs.snippets.filter((x) => x !== sn); savePrefs(); renderSettings(); });
    top.append(name, del);
    const ta = el("textarea"); ta.value = sn.v; ta.placeholder = t("snip.text"); ta.rows = 3;
    ta.addEventListener("change", () => { sn.v = ta.value; savePrefs(); });
    card.append(top, ta);
    p.appendChild(card);
  }
  const add = el("button", "", ""); add.type = "button"; add.textContent = t("snip.add");
  add.addEventListener("click", () => {
    let n = 1; while (prefs.snippets.some((x) => x.n === "prompt" + n)) n++;
    prefs.snippets.push({ n: "prompt" + n, v: "" }); savePrefs(); renderSettings();
    const inputs = p.querySelectorAll(".snipcard input"); inputs[inputs.length - 1]?.select();
  });
  p.appendChild(el("div", "row")).appendChild(add);
}
document.addEventListener("keydown", (ev) => {
  if (recording) {
    if (ev.key === "Escape") { recording = null; renderSettings(); return; }
    const c = comboOf(ev); if (!c) return;
    ev.preventDefault();
    prefs.shortcuts.keys[recording] = ev.key === "Backspace" ? "" : c;
    recording = null; savePrefs(); renderSettings();
    return;
  }
  if (!prefs.shortcuts.enabled) return;
  const c = comboOf(ev); if (!c) return;
  const action = ACTIONS.find((a) => keyFor(a) && keyFor(a) === c);
  if (!action || (window.__C2_REMOTE && action.startsWith("zoom"))) return; // (the editor's own keys, there)
  ev.preventDefault();
  if (action === "newSession") newConversation();
  if (action === "find") openFind();
  if (action === "settings") settingsOpen ? closeSettings() : openSettings();
  if (action === "toggleSide") E("side").classList.toggle("hidden");
  if (action === "togglePanel") togglePanel();
  if (action === "zoomIn") prefs.zoom = Math.min(2, +(zoomNow() + 0.1).toFixed(2));
  if (action === "zoomOut") prefs.zoom = Math.max(0.6, +(zoomNow() - 0.1).toFixed(2));
  if (action === "zoomReset") prefs.zoom = 1;
  if (action === "help") showShortcuts();
  if (action.startsWith("zoom")) { savePrefs(); zoomPage(); }
});

// Claude Code's own settings, in the old line's order. `note` says when this version
// gives a setting no effect, or may not.
const tokens = (v) => (v >= 1e6 ? v / 1e6 + "M" : v / 1000 + "K") + " tokens";
const CC = () => {
  const zh = prefs.lang === "zh";
  const L = (a, b) => (zh ? a : b);
  const ttl = [["5m", L("5 分钟", "5 minutes")], ["1h", L("1 小时", "1 hour")]];
  return [
    { name: L("上下文与记忆", "Context and memory"), tips: [
      L("这些设置保存在服务器上，换电脑也有效。", "These settings are kept on the server, so they follow you to another computer."),
      L("「自动压缩窗口」选了具体档位，服务器的默认值（约 15 万）就不再生效，要选回「默认」才会恢复。", "Picking an auto-compact window replaces the server's default (about 150K); pick \"Default\" to get it back."),
      L("关掉「自动压缩上下文」，对话就一直不压缩，额度消耗最快，不建议关。", "With auto-compact off, conversations are never compacted and use quota fastest: best left on."),
      L("服务器最小只允许 10 万，所以没有更低的档位。", "The server allows 100K at the least, so there is no lower step."),
      L("想省额度，保持「默认」或者选 10 万。", "To save quota, keep \"Default\" or pick 100K."),
    ], fields: [
      { key: "autoCompactEnabled", kind: "toggle", title: L("自动压缩上下文", "Auto-compact"), detail: L("上下文接近上限时自动摘要并继续", "Summarize and go on when the context nears its limit") },
      { key: "autoCompactWindow", kind: "choice", title: L("自动压缩窗口", "Auto-compact window"), detail: L("上下文达到这个大小前后触发自动压缩。设了它，服务器默认的提前压缩（约 15 万）就不再生效", "Compaction triggers around this size. Setting it replaces the server's early compaction (about 150K)"),
        unset: L("默认（服务器提前压缩）", "Default (server's early compaction)"), options: [100000, 200000, 300000, 400000, 500000, 750000, 1000000].map((v) => [String(v), tokens(v)]), read: Number },
      { key: "precomputeCompactionEnabled", kind: "toggle", title: L("提前准备压缩摘要", "Precompute compaction"), detail: L("在需要之前于后台算好摘要，压缩时少等", "Prepare the summary in the background so compaction waits less") },
      { key: "autoMemoryEnabled", kind: "toggle", title: L("自动记忆", "Auto memory"), detail: L("允许读写自动记忆目录", "Read and write the auto-memory folder"), note: "may" },
      { key: "autoDreamEnabled", kind: "toggle", title: L("后台整理记忆", "Background memory tidy-up"), detail: L("空闲时在后台归并、整理已有的记忆", "Merge and tidy memories in the background when idle"), note: "may" },
      { key: "fileCheckpointingEnabled", kind: "toggle", title: L("文件检查点", "File checkpoints"), detail: L("编辑前保存快照，供 /rewind 恢复。新版的修改经隧道在你电脑上完成，Claude Code 存不了快照", "Snapshots before edits for /rewind. Edits here happen on your computer over the tunnel, so Claude Code cannot snapshot them"), note: "no" },
    ] },
    { name: L("模型与额度", "Model and quota"), fields: [
      { key: "alwaysThinkingEnabled", kind: "toggle", title: L("思考", "Thinking"), detail: L("关闭后模型不再进行扩展思考", "Off: the model does no extended thinking") },
      { key: "showThinkingSummaries", kind: "toggle", title: L("显示思考过程", "Show thinking"), detail: L("索取思考摘要并显示在对话里，默认开启；关闭后模型照常思考，只是不显示", "Ask for thinking summaries and show them (on by default); off still thinks, just not shown") },
      { key: "fallbackModel", kind: "text", title: L("备用模型", "Fallback models"), detail: L("主模型过载或不可用时依次改用；逗号分隔，最多 5 个", "Used in turn when the main model is overloaded; comma-separated, up to 5"), placeholder: L("例如 sonnet, haiku", "e.g. sonnet, haiku"),
        write: (v) => (Array.isArray(v) ? v.join(", ") : ""), read: (s) => { const n = s.split(/[,，\s]+/).filter(Boolean); return n.length ? n.slice(0, 5) : null; } },
      { key: "autoContinueAtUsageLimit", kind: "toggle", title: L("额度用尽后自动继续", "Continue after the usage limit"), detail: L("订阅额度触顶时等待重置并自动接着做", "Wait for the reset and go on when the subscription limit is hit") },
      { key: "switchModelsOnFlag", kind: "toggle", title: L("触发安全拦截时换模型", "Switch models when flagged"), detail: L("消息被拦截时自动改用其他模型继续，关闭则暂停", "Go on with another model when a message is flagged; off pauses") },
      { key: "promptCacheTtl", kind: "choice", title: L("提示缓存时长", "Prompt cache time"), detail: L("主对话的提示缓存保留时间", "How long the main conversation's prompt cache lives"), unset: L("默认（自动）", "Default (automatic)"), options: ttl, read: (s) => s },
      { key: "subagentPromptCacheTtl", kind: "choice", title: L("子任务的提示缓存时长", "Subtask prompt cache time"), detail: L("主对话之外的请求", "Requests outside the main conversation"), unset: L("默认（自动）", "Default (automatic)"), options: ttl, read: (s) => s },
    ] },
    { name: L("行为", "Behaviour"), fields: [
      { key: "language", kind: "text", title: L("回复语言", "Reply language"), detail: L("例如 chinese、japanese；留空由 Claude Code 决定", "e.g. chinese, japanese; empty leaves it to Claude Code"), placeholder: "", write: (v) => v || "", read: (s) => s || null },
      { key: "askUserQuestionTimeout", kind: "choice", title: L("提问无人回答时", "Unanswered questions"), detail: L("Claude 的提问等多久后自行继续。新版暂不支持提问卡片", "How long a question waits before Claude goes on. Question cards are not supported yet"),
        unset: L("默认（一直等）", "Default (wait)"), options: [["60s", L("60 秒后继续", "after 60 s")], ["5m", L("5 分钟后继续", "after 5 min")], ["10m", L("10 分钟后继续", "after 10 min")], ["never", L("一直等", "wait")]], read: (s) => s, note: "no" },
      { key: "bashOutputMaxChars", kind: "choice", title: L("命令输出上限", "Command output limit"), detail: L("一条命令交给 Claude 的输出上限（字符），超出部分只保留开头和结尾", "How much of a command's output reaches Claude; beyond it only the head and tail are kept"),
        unset: L("默认（16K）", "Default (16K)"), options: [10000, 30000, 60000, 100000, 128000].map((v) => [String(v), (v / 1000) + L("K 字符", "K chars")]), read: Number },
      { key: "toolSearch", kind: "toggle", title: L("工具搜索", "Tool search"), detail: L("工具说明不随每次请求全部发出，用到时再查。新版只有 7 个工具，影响很小", "Describe tools only when looked for. This version has only 7 tools, so it matters little") },
    ] },
    { name: "Git", fields: [
      { key: "attribution", kind: "choice", title: L("提交与 PR 的署名", "Commit and PR attribution"), detail: L("Claude Code 默认在提交信息和 PR 描述里加署名", "Claude Code signs commit messages and PR descriptions by default"),
        unset: L("默认（加署名）", "Default (signed)"), options: [["false", L("不加署名", "unsigned")]], read: () => false },
      { key: "includeGitInstructions", kind: "toggle", title: L("内置的提交与 PR 流程说明", "Built-in commit and PR instructions"), detail: L("系统提示词里附带的提交、开 PR 的做法", "How to commit and open PRs, in the system prompt") },
    ] },
  ];
};
function claude(p) {
  p.appendChild(el("p", "hint", escHtml(t("cc.intro"))));
  if (!online) { p.appendChild(el("p", "note", escHtml(t("cc.offline")))); return; }
  if (!ccValues) { send({ t: "settings_get" }); p.appendChild(el("p", "hint", "…")); return; }
  const save = (change) => { ccSaving = true; settingsError = ""; send({ t: "settings_set", values: change }); };
  for (const g of CC()) {
    const h = el("h2"); h.textContent = g.name; p.appendChild(h);
    if (g.tips) { const ul = el("ul", "hint cctips"); for (const tip of g.tips) { const li = el("li"); li.textContent = tip; ul.appendChild(li); } p.appendChild(ul); }
    for (const f of g.fields) {
      const v = ccValues[f.key];
      let control;
      if (f.kind === "text") {
        control = el("input"); control.type = "text"; control.value = ccTyped[f.key] ?? f.write(v); control.placeholder = f.placeholder || ""; control.disabled = ccSaving;
        control.addEventListener("input", () => { ccTyped[f.key] = control.value; });
        control.addEventListener("change", () => { const val = f.read(control.value.trim()); delete ccTyped[f.key]; save({ [f.key]: val }); });
      } else {
        const opts = [["", f.unset || t("set.default")]].concat(f.kind === "toggle" ? [["true", t("set.on")], ["false", t("set.off")]] : f.options);
        const cur = v === null || v === undefined ? "" : String(v);
        control = select(opts, cur, (val) => save({ [f.key]: val === "" ? null : f.kind === "toggle" ? val === "true" : f.read(val) }));
        control.disabled = ccSaving;
      }
      const detail = f.detail + (f.note === "no" ? "" : f.note === "may" ? "（" + t("cc.mayNot").replace(/[:：]\s*$/, "") + "）" : "");
      p.appendChild(row(f.title, detail, control));
    }
  }
}

function instructions(p) {
  p.appendChild(heading("inst.title"));
  p.appendChild(el("p", "hint", escHtml(t("inst.d"))));
  if (!online) { p.appendChild(el("p", "note", escHtml(t("cc.offline")))); return; }
  if (instText === null) { send({ t: "instructions_get" }); p.appendChild(el("p", "hint", "…")); return; }
  const ta = el("textarea", "instructions"); ta.value = instDraft ?? instText; ta.placeholder = t("inst.ph");
  // What is typed survives a redraw of the page (a reconnect redraws it) until saved.
  ta.addEventListener("input", () => { instDraft = ta.value; });
  const b = el("button"); b.type = "button"; b.textContent = instSaving ? t("set.saving") : t("inst.save"); b.disabled = instSaving;
  b.addEventListener("click", () => { instSaving = true; instNotice = ""; instText = ta.value; instDraft = null; send({ t: "instructions_set", text: ta.value }); renderSettings(); });
  p.append(ta, el("div", "row"));
  p.lastChild.append(b, el("span", "hint status-ok", escHtml(instNotice)));
  if (cloudOn()) memorySection(p);
}

// C2 Cloud: what Claude Code remembers in the customer's container (its memory folders),
// to read, correct or remove.
let memState = null, memBusy = "";
function memorySection(p) {
  p.appendChild(heading("mem.title"));
  p.appendChild(el("p", "hint", escHtml(t("mem.d"))));
  if (!memState) { if (memBusy !== "get") { memBusy = "get"; send({ t: "memory_get" }); } p.appendChild(el("p", "hint", "…")); return; }
  const files = memState.files || [];
  if (!files.length) { p.appendChild(el("p", "hint", escHtml(t("mem.none")))); return; }
  for (const f of files) {
    const d = el("details", "memfile", "<summary><b></b> <span class='hint'></span></summary>");
    d.querySelector("b").textContent = f.name;
    d.querySelector(".hint").textContent = f.project.replace(/^-/, "/").replace(/-/g, "/") + " · " + new Date(f.modified * 1000).toLocaleString(locale(), { dateStyle: "short", timeStyle: "short" });
    const ta = el("textarea", "instructions"); ta.value = f.text; ta.rows = 6;
    const save = el("button"); save.type = "button"; save.textContent = t("inst.save"); save.disabled = !!memBusy;
    save.addEventListener("click", () => { memBusy = f.name; send({ t: "memory_set", project: f.project, name: f.name, text: ta.value }); renderSettings(); });
    const del = el("button", "ghost"); del.type = "button"; del.textContent = t("mem.del"); del.disabled = !!memBusy;
    del.addEventListener("click", async () => { if (!(await askConfirm(t("mem.delAsk", { n: f.name }), t("mem.del"), true))) return; memBusy = f.name; send({ t: "memory_set", project: f.project, name: f.name, text: null }); renderSettings(); });
    d.append(ta, el("div", "row")); d.lastChild.append(save, del);
    p.appendChild(d);
  }
}

// C2 Cloud: Claude Code's plugins, from its official directory, installed in the
// customer's own container. A plugin loads in the next conversation.
function pluginsTab(p) {
  p.appendChild(heading("plug.title"));
  if (!online) { p.appendChild(el("p", "note", escHtml(t("cc.offline")))); return; }
  p.appendChild(el("p", "hint", escHtml(t("plug.hint"))));
  if (!plugins) {
    // Asked once; an answer that is an error (a server without cloud conversations) is shown above and not asked again.
    if (!settingsError && plugBusy !== "list") { plugBusy = "list"; send({ t: "plugins_get", q: plugQ }); }
    if (!settingsError) p.appendChild(el("p", "hint", "…"));
    return;
  }
  if (plugins.notice) p.appendChild(el("p", "status-ok", escHtml(plugins.notice)));
  const row = (name, version, description, label, cls, act, disabled) => {
    const r = el("div", "plugrow", "<div class='pi'><b></b><span class='pv'></span><p></p></div>");
    r.querySelector("b").textContent = name; r.querySelector(".pv").textContent = version ? "v" + version : "";
    const d = r.querySelector("p"); if (description) d.textContent = description; else d.remove();
    const b = el("button", cls, ""); b.type = "button"; b.textContent = label; b.disabled = disabled || !!plugBusy;
    if (act) b.addEventListener("click", act);
    r.appendChild(b);
    return r;
  };
  const change = (kind, id) => () => { plugBusy = id; settingsError = ""; plugins.notice = ""; send({ t: kind, id }); renderSettings(); };
  p.appendChild(heading("plug.mine"));
  if (!plugins.installed.length) p.appendChild(el("p", "hint", escHtml(t("plug.none"))));
  for (const x of plugins.installed) {
    p.appendChild(row(x.name, x.version, x.official ? "" : t("plug.other"), plugBusy === x.id ? t("plug.working") : t("plug.remove"), "ghost", x.official ? change("plugin_remove", x.id) : null, !x.official));
  }
  // Worth having from the first day (the server's pick from the official directory).
  const rec = (plugins.recommended || []).filter((x) => !x.installed);
  if (rec.length) {
    p.appendChild(heading("plug.rec"));
    p.appendChild(el("p", "hint", escHtml(t("plug.recHint"))));
    for (const x of rec) p.appendChild(row(x.name, x.version, x.description, plugBusy === x.id ? t("plug.working") : t("plug.install"), "", change("plugin_install", x.id), false));
  }
  p.appendChild(heading("plug.find"));
  const q = el("input"); q.type = "search"; q.placeholder = t("plug.search", { n: plugins.total || 0 }); q.value = plugQ; q.spellcheck = false;
  const go = el("button", "ghost", ""); go.type = "button"; go.textContent = t("plug.go"); go.disabled = !!plugBusy;
  const look = () => { plugQ = q.value.trim(); plugBusy = "list"; settingsError = ""; plugins.notice = ""; send({ t: "plugins_get", q: plugQ }); renderSettings(); };
  q.addEventListener("input", () => { plugQ = q.value; });
  q.addEventListener("keydown", (e) => { if (e.key === "Enter" && !plugBusy) look(); });
  go.addEventListener("click", look);
  p.appendChild(el("div", "row")); p.lastChild.append(q, go);
  if (!plugins.found.length) p.appendChild(el("p", "hint", escHtml(t("plug.nothing"))));
  for (const x of plugins.found) {
    p.appendChild(row(x.name, x.version, x.description, x.installed ? t("plug.installed") : plugBusy === x.id ? t("plug.working") : t("plug.install"), x.installed ? "ghost" : "", x.installed ? null : change("plugin_install", x.id), x.installed));
  }
}

// C2 Cloud: the customer's own container on the server, where their tasks run (and go
// on with this computer off).
function cloudSection(p) {
  p.appendChild(heading("cloud.title"));
  p.appendChild(el("p", "hint", escHtml(t("cloud.hint"))));
  const b = el("button"); b.type = "button"; b.disabled = cloudBusy;
  b.textContent = cloudBusy ? t("cloud.getting") : cloud ? t("cloud.again") : t("cloud.get");
  b.addEventListener("click", () => { cloudBusy = true; settingsError = ""; send({ t: "cloud_get" }); renderSettings(); });
  p.appendChild(el("div", "row")); p.lastChild.appendChild(b);
  if (cloud && cloud.running) p.lastChild.appendChild(el("span", "hint status-ok", escHtml(t("cloud.ready", { f: cloud.folder || "" }))));
  const f = cloud && cloud.files;
  if (f) p.appendChild(el("p", "hint", escHtml(t(f.quota ? "cloud.disk" : "cloud.diskFree", { used: sz(f.used), quota: sz(f.quota), max: sz(f.file_max) }))));
  p.appendChild(heading("tok.title"));
}

// C2 Cloud: the customer signs in to their own Claude account, inside their container,
// with a long-lived token: made there (it never leaves the server), or one they already
// have, pasted here and sent once. The app is never told the token back.
function cloudSignIn(p) {
  const day = (s) => new Date(s * 1000).toLocaleDateString(locale(), { year: "numeric", month: "2-digit", day: "2-digit" });
  if (account.logged_in) {
    const k = account.token;
    if (k) p.appendChild(el("p", "hint", escHtml(t("tok.have", { tail: k.tail || "", d: k.saved_at ? day(k.saved_at) : "" }) + (k.ends_about ? " " + t("tok.ends", { d: day(k.ends_about) }) : ""))));
    const out = el("button", "ghost"); out.type = "button"; out.textContent = t("acct.logout"); out.disabled = acctBusy;
    out.addEventListener("click", async () => {
      if (await dialog(t("acct.logoutAsk"), el("div", "", escHtml(t("acct.logoutBody"))), [[t("sw.cancel"), "", false], [t("acct.logout"), "danger", true]]) !== true) return;
      acctBusy = true; settingsError = ""; send({ t: "account_logout" }); renderSettings();
    });
    p.appendChild(el("div", "row")); p.lastChild.appendChild(out);
    return;
  }
  p.appendChild(el("p", "hint", escHtml(t("tok.hint"))));
  const go = el("button"); go.type = "button"; go.textContent = t(acctBusy ? "cloud.getting" : "tok.make"); go.disabled = acctBusy;
  // A new link replaces the one shown: a code of the old one would be refused.
  go.addEventListener("click", () => { acctBusy = true; settingsError = ""; account.login_url = null; cloudCode = ""; send({ t: "account_login" }); renderSettings(); });
  p.appendChild(el("div", "row")); p.lastChild.appendChild(go);
  if (account.login_url) {
    const link = el("p", "hint", `<a href="#"></a>`); const a = link.querySelector("a");
    a.textContent = t("cloud.openLink"); a.addEventListener("click", (e) => { e.preventDefault(); invoke("open_url", { url: account.login_url }).catch(() => {}); });
    p.appendChild(link);
    const code = el("input"); code.type = "text"; code.placeholder = t("cloud.codePh"); code.value = cloudCode;
    p.appendChild(el("p", "hint", escHtml(t("cloud.codeAuto"))));
    code.addEventListener("input", () => { cloudCode = code.value; });
    const ok = el("button"); ok.type = "button"; ok.textContent = t("cloud.codeOk"); ok.disabled = acctBusy;
    ok.addEventListener("click", () => { if (!cloudCode.trim()) return; acctBusy = true; settingsError = ""; send({ t: "account_code", code: cloudCode.trim() }); cloudCode = ""; renderSettings(); });
    p.appendChild(el("div", "row")); p.lastChild.append(code, ok);
  }
  // The fallback: a token made elsewhere with `claude setup-token`. It is read from the
  // field at the click and kept nowhere in the app.
  const box = el("details", "", `<summary></summary>`); box.querySelector("summary").textContent = t("tok.pasteTitle");
  box.appendChild(el("p", "hint", escHtml(t("tok.pasteHint"))));
  const key = el("input"); key.type = "password"; key.autocomplete = "off"; key.spellcheck = false; key.placeholder = "sk-ant-oat01-…";
  const save = el("button"); save.type = "button"; save.textContent = t("tok.save"); save.disabled = acctBusy;
  save.addEventListener("click", () => {
    const v = key.value.trim(); key.value = "";
    if (!/^sk-ant-oat\d\d-[A-Za-z0-9_-]{20,480}$/.test(v)) { settingsError = t("tok.bad"); renderSettings(); return; }
    acctBusy = true; settingsError = ""; send({ t: "account_token", token: v }); renderSettings();
  });
  box.appendChild(el("div", "row")); box.lastChild.append(key, save);
  p.appendChild(box);
}

// A button the administrator put here (its text is theirs): a click tells them who.
function askButton(p) {
  if (!account || !account.ask_button) return;
  const ab = el("button", "ghost"); ab.type = "button"; ab.textContent = account.ask_button; ab.disabled = acctAskBusy;
  ab.addEventListener("click", () => { acctAskBusy = true; acctAskNote = ""; send({ t: "account_ask" }); renderSettings(); });
  p.appendChild(el("div", "row")); p.lastChild.append(ab, el("span", "hint status-ok", escHtml(acctAskNote)));
}

// The subscription sign-in is the administrator's (from the console): the app only
// shows whether this employee's Claude is signed in.
function accountTab(p) {
  // In C2 Cloud the sign-in is the customer's own; its heading comes with the container's section.
  if (!(account && account.cloud)) p.appendChild(heading("acct.status"));
  // What to tell the support, and what the console shows: also while there is no line.
  const no = acctNo(activeConn());
  if (no) {
    const box = el("div", "acctfacts"), r = el("div", "", "<span></span><code></code>");
    r.querySelector("span").textContent = t("acct.no"); r.querySelector("code").textContent = no;
    r.appendChild(copyButton(() => no)); box.appendChild(r); p.appendChild(box);
  }
  if (!online) { p.appendChild(el("p", "note", escHtml(t("cc.offline")))); return; }
  if (!account) { send({ t: "account_get" }); p.appendChild(el("p", "hint", "…")); return; }
  if (account.cloud) cloudSection(p);
  const status = account.logged_in ? t("acct.in", { m: account.method || "", s: account.subscription || "" }) : t("acct.out");
  p.appendChild(el("p", account.logged_in ? "status-ok" : "status-err", escHtml(status)));
  if (account.cloud) { cloudSignIn(p); if (typeof agentsSettings === "function") agentsSettings(p); }
  else p.appendChild(el("p", "hint", escHtml(t(account.logged_in ? "acct.byAdmin" : "acct.askAdmin"))));
  // In C2 Cloud the administrator's button is on the subscription tab (billing.js).
  if (!account.cloud) askButton(p);
  // A renewal key goes here too (the order emails and the server's refusals say so).
  if (typeof enterCard === "function") {
    const kb = el("button", "ghost small"); kb.type = "button"; kb.textContent = t("card.menu");
    kb.addEventListener("click", () => enterCard());
    p.appendChild(el("div", "row")).appendChild(kb);
  }
  // What the subscription is: its plan, the organization it belongs to, and until when
  // this C2 account runs (the Claude subscription's own billing date is not known here).
  const plan = account.subscription ? String(account.subscription).replace(/^./, (c) => c.toUpperCase()) +
    (/max_20x/i.test(account.tier || "") ? " 20x" : /max_5x/i.test(account.tier || "") ? " 5x" : "") : "";
  const end = lastUsage && lastUsage.expires_at;
  const facts = [
    [t("acct.plan"), plan],
    [t("acct.org"), account.org_name || ""],
    [t("acct.orgId"), account.org_id || ""],
    [t("acct.renews"), account.renews_on ? new Date(account.renews_on + "T12:00:00").toLocaleDateString(locale(), { year: "numeric", month: "2-digit", day: "2-digit" }) : ""],
    [t("acct.until"), end ? new Date(end * 1000).toLocaleString(locale(), { year: "numeric", month: "2-digit", day: "2-digit", hour: "2-digit", minute: "2-digit" }) : t("acct.noEnd")],
    [t("acct.loginEnds"), account.login_expires_at ? new Date(account.login_expires_at * 1000).toLocaleDateString(locale(), { year: "numeric", month: "2-digit", day: "2-digit" }) : ""],
  ].filter(([, v]) => v);
  if (account.logged_in && facts.length) {
    const box = el("div", "acctfacts");
    for (const [k, v] of facts) {
      const r = el("div", "", "<span></span><code></code>");
      r.querySelector("span").textContent = k; r.querySelector("code").textContent = v;
      if (k === t("acct.orgId")) r.appendChild(copyButton(() => v));
      box.appendChild(r);
    }
    p.appendChild(box);
    if (!account.renews_on) p.appendChild(el("p", "hint", escHtml(t("acct.billing"))));
    const left = loginDaysLeft(account);
    if (left !== null && left <= 10) p.appendChild(el("p", "status-warn", escHtml(left < 0 ? t("acct.loginGone") : t("acct.loginSoon", { n: left }))));
  }
  // Renewing: the plans the administrator offers; an order waits for their confirmation
  // (payment is outside C2), then the account runs that many days longer.
  if (!shop) send({ t: "shop_get" });
  else if (shop.plans.length || shop.orders.length) {
    p.appendChild(heading("shop.title"));
    p.appendChild(el("p", "hint", escHtml(t("shop.intro"))));
    for (const pl of shop.plans) {
      const b = el("button", "ghost"); b.type = "button"; b.disabled = shopBusy; b.textContent = t("shop.order");
      b.addEventListener("click", async () => {
        const note = await askText(t("shop.ask", { n: pl.name }), "");
        if (note === null) return;
        shopBusy = true; settingsError = ""; send({ t: "shop_order", plan: pl.id, note }); renderSettings();
      });
      p.appendChild(row(pl.name, t("shop.line", { n: pl.days, p: pl.price || "" }).replace(/ · $/, ""), b));
    }
    if (shop.orders.length) {
      const st = { pending: ["shop.pending", "status-warn"], done: ["shop.done", "status-ok"], refused: ["shop.refused", "status-err"] };
      const box = el("div", "orders");
      for (const o of shop.orders.slice(0, 5)) {
        const [k, cls] = st[o.status] || st.pending;
        const r = el("div", "hint", "");
        r.innerHTML = `#${o.id} · ${escHtml(o.plan)} · ${escHtml(new Date(o.at * 1000).toLocaleDateString(locale()))} · <span class='${cls}'>${escHtml(t(k))}</span>`;
        box.appendChild(r);
      }
      p.appendChild(box);
    }
  }
  // Moving to a new computer is asked for here, on the bound one: a code for the new
  // computer, good for half an hour; this one is signed out once it is used.
  p.appendChild(heading("move.title"));
  const mv = el("button", "ghost"); mv.type = "button"; mv.textContent = t("move.button");
  mv.addEventListener("click", async () => { if (await askConfirm(t("move.ask"))) send({ t: "transfer_start" }); });
  p.appendChild(el("div", "row")); p.lastChild.append(mv);
  p.appendChild(el("p", "hint", escHtml(t("move.hint"))));
  // A new sign-in code when the old one may have leaked: the old one stops at once.
  p.appendChild(heading("code.title"));
  const nc = el("button", "ghost"); nc.type = "button"; nc.textContent = t("code.button");
  nc.addEventListener("click", async () => { if (await askConfirm(t("code.ask"))) send({ t: "login_code_new" }); });
  p.appendChild(el("div", "row")); p.lastChild.append(nc);
  p.appendChild(el("p", "hint", escHtml(t("code.hint"))));
  // Terminal companion devices: use your own terminal emulator (`c2ly-client term`)
  // alongside the app without taking a computer slot (at most 2 per account).
  if (companions === null) { companions = []; send({ t: "companion_list" }); }
  p.appendChild(heading("comp.title"));
  const addComp = el("button", "ghost"); addComp.type = "button"; addComp.textContent = t("comp.add");
  addComp.addEventListener("click", () => { pairAt = lineAt; send({ t: "companion_pair_start" }); });
  const refComp = el("button", "ghost"); refComp.type = "button"; refComp.textContent = t("comp.refresh");
  refComp.addEventListener("click", () => send({ t: "companion_list" }));
  p.appendChild(el("div", "row")); p.lastChild.append(addComp, refComp);
  if (companions.length === 0) {
    p.appendChild(el("p", "hint", escHtml(t("comp.empty"))));
  } else {
    const box = el("div", "orders");
    for (const c of companions) {
      const r = el("div", "row");
      const name = c.label || (c.device_id || "").slice(0, 12);
      const seen = c.last_seen ? new Date(c.last_seen * 1000).toLocaleString(locale()) : "—";
      const st = c.online ? `<span class="status-ok">${escHtml(t("comp.online"))}</span>` : escHtml(t("comp.offline"));
      const info = el("span", "hint grow", `${escHtml(name)} · ${st} · ${escHtml(t("comp.lastSeen", { t: seen }))}`);
      const rev = el("button", "bad"); rev.type = "button"; rev.textContent = t("comp.revoke");
      rev.addEventListener("click", async () => {
        if (await askConfirm(t("comp.revokeAsk", { name }), t("comp.revoke"), true)) {
          send({ t: "companion_revoke", device_id: c.device_id });
        }
      });
      r.append(info, rev);
      box.appendChild(r);
    }
    p.appendChild(box);
    const how = el("div"); p.appendChild(how);
    clientCommand().then(({ cmd: me }) => { if (me) how.replaceChildren(el("p", "hint", escHtml(t("comp.open"))), commandLine(me + " term")); });
  }
  p.appendChild(el("p", "hint", escHtml(t("comp.hint"))));
  // The employee's own data: every conversation of theirs goes on request (usage and
  // violation records are the company's and stay).
  p.appendChild(heading("acct.data"));
  const del = el("button", "bad"); del.type = "button"; del.textContent = t("acct.deleteAll");
  del.addEventListener("click", async () => {
    if (!(await askConfirm(t("acct.deleteAllAsk"), t("conv.deleteBtn"), true))) return;
    acctNotice = "…"; send({ t: "chat_delete_all" }); renderSettings();
  });
  p.appendChild(el("div", "row")); p.lastChild.append(del, el("span", "hint status-ok", escHtml(acctNotice)));
  p.appendChild(el("p", "hint", escHtml(t("acct.deleteAllHint"))));
}

function usage(p) {
  p.appendChild(heading("use.title"));
  const u = lastUsage;
  if (!u) { p.appendChild(el("p", "hint", escHtml(t("use.none")))); return; }
  const spans = [...(u.five_hours ? [["5 h", u.five_hours]] : []), ["24 h", u.today], ["7 d", u.week], ["30 d", u.month]];
  const hit = (s) => { const a = s.input + s.cache_write + s.cache_read; return a ? Math.round(100 * s.cache_read / a) + "%" : "—"; };
  const r = (k, f) => "<tr><td>" + escHtml(t(k)) + "</td>" + spans.map(([, s]) => "<td>" + f(s) + "</td>").join("") + "</tr>";
  const tbl = el("table", "usage",
    "<tr><th></th>" + spans.map(([n]) => "<th>" + n + "</th>").join("") + "</tr>" +
    r("use.cost", (s) => usd(s.cost_usd)) + r("use.requests", (s) => s.requests) + r("use.input", (s) => tk(s.input + s.cache_write)) +
    r("use.cacheRead", (s) => tk(s.cache_read)) + r("use.output", (s) => tk(s.output)) + r("use.hit", hit) +
    (u.budget_usd != null ? "<tr><td>" + escHtml(t("use.budget")) + "</td><td colspan=3>" + escHtml(t("use.of", { a: usd(u.today.cost_usd), b: usd(u.budget_usd) })) + "</td></tr>" : ""));
  p.appendChild(tbl);
  p.appendChild(el("p", "hint", escHtml(t("use.hint"))));
}

// ---- start ----------------------------------------------------------------
drawList(); drawBar(); drawFolder();
// What was begun for a new conversation before the app was closed is in the box again: from the
// first moment on the box is somebody's, and nothing is written over a draft that is not shown.
switchDraft("");
// The device loop outlives a reload of this page: ask whether it is running before
// starting one, so Disconnect and switching connections act on it.
// Nothing connects before the privacy notice is accepted (declining quits). Not before the scripts
// after this one are there: what a line in use needs (`lineGoesOn`) is in them.
const whenLoaded = (f) => (document.readyState === "loading" ? document.addEventListener("DOMContentLoaded", f, { once: true }) : f());
whenLoaded(() => privacyGate(prefs.lang, (chosen) => {
  // The language picked while reading the notice is the app's from now on.
  if (chosen && chosen !== prefs.lang && typeof setLanguage === "function") setLanguage(chosen);
  invoke("is_running").catch(() => false).then((on) => {
    // The page was reloaded under a running loop: its state (online, the employee's
    // name, usage) is asked again, or the corner would say "offline" while it works.
    if (on) { running = true; lineGoesOn(); invoke("replay_state").catch(() => {}); if (settingsOpen) renderSettings(); }
    else if (prefs.autoConnect && prefs.connected) connect();
    // Never joined yet: the activation key from the purchase email, asked at once.
    else if (!joined(activeConn()) && typeof firstKey === "function") firstKey();
    else openSettings("connection");
  });
}));
