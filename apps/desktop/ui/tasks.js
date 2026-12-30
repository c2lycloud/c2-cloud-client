// The tasks a conversation handed out.
//
// The customer talks to one conversation; it has other assistants write and review. This
// page of the side panel shows each task, what it waits for and how to stop it, and the
// side bar keeps the conversations of those assistants under the one that asked.
// Everything here follows `lead` in the server's list of conversations. A server that says
// nothing there (an older one, or one without that part) gets no new message, and
// the panel and the list are as they were.
let lead = null;               // {auto, steps: {conversation of a step: the one that asked}, off: no new ones}; null: no tasks here
let leadFresh = false;         // heard on this connection: only then is anything asked for
let leadAsked = null;          // the conversation whose tasks this connection follows
let leadSees = null;           // {main, tasks, skew} or {main, error}: the last answer
const leadStopping = new Map(); // task id → the timer after which its button works again
const leadOpen = new Set();    // conversations whose steps are unfolded in the side bar
let leadUnder = new Map();     // conversation → its steps, as the side bar last listed them
let leadShownStep = null;      // the step whose list was unfolded because it was opened
const LEAD_STOP_MS = 15000;
const LEAD_TICK_MS = 30000;

const leadOn = () => !!lead;
const leadMainOf = (id) => (lead && lead.steps[id]) || null;
/** The conversation whose tasks go with the one on screen; null when there is none on this server. */
function leadMain() {
  if (!lead || !current) return null;
  const main = leadMainOf(current) || current;
  return sessions.some((c) => c.id === main) ? main : null;
}

/** What the server said with the list of conversations. */
function leadHeard(l) {
  const auto = lead && lead.auto;
  lead = l ? { auto: l.auto !== false, steps: l.steps || {}, off: !!l.off } : null;
  leadFresh = !!lead;
  if (!lead) { leadAsked = null; leadSees = null; leadStops(); }
  drawLeadChip();
  if ((lead && lead.auto) !== auto && settingsOpen) renderSettingsSoft();
}
/** The connection changed: the server follows nothing for this computer any more. */
function leadOffline() { leadFresh = false; leadAsked = null; leadStops(); }
/** Another account is in use: nothing of the former one stays. */
function leadForget() { leadOffline(); lead = null; leadSees = null; leadOpen.clear(); leadUnder = new Map(); leadShownStep = null; drawLeadChip(); }
function leadStops(id) {
  for (const [k, timer] of leadStopping) if (id === undefined || k === id) { clearTimeout(timer); leadStopping.delete(k); }
}
const leadSend = (msg) => invoke("control", { msg });

/** Follows the tasks of the conversation on screen: one question when it changes, then the server tells. */
function leadSync() {
  if (!lead || !leadFresh) return;
  const main = leadMain();
  if (main === leadAsked) return;
  const before = leadAsked;
  leadAsked = main;
  if (!main) { leadSees = null; leadSend({ t: "lead_tasks_get", session: before, watch: false }).catch(() => {}); return; }
  if (leadSees && leadSees.main !== main) leadSees = null;
  leadSend({ t: "lead_tasks_get", session: main }).catch((e) => leadFailed(main, String(e)));
}
/** An answer or a push about tasks; true when the event was one. */
function leadEvent(v) {
  if (v.kind === "lead_tasks") {
    if (!lead || v.session !== leadAsked) return true;
    try {
      const said = JSON.parse(v.text);
      leadSees = { main: v.session, tasks: said.tasks || [], skew: said.now - Date.now() / 1000 };
      for (const k of said.tasks || []) if (!k.live) leadStops(k.id);
    } catch { return true; }
    leadDraw();
    return true;
  }
  if (v.kind === "lead_tasks_error") {
    if (!v.session) { tell(serverText(v.text)); if (settingsOpen) renderSettings(); }
    else leadFailed(v.session, v.text);
    return true;
  }
  return false;
}
function leadFailed(session, why) {
  if (leadStopping.size) { leadStops(); tell(serverText(why)); } // a press of the button was refused
  else if (session === leadAsked && !(leadSees && leadSees.tasks)) leadSees = { main: session, error: serverText(why) };
  leadDraw();
}
function leadDraw() { if (prefs.panel) drawPanel(); else { drawBadges(); drawCards(); } }

const leadLive = () => (leadSees && leadSees.tasks || []).filter((k) => k.live);
/** Tasks at work, and those that wait for the customer: the numbers on the tab and on the panel's button. */
const leadCounts = () => ({ live: leadLive().length, needs: leadLive().filter((k) => k.waits && (k.waits.kind === "ask" || k.waits.kind === "confirm")).length });

/** The start of what a task is about, on one line: which one is meant. */
const leadShort = (task) => { const s = String((task.parts && task.parts[0] && task.parts[0].task) || "").replace(/\s+/g, " ").trim(); return s.length > 40 ? s.slice(0, 40) + "…" : s; };
async function leadStopOne(task) {
  const main = leadSees && leadSees.main;
  if (!main || !(await askConfirm("「" + leadShort(task) + "」\n" + t("tasks.stopAsk"), t("tasks.stop"), true))) return;
  leadStops(task.id);
  leadStopping.set(task.id, setTimeout(() => { leadStopping.delete(task.id); leadDraw(); }, LEAD_STOP_MS));
  leadDraw();
  leadSend({ t: "lead_task_stop", session: main, job_id: task.id }).catch((e) => leadFailed(main, String(e)));
}
async function leadStopAll() {
  const main = leadSees && leadSees.main;
  if (!main || !(await askConfirm(t("tasks.stopAllAsk"), t("tasks.stopAll"), true))) return;
  const r = await invoke("stop_here", { session: main, all: true }).catch(() => null);
  if (!r || !r.told) tell(t("stop.onlyHere"));
}
function leadAuto(on) {
  leadSend({ t: "lead_auto_set", on }).catch((e) => { tell(serverText(String(e))); renderSettings(); });
}

// ---- in words -----------------------------------------------------------------------
function leadUsed(k) {
  const end = k.ended_at || (k.live ? Date.now() / 1000 + leadSees.skew : 0);
  if (!end || !k.started_at) return "";
  const min = Math.floor(Math.max(0, end - k.started_at) / 60);
  if (min < 1) return t("tasks.usedNow");
  return min < 60 ? t("tasks.usedMin", { m: min }) : t("tasks.usedHour", { h: Math.floor(min / 60), m: min % 60 });
}
function leadWaits(w) {
  if (w.kind === "ask") return t("tasks.wait." + (["question", "approve", "plan"].includes(w.what) ? w.what : "question"));
  if (w.kind === "confirm") return t("tasks.wait.confirm") + (w.text ? "\n" + w.text : "");
  if (w.kind === "quota") return w.at ? t("tasks.wait.quotaAt", { a: agentName(w.assistant), at: whenText(w.at) }) : t("tasks.wait.quota", { a: agentName(w.assistant) });
  return w.kind === "folder" || w.kind === "place" ? t("tasks.wait." + w.kind) : "";
}
const LEAD_ENDS = ["done", "failed", "frozen", "rework_exhausted", "loop_guard", "budget_exhausted", "cancelled"];
function leadState(k) {
  if (k.live) return k.summing_up ? t("tasks.summing", { a: agentName(k.summing_up) }) : t(k.waits ? "tasks.waiting" : "tasks.running");
  return t("tasks.end." + (LEAD_ENDS.includes(k.status) ? k.status : "failed"));
}
function leadStep(p) {
  const w = p.writer ? agentName(p.writer) : "", r = p.reviewer ? agentName(p.reviewer) : "";
  if (p.at === "fixing") return t("tasks.at.fixing", { w, n: p.reworks || 1 });
  return ["next", "writing", "to_review", "reviewing", "passed", "failed", "stopped"].includes(p.at) ? t("tasks.at." + p.at, { w, r }) : "";
}

// ---- the page ------------------------------------------------------------------------
function drawTasks(body) {
  const main = leadMain();
  const sees = leadSees && leadSees.main === main ? leadSees : null;
  // Drawn again only when it says something else: a push must not take a press away.
  const sig = JSON.stringify([LANG, main, current, sees && (sees.error || sees.tasks), leadHere(), [...leadStopping.keys()]]);
  if (body.firstElementChild && body.firstElementChild.leadSig === sig) return leadTick();
  const box = el("div", "ptasks", "");
  box.leadSig = sig;
  const line = (cls, text) => { const d = el("div", cls, ""); d.textContent = text; return d; };
  const press = (cls, text, f) => { const b = el("button", cls, ""); b.type = "button"; b.textContent = text; b.addEventListener("click", f); return b; };
  if (main && main !== current) box.appendChild(press("tback", t("tasks.back"), () => openConv(main)));
  if (!main || (sees && sees.tasks && !sees.tasks.length)) leadGuide(box, line, press, main);
  else if (!sees) box.appendChild(line("thint", t("tasks.loading")));
  else if (sees.error) box.append(line("thint", sees.error), press("ghost tstop", t("tasks.again"), leadAgain));
  else {
    const live = leadLive().length;
    if (live) {
      const head = el("div", "thead", "");
      head.append(line("grow", t("tasks.live", { n: live })), press("ghost tstop", t("tasks.stopAll"), leadStopAll));
      box.appendChild(head);
    }
    for (const k of sees.tasks) box.appendChild(leadTask(k, line, press));
  }
  body.replaceChildren(box);
  leadTick();
}
/** How to hand out work, where there is none yet: three requests to begin with. */
function leadGuide(box, line, press, main) {
  if ((main && main !== current) || !leadHere()) return void box.appendChild(line("thint", t("tasks.none")));
  box.append(line("tstate", t("tasks.guide")), line("thint", t("tasks.guideD")));
  for (const k of LEAD_SAYS) {
    const b = press("ttask tsay", "", () => leadSay(t("tasks.say." + k)));
    b.append(line("tstate", t("tasks.guide." + k)), line("tat", t("tasks.guide." + k + "D")));
    box.appendChild(b);
  }
  box.appendChild(line("thint", t("tasks.guideMore")));
}
const LEAD_SAYS = ["one", "many", "look"];
/** Put before what is typed already, in the place of another of the three, for the customer to
 *  finish and send. */
function leadSay(words) {
  if (!current && !convCloud()) { closePopup(); newPlace = "cloud"; drawPlaceChip(); }
  const i = E("input"), before = LEAD_SAYS.map((k) => t("tasks.say." + k)).find((w) => i.value.startsWith(w));
  setInput(words + (before ? i.value.slice(before.length) : i.value));
  i.dispatchEvent(new Event("input")); // what follows what is typed: the menu of commands, the look of a "!" line
  i.focus();
  i.setSelectionRange(i.value.length, i.value.length);
}
/** Asks again for what could not be read. Without a connection nothing would come: it stays as it is. */
function leadAgain() {
  if (!leadFresh) return tell(t("tasks.offline"));
  leadAsked = leadSees = null;
  leadSync(); leadDraw();
}
/** Whether the conversation can hand out tasks: in the cloud. A new one goes there for it. */
const leadHere = () => !!lead && !lead.off && cloudOn() && (!current || convCloud());
function drawLeadChip() {
  const b = E("leadchip"), hide = !leadHere();
  if (!b || b.hidden === hide) return;
  b.hidden = hide; leadDraw(); // the page says how only where it can be done
}
function leadShow() {
  if (cardOpen("tasks")) { drawCards(); cardEl("tasks").style.zIndex = String(++cardZ); return; }
  ptab = "tasks"; setPanel(true);
}
function leadTask(k, line, press) {
  const d = el("section", "ttask" + (k.live ? "" : " over"), "");
  const head = el("div", "tline", "");
  const used = line("tused", ""); used.dataset.task = k.id;
  head.append(line("tstate" + (k.live ? " on" : k.status === "done" ? " ok" : k.status === "cancelled" ? "" : " bad"), leadState(k)), used);
  if (k.live) {
    const b = press("ghost tstop", t(leadStopping.has(k.id) ? "tasks.stopping" : "tasks.stop"), () => leadStopOne(k));
    b.disabled = leadStopping.has(k.id);
    head.appendChild(b);
  }
  d.appendChild(head);
  if (k.waits && k.live) {
    const mine = k.waits.kind === "ask" || k.waits.kind === "confirm";
    const w = line("twait" + (mine ? " mine" : ""), leadWaits(k.waits));
    const to = k.waits.kind === "ask" ? k.waits.session || leadSees.main : k.waits.kind === "confirm" ? leadSees.main : null;
    if (to && to !== current) w.appendChild(press("primary", t("tasks.answer"), () => openConv(to)));
    d.appendChild(w);
  }
  for (const p of k.parts || []) {
    const part = el("div", "tpart", "");
    const what = line("twhat", p.task); what.title = p.task;
    part.append(what, line("tat", leadStep(p)));
    const who = el("div", "twho", "");
    const one = (key, agent, session) => {
      if (!agent) return;
      const text = t(key, { a: agentName(agent) });
      if (session && session !== current) { const b = press("tlink", text, () => openConv(session)); b.title = t("tasks.open"); who.appendChild(b); }
      else who.appendChild(line("", text));
    };
    one("tasks.writer", p.writer, p.write_session);
    one("tasks.reviewer", p.reviewer, p.review_session);
    part.appendChild(who);
    d.appendChild(part);
  }
  if (k.why && !k.live) d.appendChild(line("twhy", serverText(k.why)));
  return d;
}
/** The clocks alone, in place: nothing is asked of the server for them. */
function leadTick() {
  if (!leadSees || !leadSees.tasks) return;
  document.querySelectorAll(".ptasks [data-task]").forEach((n) => {
    const k = leadSees.tasks.find((x) => x.id === n.dataset.task);
    if (k) n.textContent = leadUsed(k);
  });
}
setInterval(() => { if (!document.hidden && leadLive().length) leadTick(); }, LEAD_TICK_MS);

// ---- the side bar ---------------------------------------------------------------------
/** The conversations to list, with the steps' own taken out and kept under the one that
 *  asked. A step whose asking conversation is not listed stays an ordinary row. */
function leadFold(all) {
  leadUnder = new Map();
  if (!lead) return all;
  const here = new Set(all.map((c) => c.id));
  const rows = all.filter((c) => {
    const main = leadMainOf(c.id);
    if (!main || !here.has(main) || leadMainOf(main)) return true;
    if (!leadUnder.has(main)) leadUnder.set(main, []);
    leadUnder.get(main).push(c);
    return false;
  });
  // Opening a step unfolds its list once; it can be folded again while the step is on screen.
  if (current !== leadShownStep) { leadShownStep = current; const main = leadMainOf(current); if (main) leadOpen.add(main); }
  return rows;
}
const leadSteps = (id) => leadUnder.get(id) || [];
/** What the row of the asking conversation shows of its steps: one waits for the customer, or one is at work. */
const leadNeeds = (id) => (leadSteps(id).find((c) => c.waiting) || {}).waiting || null;
const leadRuns = (id) => leadSteps(id).some((c) => c.running);
/** The button on a conversation's row that unfolds its steps. */
function leadFolder(row, c) {
  const n = leadSteps(c.id).length;
  if (!n) return;
  const b = el("button", "stepsn", ""); b.type = "button";
  b.textContent = (leadOpen.has(c.id) ? "▾ " : "▸ ") + n; b.title = t("tasks.steps", { n });
  b.setAttribute("aria-expanded", String(leadOpen.has(c.id)));
  b.addEventListener("click", (ev) => { ev.stopPropagation(); if (!leadOpen.delete(c.id)) leadOpen.add(c.id); drawList(); });
  row.querySelector(".t").after(b);
}
/** One conversation in the side bar, and its steps under it when unfolded, or when a search found one. */
function leadPut(box, c, found) {
  box.appendChild(convRow(c));
  const steps = leadSteps(c.id);
  for (const s of leadOpen.has(c.id) ? steps : found ? steps.filter(found) : []) {
    const row = convRow(s); row.classList.add("step"); box.appendChild(row);
  }
}

/** The server has a message: said to a step at work, it is read when that step's turn is over. */
function leadAccepted(sent) {
  const id = sent && sent.msg && sent.msg.session;
  if (!id || id !== current || !leadMainOf(id)) return;
  if (sessions.some((c) => c.id === id && c.running)) add(el("div", "note", escHtml(t("tasks.said"))));
}
