// C2 Cloud: other assistants (ChatGPT's Codex first) beside Claude. They think in the cloud container
// and work there, or, in a conversation on this computer, in its folder here through the same tools as Claude.
// A new conversation picks its assistant from the chip by the box; a started one keeps it.
// Each customer signs in to the assistant with their own account: the server runs the
// assistant's own sign-in in their container and hands us a link and a one-time code for
// their browser. Nothing of the account passes through the app (docs: chat.md, section 8).

let agentsState = null;   // the server's answer to agents_get: { on, agents: [{ id, name, signed_in, login? }] }
let agentsOf = "";         // of which server and account that is
let newAgent = "claude";  // the next new conversation's assistant; back to Claude after each
let agentWait = "";       // an assistant whose sign-in or sign-out we are waiting on
let agentCut = false;     // the line broke while we waited: the next answer tells how it stands
let agentPasted = "";     // an assistant whose sign-in code the customer has just sent back
const AGENT_SHORT = { claude: "Claude", codex: "ChatGPT", gemini: "Gemini" };
const agentName = (id) => AGENT_SHORT[id] || ((agentsState && agentsState.agents.find((a) => a.id === id)) || {}).name || id;
const agentsOn = () => cloudOn() && !!(agentsState && agentsState.on && agentsState.agents.length);
// In an open conversation: another assistant that answers the next message ({ conv, id }),
// sent as "@Name …" (the server's guest.rs); after it is sent, the conversation's own again.
let replyTo = null;
const replyId = () => (replyTo && replyTo.conv === current ? replyTo.id : null);
// Our own simple mark for an assistant: a shape and its letters (no maker's logo).
const AGENT_MARK = { claude: ["c", "C"], codex: ["g", "G"], gemini: ["m", "Ge"] };
function avatar(id, small) {
  const [k, l] = AGENT_MARK[id] || ["u", (agentName(id) || "?").slice(0, 1)];
  const s = el("span", "av " + k + (small ? " sm" : ""), ""); s.textContent = l; return s;
}
// "C Claude": who says what follows.
function whoLine(id, extra) {
  const d = el("div", "who", "");
  d.append(avatar(id, true), el("b", "", escHtml(agentName(id))));
  if (extra) d.appendChild(el("span", "", escHtml(" · " + extra)));
  return d;
}

/** On a new line: a sign-in goes on in the container meanwhile, so it is asked how it stands. */
function agentsOnline() { if (agentWait) { agentCut = true; agentsRefresh(); } }
/** Another account comes into use: the sign-in was the former one's. */
function agentsForget() {
  if (agentWait) document.querySelector(`.dlgback[data-agent="${agentWait}"]`)?.remove();
  agentWait = agentPasted = ""; agentCut = false; agentsState = null;
}
function agentsRefresh() {
  if (!cloudOn()) return;
  invoke("control", { msg: { t: "agents_get" } }).catch(() => {});
}

// The open conversation's assistant, or the one chosen for the next new conversation.
function convAgent() {
  if (!current) return newAgent;
  const c = sessions.find((s) => s.id === current);
  // (Just begun and not in the list yet: the one it was sent to.)
  return (c ? c.agent : (starts.get(current) || {}).agent) || "claude";
}

function drawAgentChip() {
  if (typeof drawQuota === "function") drawQuota(); // the quota shown is the assistant's
  const b = E("agentchip"); if (!b) return;
  const who = convAgent();
  b.hidden = !(agentsOn() || who !== "claude");
  const to = replyId();
  E("agentt").textContent = current ? t("agent.replyBy", { n: agentName(to || who) }) : agentName(who);
  b.classList.toggle("fixed", !!current && !agentsOn());
  b.classList.toggle("other", current ? !!to : who !== "claude");
  b.title = t(current ? (agentsOn() ? "agent.replyHint" : "agent.fixed") : "agent.pick", { n: agentName(who) });
  // Claude's models and efforts mean nothing to another assistant: it has its own, as it
  // offered them to this customer (the server asks it once). They go with every message, so
  // another one can be picked in a conversation under way: it is for the next answer. Not
  // shown while a third one is to answer, which has its own.
  const other = who !== "claude";
  for (const id of ["model", "effort"]) { const w = E(id) && E(id).parentElement; if (w && w.classList.contains("selwrap")) w.hidden = other; }
  const a = other && !to && agentsState ? agentsState.agents.find((x) => x.id === who) : null;
  fillAgentSel("amodel", a && a.models, who, "model");
  fillAgentSel("aeffort", a && agentLevels(a), who, "effort");
}

// The levels of thinking go with the model: those of the one picked, once it was used; until then
// the default model's, without a word on which is its default.
function agentLevels(a) {
  const m = agentPick("model", a.id);
  if (!m || m === a.models.current) return a.efforts;
  return (a.levels && a.levels[m]) || (a.efforts && { ...a.efforts, current: null });
}

// What the customer picked for an assistant's next conversation ("" or null: its default).
function agentPick(kind, id) {
  const v = ((kind === "model" ? prefs.agentModel : prefs.agentEffort) || {})[id] || "";
  const a = agentsState && agentsState.agents.find((x) => x.id === id);
  const list = a && (kind === "model" ? a.models : agentLevels(a));
  return v && list && list.options.some((o) => o.value === v) ? v : null;
}

// One chip of another assistant's: its default first, then what it offers.
function fillAgentSel(id, choice, who, kind) {
  const sel = E(id); if (!sel) return;
  const wrap = sel.parentElement;
  const opts = (choice && choice.options) || [];
  if (wrap && wrap.classList.contains("selwrap")) wrap.hidden = !opts.length;
  if (!opts.length) return;
  const cur = opts.find((o) => o.value === choice.current);
  const sig = who + "|" + JSON.stringify(choice);
  if (sel.dataset.sig !== sig) {
    sel.dataset.sig = sig;
    sel.textContent = "";
    const first = el("option"); first.value = "";
    first.textContent = t(kind === "model" ? "agent.modelDefault" : "agent.effortDefault", { m: cur ? cur.name : "" }).replace(/（）|\(\)| \(\)/, "");
    sel.appendChild(first);
    for (const o of opts) { const x = el("option"); x.value = o.value; x.textContent = o.name || o.value; sel.appendChild(x); }
  }
  const v = agentPick(kind, who) || "";
  if (sel.value !== v) { sel.value = v; sel.dispatchEvent(new Event("sync")); }
}

for (const [id, key] of [["amodel", "agentModel"], ["aeffort", "agentEffort"]]) {
  const sel = E(id);
  if (!sel) continue;
  ownSelect(sel, true);
  sel.parentElement.hidden = true;
  sel.addEventListener("change", () => { prefs[key] = { ...(prefs[key] || {}), [convAgent()]: sel.value }; savePrefs(); drawAgentChip(); });
}

{
  const chip = E("agentchip"), wrap = el("span", "selwrap");
  chip.insertAdjacentElement("afterend", wrap); wrap.append(chip);
  chip.addEventListener("click", (ev) => {
    ev.stopPropagation();
    if (current && !agentsOn()) return tell(t("agent.fixed", { n: agentName(convAgent()) }));
    if (wrap.querySelector(".menu")) return closeMenu();
    if (current) return replyMenu(wrap);
    closeMenu();
    agentsRefresh();
    const m = el("div", "menu sel described");
    m.appendChild(el("div", "mhead", escHtml(t("agent.head"))));
    const item = (id, tag, desc, fn, on) => {
      const b = el("button", on ? "cur" : ""); b.type = "button";
      const nm = el("span", "mname", "");
      const top = el("span", "mtop", ""); top.append(el("span", "", escHtml(agentName(id))), el("span", "mtag", escHtml(tag)));
      nm.append(top, el("small", "mdesc", escHtml(desc)));
      b.append(nm, el("span", "tick", on ? "✓" : ""));
      b.addEventListener("click", () => { closeMenu(); fn(); });
      m.appendChild(b);
    };
    item("claude", t("agent.claudeTag"), t("agent.claudeD"), () => { newAgent = "claude"; drawPlaceChip(); }, newAgent === "claude");
    const list = (agentsState && agentsState.agents) || [];
    for (const a of list) {
      if (a.signed_in) {
        item(a.id, t("agent.bothTag"), t("agent.signedD", { n: agentName(a.id) }), () => { newAgent = a.id; drawPlaceChip(); }, newAgent === a.id);
      } else {
        item(a.id, t("agent.notSigned"), t("agent.signInD", { n: agentName(a.id) }), () => agentSignIn(a.id), false);
      }
    }
    for (const a of list.filter((a) => a.signed_in)) {
      const b = el("button", "msmall"); b.type = "button"; b.textContent = t("agent.signOut", { n: agentName(a.id) });
      b.addEventListener("click", () => { closeMenu(); agentSignOut(a.id); });
      m.appendChild(b);
    }
    wrap.appendChild(m);
    const over = m.getBoundingClientRect().right - (innerWidth - 8);
    if (over > 0) m.style.left = `${-over}px`;
  });
}

// In an open conversation: who answers the next message. Its own assistant, or another
// signed-in one, which is told the conversation so far and answers in it.
function replyMenu(wrap) {
  closeMenu();
  agentsRefresh();
  const own = convAgent(), to = replyId() || own;
  const m = el("div", "menu sel described");
  m.appendChild(el("div", "mhead", escHtml(t("agent.replyHead"))));
  const item = (id, desc, fn, on) => {
    const b = el("button", on ? "cur" : ""); b.type = "button";
    const nm = el("span", "mname", "");
    const top = el("span", "mtop", ""); top.append(avatar(id, true), el("span", "", escHtml(agentName(id))));
    nm.append(top, el("small", "mdesc", escHtml(desc)));
    b.append(nm, el("span", "tick", on ? "✓" : ""));
    b.addEventListener("click", () => { closeMenu(); fn(); });
    m.appendChild(b);
  };
  const pick = (id) => { replyTo = id === own ? null : { conv: current, id }; drawAgentChip(); E("input").focus(); };
  item(own, t("agent.replyOwn"), () => pick(own), to === own);
  const others = [{ id: "claude", signed_in: true }, ...((agentsState && agentsState.agents) || [])].filter((a) => a.id !== own);
  for (const a of others) {
    if (a.signed_in) item(a.id, t("agent.replyOther", { n: agentName(a.id), o: agentName(own) }), () => pick(a.id), to === a.id);
    else item(a.id, t("agent.notSigned"), () => agentSignIn(a.id), false);
  }
  wrap.appendChild(m);
  const over = m.getBoundingClientRect().right - (innerWidth - 8);
  if (over > 0) m.style.left = `${-over}px`;
}

function agentSignIn(id) {
  agentWait = id; agentPasted = "";
  invoke("control", { msg: { t: "agent_login", agent: id } }).catch((e) => { agentWait = ""; tell(serverText(String(e))); });
  agentDialog(id, null);
}

async function agentSignOut(id) {
  if (!(await askConfirm(t("agent.signOutAsk", { n: agentName(id) }), t("agent.signOutGo"), true))) return;
  agentWait = id;
  if (newAgent === id) newAgent = "claude";
  invoke("control", { msg: { t: "agent_logout", agent: id } }).catch((e) => { agentWait = ""; tell(serverText(String(e))); });
}

// A sign-in whose page shows a code (Gemini): the link to open, and a box for that code.
function agentPasteDialog(id, login) {
  const body = el("div", "agentlogin", "");
  body.appendChild(el("p", "", escHtml(t("agent.pasteSteps", { n: agentName(id) }))));
  const link = el("a", "", ""); link.href = "#"; link.textContent = login.url;
  link.addEventListener("click", (e) => { e.preventDefault(); invoke("open_url", { url: login.url }).catch(() => {}); });
  body.appendChild(link);
  const row = el("div", "agentrow agentcode", "");
  const inp = el("input"); inp.type = "text"; inp.autocomplete = "off"; inp.spellcheck = false; inp.placeholder = t("agent.pasteLabel"); inp.style.width = "100%";
  row.append(inp);
  body.appendChild(row);
  const left = Math.max(0, Math.round((login.expires_at - Date.now() / 1000) / 60));
  body.appendChild(el("p", "hint", escHtml(t("agent.expires", { m: left }))));
  body.appendChild(el("p", "hint", escHtml(t("agent.pasteSafe"))));
  inp.addEventListener("keydown", (ev) => { if (ev.key === "Enter") { ev.preventDefault(); inp.closest(".dlg").querySelector("button.primary").click(); } });
  dialog(t("agent.signInTitle", { n: agentName(id) }), body, [[t("agent.close"), "ghost", null], [t("agent.open"), "ghost", "open"], [t("agent.pasteGo"), "primary", "done"]]).then((v) => {
    const code = inp.value.trim();
    if (v === "open") { invoke("open_url", { url: login.url }).catch(() => {}); agentPasteDialog(id, login); return; }
    if (v !== "done") return;
    if (!code) { agentPasteDialog(id, login); return; }
    agentWait = id; agentPasted = id;
    invoke("control", { msg: { t: "agent_login", agent: id, code } }).catch((e) => { agentPasted = ""; agentErr(String(e)); });
    const wait = el("div", "agentlogin", ""); wait.appendChild(el("p", "hint", escHtml(t("agent.pasteSent"))));
    dialog(t("agent.signInTitle", { n: agentName(id) }), wait, [[t("agent.close"), "ghost", null]]);
    document.querySelector(".dlgback")?.setAttribute("data-agent", id);
  });
  document.querySelector(".dlgback")?.setAttribute("data-agent", id);
}

// The sign-in, while it waits: the link to open and the code to type there.
function agentDialog(id, login) {
  if (login && login.paste) return agentPasteDialog(id, login);
  const body = el("div", "agentlogin", "");
  if (!login) {
    body.appendChild(el("p", "hint", escHtml(t("agent.starting"))));
  } else {
    body.appendChild(el("p", "", escHtml(t("agent.steps", { n: agentName(id) }))));
    const code = el("div", "agentcode", ""); code.textContent = login.code;
    const copy = el("button", "ghost small", ""); copy.type = "button"; copy.textContent = t("agent.copy");
    copy.addEventListener("click", () => { navigator.clipboard?.writeText(login.code).then(() => { copy.textContent = t("agent.copied"); }).catch(() => {}); });
    const row = el("div", "agentrow", ""); row.append(code, copy);
    body.appendChild(row);
    const link = el("a", "", ""); link.href = "#"; link.textContent = login.url;
    link.addEventListener("click", (e) => { e.preventDefault(); invoke("open_url", { url: login.url }).catch(() => {}); });
    body.appendChild(link);
    const left = Math.max(0, Math.round((login.expires_at - Date.now() / 1000) / 60));
    body.appendChild(el("p", "hint", escHtml(t("agent.expires", { m: left }))));
    body.appendChild(el("p", "hint", escHtml(t("agent.safe"))));
  }
  const buttons = login ? [[t("agent.close"), "ghost", null], [t("agent.open"), "primary", "open"]] : [[t("agent.close"), "ghost", null]];
  dialog(t("agent.signInTitle", { n: agentName(id) }), body, buttons).then((v) => {
    if (v === "open" && login) { invoke("open_url", { url: login.url }).catch(() => {}); agentDialog(id, login); }
  });
  document.querySelector(".dlgback")?.setAttribute("data-agent", id);
}

// The server's answer, and its word when a sign-in ends.
function onAgents(state) {
  // One may come after a newer one (the server counts them): that one stays.
  if (agentsState && agentsOf === connKey() && state.no < agentsState.no) return;
  agentsOf = connKey();
  const before = agentsState, marked = agentsOn();
  agentsState = state;
  if (agentsOn() !== marked) drawList(); // each conversation shows its assistant's mark, or none does
  const id = agentWait;
  if (id) {
    const a = state.agents.find((x) => x.id === id);
    const was = before && before.agents.find((x) => x.id === id);
    const open = document.querySelector(`.dlgback[data-agent="${id}"]`);
    if (a && a.signed_in && !(was && was.signed_in)) {
      agentWait = ""; agentPasted = ""; open?.remove();
      newAgent = id;
      tell(t("agent.signedIn", { n: agentName(id) }));
    } else if (a && !a.signed_in && was && was.signed_in) {
      agentWait = ""; tell(t("agent.signedOut", { n: agentName(id) }));
    } else if (a && !a.login && !a.signed_in && agentPasted === id) {
      // The code went in, and the sign-in ended without signing in.
      agentWait = ""; agentPasted = ""; open?.remove(); tell(t("agent.pasteFailed", { n: agentName(id) }));
    } else if (a && a.login && open && !open.querySelector(".agentcode") && agentPasted !== id) {
      agentDialog(id, a.login);
    } else if (a && !a.login && !a.signed_in && open && open.querySelector(".agentcode")) {
      agentWait = ""; open.remove(); tell(t("agent.expired", { n: agentName(id) }));
    }
    // Nothing under way and nothing changed: what was asked for did not get there.
    if (agentCut && agentWait && !(a && a.login)) agentErr(t("set.cut"));
  }
  agentCut = false;
  drawPlaceChip();
  if (settingsOpen && currentTab === "account") renderSettings();
}

// Settings → Account: each other assistant, signed in or not, with its button (the chip
// by the box is the other way in, easy to miss).
function agentsSettings(p) {
  if (!agentsState) { agentsRefresh(); return; }
  if (!agentsOn()) return;
  p.appendChild(heading("agent.setTitle"));
  p.appendChild(el("p", "hint", escHtml(t("agent.setHint"))));
  for (const a of agentsState.agents) {
    const b = el("button", "ghost small"); b.type = "button";
    b.disabled = agentWait === a.id;
    b.textContent = a.signed_in ? t("agent.signOutGo") : t("agent.signInBtn");
    b.addEventListener("click", () => (a.signed_in ? agentSignOut(a.id) : agentSignIn(a.id)));
    const r = row(agentName(a.id), t(a.signed_in ? "agent.signedShort" : "agent.notSigned"), b);
    r.querySelector("small")?.classList.add(a.signed_in ? "status-ok" : "status-err");
    p.appendChild(r);
  }
}

// An error while we wait on a sign-in is that sign-in's.
function agentErr(text) {
  if (!agentWait) return false;
  const id = agentWait; agentWait = ""; agentPasted = "";
  document.querySelector(`.dlgback[data-agent="${id}"]`)?.remove();
  tell(serverText(text));
  return true;
}

drawAgentChip();
