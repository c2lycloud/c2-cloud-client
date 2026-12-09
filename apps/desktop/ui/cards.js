// Question cards and plan approval. Claude asks with its `ask_user` tool or presents a
// plan with `present_plan`; the server waits for the answer and shows the call as a
// `question` / `plan` event, closed by an `answer` event once answered. The owner picks
// options (or types their own answer), approves a plan or sends it back with feedback;
// a message typed in the box instead also answers. Plan mode is a switch by the message
// box, per conversation: Claude only looks around until its plan is approved. Loaded
// after app.js and uses its helpers.
const planBy = {}; // conversation id ("" for a new one) -> plan mode on
const planOn = () => !!planBy[current || ""];
function drawPlanChip() {
  E("planchip").classList.toggle("on", planOn());
  E("planchip").title = t(planOn() ? "plan.chipOn" : "plan.chipOff");
}
E("planchip").addEventListener("click", () => { planBy[current || ""] = !planOn(); drawPlanChip(); });

function answerCard(card, answer) {
  card.querySelectorAll("button, input, textarea").forEach((b) => { b.disabled = true; });
  card.classList.add("sending");
  invoke("control", { msg: { t: "chat_answer", session: card.dataset.session, id: card.dataset.qid, answer } })
    .catch((err) => {
      card.classList.remove("sending");
      card.querySelectorAll("button, input, textarea").forEach((b) => { b.disabled = false; });
      add(el("div", "note err", escHtml(serverText(String(err)))));
    });
}

function questionCard(text) {
  let v; try { v = JSON.parse(text); } catch { return; }
  const card = el("div", "qcard");
  card.dataset.qid = v.id; card.dataset.session = current || "";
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
    q.options.forEach((o) => {
      const b = el("button", "opt", "<b></b><small></small>"); b.type = "button";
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
  row.appendChild(el("span", "hint", escHtml(t("q.orType"))));
  card.appendChild(row);
  return card;
}

function planCard(text) {
  let v; try { v = JSON.parse(text); } catch { return; }
  const card = el("div", "qcard plancard", "<div class='ptop'></div><div class='m ai plan'></div><div class='row qrow2'></div><div class='fb' hidden><textarea rows='2'></textarea><div class='row'></div></div>");
  card.dataset.qid = v.id; card.dataset.session = current || "";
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
  let v; try { v = JSON.parse(text); } catch { return; }
  const card = el("div", "qcard actcard", "<div class='ptop'></div><div class='atitle'></div><div class='abody'></div><div class='row qrow2'></div>");
  card.dataset.qid = v.id; card.dataset.session = current || "";
  // Another assistant's conversation (agents.js) names that assistant.
  const who = typeof convAgent === "function" ? convAgent() : "claude";
  card.querySelector(".ptop").textContent = who === "claude" ? t("act.title") : t("act.titleOther", { n: agentName(who) });
  card.querySelector(".atitle").textContent = v.title || v.name || "";
  const body = card.querySelector(".abody");
  if (v.command) { const c = el("pre", "cccmd", ""); c.textContent = "$ " + v.command; body.appendChild(c); }
  if (typeof v.new === "string" && typeof diffNode === "function") body.appendChild(diffNode(typeof v.old === "string" ? v.old : "", v.new));
  if (v.input && !v.command) { const i = el("pre", "", ""); i.textContent = v.input; body.appendChild(i); }
  const yes = el("button", "primary"); yes.type = "button"; yes.textContent = t("act.allow");
  const no = el("button", "ghost"); no.type = "button"; no.textContent = t("act.deny");
  yes.addEventListener("click", () => answerCard(card, { approve: true }));
  no.addEventListener("click", () => answerCard(card, { approve: false }));
  card.querySelector(".qrow2").append(yes, no, el("span", "hint", escHtml(t("act.orType"))));
  return card;
}

// A card was answered: settle it and say how.
function closeCard(text) {
  let v; try { v = JSON.parse(text); } catch { return; }
  const card = (sink || msgs).querySelector(`.qcard[data-qid="${CSS.escape(String(v.id))}"]`);
  let said;
  if (v.stopped) said = t("q.stopped");
  else if (v.typed) said = t("q.typed");
  else if (v.skipped) said = t("q.skipped");
  else if (v.act) said = t(v.approve ? "act.allowed" : "act.denied");
  else if ("approve" in v) said = v.approve ? t("plan.approved") + (v.feedback ? "：" + v.feedback : "") : t("plan.sentBack") + (v.feedback ? "：" + v.feedback : "");
  else said = t("q.answered") + Object.values(v.answers || {}).join("；");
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
// Cards nobody can answer any more (the turn ended without an answer).
function expireCards() {
  msgs.querySelectorAll(".qcard:not(.done)").forEach((c) => settle(c, t("q.expired"), "no"));
}

function renderCard(kind, text) {
  if (!turn) newTurn();
  turn.group = null; turn.streaming = null;
  const card = kind === "question" ? questionCard(text) : kind === "approve" ? approveCard(text) : planCard(text);
  if (card) add(card);
}

drawPlanChip();
