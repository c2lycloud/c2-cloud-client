// Claude Code's terminal habits in the composer: the whole input history (↑ ↓, Ctrl+R),
// `!` to run a command in the project folder, Shift+Tab for plan mode, and the
// project's own commands (.claude/commands) and skills (.claude/skills) under `/`.
// Everything here only adds to the composer: a message typed and sent as before goes
// as before.

// ---- input history -----------------------------------------------------------------
const HIST_KEY = "c2ly-history", HIST_MAX = 300;
let hist = []; try { hist = JSON.parse(localStorage.getItem(HIST_KEY) || "[]") || []; } catch {}
let histAt = -1, histDraft = ""; // -1: not browsing; the draft is what was typed before ↑
function remember(text) {
  text = String(text || "").trim();
  if (!text) return;
  if (hist[hist.length - 1] !== text) hist.push(text);
  if (hist.length > HIST_MAX) hist = hist.slice(-HIST_MAX);
  histAt = -1;
  try { localStorage.setItem(HIST_KEY, JSON.stringify(hist)); } catch {}
}
function showHist(v) {
  const i = E("input"); i.value = v; i.style.height = "auto"; i.style.height = Math.min(i.scrollHeight, 240) + "px";
  i.selectionStart = i.selectionEnd = v.length; drawBang();
}
// ↑ on the first line (or in an empty box) goes back; ↓ on the last line comes forward,
// past the newest to what was being typed. Elsewhere the arrows move the caret as usual.
E("input").addEventListener("keydown", (ev) => {
  if (popup || histPop || imeBusy(ev) || ev.altKey || ev.metaKey || ev.ctrlKey || ev.shiftKey) return;
  const i = E("input"), v = i.value;
  if (ev.key === "ArrowUp" && !v.slice(0, i.selectionStart).includes("\n") && hist.length) {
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
  histItems = hist.slice().reverse().filter((h) => !seen.has(h) && seen.add(h) && (!q || h.toLowerCase().includes(q))).slice(0, 12);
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
let shellNotes = [];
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
  const cloud = convCloud(), root = cloud ? "" : shownFolder();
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
    // What never ran (one already running, the service paused) is said, and is nothing to tell Claude.
    r = a.error ? { code: null, out: serverText(String(a.error)), never: true } : { code: a.code, out: String(a.out || "") + (a.timed_out ? "\n" + t("bang.timedOut") : "") };
    if (!a.error) { if (typeof cloudBang === "function") cloudBang(command, r); cloudFilesChanged(); }
  } else {
    try { r = await invoke("run_shell", { root, command }); }
    catch (err) { r = { code: null, out: String(err) }; }
  }
  box.classList.remove("live");
  const out = String(r.out || "").replace(/\s+$/, "");
  box.querySelector("pre").textContent = (out || t("bang.empty")) + (r.code ? "\n\n" + t("bang.exit", { n: r.code }) : "");
  if (r.code !== 0) box.classList.add("err");
  if (r.never) { keepBottom(); return false; }
  shellNotes.push("<bash-input>" + command + "</bash-input>\n<bash-stdout>" + out + "</bash-stdout>" + (r.code ? "\n<bash-exit-code>" + r.code + "</bash-exit-code>" : ""));
  add(el("div", "note", escHtml(t("bang.ctx"))));
  keepBottom();
  return true;
}
// What the commands run since the last message add in front of the next one.
function takeShellNotes() { const n = shellNotes; shellNotes = []; return n.length ? n.join("\n\n") + "\n\n" : ""; }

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
async function expandCustom(text) {
  const m = /^\/([\w:.-]+)(?:\s+([\s\S]*))?$/.exec(text);
  if (!m) return null;
  const it = (await customCommands(shownFolder())).find((c) => c.name === m[1]);
  if (!it) return null;
  const args = (m[2] || "").trim();
  if (it.kind === "skill") return t("skill.use", { n: it.name }) + (args ? "\n\n" + args : "");
  const pos = args.split(/\s+/).filter(Boolean);
  let body = String(it.body || "").replace(/\$ARGUMENTS/g, args).replace(/\$([1-9])/g, (_, k) => pos[k - 1] || "");
  if (args && !/\$ARGUMENTS|\$[1-9]/.test(it.body || "")) body += "\n\n" + args;
  return body.trim();
}

// ---- /context ---------------------------------------------------------------------------
// The context window: 200k, or 1M once a conversation is past 200k.
function ctxWindow(n) { return n > 200_000 ? 1_000_000 : 200_000; }
function ctxPct(n) { return Math.min(100, Math.round((100 * n) / ctxWindow(n))); }
function contextNote() {
  const n = convStats.context || 0;
  if (!n) return t("ctx.empty");
  return t("ctx.note", { n: tk(n), p: ctxPct(n), w: tk(ctxWindow(n)) });
}
