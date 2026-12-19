// C2 Cloud: the subscription bought on the website, its invoices, and support tickets,
// as two settings tabs ("subscription", "support"). Everything comes from the server
// over the app's own connection; links the server sends (a renewal, an invoice) are
// opened at once and kept nowhere (app.js hands these events here before its log).
// Loaded after app.js and uses its helpers. Globals here start with sub/tk/billing.
let subState = null, subBusy = false, subNote = "", subNoteErr = false;
let tkList = null, tkThread = null, tkBusy = false, tkErr = "", tkNew = false;
let cqState = null, cqPending = false, cqBusy = false, cqErr = "", cqUnsupported = false, cqOldServer = false, cqTimer = null;
let cqReqId = "", cqReqSeq = 0, cqEverAnswered = false;
const tkDraft = { subject: "", text: "", reply: "" };

function billingOnline() {
  invoke("control", { msg: { t: "sub_get" } }).catch(() => {});
  invoke("control", { msg: { t: "ticket_list" } }).catch(() => {});
  if (settingsOpen && currentTab === "company_quota") cqRefresh();
}
// Another account: nothing of the one before stays on screen.
function billingForget() {
  subState = null; subBusy = false; subNote = ""; subNoteErr = false;
  tkList = null; tkThread = null; tkBusy = false; tkErr = ""; tkDraft.subject = tkDraft.text = tkDraft.reply = "";
  cqForget();
  billingNav();
}
function tkUnread() { return ((tkList && tkList.tickets) || []).reduce((n, x) => n + (x.unread || 0), 0); }
// The two tabs show only where they mean something; the support tab carries the
// number of answers not read yet, and the settings button a dot.
function billingNav() {
  const b = (k) => E("snav").querySelector(`button[data-tab='${k}']`);
  const s = b("subscription"), u = b("support");
  if (s) s.hidden = !cloudOn() && !(subState && subState.expires_at);
  const n = tkUnread();
  if (u) { u.hidden = !(tkList && tkList.on); u.textContent = t("set.support") + (n ? ` (${n})` : ""); }
  E("opensettings").classList.toggle("dotted", n > 0);
}
function billingRedraw(tab) { billingNav(); if (settingsOpen && currentTab === tab) renderSettings(); }

// What the server answered; never logged (the renewal and invoice links are secrets).
function onBilling(kind, text) {
  let v = {}; try { v = JSON.parse(text); } catch {}
  switch (kind) {
    case "sub_state": subState = v; subBusy = false; return billingRedraw("subscription");
    case "sub_renew": case "inv_open":
      subBusy = false;
      invoke("open_url", { url: String(v.url || "") }).catch((e) => { subNote = String(e); subNoteErr = true; });
      subNote = t(kind === "sub_renew" ? "sub.opened" : "sub.invOpened"); subNoteErr = false;
      return billingRedraw("subscription");
    case "sub_error": subBusy = false; subNote = serverText(String(v.error || "")); subNoteErr = true; return billingRedraw("subscription");
    case "tk_list": tkList = v; return billingRedraw("support");
    case "tk_thread":
      tkBusy = false; tkErr = "";
      if (tkNew) { tkNew = false; tkDraft.subject = ""; tkDraft.text = ""; }
      if (!tkThread || tkThread.ticket.id !== v.ticket.id || v.msgs.length !== tkThread.msgs.length) tkDraft.reply = "";
      tkThread = v;
      invoke("control", { msg: { t: "ticket_list" } }).catch(() => {}); // the unread count
      return billingRedraw("support");
    case "tk_error": tkBusy = false; tkNew = false; tkErr = serverText(String(v.error || "")); return billingRedraw("support");
  }
}

const dayText = (sec) => new Date(sec * 1000).toLocaleDateString(locale(), { year: "numeric", month: "2-digit", day: "2-digit" });

function subscriptionTab(p) {
  p.appendChild(heading("sub.title"));
  if (!subState) {
    if (subNote) { const n = el("div", "note err", ""); n.textContent = subNote; p.appendChild(n); }
    p.appendChild(el("p", "hint", escHtml(t(online ? "sub.loading" : "cc.offline")))); if (online) billingOnline(); return;
  }
  const s = subState;
  const until = el("div", "", "");
  if (s.ends_on) {
    const b = el("b", "", ""); b.textContent = s.ends_on; until.appendChild(b);
    const d = el("span", "hint", ""); d.textContent = " · " + t(s.days_left > 0 ? "sub.left" : "sub.ended", { n: s.days_left }); until.appendChild(d);
  } else until.textContent = t("sub.noEnd");
  p.appendChild(row(t("sub.ends"), t("sub.endsD"), until));
  // The container's size, and an upgrade to a bigger one (a page with only those plans).
  if (s.plan) {
    const pl = s.plan, now = el("div", "", "");
    const b = el("b", "", ""); b.textContent = pl.name || pl.tier; now.appendChild(b);
    const d = el("span", "hint", ""); d.textContent = ` · ${pl.cpus} vCPU · ${pl.mem_gb} GB RAM · ${pl.disk_gb} GB`; now.appendChild(d);
    p.appendChild(row(t("sub.plan"), t("sub.planD", { fits: pl.fits }), now));
    if (s.can_upgrade) {
      const up = el("button", "", ""); up.type = "button"; up.textContent = subBusy ? t("sub.opening") : t("sub.upgrade");
      up.disabled = subBusy;
      up.addEventListener("click", () => { subBusy = true; subNote = ""; renderSettings(); invoke("control", { msg: { t: "sub_renew", lang: prefs.lang, up: true } }).catch((e) => onBilling("sub_error", JSON.stringify({ error: String(e) }))); });
      p.appendChild(row(t("sub.upgrade"), t("sub.upgradeD"), up));
    }
  }
  const renew = el("button", "primary", ""); renew.type = "button"; renew.textContent = subBusy ? t("sub.opening") : t("sub.renew");
  renew.disabled = subBusy || !s.can_renew;
  renew.addEventListener("click", () => { subBusy = true; subNote = ""; renderSettings(); invoke("control", { msg: { t: "sub_renew", lang: prefs.lang } }).catch((e) => onBilling("sub_error", JSON.stringify({ error: String(e) }))); });
  p.appendChild(row(t("sub.renew"), s.can_renew ? t("sub.renewD") : serverText(String(s.why_not || "")), renew));
  if (subNote) { const n = el("div", "note" + (subNoteErr ? " err" : ""), ""); n.textContent = subNote; p.appendChild(n); }
  // The administrator's button (its text from the console); the account is read once if not yet.
  if (account) askButton(p); else if (online) send({ t: "account_get" });

  p.appendChild(heading("sub.bought"));
  if (!s.orders.length) { p.appendChild(el("p", "hint", escHtml(t("sub.none")))); return; }
  for (const o of s.orders) {
    const what = `${o.plan} · ${t(o.months === 1 ? "sub.month1" : "sub.months", { n: o.months })} · ${o.price}`;
    const when = (o.paid_at ? dayText(o.paid_at) : "") + (o.test ? " · TEST" : "") + (o.state === "held" ? " · " + t("sub.held") : o.state === "review" ? " · " + t("sub.review") : o.end ? " · " + t("sub.until", { d: dayText(o.end) }) : "");
    let ctl = null;
    if (o.invoice) {
      ctl = el("button", "ghost small", ""); ctl.type = "button"; ctl.textContent = t("sub.invoice", { n: o.invoice });
      ctl.addEventListener("click", () => { subNote = ""; invoke("control", { msg: { t: "invoice_open", number: o.invoice } }).catch(() => {}); });
    }
    p.appendChild(row(what, when, ctl));
  }
  p.appendChild(el("p", "hint", escHtml(t("sub.cardsD"))));
}

function supportTab(p) {
  if (!tkList) {
    p.appendChild(heading("tk.title"));
    // Offline, the way to reach us without the app.
    p.appendChild(el("p", "hint", escHtml(online ? t("sub.loading") : t("tk.offline"))));
    if (online) billingOnline();
    return;
  }
  if (tkErr) { const n = el("div", "note err", ""); n.textContent = tkErr; p.appendChild(n); }
  if (tkThread) return tkThreadView(p);
  p.appendChild(heading("tk.title"));
  p.appendChild(el("p", "hint", escHtml(t("tk.hint"))));
  // A new ticket: a subject and a message.
  const form = el("div", "tkform", "");
  const subj = el("input", "", ""); subj.maxLength = 120; subj.placeholder = t("tk.subject"); subj.value = tkDraft.subject;
  subj.addEventListener("input", () => { tkDraft.subject = subj.value; });
  const text = el("textarea", "", ""); text.maxLength = 4000; text.rows = 5; text.placeholder = t("tk.textPh"); text.value = tkDraft.text;
  text.addEventListener("input", () => { tkDraft.text = text.value; });
  const go = el("button", "primary", ""); go.type = "button"; go.textContent = tkBusy ? t("tk.sending") : t("tk.send"); go.disabled = tkBusy;
  go.addEventListener("click", () => {
    if (!tkDraft.subject.trim() || !tkDraft.text.trim()) { tkErr = t("tk.empty"); return renderSettings(); }
    tkBusy = true; tkErr = ""; renderSettings();
    // The draft stays until the server says it has the ticket (a refusal keeps it).
    tkNew = true;
    invoke("control", { msg: { t: "ticket_new", subject: tkDraft.subject, text: tkDraft.text } }).catch((e) => onBilling("tk_error", JSON.stringify({ error: String(e) })));
    setTimeout(() => { if (tkBusy && tkNew) { tkBusy = false; tkNew = false; tkErr = t("tk.noAnswer"); billingRedraw("support"); } }, 20000);
  });
  form.append(subj, text, go);
  p.appendChild(form);
  p.appendChild(heading("tk.mine"));
  if (!tkList.tickets.length) { p.appendChild(el("p", "hint", escHtml(t("tk.none")))); return; }
  for (const x of tkList.tickets) {
    const open = el("button", "ghost small", ""); open.type = "button"; open.textContent = t("tk.open");
    open.addEventListener("click", () => { tkErr = ""; invoke("control", { msg: { t: "ticket_get", ticket: x.id } }).catch(() => {}); });
    const r = row(`#${x.id} · ${x.subject}`, t(x.state === "closed" ? "tk.closed" : x.last_by === "support" ? "tk.answered" : "tk.waiting") + " · " + dayText(x.updated_at) + (x.unread ? " · " + t("tk.new", { n: x.unread }) : ""), open);
    if (x.unread) r.classList.add("unread");
    p.appendChild(r);
  }
}

function tkThreadView(p) {
  const tk = tkThread.ticket;
  const back = el("button", "ghost small", ""); back.type = "button"; back.textContent = t("tk.back");
  back.addEventListener("click", () => { tkThread = null; tkErr = ""; renderSettings(); });
  p.appendChild(back);
  const h = el("h2", "", ""); h.textContent = `#${tk.id} · ${tk.subject}`; p.appendChild(h);
  const box = el("div", "tkthread", "");
  for (const m of tkThread.msgs) {
    const b = el("div", "tkmsg " + (m.by === "support" ? "them" : "me"), "<small></small><div></div>");
    b.querySelector("small").textContent = t(m.by === "support" ? "tk.support" : "tk.me") + " · " + new Date(m.at * 1000).toLocaleString(locale());
    b.querySelector("div").textContent = m.text;
    box.appendChild(b);
  }
  p.appendChild(box);
  if (tk.state === "closed") { p.appendChild(el("p", "hint", escHtml(t("tk.closedD")))); return; }
  const text = el("textarea", "", ""); text.maxLength = 4000; text.rows = 4; text.placeholder = t("tk.replyPh"); text.value = tkDraft.reply;
  text.addEventListener("input", () => { tkDraft.reply = text.value; });
  const send = el("button", "primary", ""); send.type = "button"; send.textContent = tkBusy ? t("tk.sending") : t("tk.reply"); send.disabled = tkBusy;
  send.addEventListener("click", () => {
    if (!tkDraft.reply.trim()) return;
    tkBusy = true; tkErr = ""; renderSettings();
    invoke("control", { msg: { t: "ticket_reply", ticket: tk.id, text: tkDraft.reply } }).catch((e) => onBilling("tk_error", JSON.stringify({ error: String(e) })));
  });
  const close = el("button", "ghost", ""); close.type = "button"; close.textContent = t("tk.close");
  close.addEventListener("click", async () => {
    if (!(await askConfirm(t("tk.closeAsk"), t("tk.close")))) return;
    invoke("control", { msg: { t: "ticket_close", ticket: tk.id } }).catch(() => {});
  });
  const acts = el("div", "tkacts", ""); acts.append(close, send);
  p.append(text, acts);
}

// ---- company quota (V2-604 3b) -------------------------------------------------------
// The customer's own company quota: read-only balance, available credit, active holds,
// recent statement lines, and their own "allow company quota" switch.
function cqClearTimer() {
  if (cqTimer) { clearTimeout(cqTimer); cqTimer = null; }
}
function cqNextReqId() {
  cqReqSeq += 1;
  return "cq-" + Date.now().toString(36) + "-" + cqReqSeq;
}
function cqReplyReqId(v) {
  return (v && typeof v.request_id === "string" && v.request_id) ? v.request_id : null;
}
function cqProto(v) {
  return (v && typeof v.proto === "number" && Number.isFinite(v.proto)) ? v.proto : 0;
}
function cqHasNum(v) {
  return typeof v === "number" && Number.isFinite(v);
}
function cqForget() {
  cqClearTimer();
  cqState = null; cqPending = false; cqBusy = false; cqErr = ""; cqUnsupported = false; cqOldServer = false;
  cqReqId = ""; cqEverAnswered = false;
}
function cqFailOldServer() {
  cqClearTimer();
  cqReqId = "";
  cqPending = false; cqBusy = false;
  cqState = null; cqUnsupported = false; cqOldServer = true;
  cqErr = "";
  cqRedraw();
}
function cqRedraw() {
  if (settingsOpen && currentTab === "company_quota") renderSettings();
}
function cqRefresh() {
  if (!online || cqBusy) return;
  cqClearTimer();
  const reqId = cqNextReqId();
  cqReqId = reqId;
  cqPending = true; cqBusy = false; cqErr = ""; cqUnsupported = false; cqOldServer = false;
  const initial = !cqEverAnswered && !cqState;
  cqTimer = setTimeout(() => {
    if (cqReqId !== reqId) return;
    cqTimer = null;
    cqReqId = "";
    cqPending = false; cqBusy = false;
    if (!cqEverAnswered && !cqState) { cqUnsupported = true; cqErr = ""; } else { cqErr = t("cq.noAnswer"); }
    cqRedraw();
  }, initial ? 6000 : 10000);
  invoke("control", { msg: { t: "company_quota_get", request_id: reqId } }).catch((e) => {
    if (cqReqId !== reqId) return;
    cqClearTimer();
    cqReqId = "";
    cqPending = false; cqBusy = false;
    cqErr = serverText(String(e));
    cqRedraw();
  });
}
function cqSetAllowed(allowed) {
  if (!online || cqBusy) return;
  cqClearTimer();
  const reqId = cqNextReqId();
  cqReqId = reqId;
  cqPending = true; cqBusy = true; cqErr = ""; cqOldServer = false;
  cqRedraw();
  cqTimer = setTimeout(() => {
    if (cqReqId !== reqId) return;
    cqTimer = null;
    cqReqId = "";
    cqPending = false; cqBusy = false;
    if (!cqEverAnswered && !cqState) { cqUnsupported = true; cqErr = ""; } else { cqErr = t("cq.noAnswer"); }
    cqRedraw();
  }, 10000);
  invoke("control", { msg: { t: "company_quota_set", allowed: !!allowed, request_id: reqId } }).catch((e) => {
    if (cqReqId !== reqId) return;
    cqClearTimer();
    cqReqId = "";
    cqPending = false; cqBusy = false;
    cqErr = serverText(String(e));
    cqRedraw();
  });
}
// Require proto >= 2 (R-103) and correlate replies strictly by our active non-empty request_id
// (missing, null, and "" all normalize to null, matching c2ly-protocol's Option<String>).
// While a request is waiting, any company_quota / company_quota_error reply without proto or
// with proto < 2 immediately ends waiting with cqOldServer instead of timing out.
function onCompanyQuota(text) {
  let v = null;
  try { v = JSON.parse(text); } catch {}
  if (!v || typeof v !== "object" || Array.isArray(v)) return;
  if (!cqPending || !cqReqId) return;
  if (cqProto(v) < 2) { cqFailOldServer(); return; }
  const rid = cqReplyReqId(v);
  if (!rid || rid !== cqReqId) return;
  cqClearTimer();
  cqReqId = "";
  cqPending = false; cqBusy = false; cqUnsupported = false; cqOldServer = false; cqEverAnswered = true;
  cqErr = "";
  cqState = v;
  cqRedraw();
}
function onCompanyQuotaError(text) {
  let v = null;
  try { v = JSON.parse(text); } catch {}
  if (!v || typeof v !== "object" || Array.isArray(v)) return;
  if (!cqPending || !cqReqId) return;
  if (cqProto(v) < 2) { cqFailOldServer(); return; }
  const rid = cqReplyReqId(v);
  if (!rid || rid !== cqReqId) return;
  cqClearTimer();
  cqReqId = "";
  cqPending = false; cqBusy = false; cqOldServer = false; cqEverAnswered = true;
  const msg = typeof v.message === "string" ? v.message : "";
  if (/not enabled|not supported|disabled/i.test(msg)) {
    cqState = null; cqUnsupported = true; cqErr = "";
  } else {
    cqErr = serverText(msg || t("cq.noAnswer"));
  }
  cqRedraw();
}
function cqEuro(micro, signed) {
  const raw = Number(micro);
  const n = Number.isFinite(raw) ? Math.trunc(raw) : 0;
  const sign = n < 0 ? "-" : (signed && n > 0 ? "+" : "");
  const abs = Math.abs(n);
  const euros = Math.floor(abs / 1000000);
  const frac = String(abs % 1000000).padStart(6, "0").replace(/0+$/, "");
  const dec = frac.length < 2 ? frac.padEnd(2, "0") : frac;
  return `${sign}${euros}.${dec} €`;
}
function cqTime(sec) {
  return sec ? new Date(sec * 1000).toLocaleString(locale(), { year: "numeric", month: "2-digit", day: "2-digit", hour: "2-digit", minute: "2-digit" }) : "—";
}
function cqKind(kind) {
  const k = String(kind || "");
  if (["usage", "grant", "purchase", "monthly", "refund", "correction"].includes(k)) return t("cq.kind." + k);
  return k || "—";
}
function cqCell(tag, text, cls) {
  const c = el(tag, cls || "", "");
  c.textContent = text;
  return c;
}

function cqSwitchRow(allowed) {
  const ctl = el("div", "cqctl", "");
  const badge = el("span", "hint" + (allowed ? " status-ok" : ""), "");
  badge.textContent = cqBusy ? t("set.saving") : t(allowed ? "cq.allowedOn" : "cq.allowedOff");
  const sw = check(allowed, (v) => cqSetAllowed(v));
  sw.disabled = cqBusy || !online;
  ctl.append(badge, sw);
  return row(t("cq.allow"), t(allowed ? "cq.allowOnD" : "cq.allowOffD"), ctl);
}

function companyQuotaTab(p) {
  if (!cqState && online && !cqUnsupported && !cqOldServer && !cqPending && !cqErr) cqRefresh();
  const head = el("div", "cqhead", "");
  head.appendChild(heading("cq.title"));
  const ref = el("button", "ghost small", "");
  ref.type = "button"; ref.textContent = t("cq.refresh");
  ref.disabled = !online || cqPending || cqBusy;
  ref.addEventListener("click", () => { cqRefresh(); renderSettings(); });
  head.appendChild(ref);
  p.appendChild(head);

  if (cqErr) {
    const n = el("div", "note err", ""); n.textContent = cqErr; p.appendChild(n);
  }
  if (!cqState) {
    if (!online) { p.appendChild(el("p", "hint", escHtml(t("cq.offline")))); return; }
    if (cqOldServer) { p.appendChild(el("p", "hint", escHtml(t("cq.oldServer")))); return; }
    if (cqUnsupported) { p.appendChild(el("p", "hint", escHtml(t("cq.notEnabled")))); return; }
    if (cqPending) p.appendChild(el("p", "hint", escHtml(t("cq.loading"))));
    return;
  }

  const s = cqState;
  if (s.enabled === false) {
    p.appendChild(el("p", "hint", escHtml(t("cq.notEnabled"))));
    return;
  }
  const isClosed = s.closed === true;
  if (isClosed || s.company_quota_unavailable === true) {
    p.appendChild(cqSwitchRow(isClosed ? false : s.allowed !== false));
    p.appendChild(el("p", "hint", escHtml(t("cq.unavailable"))));
    return;
  }
  const balMicro = cqHasNum(s.balance_micro) ? s.balance_micro : 0;
  const availMicro = cqHasNum(s.available_micro) ? s.available_micro : 0;
  const hasHeld = cqHasNum(s.held_micro);
  const hasRunning = cqHasNum(s.running_held_micro);
  const hasUnknown = cqHasNum(s.unknown_micro);
  const heldMicro = hasHeld ? s.held_micro : 0;
  const runningMicro = hasRunning
    ? s.running_held_micro
    : (hasUnknown && hasHeld ? Math.max(0, s.held_micro - s.unknown_micro) : null);
  const unknownMicro = hasUnknown ? s.unknown_micro : null;
  const totalHeldMicro = (hasRunning && hasUnknown)
    ? (s.running_held_micro + s.unknown_micro)
    : (hasHeld ? s.held_micro : ((hasRunning ? s.running_held_micro : 0) + (hasUnknown ? s.unknown_micro : 0)));
  const holds = Array.isArray(s.holds) ? s.holds : [];
  const lines = Array.isArray(s.lines) ? s.lines : [];
  const balText = cqHasNum(s.balance_micro) ? cqEuro(s.balance_micro) : (typeof s.balance === "string" && s.balance ? s.balance : cqEuro(0));
  const availText = cqHasNum(s.available_micro) ? cqEuro(s.available_micro) : (typeof s.available === "string" && s.available ? s.available : cqEuro(0));
  const emptyAccount = balMicro === 0 && availMicro === 0 && totalHeldMicro === 0 && !holds.length && !lines.length;

  if (emptyAccount) {
    p.appendChild(el("p", "hint", escHtml(t("cq.emptyNotice"))));
  } else if (balMicro <= 0 && totalHeldMicro === 0) {
    p.appendChild(el("p", "hint", escHtml(t("cq.zeroBalance"))));
  }

  p.appendChild(cqSwitchRow(s.allowed !== false));

  const val = (txt, cls) => { const b = el("b", "cqval" + (cls ? " " + cls : ""), ""); b.textContent = txt; return b; };
  p.appendChild(row(t("cq.balance"), t("cq.balanceD"), val(balText)));
  p.appendChild(row(t("cq.available"), t("cq.availableD"), val(availText, availMicro > 0 ? "status-ok" : "")));
  if (runningMicro !== null || unknownMicro !== null) {
    if (runningMicro !== null) {
      p.appendChild(row(
        t("cq.runningHeld"),
        holds.length ? t("cq.runningHeldCount", { n: holds.length }) : t("cq.runningHeldD"),
        val(cqEuro(runningMicro)),
      ));
    }
    if (unknownMicro !== null) {
      p.appendChild(row(
        t("cq.unknown"),
        t("cq.unknownD"),
        val(cqEuro(unknownMicro), unknownMicro > 0 ? "status-warn" : ""),
      ));
    }
  } else {
    const heldText = hasHeld ? cqEuro(heldMicro) : (typeof s.held === "string" && s.held ? s.held : cqEuro(0));
    p.appendChild(row(t("cq.held"), t("cq.heldD"), val(heldText)));
  }

  if (holds.length) {
    p.appendChild(heading("cq.holds"));
    const wrap = el("div", "cqwrap", "");
    const tbl = el("table", "usage cqtable", "");
    const hr = el("tr", "", "");
    hr.append(
      cqCell("th", t("cq.colTime")),
      cqCell("th", t("cq.holdRef")),
      cqCell("th", t("cq.holdAmount"), "num"),
      cqCell("th", t("cq.holdSpent"), "num"),
    );
    tbl.appendChild(hr);
    for (const h of holds) {
      const tr = el("tr", "", "");
      tr.append(
        cqCell("td", cqTime(h.created_at), "cqtime"),
        cqCell("td", String(h.reference || "—"), "cqmodel"),
        cqCell("td", cqEuro(h.amount), "num"),
        cqCell("td", cqEuro(h.spent), "num"),
      );
      tbl.appendChild(tr);
    }
    wrap.appendChild(tbl);
    p.appendChild(wrap);
  }

  p.appendChild(heading("cq.lines"));
  if (!lines.length) {
    p.appendChild(el("p", "hint", escHtml(t("cq.noLines"))));
    return;
  }
  const wrap = el("div", "cqwrap", "");
  const tbl = el("table", "usage cqtable", "");
  const hr = el("tr", "", "");
  hr.append(
    cqCell("th", t("cq.colTime")),
    cqCell("th", t("cq.colKind")),
    cqCell("th", t("cq.colAmount"), "num"),
    cqCell("th", t("cq.colModel")),
    cqCell("th", t("cq.colNote")),
  );
  tbl.appendChild(hr);
  for (const l of lines) {
    const tr = el("tr", "", "");
    const delta = Number(l.delta) || 0;
    const noteText = l.note ? String(l.note) : (l.reference ? String(l.reference) : "—");
    const noteTd = cqCell("td", noteText, "cqnote");
    if (l.note && l.reference) noteTd.title = String(l.reference);
    tr.append(
      cqCell("td", cqTime(l.at), "cqtime"),
      cqCell("td", cqKind(l.kind)),
      cqCell("td", cqEuro(delta, true), "num" + (delta > 0 ? " status-ok" : "")),
      cqCell("td", String(l.model || "—"), "cqmodel"),
      noteTd,
    );
    tbl.appendChild(tr);
  }
  wrap.appendChild(tbl);
  p.appendChild(wrap);
}
