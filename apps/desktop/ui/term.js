// C2 Cloud: the terminal mode. The official Claude Code, full screen, running in the
// customer's own container: the server gives it a real terminal and this
// draws it with xterm.js. Claude Code goes on when this window or the computer is
// closed; opening the terminal again attaches to it and redraws the screen.

let termUi = null;          // { x: Terminal, fit: FitAddon }
let termId = "";            // the terminal shown, once the server has opened it
let termAsk = "";           // the request waiting for its answer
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

function termMake() {
  if (termUi) return termUi;
  const x = new Terminal({
    fontFamily: 'ui-monospace, "SF Mono", Menlo, Consolas, "PingFang SC", monospace', fontSize: 13.5, lineHeight: 1.15,
    cursorBlink: true, allowProposedApi: false, scrollback: 5000, theme: termTheme(), macOptionIsMeta: true,
  });
  const fit = new FitAddon.FitAddon();
  x.loadAddon(fit);
  x.open(E("termhost"));
  // Keys go to Claude Code as they are: Ctrl+C included.
  x.onData((d) => {
    if (!termId) return;
    // Offline, keys are not taken silently: the note says the terminal comes back.
    if (!online) { termNote(t("term.reconnecting")); return; }
    invoke("control", { msg: { t: "term_input", term: termId, data: d } }).catch(() => termNote(t("term.reconnecting")));
  });
  x.onResize(({ cols, rows }) => { if (termId) invoke("control", { msg: { t: "term_resize", term: termId, cols, rows } }).catch(() => {}); });
  new ResizeObserver(() => { if (!E("termview").hidden) { try { fit.fit(); } catch {} } }).observe(E("termhost"));
  termUi = { x, fit };
  return termUi;
}

function termNote(text) {
  const n = E("termnote"); n.textContent = text || ""; n.hidden = !text;
}

// Open the terminal for the conversation shown (or a new one), attaching to its
// terminal when it already has one running.
function openTerminal() {
  if (!online) { termNote(t("term.offline")); }
  E("chatview").hidden = true; E("termview").hidden = false;
  const { x, fit } = termMake();
  try { fit.fit(); } catch {}
  x.focus();
  const conv = convCloud() && current ? current : "";
  const running = conv && sessions.some((s) => s.id === conv && s.running);
  const known = termOfConv[conv] || termKnown.find((k) => conv && k.session === conv)?.term || "";
  if (termId && termId === known) return; // already showing it
  x.reset(); termId = ""; termNote(t("term.opening"));
  E("termtitle").textContent = conv ? (sessions.find((s) => s.id === conv)?.title || t("term.conv")) : t("term.fresh");
  termAsk = "t" + Math.random().toString(36).slice(2, 10);
  // A conversation that is running in the chat is not opened a second time.
  const session = known || running ? "" : conv;
  if (running && !known) termNote(t("term.busy"));
  invoke("control", { msg: { t: "term_open", id: termAsk, term: known, session, cols: x.cols, rows: x.rows } })
    .catch((e) => termNote(serverText(String(e))));
}

// After the link came back, the terminal shown is attached again (the server draws it
// to the connection that opened it; a new connection must ask): what was kept is
// replayed and the screen redrawn.
function termReattach() {
  if (!termId || !termUi || E("termview").hidden) return;
  const x = termUi.x;
  x.reset();
  termAsk = "t" + Math.random().toString(36).slice(2, 10);
  invoke("control", { msg: { t: "term_open", id: termAsk, term: termId, session: "", cols: x.cols, rows: x.rows } })
    .then(() => termNote(""))
    .catch((e) => termNote(serverText(String(e))));
}

/** Another account comes into use: the terminals are the former one's. */
function termForget() {
  termId = termAsk = ""; termKnown = []; termListAsked = false;
  for (const c of Object.keys(termOfConv)) delete termOfConv[c];
  if (termUi) termUi.x.reset();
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

// What the server says about terminals (kinds term_*). Their output is the customer's
// screen: never copied into the log a problem report carries.
function onTerm(kind, text) {
  let v = {}; try { v = JSON.parse(text); } catch {}
  switch (kind) {
    case "term_opened":
      if (v.id !== termAsk) return;
      termId = v.term; termAsk = "";
      if (v.session) termOfConv[v.session] = v.term;
      if (!termKnown.some((k) => k.term === v.term)) termKnown.push({ term: v.term, session: v.session || "" });
      termNote("");
      return;
    case "term_out":
      if (v.term === termId && termUi) termUi.x.write(termBytes(v.data || ""));
      return;
    case "term_busy":
      // Keys refused: the program in the terminal is not reading them yet.
      if (v.term === termId) termNote(t("term.keysWait"));
      return;
    case "term_exit":
      termKnown = termKnown.filter((k) => k.term !== v.term);
      for (const c of Object.keys(termOfConv)) if (termOfConv[c] === v.term) delete termOfConv[c];
      if (v.term === termId) { termId = ""; if (termUi) termUi.x.write("\r\n\x1b[90m" + t("term.ended") + "\x1b[0m\r\n"); termNote(t("term.endedNote")); }
      return;
    case "term_moved":
      if (v.term === termId) { termId = ""; termNote(t("term.moved")); }
      return;
    case "term_error":
      if (!v.id || v.id === termAsk) {
        termAsk = ""; termNote(serverText(String(v.error || "")));
        // Not signed in to Claude: the app's own sign-in, not Claude Code's login screen.
        if (v.sign_in) { closeTerminalView(); openSettings("account"); settingsError = t("term.signIn"); renderSettings(); }
      }
      return;
    case "term_list":
      termKnown = Array.isArray(v.terms) ? v.terms : [];
      for (const k of termKnown) if (k.session) termOfConv[k.session] = k.term;
      return;
  }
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
// Once connected, learn which terminals are still running from before.
setInterval(() => { if (online && !termKnown.length && !termListAsked) { termListAsked = true; invoke("control", { msg: { t: "term_list" } }).catch(() => {}); } if (!online) termListAsked = false; }, 2000);
let termListAsked = false;
