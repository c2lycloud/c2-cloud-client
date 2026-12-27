// Claude Code's terminal habits in the composer: the whole input history (↑ ↓, Ctrl+R),
// `!` to run a command in the project folder, Shift+Tab for plan mode, and the
// project's own commands (.claude/commands) and skills (.claude/skills) under `/`.
// Everything here only adds to the composer: a message typed and sent as before goes
// as before.

// ---- input history -----------------------------------------------------------------
// Each employee's own (`connKey`): the computer may be used by several.
const HIST_KEY = "c2ly-history", HIST_MAX = 300;
let hist = [], histOf = null; // whose is loaded
let histAt = -1, histDraft = ""; // -1: not browsing; the draft is what was typed before ↑
const histAs = (key) => { try { const v = JSON.parse(localStorage.getItem(key) || "[]"); return Array.isArray(v) ? v.filter((x) => typeof x === "string") : []; } catch { return []; } };
// (There was one for the whole computer before. Whose it is was decided with all else that was kept
// then, and is stored with that (`prefs.histFor`): until there is room for it under their name, it is
// where it was, and nobody else's.)
// Only this page writes it, so what is said now is known by itself and not by its words (the same may be
// said again and again): each is an object of its own, in the list of every name it is under (`histIn`,
// read from the disk once), and has its number in the order they were said (`no`; those of before: 0).
// What finds no room is only there till it does. The names they had before (`histFrom`) are kept with the
// one they have now until its list is stored; `histGot`: what a list has, and of what was stored before
// also what has left it for newer ones.
const histIn = {}, histGot = {}, histFrom = {}; let histNo = 0;
/** A former number's history is with the one they have now (`prefs.histTo`), also while another connection
 *  of theirs still goes by it: whose that line is, only its own server says. */
function histWho(who) { for (const seen = new Set(); (prefs.histTo || {})[who] && !seen.has(who); who = prefs.histTo[who]) seen.add(who); return who; }
/** The list of `who`, with what has come under their former names since (another connection of theirs may
 *  go on writing there). */
function histList(who, seen = new Set()) {
  seen.add(who);
  if (!histIn[who]) {
    const v = histAs(HIST_KEY + " " + who);
    histGot[who] = new Set(histIn[who] = (prefs.histFor === who ? [...histAs(HIST_KEY), ...v] : v).slice(-HIST_MAX).map((text) => ({ text, no: 0 })));
    // (Had there been no room for it: what is still stored under a former number.)
    for (const [from, to] of Object.entries(prefs.histTo || {})) if (to === who && localStorage.getItem(HIST_KEY + " " + from) !== null) (histFrom[who] = histFrom[who] || new Set()).add(from);
  }
  for (const from of histFrom[who] || []) if (!seen.has(from)) histAdd(who, histList(from, seen));
  return histIn[who];
}
/** The same said again at once (which is seen when all of it is together) is there once. */
const histAgain = (list, i) => i > 0 && list[i].no > 0 && list[i - 1].text === list[i].text;
/** Those that never were in it, each after all that was said before it. */
function histAdd(who, more) {
  const list = histIn[who], got = histGot[who];
  for (const x of more) if (!got.has(x)) { let at = list.length; while (at && list[at - 1].no > x.no) at--; got.add(x); list.splice(at, 0, x); }
  histTrim(who);
}
/** The newest there is room for in a list. */
function histLast(list) {
  let from = list.length, n = 0;
  while (from && n < HIST_MAX) if (!histAgain(list, --from)) n++;
  return list.slice(from);
}
/** Stored already, here or under a name before. What never found room must not cost these theirs. */
const histKept = (x) => !x.no || x.kept;
const histTexts = (list) => histLast(list).filter((x, i, l) => !histAgain(l, i)).map((x) => x.text);
/** What is older than all there is room for does not stay: neither of all, nor of those that are stored. */
function histTrim(who) {
  const list = histIn[who], stay = new Set([...histLast(list), ...histLast(list.filter(histKept))]);
  if (stay.size === list.length) return;
  for (const x of list) if (x.no && !stay.has(x)) histGot[who].delete(x);
  histIn[who] = list.filter((x) => stay.has(x));
}
const histRead = (who) => histTexts(histList(who));
const histForget = (who) => { delete histIn[who]; delete histGot[who]; };
/** Under which name it is stored: only one at a time, or somebody would find the other. While nobody
 *  is named and the settings as stored still say a former address, the next start looks under that. */
const histUnder = (who) => (who.startsWith("?") && [...(histFrom[who] || [])].find((from) => (prefsStored().connections || []).some((c) => ownerOf(c) === from))) || who;
/** The settings are stored: what waited for that goes along. What has no room under the new address
 *  is not left under the former one. */
function histStored() {
  for (const who of Object.keys(histFrom)) if (who.startsWith("?") && histUnder(who) === who && !histSave(who)) {
    for (const from of histFrom[who]) { localStorage.removeItem(HIST_KEY + " " + from); histForget(from); }
    delete histFrom[who];
  }
}
function histSave(who) {
  const all = histList(who), at = histUnder(who), late = [...(histFrom[who] || [])].filter((from) => from !== at).map((from) => [HIST_KEY + " " + from, localStorage.getItem(HIST_KEY + " " + from)]).filter(([, v]) => v !== null);
  const put = (texts) => { try { if (texts.length) localStorage.setItem(HIST_KEY + " " + at, JSON.stringify(texts)); else localStorage.removeItem(HIST_KEY + " " + at); return true; } catch { return false; } }, free = () => { for (const [key] of late) localStorage.removeItem(key); };
  let whole = put(histTexts(all));
  if (!whole) {
    free(); // (with the room of those)
    whole = put(histTexts(all));
    // Not all of it: then what is stored already, together and in its order, which only this page knows. The rest waits here.
    if (!whole && !put(histTexts(all.filter(histKept)))) { for (const [key, v] of late) try { localStorage.setItem(key, v); } catch {} return false; }
  }
  if (whole) { for (const x of histLast(all)) x.kept = true; histTrim(who); }
  free(); for (const from of histFrom[who] || []) histForget(from); // (it is with theirs)
  delete histFrom[who];
  if (at !== who) { histFrom[who] = new Set([at]); histIn[at] = [...histIn[who]]; histGot[at] = new Set(histGot[who]); } // (one list, as it is stored)
  if (prefs.histFor === who) { localStorage.removeItem(HIST_KEY); delete prefs.histFor; savePrefs(); }
  return true;
}
/** What is stored under one name goes to the other: with the room of the former one, if need be; and
 *  if there is none, it stays where it is. */
function histPut(key, who) {
  const old = localStorage.getItem(key); if (histSave(who)) return;
  localStorage.removeItem(key); if (histSave(who)) return;
  try { if (old !== null) localStorage.setItem(key, old); } catch {}
}
function histMine() {
  if (histOf !== histWho(connKey())) { histOf = histWho(connKey()); histAt = -1; histDraft = ""; }
  if (histAt === -1) hist = histRead(histOf); // (while they look back, it stays as it is)
  return hist;
}
/** `who`: who sent it, when another account may be in use by now. */
function remember(text, who = connKey()) {
  text = String(text || "").trim();
  if (!text) return;
  if (who === connKey()) histAt = -1;
  who = histWho(who); const list = histList(who), last = list[list.length - 1];
  // (Said again: nothing new, unless something was said in between, maybe on a connection not known to be theirs yet.)
  if (!last || last.text !== text || !last.no || last.no !== histNo) histAdd(who, [{ text, no: ++histNo }]);
  if (prefs.histFor === who) histPut(HIST_KEY, who); else histSave(who);
}
/** The box is about to be another conversation's or another employee's: what was being written is
 *  in it again, and nothing of the looking back stays. */
function histLeave() {
  if (histPop) closeHist(histBefore);
  if (histAt !== -1) showHist(histDraft);
  histAt = -1; histDraft = histBefore = ""; histItems = []; hist = []; histOf = null;
}
/** The same employee under another name (`ownerIs`). Also with nothing written yet: what comes is to be
 *  found where the settings, as stored, look for it. */
function histMoved(from, to) {
  // All the numbers known to be one employee's lead to one history, and no word of a server's takes them
  // apart: what comes to any of them comes to that one. Only as that one itself is called by another of
  // theirs, its history goes there.
  const a = histWho(from), b = histWho(to);
  if (a !== b) { from = a; to = b; } else if (from !== a) to = a;
  // Read first: what is still stored under a former number is found by where that one leads so far.
  const old = histList(from), mine = histList(to), before = histFrom[from] || new Set();
  if (!from.startsWith("?")) {
    // (Also when no line goes by it now: one may yet. The last 20 will do.)
    const { [from]: _, [to]: __, ...others } = prefs.histTo || {}; for (const name of Object.keys(others)) if (others[name] === from) others[name] = to;
    prefs.histTo = Object.fromEntries([...Object.entries(others), [from, to]].slice(-20));
  }
  // Back to a name it had: that one's is in it, at its place.
  if (before.has(to)) { const got = histGot[to]; histIn[to] = [...old]; histGot[to] = new Set(histGot[from]); histAdd(to, mine); for (const x of got) if (!x.no) histGot[to].add(x); }
  else { histAdd(to, old); for (const x of histGot[from]) if (!x.no) histGot[to].add(x); }
  if (prefs.histFor === from) prefs.histFor = to; // (stored with the boxes' new names)
  histFrom[to] = new Set([...(histFrom[to] || []), ...before, from]); histFrom[to].delete(to); delete histFrom[from];
  const all = histRead(to);
  // No room for it under their name: what is under a name that whoever signs in with that key and
  // address next goes by at first would be that one's.
  if (!histSave(to) && !to.startsWith("?")) for (const x of histFrom[to]) if (x.startsWith("?")) { localStorage.removeItem(HIST_KEY + " " + x); histForget(x); histFrom[to].delete(x); }
  if (histOf === from || histOf === to) { histOf = to; if (histAt !== -1) histAt = Math.max(0, all.length - (hist.length - histAt)); hist = all; }
}
// (The one of before: theirs, if only one employee had used the computer; else nobody's.)
try { if (prefs.histFor) histPut(HIST_KEY, prefs.histFor); else localStorage.removeItem(HIST_KEY); } catch {}
function showHist(v) {
  const i = E("input"); i.value = v; i.style.height = "auto"; i.style.height = Math.min(i.scrollHeight, 240) + "px";
  i.selectionStart = i.selectionEnd = v.length; drawBang();
}
// ↑ on the first line (or in an empty box) goes back; ↓ on the last line comes forward,
// past the newest to what was being typed. Elsewhere the arrows move the caret as usual.
E("input").addEventListener("keydown", (ev) => {
  if (popup || histPop || imeBusy(ev) || ev.altKey || ev.metaKey || ev.ctrlKey || ev.shiftKey) return;
  const i = E("input"), v = i.value;
  if (ev.key === "ArrowUp" && !v.slice(0, i.selectionStart).includes("\n") && histMine().length) {
    if (histAt === -1) { histDraft = v; histAt = hist.length; }
    if (histAt === 0) return;
    ev.preventDefault(); histAt--; showHist(hist[histAt]);
  } else if (ev.key === "ArrowDown" && histAt !== -1 && !v.slice(i.selectionEnd).includes("\n")) {
    ev.preventDefault(); histAt++;
    if (histAt >= hist.length) { histAt = -1; showHist(histDraft); } else showHist(hist[histAt]);
  }
});
E("input").addEventListener("input", (ev) => { if (ev.isTrusted) histAt = -1; });

// Ctrl+R: the history, newest first, narrowed by what is in the box.
let histPop = null, histItems = [], histIdx = 0, histBefore = "";
function closeHist(restore) { if (histPop) { histPop.remove(); histPop = null; } if (restore != null) showHist(restore); }
function drawHist() {
  const q = E("input").value.trim().toLowerCase();
  const seen = new Set();
  histItems = histMine().slice().reverse().filter((h) => !seen.has(h) && seen.add(h) && (!q || h.toLowerCase().includes(q))).slice(0, 12);
  histIdx = Math.min(histIdx, Math.max(0, histItems.length - 1));
  if (!histPop) { histPop = el("div", "menu popup histpop"); E("input").parentElement.appendChild(histPop); }
  histPop.innerHTML = "";
  const head = el("div", "pophead"); head.textContent = t("hist.title"); histPop.appendChild(head);
  if (!histItems.length) { const n = el("div", "pophead"); n.textContent = t("hist.none"); histPop.appendChild(n); return; }
  histItems.forEach((h, k) => {
    const b = el("button", k === histIdx ? "cur" : ""); b.type = "button"; b.innerHTML = "<span></span>";
    b.querySelector("span").textContent = h.replace(/\s+/g, " ").slice(0, 120);
    b.addEventListener("mousedown", (ev) => { ev.preventDefault(); pickHist(k); });
    histPop.appendChild(b);
  });
  const cur = histPop.querySelector("button.cur"); if (cur) cur.scrollIntoView({ block: "nearest" });
}
function pickHist(k) { const h = histItems[k]; closeHist(h != null ? h : histBefore); E("input").focus(); }
E("input").addEventListener("keydown", (ev) => {
  if (imeBusy(ev)) return;
  if (ev.ctrlKey && !ev.metaKey && !ev.altKey && (ev.key === "r" || ev.key === "R")) {
    ev.preventDefault(); ev.stopImmediatePropagation();
    if (histPop) { histIdx = (histIdx + 1) % Math.max(1, histItems.length); drawHist(); return; } // again: the next older match
    closePopup(); histBefore = E("input").value; histIdx = 0; drawHist(); return;
  }
  if (!histPop) return;
  if (ev.key === "ArrowDown" || ev.key === "ArrowUp") {
    histIdx = (histIdx + (ev.key === "ArrowDown" ? 1 : histItems.length - 1)) % Math.max(1, histItems.length); drawHist();
  } else if (ev.key === "Enter" || ev.key === "Tab") pickHist(histIdx);
  else if (ev.key === "Escape") closeHist(histBefore);
  else return;
  ev.preventDefault(); ev.stopImmediatePropagation();
}, true);
E("input").addEventListener("input", () => { if (histPop) { histIdx = 0; drawHist(); } });
E("input").addEventListener("blur", () => setTimeout(() => closeHist(), 150));

// ---- Shift+Tab: plan mode on and off, as in Claude Code ------------------------------
E("input").addEventListener("keydown", (ev) => {
  if (ev.key !== "Tab" || !ev.shiftKey || popup || histPop || imeBusy(ev)) return;
  ev.preventDefault();
  handleSlash("/plan");
});

// ---- ! runs a command in the project folder ----------------------------------------
// Only a plain ASCII "!" at the very start (a Chinese "！" is just text). A bar says so
// while it is there; Esc takes the "!" off. The command and its output go with the
// next message, so Claude knows what was run.
let shellNotes = {}; // whose draft → what was run there
function shellForget() { shellNotes = {}; }
function shellMoved(named) { for (const k of Object.keys(shellNotes)) if (named(k) !== k) { shellNotes[named(k)] = [...(shellNotes[named(k)] || []), ...shellNotes[k]]; delete shellNotes[k]; } }
const bangBar = el("div", "bangbar"); bangBar.hidden = true;
E("input").parentElement.insertBefore(bangBar, E("input"));
function bangOn() { return E("input").value.startsWith("!") && !pending.length; }
function drawBang() {
  const on = bangOn();
  bangBar.hidden = !on;
  E("input").classList.toggle("bang", on);
  if (on && convCloud()) bangBar.textContent = t("bang.barCloud");
  else if (on) { const f = shownFolder(); bangBar.textContent = f ? t("bang.bar", { f: f.split(/[\\/]/).filter(Boolean).pop() || f }) : t("bang.noFolder"); }
}
E("input").addEventListener("input", drawBang);
E("input").addEventListener("keydown", (ev) => {
  if (ev.key !== "Escape" || !bangOn() || popup || histPop || imeBusy(ev)) return;
  ev.preventDefault(); ev.stopImmediatePropagation();
  const i = E("input"); i.value = i.value.slice(1); drawBang();
}, true);
// In a cloud conversation the command runs in the customer's container: the server
// runs it as them, in the work folder, and answers once (never asked twice: a command
// is not to be run twice).
const shellWait = {};
function onShellDone(text) {
  let a; try { a = JSON.parse(text); } catch { return; }
  const w = shellWait[a.id]; if (w) { delete shellWait[a.id]; w(a); }
}
function cloudShell(command) {
  const id = newId("s");
  return new Promise((resolve) => {
    const end = (a) => { clearTimeout(timer); delete shellWait[id]; resolve(a); };
    const timer = setTimeout(() => end({ error: t("bang.noAnswer") }), 140000);
    shellWait[id] = end;
    invoke("control", { msg: { t: "shell_run", id, command } }).catch((e) => end({ error: String(e) }));
  });
}
async function runBang(command) {
  const acct = acctTurn, place = boxNow(), key = draftFor;
  const cloud = convCloud(), root = cloud ? "" : await workRoot();
  if (root === null || place !== boxNow()) return false; // another conversation is open now
  if (!cloud && !root) { add(el("div", "note err", escHtml(t("bang.noFolder")))); return false; }
  if (!command.trim()) return false;
  const box = el("details", "tool bangrun live", "<summary></summary><pre></pre>");
  box.open = true;
  box.querySelector("summary").textContent = "! " + command;
  box.querySelector("pre").textContent = t("bang.running");
  add(box); keepBottom();
  let r;
  if (cloud) {
    const a = await cloudShell(command);
    if (acct !== acctTurn) return false; // the former account's: nothing of it is shown or told here
    // What never ran (one already running, the service paused) is said, and is nothing to tell Claude.
    r = a.error ? { code: null, out: serverText(String(a.error)), never: true } : { code: a.code, out: String(a.out || "") + (a.timed_out ? "\n" + t("bang.timedOut") : "") };
    if (!a.error) { if (typeof cloudBang === "function") cloudBang(command, r); cloudFilesChanged(); }
  } else {
    try { r = await invoke("run_shell", { root, command }); }
    catch (err) { r = { code: null, out: String(err) }; }
    if (acct !== acctTurn) return false;
  }
  box.classList.remove("live");
  const out = String(r.out || "").replace(/\s+$/, "");
  box.querySelector("pre").textContent = (out || t("bang.empty")) + (r.code ? "\n\n" + t("bang.exit", { n: r.code }) : "");
  if (r.code !== 0) box.classList.add("err");
  if (r.never) { keepBottom(); return false; }
  const to = place === boxNow() ? draftFor : key; // (it may have another name by now)
  (shellNotes[to] = shellNotes[to] || []).push("<bash-input>" + command + "</bash-input>\n<bash-stdout>" + out + "</bash-stdout>" + (r.code ? "\n<bash-exit-code>" + r.code + "</bash-exit-code>" : ""));
  if (place !== boxNow()) return true; // told with the next message of its own conversation
  add(el("div", "note", escHtml(t("bang.ctx"))));
  keepBottom();
  return true;
}
// What the commands run since the last message add in front of the next one of the same
// conversation (`key`: whose draft it is).
function takeShellNotes(key) { const n = shellNotes[key] || []; delete shellNotes[key]; return n.length ? n.join("\n\n") + "\n\n" : ""; }

// ---- the project's commands and skills -----------------------------------------------
// .claude/commands/<name>.md (a sub-folder makes <folder>:<name>) and
// .claude/skills/<name>/SKILL.md, read from the conversation's folder.
const customCache = new Map(); // folder -> {at, list: [{name, desc, kind, rel}]}
async function customCommands(root) {
  if (!root) return [];
  const c = customCache.get(root);
  if (c && Date.now() - c.at < 30_000) return c.list;
  const list = [];
  const walk = async (rel, prefix, depth) => {
    let entries = []; try { entries = await invoke("list_dir", { root, rel }); } catch { return; }
    for (const [name, dir] of entries) {
      if (dir && depth < 2) await walk(rel + "/" + name, prefix + name + ":", depth + 1);
      else if (!dir && /\.md$/i.test(name)) list.push({ name: prefix + name.replace(/\.md$/i, ""), kind: "cmd", rel: rel + "/" + name });
    }
  };
  await walk(".claude/commands", "", 0);
  let skills = []; try { skills = await invoke("list_dir", { root, rel: ".claude/skills" }); } catch {}
  for (const [name, dir] of skills) if (dir) list.push({ name, kind: "skill", rel: ".claude/skills/" + name + "/SKILL.md" });
  // Descriptions from each file's front matter (or its first line), read on the way.
  await Promise.all(list.map(async (it) => {
    try { const { meta, body } = frontMatter(await invoke("read_text", { root, rel: it.rel })); it.desc = meta.description || firstLine(body); it.body = body; }
    catch { it.desc = ""; }
  }));
  customCache.set(root, { at: Date.now(), list });
  return list;
}
function frontMatter(text) {
  const m = /^---\r?\n([\s\S]*?)\r?\n---\r?\n?/.exec(text);
  if (!m) return { meta: {}, body: text };
  const meta = {};
  m[1].split(/\r?\n/).forEach((l) => { const k = /^([\w-]+):\s*(.*)$/.exec(l); if (k) meta[k[1]] = k[2].replace(/^["']|["']$/g, ""); });
  return { meta, body: text.slice(m[0].length) };
}
// The text a project command or skill stands for, or null when `text` is not one.
// A command's $ARGUMENTS and $1…$9 are filled from what follows its name.
async function expandCustom(text, folder) {
  const m = /^\/([\w:.-]+)(?:\s+([\s\S]*))?$/.exec(text);
  if (!m) return null;
  const it = (await customCommands(folder ?? shownFolder())).find((c) => c.name === m[1]);
  if (!it) return null;
  const args = (m[2] || "").trim();
  if (it.kind === "skill") return t("skill.use", { n: it.name }) + (args ? "\n\n" + args : "");
  const pos = args.split(/\s+/).filter(Boolean);
  let body = String(it.body || "").replace(/\$ARGUMENTS/g, args).replace(/\$([1-9])/g, (_, k) => pos[k - 1] || "");
  if (args && !/\$ARGUMENTS|\$[1-9]/.test(it.body || "")) body += "\n\n" + args;
  return body.trim();
}

// ---- /context ---------------------------------------------------------------------------
// The size is said as it is. A share of "the window" would be a guess: the server does not
// say which window a model has (1M for some), and Claude's conversations are compacted long
// before, at about CTX_FULL unless the customer chose otherwise. The bar fills towards that.
const CTX_FULL = 150_000;
function ctxFill(n) { return Math.min(100, Math.round((100 * n) / CTX_FULL)); }
function contextNote() {
  const n = convStats.context || 0;
  if (!n) return t("ctx.empty");
  return t("ctx.note", { n: tk(n) });
}
