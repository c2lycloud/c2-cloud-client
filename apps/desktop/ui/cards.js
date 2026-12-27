// Question cards and plan approval. Claude asks with its `ask_user` tool or presents a
// plan with `present_plan`; the server waits for the answer and shows the call as a
// `question` / `plan` event, closed by an `answer` event once answered. The owner picks
// options (or types their own answer), approves a plan or sends it back with feedback;
// a message typed in the box instead also answers. Plan mode is a switch by the message
// box, per conversation: Claude only looks around until its plan is approved. Loaded
// after app.js and uses its helpers.
const planBy = {}; // the box (`draftKey`) -> plan mode on
const planOn = () => !!planBy[draftKey(current)];
function drawPlanChip() {
  E("planchip").classList.toggle("on", planOn());
  E("planchip").title = t(planOn() ? "plan.chipOn" : "plan.chipOff");
}
E("planchip").addEventListener("click", () => { planBy[draftKey(current)] = !planOn(); drawPlanChip(); });

function lockCard(card) {
  card.querySelectorAll("button, input, textarea").forEach((b) => { b.disabled = true; });
  card.classList.add("sending");
}
/** Open again only while it still waits, and never what could not be chosen before. */
function openCard(card) {
  card.classList.remove("sending");
  if (!card.classList.contains("done")) card.querySelectorAll("button, input, textarea").forEach((b) => { b.disabled = b.dataset.off === "1"; });
}
// What is known of each question, by conversation and id, whichever card shows it: the line its
// answer was sent on (`sent`), and the answer the server told of (`said`). The history may be of a
// moment before either, and the same question may come from it and live.
const asked = new Map();
let lineNo = 0;
function cardsNewLine() { lineNo++; } // with every connection (app.js)
const askedKey = (card) => card.dataset.session + "|" + card.dataset.qid;
function noteAsked(key, v) {
  asked.set(key, { ...asked.get(key), ...v });
  if (asked.size <= 300) return;
  // The oldest is forgotten, but never one that is on its way: it would be sent twice.
  for (const k of asked.keys()) if (k !== key && (!onItsWay(k) || asked.get(k).said)) { asked.delete(k); return; }
}
/** Sent on this line: it is on its way, and is not sent again. Lost with an earlier one, it can be. */
const onItsWay = (key) => (asked.get(key) || {}).sent === lineNo;
/** It did not get there, or was refused: it can be given again, on the card that shows it now. */
function answerAgain(key) {
  noteAsked(key, { sent: null });
  for (const c of msgs.querySelectorAll(".qcard")) if (askedKey(c) === key && c.classList.contains("sending")) openCard(c);
}
/** Whether an answer given there is on its way, and not heard of yet. */
const answerWaits = (session) => [...asked.keys()].some((key) => key.startsWith(session + "|") && onItsWay(key) && !asked.get(key).said);
/** An error the server tells of in a conversation does not say what it is about. An answer it took
 * is told of (`answer`); one still on its way may be what was refused. Given twice, the server
 * refuses the second. */
function answersRefused(session) {
  for (const key of [...asked.keys()]) if (key.startsWith(session + "|") && onItsWay(key)) answerAgain(key);
}
function answerCard(card, answer) {
  const key = askedKey(card);
  if (onItsWay(key) || (asked.get(key) || {}).said) return;
  const line = lineNo; noteAsked(key, { sent: line });
  lockCard(card);
  invoke("control", { msg: { t: "chat_answer", session: card.dataset.session, id: card.dataset.qid, answer } })
    .catch((err) => {
      if ((asked.get(key) || {}).sent !== line) return; // given again since
      openCard(card); // it may be out of the page, and come back in
      answerAgain(key); // or another was drawn for it meanwhile
      if (card.dataset.session === (current || "")) add(el("div", "note err", escHtml(serverText(String(err)))));
    });
}

function questionCard(text) {
  let v; try { v = JSON.parse(text); } catch { return; }
  const card = el("div", "qcard");
  card.dataset.qid = v.id; if (v.ends) card.dataset.ends = "1"; card.dataset.session = current || "";
  const picks = v.questions.map(() => new Set());
  const others = [];
  const single = v.questions.length === 1 && !v.questions[0].multiSelect;
  const submit = el("button", "primary"); submit.type = "button"; submit.textContent = t("q.submit"); submit.disabled = true;
  const ready = () => { submit.disabled = !v.questions.some((_, i) => picks[i].size || others[i].value.trim()); };
  const collect = () => {
    const answers = {};
    v.questions.forEach((q, i) => {
      const parts = [...picks[i]];
      if (others[i].value.trim()) parts.push(others[i].value.trim());
      if (parts.length) answers[q.question] = parts.join(", ");
    });
    return { answers };
  };
  v.questions.forEach((q, i) => {
    const box = el("div", "q", "<div class='qtop'><span class='qh'></span><span class='qt'></span></div><div class='opts'></div>");
    box.querySelector(".qh").textContent = q.header || t("q.question");
    if (!q.header) box.querySelector(".qh").remove();
    box.querySelector(".qt").textContent = q.question + (q.multiSelect ? t("q.multi") : "");
    q.options.forEach((o, n) => {
      const b = el("button", "opt", "<b></b><small></small>"); b.type = "button";
      if (v.questions.length === 1 && n < 9) b.dataset.n = n + 1; // what pickByKey presses
      b.dataset.label = o.label;
      b.querySelector("b").textContent = o.label;
      if (o.description) b.querySelector("small").textContent = o.description; else b.querySelector("small").remove();
      b.addEventListener("click", () => {
        if (q.multiSelect) { picks[i].has(o.label) ? picks[i].delete(o.label) : picks[i].add(o.label); }
        else { picks[i].clear(); picks[i].add(o.label); others[i].value = ""; }
        box.querySelectorAll(".opt").forEach((x) => x.classList.toggle("on", picks[i].has(x.dataset.label)));
        if (single) answerCard(card, collect()); else ready();
      });
      box.querySelector(".opts").appendChild(b);
    });
    const other = el("input", "qother"); other.type = "text"; other.placeholder = t("q.other");
    other.addEventListener("input", () => {
      if (!q.multiSelect && other.value.trim()) { picks[i].clear(); box.querySelectorAll(".opt").forEach((x) => x.classList.remove("on")); }
      ready();
    });
    other.addEventListener("keydown", (ev) => { if (ev.key === "Enter" && !imeBusy(ev) && !submit.disabled) answerCard(card, collect()); });
    others.push(other);
    box.appendChild(other);
    card.appendChild(box);
  });
  const row = el("div", "row qrow2");
  submit.addEventListener("click", () => answerCard(card, collect()));
  if (!single) row.appendChild(submit);
  // Not answering is an answer too: Claude goes on with its own judgement.
  const skip = el("button", "ghost"); skip.type = "button"; skip.textContent = t("q.skip");
  skip.addEventListener("click", () => answerCard(card, { skipped: true }));
  row.appendChild(skip);
  row.appendChild(el("span", "hint", escHtml(t("q.orType") + (v.questions.length === 1 ? t(isMac ? "q.keysMac" : "q.keys") : ""))));
  card.appendChild(row);
  return card;
}

/** 1 to 9 press the option of that number on the question that waits, as a click does. Where text
    is being written a number is text, so there it takes ⌘ (Ctrl) too; not ⌥ or Alt, which write
    signs of their own ("{" on a French Mac). Only a question: what Claude may run or change is
    allowed with a click alone. */
function pickByKey(ev) {
  const m = /^(Digit|Numpad)([1-9])$/.exec(ev.code || ""), mod = isMac ? ev.metaKey : ev.ctrlKey;
  if (!m || ev.repeat || ev.altKey || (isMac ? ev.ctrlKey : ev.metaKey) || ev.defaultPrevented || imeBusy(ev)) return;
  // The number pad may move instead of write; with Shift a French row writes the number, others a sign.
  if ((m[1] === "Numpad" || ev.shiftKey) && ev.key !== m[2]) return;
  const at = ev.target, writing = !!at && (/^(input|textarea|select)$/i.test(at.tagName || "") || !!at.isContentEditable);
  if ((writing && !mod) || document.querySelector(".dlgback")) return;
  const card = [...msgs.querySelectorAll(".qcard:not(.done):not(.sending)")].pop();
  const b = card && card.querySelector(`.opt[data-n="${m[2]}"]`);
  if (!b || b.disabled || !inSight(b)) return;
  // An answer of one's own that is written there is not thrown away by a key.
  if ([...card.querySelectorAll(".qother")].some((i) => i.value.trim())) return;
  ev.preventDefault(); b.click();
}
/** Whether its middle is what is on top there: not scrolled away, and nothing over it (a picture
    made large, a menu, the panel). */
function inSight(n) {
  const r = n.getBoundingClientRect(); if (!r.width || !r.height) return false;
  const top = document.elementFromPoint(r.left + r.width / 2, r.top + r.height / 2);
  return !!top && n.contains(top);
}
document.addEventListener("keydown", pickByKey);

function planCard(text) {
  let v; try { v = JSON.parse(text); } catch { return; }
  const card = el("div", "qcard plancard", "<div class='ptop'></div><div class='m ai plan'></div><div class='row qrow2'></div><div class='fb' hidden><textarea rows='2'></textarea><div class='row'></div></div>");
  card.dataset.qid = v.id; if (v.ends) card.dataset.ends = "1"; card.dataset.session = current || "";
  card.querySelector(".ptop").textContent = t("plan.title");
  card.querySelector(".plan").innerHTML = md(v.plan);
  const yes = el("button", "primary"); yes.type = "button"; yes.textContent = t("plan.approve");
  const no = el("button", "ghost"); no.type = "button"; no.textContent = t("plan.revise");
  const fb = card.querySelector(".fb"), area = fb.querySelector("textarea");
  area.placeholder = t("plan.feedbackPh");
  const sendFb = el("button", "primary"); sendFb.type = "button"; sendFb.textContent = t("plan.sendFeedback");
  yes.addEventListener("click", () => answerCard(card, { approve: true }));
  no.addEventListener("click", () => { fb.hidden = false; area.focus(); });
  sendFb.addEventListener("click", () => answerCard(card, { approve: false, feedback: area.value.trim() }));
  card.querySelector(".qrow2").append(yes, no);
  fb.querySelector(".row").appendChild(sendFb);
  return card;
}

// C2 Cloud, when the owner asked to be asked first: Claude wants to change something in
// the container. The step as Claude Code's interface titles it, what it would run or
// write, and allow / deny.
function approveCard(text) {
  let v; try { v = JSON.parse(text); } catch { return el("div", "note", escHtml(t("act.unreadable"))); }
  if (v.cut) return el("div", "note", escHtml(t("act.unreadable")));
  const card = el("div", "qcard actcard", "<div class='ptop'></div><div class='atitle'></div><div class='abody'></div><div class='row qrow2'></div>");
  card.dataset.qid = v.id; if (v.ends) card.dataset.ends = "1"; card.dataset.session = current || "";
  // Another assistant's conversation (agents.js) names that assistant.
  const who = typeof convAgent === "function" ? convAgent() : "claude";
  card.querySelector(".ptop").textContent = who === "claude" ? t("act.title") : t("act.titleOther", { n: agentName(who) });
  card.querySelector(".atitle").textContent = v.title || v.name || "";
  const body = card.querySelector(".abody"), foot = card.querySelector(".qrow2");
  if (v.command) { const c = el("pre", "cccmd", ""); c.textContent = "$ " + v.command; body.appendChild(c); }
  if (typeof v.new === "string" && typeof diffNode === "function") body.appendChild(diffNode(typeof v.old === "string" ? v.old : "", v.new));
  if (v.input && !v.command) { const i = el("pre", "", ""); i.textContent = v.input; body.appendChild(i); }
  // How long it is, outside of what scrolls. A server that does not vouch for the whole of it
  // (`whole`, since 0.1.67) may have left something out: that is not allowed from here.
  const shown = [v.command, v.old, v.new, v.input].filter((x) => typeof x === "string");
  const cut = v.whole !== true;
  const lines = shown.reduce((n, x) => n + x.split("\n").length, 0), chars = shown.reduce((n, x) => n + x.length, 0);
  if (cut) foot.before(el("div", "hint warn", escHtml(t("act.cut"))));
  else if (lines > 10 || chars > 700) foot.before(el("div", "hint", escHtml(t("act.lines", { n: lines, c: chars }))));
  const yes = el("button", "primary"); yes.type = "button"; yes.textContent = t("act.allow"); if (cut) { yes.disabled = true; yes.dataset.off = "1"; }
  const no = el("button", "ghost"); no.type = "button"; no.textContent = t("act.deny");
  // A step of a shared task: this kind of command need not be asked about again in it. A
  // choice of its own, off until taken, that says which kind; the buttons stay where they are.
  let all = null;
  if (v.can_allow_in_task && v.command_class && !cut) {
    const l = el("label", "actall", "<input type='checkbox'><span></span>");
    all = l.querySelector("input"); l.querySelector("span").textContent = t("act.allowTask", { c: v.command_class });
    foot.before(l);
  }
  yes.addEventListener("click", () => answerCard(card, all && all.checked ? { approve: true, allow_in_task: true } : { approve: true }));
  no.addEventListener("click", () => answerCard(card, { approve: false }));
  foot.append(yes, no, el("span", "hint", escHtml(t("act.orType"))));
  return card;
}

// How a card ended, in words. A server from before the reasons (`why`), or a reason from after
// this app: stopped, as ever.
function cardEnd(v) {
  if (v.stopped) return t(v.why === "interrupted" ? "q.interrupted" : v.why === "expired" ? "q.late" : v.why === "unknown" ? "q.expired" : "q.stopped");
  if (v.typed) return t("q.typed");
  if (v.skipped) return t("q.skipped");
  if (v.act) return t(v.approve ? "act.allowed" : "act.denied");
  if ("approve" in v) return t(v.approve ? "plan.approved" : "plan.sentBack") + (v.feedback ? "：" + v.feedback : "");
  return t("q.answered") + Object.values(v.answers || {}).join("；");
}
// A card was answered: settle it and say how.
function closeCard(text) {
  let v; try { v = JSON.parse(text); } catch { return; }
  noteAsked((current || "") + "|" + v.id, { said: text });
  const card = (sink || msgs).querySelector(`.qcard[data-qid="${CSS.escape(String(v.id))}"]`);
  const said = cardEnd(v);
  if (!card) { add(el("div", "note", escHtml(said))); return; }
  settle(card, said, v.approve === false || v.stopped || v.skipped ? "no" : "yes");
  if (v.answers) {
    const chosen = Object.values(v.answers).join(", ");
    card.querySelectorAll(".opt").forEach((b) => b.classList.toggle("on", chosen.split(", ").includes(b.dataset.label)));
  }
}
function settle(card, said, how) {
  card.classList.remove("sending"); card.classList.add("done");
  card.querySelectorAll("button, input, textarea").forEach((b) => { b.disabled = true; });
  card.querySelector(".fb")?.setAttribute("hidden", "");
  card.querySelector(".qstate")?.remove();
  card.appendChild(el("div", "qstate " + how, escHtml(said)));
}
// Cards nobody can answer any more (the turn ended without an answer). In a history
// (`recorded`), a card whose server writes every end (`ends`) and that has none was cut off with it.
function expireCards(recorded) {
  msgs.querySelectorAll(".qcard:not(.done)").forEach((c) => settle(c, t(recorded && c.dataset.ends ? "q.interrupted" : "q.expired"), "no"));
}

// Those of an older page, just put on top. How they ended may be on a later one (`asked` knows it);
// of the others at most one can still be answered: the last, when the conversation waits for its
// owner and shows no later card that it could be for.
function olderCards() {
  const open = [...msgs.querySelectorAll(".qcard:not(.done)")], older = open.filter((c) => c.dataset.older);
  if (!older.length) return;
  const c = sessions.find((s) => s.id === current);
  // Not known yet: until the list has it, none of them can be answered.
  if (!c) { cardsUnsure = current; older.forEach(lockCard); return; }
  const kind = (o) => (o.classList.contains("plancard") ? "plan" : o.classList.contains("actcard") ? "approve" : "question");
  const last = c.running && older.length === open.length && kind(older.at(-1)) === c.waiting ? older.at(-1) : null;
  for (const o of older) if (o !== last) settle(o, t(o.dataset.ends ? "q.interrupted" : "q.expired"), "no");
  if (last && last.classList.contains("sending") && !onItsWay(askedKey(last))) openCard(last);
}

// Its history came before the list had the conversation: whether it is at work is not known yet.
let cardsUnsure = null;
function cardsListed() {
  if (!cardsUnsure) return;
  const c = cardsUnsure === current ? sessions.find((s) => s.id === current) : null;
  if (cardsUnsure === current && !c) return;
  cardsUnsure = null;
  if (c && !c.running) expireCards(true); else olderCards();
}

// The conversation is drawn anew from its history while a card waits: the same card goes back in,
// with what was picked and typed in it. An answer in the history settles it as any other.
let cardsKept = null; // by id, while that history is drawn
function keepCards(session) {
  const at = document.activeElement, from = at && at.selectionStart, to = at && at.selectionEnd;
  const all = [...msgs.querySelectorAll(".qcard")].filter((c) => !c.classList.contains("done") && c.dataset.session === session);
  cardsKept = new Map(all.map((c) => [String(c.dataset.qid), c]));
  // An answer that may have been lost with the line can be given again.
  for (const c of all) if (c.classList.contains("sending") && !onItsWay(askedKey(c))) openCard(c);
  return () => {
    // Come while that history was on its way: not in it yet.
    for (const c of cardsKept.values()) add(c);
    cardsKept = null;
    if (at && all.some((c) => c.contains(at))) { at.focus(); if (from != null && at.setSelectionRange) at.setSelectionRange(from, to); }
  };
}
/** The one with this id that is kept, once. */
function keptCard(text) {
  if (!cardsKept || !cardsKept.size) return null;
  let id; try { id = String(JSON.parse(text).id); } catch { return null; }
  const c = cardsKept.get(id); cardsKept.delete(id);
  return c || null;
}

function renderCard(kind, text) {
  if (!turn) newTurn();
  turn.group = null; turn.streaming = null;
  const card = keptCard(text) || (kind === "question" ? questionCard(text) : kind === "approve" ? approveCard(text) : planCard(text));
  if (!card) return;
  if (!card.dataset.qid) { add(card); return; } // what could not be read is a note
  // One card for a question: the history had it already, or it was live first.
  if ([...(sink || msgs).querySelectorAll(".qcard")].some((c) => askedKey(c) === askedKey(card))) return;
  add(card);
  const known = asked.get(askedKey(card)) || {};
  if (known.said) closeCard(known.said);
  else if (onItsWay(askedKey(card))) lockCard(card);
}

drawPlanChip();
