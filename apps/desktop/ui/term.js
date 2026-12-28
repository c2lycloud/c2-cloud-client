// C2 Cloud: the terminal mode. The official Claude Code, full screen, running in the
// customer's own container: the server gives it a real terminal and this
// draws it with xterm.js. Claude Code goes on when this window or the computer is
// closed; opening the terminal again attaches to it and redraws the screen.

let termUi = null;          // { x: Terminal, fit: FitAddon }
let termId = "";            // the terminal shown, once the server has attached it to this line
let termAt = null;          // whose the view is: a conversation's, "" of none; null: nobody's now
let termWaits = {};         // requests waiting for their answer: id → { at, term (a running one), auto, cols, rows }
let termWants = false;      // the view waits for the list of them, to know what to open
let termHeld = {};           // drawn before the word that it is attached, by a server of before (termHold)
let termListed = false;     // which ones are running is known, on this line
let termKnown = [];         // the account's running terminals ({term, session, attached})
const termOfConv = {};      // conversation → its terminal

function termTheme() {
  return {
    background: "#111111", foreground: "#ededed", cursor: "#ffc46b", cursorAccent: "#111111",
    selectionBackground: "rgba(255,94,142,.28)",
    black: "#18181b", red: "#ff6b72", green: "#4ade80", yellow: "#fbbf24", blue: "#60a5fa", magenta: "#c084fc", cyan: "#22d3ee", white: "#e4e4e7",
    brightBlack: "#52525b", brightRed: "#ff8a8f", brightGreen: "#86efac", brightYellow: "#fcd34d", brightBlue: "#93c5fd", brightMagenta: "#d8b4fe", brightCyan: "#67e8f9", brightWhite: "#fafafa",
  };
}

// The one that is drawn on, empty. xterm.js draws what is written to it a little later: a reset does
// not take back what was written before it. So one that was written to is thrown away with all that.
function termFresh() {
  const old = termUi; if (old && !old.used) return old;
  const had = !!old && E("termhost").contains(document.activeElement);
  termUi = null; if (old) old.x.dispose();
  termMake(old?.x); if (had) termUi.x.focus();
  return termUi;
}

function termWrite(data) {
  termUi.used = true; termUi.x.write(data);
}

function termMake(size) {
  if (termUi) return termUi;
  const x = new Terminal({
    ...(size ? { cols: size.cols, rows: size.rows } : {}),
    fontFamily: 'ui-monospace, "SF Mono", Menlo, Consolas, "PingFang SC", monospace', fontSize: 13.5, lineHeight: 1.15,
    cursorBlink: true, allowProposedApi: false, scrollback: 5000, theme: termTheme(), macOptionIsMeta: true,
  });
  const fit = new FitAddon.FitAddon();
  x.loadAddon(fit);
  x.open(E("termhost"));
  // Keys go to Claude Code as they are: Ctrl+C included.
  x.onData((d) => {
    if (termUi?.x !== x) return; // (an answer to what was asked in the one before)
    // Offline, keys are not taken silently: the note says the terminal comes back.
    if (!online && termAt !== null) { termNote(t("term.reconnecting")); return; }
    if (!termId) return;
    invoke("control", { msg: { t: "term_input", term: termId, data: d } }).catch(() => termNote(t("term.reconnecting")));
  });
  x.onResize(({ cols, rows }) => { if (termId && termUi?.x === x) invoke("control", { msg: { t: "term_resize", term: termId, cols, rows } }).catch(() => {}); });
  if (!size) new ResizeObserver(() => { if (termUi && !E("termview").hidden) { try { termUi.fit.fit(); } catch {} } }).observe(E("termhost"));
  termUi = { x, fit, used: false };
  return termUi;
}

function termNote(text) {
  const n = E("termnote"); n.textContent = text || ""; n.hidden = !text;
}

const termFor = (conv) => termOfConv[conv] || termKnown.find((k) => (k.session || "") === conv)?.term || "";

// Open the terminal for the conversation shown (or a new one), attaching to its
// terminal when it already has one running.
function openTerminal() {
  if (settingsOpen) closeSettings();
  E("chatview").hidden = true; E("termview").hidden = false;
  const { fit } = termMake();
  try { fit.fit(); } catch {}
  termUi.x.focus();
  const conv = convCloud() && current ? current : "";
  // A conversation that is running in the chat is not opened a second time.
  const busy = !!conv && !termFor(conv) && sessions.some((s) => s.id === conv && s.running), at = busy ? "" : conv;
  if (termId && termAt === at && termId === termFor(at)) return; // already showing it
  termAt = at;
  E("termtitle").textContent = at ? (sessions.find((s) => s.id === conv)?.title || t("term.conv")) : t("term.fresh");
  termAttach(false, busy);
}

// Attach the view to its terminal: the running one, else a new one, once it is known that there is
// none. One request at a time for each. `auto`: not asked for by a click.
function termAttach(auto, busy) {
  const { x } = termFresh(), at = termAt, known = termFor(at);
  termId = "";
  termNote(t(!online ? "term.offline" : busy ? "term.busy" : "term.opening"));
  // (Not before it is known whose the line is: `termReattach` goes on then.)
  if (!online || !lineKnown || Object.values(termWaits).some((w) => w.at === at)) return;
  const failed = (e) => { if (termAt === at && !termId) termNote(serverText(String(e))); };
  termWants = !known && !termListed;
  if (termWants) { invoke("control", { msg: { t: "term_list" } }).catch(failed); return; }
  const id = "t" + Math.random().toString(36).slice(2, 10);
  termWaits[id] = { at, term: known, auto, cols: x.cols, rows: x.rows, others: termKnown.map((k) => k.term) };
  invoke("control", { msg: { t: "term_open", id, term: known, session: known ? "" : at, cols: x.cols, rows: x.rows } })
    .catch((e) => { if (termWaits[id]) { delete termWaits[id]; failed(e); } });
}

// The line is gone, or a new one came: nothing is attached to it, so no keys go until it is again.
function termLineGone() {
  termId = ""; termWaits = {}; termHeld = {}; termListed = termWants = false;
}

// A new line, and it is known whose it is: which terminals run is asked again, and the one shown is
// attached again (the server draws it to the connection that opened it; a new connection must
// ask): what was kept is replayed and the screen redrawn. One not shown, when it is shown again.
function termReattach() {
  termLineGone();
  const shown = termAt !== null && !E("termview").hidden;
  if (shown) termAttach(true);
  if (!shown || termFor(termAt)) invoke("control", { msg: { t: "term_list" } }).catch(() => {});
}

/** It has ended. */
function termGone(term) {
  termKnown = termKnown.filter((k) => k.term !== term);
  for (const c of Object.keys(termOfConv)) if (termOfConv[c] === term) delete termOfConv[c];
}

/** Another account comes into use: the terminals are the former one's. */
function termForget() {
  termLineGone(); termAt = null; termKnown = [];
  for (const c of Object.keys(termOfConv)) delete termOfConv[c];
  if (termUi) termFresh();
  termNote(""); if (!E("termview").hidden) closeTerminalView();
}

function closeTerminalView() {
  E("termview").hidden = true; E("chatview").hidden = false;
}

function endTerminal() {
  if (!termId) return closeTerminalView();
  if (!confirm(t("term.endAsk"))) return;
  invoke("control", { msg: { t: "term_close", term: termId } }).catch(() => {});
}

function termBytes(b64) {
  const s = atob(b64), out = new Uint8Array(s.length);
  for (let i = 0; i < s.length; i++) out[i] = s.charCodeAt(i);
  return out;
}

// A server of before (0.1.66) sends what a terminal had drawn, and goes on with it, before it says
// that it is attached: kept until then. What it had drawn comes in parts, and what it draws meanwhile
// may come between them: that goes after them (some of it may be in them already; that server does
// not say). (One of now says it first; what comes before is of an earlier time, and is not drawn.)
// Of the one asked for, or of a new one, whose name is not known yet: none of those there were then.
const termAwaited = (term) => Object.values(termWaits).filter((w) => (w.term ? w.term === term : !w.others.includes(term)));
function termHold(v) {
  if (!termAwaited(v.term).length) { delete termHeld[v.term]; return; }
  const h = (termHeld[v.term] ||= { kept: [], since: [], gone: "" });
  if (v.replay && !h.kept.length) h.since = []; // it is attached from here on
  (v.replay ? h.kept : h.since).push(v.data || "");
}
/** It ended, or went to another window, before the word that it is attached: that word may be out of
 *  date then, also when what it had drawn comes after this (it may have been on its way). A click asks again. */
function termLost(term, gone) {
  if (!termAwaited(term).length) delete termHeld[term];
  else (termHeld[term] ||= { kept: [], since: [], gone: "" }).gone = gone;
}

// What the server says about terminals (kinds term_*). Their output is the customer's
// screen: never copied into the log a problem report carries.
function onTerm(kind, text) {
  let v = {}; try { v = JSON.parse(text); } catch {}
  switch (kind) {
    // It is attached. What it had drawn before comes after this, and all else about it: what came
    // earlier was of the time before.
    case "term_opened": {
      const w = termWaits[v.id];
      if (!w) return;
      delete termWaits[v.id];
      const early = !v.whole && termHeld[v.term]; delete termHeld[v.term];
      if (early?.gone) { // a click asks for it again, or for another one
        if (termAt === w.at) { termId = ""; if (early.gone === "exit") termEnded(); else { termAt = null; termNote(t("term.moved")); } }
        return;
      }
      if (v.session) termOfConv[v.session] = v.term;
      if (!termKnown.some((k) => k.term === v.term)) termKnown.push({ term: v.term, session: v.session || "" });
      if (termAt !== w.at) return; // another one is shown by now
      const { x } = termFresh();
      termId = v.term; termNote("");
      if (early) for (const data of [...early.kept, ...early.since]) termWrite(termBytes(data));
      if (x.cols !== w.cols || x.rows !== w.rows) invoke("control", { msg: { t: "term_resize", term: termId, cols: x.cols, rows: x.rows } }).catch(() => {});
      return;
    }
    case "term_out":
      if (v.term !== termId || !termUi) return termHold(v);
      if (v.start) termFresh(); // all that was kept, from its beginning: also after the line was too slow for it
      termWrite(termBytes(v.data || ""));
      return;
    case "term_busy":
      // Keys refused: the program in the terminal is not reading them yet.
      if (v.term === termId) termNote(t("term.keysWait"));
      return;
    case "term_exit":
      termLost(v.term, "exit"); termGone(v.term);
      if (v.term === termId) termEnded(v.why);
      return;
    case "term_moved":
      termLost(v.term, "moved");
      if (v.term === termId) { termId = ""; termAt = null; termNote(t("term.moved")); } // a click takes it back
      return;
    case "term_error": {
      if (v.id && !termWaits[v.id]) return;
      if (v.of) { if (!termId) termNote(serverText(String(v.error || ""))); return; } // of the list, or an end: what is being opened goes on
      const w = termWaits[v.id];
      if (w) delete termWaits[v.id]; else termWaits = {};
      const gone = !!w?.term && /this terminal has ended/.test(v.error || "");
      if (gone) termGone(w.term);
      if (w && termAt !== w.at) return;
      const shown = !E("termview").hidden;
      // The one asked for ended while nobody was told: another, if it was to be opened now.
      if (gone && w.auto) { termAt = null; termNote(t("term.endedNote")); return; }
      if (gone) { if (shown) termAttach(false); return; }
      termNote(serverText(String(v.error || "")));
      // Not signed in to Claude: the app's own sign-in, not Claude Code's login screen.
      if (v.sign_in && shown) { closeTerminalView(); openSettings("account"); settingsError = t("term.signIn"); renderSettings(); }
      return;
    }
    case "term_list":
      termKnown = Array.isArray(v.terms) ? v.terms : []; termListed = true;
      for (const c of Object.keys(termOfConv)) delete termOfConv[c];
      if (termId && !termKnown.some((k) => k.term === termId)) termKnown.push({ term: termId, session: termAt || "" });
      for (const k of termKnown) if (k.session) termOfConv[k.session] = k.term;
      if (termWants && termAt !== null && !E("termview").hidden) termAttach(false);
      return;
  }
}

/** The one shown is over. */
function termEnded(why) {
  termId = ""; termAt = null;
  if (termUi) termWrite("\r\n\x1b[90m" + t("term.ended") + "\x1b[0m\r\n");
  termNote(why ? serverText(String(why)) : t("term.endedNote"));
}

// The button shows where terminals can run: cloud conversations.
function drawTermButton() {
  const b = E("termbtn"); if (!b) return;
  b.hidden = !(typeof cloudOn === "function" && cloudOn());
}
E("termbtn")?.addEventListener("click", openTerminal);
E("termback")?.addEventListener("click", closeTerminalView);
E("termend")?.addEventListener("click", endTerminal);
setInterval(drawTermButton, 1500);
drawTermButton();
