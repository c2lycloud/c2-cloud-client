// C2 Cloud: the subscription bought on the website, its invoices, and support tickets,
// as two settings tabs ("subscription", "support"). Everything comes from the server
// over the app's own connection; links the server sends (a renewal, an invoice) are
// opened at once and kept nowhere (app.js hands these events here before its log).
// Loaded after app.js and uses its helpers. Globals here start with sub/tk/billing.
let subState = null, subBusy = false, subNote = "", subNoteErr = false;
let tkList = null, tkThread = null, tkBusy = false, tkErr = "", tkNew = false;
let cqState = null, cqStale = false, cqPending = false, cqBusy = false, cqOp = "", cqTargetAllowed = null;
let cqErr = "", cqUnsupported = false, cqUnavailable = false, cqOldServer = false, cqNoReply = false;
let cqSeenProto2 = false, cqCanWrite = false, cqAuthUncertain = false, cqNeedsConfirmRead = false, cqConfirmRead = false, cqRendering = false;
let cqTimer = null, cqReqId = "", cqReqSeq = 0, cqEverAnswered = false;
let cqLocalGen = 1, cqReqConnKey = "", cqReqConnGen = 0, cqNegotiatedKey = "", cqNegotiatedGen = 0;
const tkDraft = { subject: "", text: "", reply: "" };

function billingOnline() {
  invoke("control", { msg: { t: "sub_get" } }).catch(() => {});
  invoke("control", { msg: { t: "ticket_list" } }).catch(() => {});
  cqOnOnline();
}
function billingOffline() {
  cqOnOffline();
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
function cqHasMicro(v) {
  return typeof v === "number" && Number.isSafeInteger(v);
}
function cqIsObj(v) {
  return !!v && typeof v === "object" && !Array.isArray(v);
}
function cqHasTime(sec) {
  return typeof sec === "number" && Number.isFinite(sec) && sec > 0;
}
function cqOptTime(v) {
  return v === undefined || v === null || (typeof v === "number" && Number.isFinite(v));
}
function cqOptStr(v) {
  return v === undefined || v === null || typeof v === "string";
}
function cqValidHold(h) {
  return cqIsObj(h)
    && cqOptTime(h.created_at)
    && cqOptStr(h.reference)
    && cqHasMicro(h.amount) && h.amount >= 0
    && cqHasMicro(h.spent) && h.spent >= 0;
}
function cqValidLine(l) {
  return cqIsObj(l)
    && cqOptTime(l.at)
    && cqOptStr(l.kind)
    && cqHasMicro(l.delta)
    && cqOptStr(l.model)
    && cqOptStr(l.note)
    && cqOptStr(l.reference);
}
function cqIsFrozen() {
  return typeof connSwitching !== "undefined" && !!connSwitching;
}
function cqAuthContext() {
  if (typeof authedConnGen === "number" || typeof authedConnKey === "string") {
    const key = typeof authedConnKey === "string" ? authedConnKey : "";
    const gen = typeof authedConnGen === "number" ? authedConnGen : 0;
    const activeKey = (typeof connProfileKey === "function" && typeof activeConn === "function")
      ? connProfileKey(activeConn()) : key;
    if (!online || cqIsFrozen() || !key || gen <= 0 || (activeKey && key !== activeKey)) {
      return { key: "", gen: 0 };
    }
    return { key, gen };
  }
  if (!online || cqIsFrozen()) return { key: "", gen: 0 };
  const key = (typeof prefs === "object" && prefs && prefs.active) ? String(prefs.active) : "default";
  return { key, gen: cqLocalGen };
}
function cqCanWriteNow(auth) {
  const a = auth || cqAuthContext();
  return !!(a.key && a.gen > 0 && cqCanWrite && cqNegotiatedKey === a.key && cqNegotiatedGen === a.gen);
}
function cqReqMatchesAuth(auth) {
  const a = auth || cqAuthContext();
  return !!(a.key && a.gen > 0 && cqReqConnKey === a.key && cqReqConnGen === a.gen);
}
function cqForget() {
  cqClearTimer();
  cqLocalGen += 1;
  cqState = null; cqStale = false; cqPending = false; cqBusy = false; cqOp = ""; cqTargetAllowed = null;
  cqErr = ""; cqUnsupported = false; cqUnavailable = false; cqOldServer = false; cqNoReply = false;
  cqSeenProto2 = false; cqCanWrite = false; cqAuthUncertain = false; cqNeedsConfirmRead = false; cqConfirmRead = false;
  cqReqId = ""; cqReqConnKey = ""; cqReqConnGen = 0; cqNegotiatedKey = ""; cqNegotiatedGen = 0; cqEverAnswered = false;
}
function cqMarkGetDowngradeUncertain() {
  cqClearTimer();
  cqReqId = ""; cqReqConnKey = ""; cqReqConnGen = 0;
  cqPending = false; cqBusy = false; cqOp = ""; cqTargetAllowed = null; cqConfirmRead = false;
  cqCanWrite = false;
  cqOldServer = false;
  cqNoReply = false;
  cqAuthUncertain = true;
  if (cqState) {
    if (cqState.closed === true || cqState.company_quota_unavailable === true) {
      cqState = null;
      cqStale = false;
    } else {
      cqStale = true;
    }
  }
  cqErr = t("cq.downgradeRetry");
  cqRedraw();
}
function cqFailOldServer() {
  // Never clear cqSeenProto2 within the same connection generation; once proto 2 has been
  // seen on this connection, a low-proto GET reply keeps uncertain/retryable state instead.
  if (cqSeenProto2) {
    cqMarkGetDowngradeUncertain();
    return;
  }
  cqClearTimer();
  cqReqId = ""; cqReqConnKey = ""; cqReqConnGen = 0;
  cqPending = false; cqBusy = false; cqOp = ""; cqTargetAllowed = null;
  cqState = null; cqStale = false; cqUnsupported = false; cqUnavailable = false; cqNoReply = false; cqOldServer = true;
  cqCanWrite = false; cqNegotiatedKey = ""; cqNegotiatedGen = 0;
  cqAuthUncertain = false; cqNeedsConfirmRead = false; cqConfirmRead = false;
  cqErr = "";
  cqRedraw();
}
function cqRedraw() {
  if (!cqRendering && settingsOpen && currentTab === "company_quota") renderSettings();
}
function cqResolvedAllowed(v) {
  if (!v || typeof v !== "object") return null;
  if (v.closed === true) return v.allowed === true ? null : false;
  if (typeof v.allowed === "boolean") return v.allowed;
  return null;
}
function cqIsUnavailableState() {
  return !!(cqUnavailable || (!cqStale && cqState && (cqState.closed === true || cqState.company_quota_unavailable === true)));
}
function cqMarkWriteUnknownAndReread(errMsg, dropCanWrite) {
  cqClearTimer();
  cqReqId = ""; cqReqConnKey = ""; cqReqConnGen = 0;
  cqPending = false; cqBusy = false; cqOp = ""; cqTargetAllowed = null; cqConfirmRead = false;
  // Same-ID downgrade revokes write capability until re-confirmed, without erasing
  // that this connection has already seen proto 2.
  if (dropCanWrite) cqCanWrite = false;
  cqAuthUncertain = true;
  cqErr = errMsg;
  const auth = cqAuthContext();
  if (auth.key && auth.gen > 0) {
    cqNeedsConfirmRead = false;
    cqRefresh({ keepErr: true, confirm: true });
  } else {
    cqNeedsConfirmRead = true;
    cqRedraw();
  }
}
function cqMarkConnectionChanged() {
  cqLocalGen += 1;
  const wasWrite = cqPending && cqOp === "set";
  const wasRead = cqPending && cqOp === "get";
  const wasConfirmRead = wasRead && cqConfirmRead;
  const hadState = !!(cqState || cqUnavailable || cqUnsupported || cqOldServer || cqAuthUncertain);
  const hadNegotiated = cqSeenProto2 || cqCanWrite;
  cqSeenProto2 = false;
  cqCanWrite = false;
  cqNegotiatedKey = "";
  cqNegotiatedGen = 0;
  cqConfirmRead = false;
  if (wasWrite) {
    cqClearTimer();
    cqReqId = ""; cqReqConnKey = ""; cqReqConnGen = 0;
    cqPending = false; cqBusy = false; cqOp = ""; cqTargetAllowed = null;
    cqAuthUncertain = true;
    cqNeedsConfirmRead = true;
    cqErr = t("cq.writeUnknown");
  } else if (wasRead) {
    cqClearTimer();
    cqReqId = ""; cqReqConnKey = ""; cqReqConnGen = 0;
    cqPending = false; cqBusy = false; cqOp = ""; cqTargetAllowed = null;
    if (wasConfirmRead) cqNeedsConfirmRead = true;
  }
  if (!wasWrite && !cqNeedsConfirmRead) {
    cqErr = "";
  }
  if (cqState) {
    if (cqState.closed === true || cqState.company_quota_unavailable === true) {
      cqState = null;
      cqStale = false;
    } else {
      cqStale = true;
    }
    cqAuthUncertain = true;
  } else if (cqUnavailable) {
    cqAuthUncertain = true;
  }
  cqUnavailable = false;
  cqUnsupported = false;
  cqOldServer = false;
  cqNoReply = false;
  return { wasWrite, wasRead, hadState, hadNegotiated };
}
function cqOnOffline() {
  const { wasWrite, wasRead, hadState, hadNegotiated } = cqMarkConnectionChanged();
  if (wasWrite || wasRead || hadState || hadNegotiated) cqRedraw();
}
function cqOnOnline() {
  cqMarkConnectionChanged();
  if (cqNeedsConfirmRead) {
    cqNeedsConfirmRead = false;
    cqRefresh({ keepErr: true, confirm: true });
    return;
  }
  if (settingsOpen && currentTab === "company_quota") {
    cqRefresh();
    return;
  }
  if (cqState || cqAuthUncertain) cqRedraw();
}
function cqRefresh(opts) {
  const keepErr = !!(opts && opts.keepErr);
  const silent = !!(opts && opts.silent);
  const confirm = !!(opts && opts.confirm);
  const auth = cqAuthContext();
  if (!auth.key || !auth.gen || cqBusy || cqPending) return;
  cqClearTimer();
  const reqId = cqNextReqId();
  cqReqId = reqId;
  cqReqConnKey = auth.key;
  cqReqConnGen = auth.gen;
  cqPending = true; cqBusy = false; cqOp = "get"; cqTargetAllowed = null; cqConfirmRead = confirm;
  if (!keepErr) cqErr = "";
  cqUnsupported = false; cqOldServer = false; cqNoReply = false;
  const initial = !cqEverAnswered && !cqState && !cqSeenProto2;
  if (!silent) cqRedraw();
  cqTimer = setTimeout(() => {
    if (cqReqId !== reqId || !cqReqMatchesAuth()) return;
    cqTimer = null;
    cqReqId = ""; cqReqConnKey = ""; cqReqConnGen = 0;
    cqPending = false; cqBusy = false; cqOp = ""; cqTargetAllowed = null; cqConfirmRead = false;
    cqNoReply = true;
    cqErr = t("cq.noAnswer");
    cqRedraw();
  }, initial ? 6000 : 10000);
  invoke("control", { msg: { t: "company_quota_get", request_id: reqId } }).catch((e) => {
    if (cqReqId !== reqId || !cqReqMatchesAuth()) return;
    cqClearTimer();
    cqReqId = ""; cqReqConnKey = ""; cqReqConnGen = 0;
    cqPending = false; cqBusy = false; cqOp = ""; cqTargetAllowed = null; cqConfirmRead = false;
    cqErr = serverText(String(e));
    cqRedraw();
  });
}
function cqSetAllowed(allowed) {
  const want = !!allowed;
  const auth = cqAuthContext();
  if (!auth.key || !auth.gen || cqBusy || cqPending || !cqCanWriteNow(auth)) return;
  if (want && (cqAuthUncertain || cqStale || cqIsUnavailableState())) return;
  cqClearTimer();
  const reqId = cqNextReqId();
  cqReqId = reqId;
  cqReqConnKey = auth.key;
  cqReqConnGen = auth.gen;
  cqPending = true; cqBusy = true; cqOp = "set"; cqTargetAllowed = want; cqConfirmRead = false;
  cqErr = ""; cqOldServer = false; cqNoReply = false;
  cqRedraw();
  cqTimer = setTimeout(() => {
    if (cqReqId !== reqId || !cqReqMatchesAuth()) return;
    cqTimer = null;
    cqMarkWriteUnknownAndReread(t("cq.writeUnknown"), false);
  }, 10000);
  invoke("control", { msg: { t: "company_quota_set", allowed: want, request_id: reqId } }).catch((e) => {
    if (cqReqId !== reqId || !cqReqMatchesAuth()) return;
    cqClearTimer();
    cqReqId = ""; cqReqConnKey = ""; cqReqConnGen = 0;
    cqPending = false; cqBusy = false; cqOp = ""; cqTargetAllowed = null; cqConfirmRead = false;
    cqErr = serverText(String(e));
    cqRedraw();
  });
}
function cqHandleLowProto(rid) {
  if (!rid) {
    // Only a fresh connection's initial probe GET (never saw proto 2 and not a confirm reread)
    // may classify a no-ID low-proto reply as an old server.
    if (cqOp === "get" && !cqSeenProto2 && !cqConfirmRead) {
      cqFailOldServer();
    }
    return;
  }
  // rid === cqReqId here (foreign IDs were already filtered out).
  if (cqOp === "set") {
    cqMarkWriteUnknownAndReread(t("cq.writeUnknown"), true);
    return;
  }
  if (cqSeenProto2) {
    // Already negotiated proto 2 in this connection generation: pause writes and retain
    // uncertain/retryable state without erasing history or showing the upgrade banner.
    cqMarkGetDowngradeUncertain();
    return;
  }
  cqFailOldServer();
}
// Require proto >= 2 (R-103) and correlate replies strictly by our active non-empty request_id,
// authenticated profile key, and connection generation
// (missing, null, and "" all normalize to null, matching c2ly-protocol's Option<String>).
// Foreign IDs and mismatched profile/generation replies are ignored first regardless of proto;
// no-ID packets never terminate writes, confirm rereads, or connections that already saw proto 2;
// same-ID proto < 2 during SET marks result unknown, pauses writes (keeping cqSeenProto2), and re-reads;
// same-ID proto < 2 during GET after proto 2 was seen pauses writes and retains uncertain/retryable state.
function onCompanyQuota(text) {
  let v = null;
  try { v = JSON.parse(text); } catch {}
  if (!v || typeof v !== "object" || Array.isArray(v)) return;
  if (!cqPending || !cqReqId) return;
  const auth = cqAuthContext();
  if (!cqReqMatchesAuth(auth)) return;
  const rid = cqReplyReqId(v);
  if (rid && rid !== cqReqId) return;
  if (cqProto(v) < 2) {
    cqHandleLowProto(rid);
    return;
  }
  if (!rid) return;

  const op = cqOp;
  const target = cqTargetAllowed;
  const resolved = cqResolvedAllowed(v);
  if (op === "set") {
    const conflict = (target === true && (resolved !== true || v.closed === true || v.company_quota_unavailable === true))
      || (target === false && resolved !== false);
    if (conflict) {
      cqSeenProto2 = true; cqCanWrite = true; cqNegotiatedKey = auth.key; cqNegotiatedGen = auth.gen;
      cqEverAnswered = true; cqOldServer = false; cqNoReply = false;
      cqMarkWriteUnknownAndReread(t("cq.stateConflict"), false);
      return;
    }
  }

  cqClearTimer();
  cqReqId = ""; cqReqConnKey = ""; cqReqConnGen = 0;
  cqPending = false; cqBusy = false; cqOp = ""; cqTargetAllowed = null; cqConfirmRead = false;
  cqSeenProto2 = true; cqCanWrite = true; cqNegotiatedKey = auth.key; cqNegotiatedGen = auth.gen;
  cqEverAnswered = true;
  cqOldServer = false; cqNoReply = false;
  cqErr = "";

  if (v.enabled === false) {
    cqState = null;
    cqStale = false;
    cqUnsupported = true;
    cqUnavailable = false;
    cqAuthUncertain = false;
    cqNeedsConfirmRead = false;
    cqRedraw();
    return;
  }

  cqUnsupported = false;
  cqUnavailable = v.closed === true || v.company_quota_unavailable === true;
  cqState = v;
  cqStale = false;
  if (resolved !== null) {
    cqAuthUncertain = false;
    cqNeedsConfirmRead = false;
  } else {
    cqAuthUncertain = true;
  }
  cqRedraw();
}
function onCompanyQuotaError(text) {
  let v = null;
  try { v = JSON.parse(text); } catch {}
  if (!v || typeof v !== "object" || Array.isArray(v)) return;
  if (!cqPending || !cqReqId) return;
  const auth = cqAuthContext();
  if (!cqReqMatchesAuth(auth)) return;
  const rid = cqReplyReqId(v);
  if (rid && rid !== cqReqId) return;
  if (cqProto(v) < 2) {
    cqHandleLowProto(rid);
    return;
  }
  if (!rid) return;

  cqClearTimer();
  cqReqId = ""; cqReqConnKey = ""; cqReqConnGen = 0;
  cqPending = false; cqBusy = false; cqOp = ""; cqTargetAllowed = null; cqConfirmRead = false;
  cqSeenProto2 = true; cqCanWrite = true; cqNegotiatedKey = auth.key; cqNegotiatedGen = auth.gen;
  cqEverAnswered = true;
  cqOldServer = false; cqNoReply = false;

  const msg = typeof v.message === "string" ? v.message : "";
  if (v.company_quota_unavailable === true || v.unavailable === true || /unavailable|temporarily|disabled/i.test(msg)) {
    cqUnavailable = true;
    cqUnsupported = false;
    cqErr = "";
  } else if (/not enabled|not supported|unsupported/i.test(msg)) {
    cqState = null;
    cqStale = false;
    cqUnsupported = true;
    cqUnavailable = false;
    cqAuthUncertain = false;
    cqNeedsConfirmRead = false;
    cqErr = "";
  } else {
    cqErr = serverText(msg || t("cq.noAnswer"));
  }
  cqRedraw();
}
function cqEuro(micro, signed) {
  if (!cqHasMicro(micro)) return "—";
  const n = micro;
  const sign = n < 0 ? "-" : (signed && n > 0 ? "+" : "");
  const abs = Math.abs(n);
  const euros = Math.floor(abs / 1000000);
  const frac = String(abs % 1000000).padStart(6, "0").replace(/0+$/, "");
  const dec = frac.length < 2 ? frac.padEnd(2, "0") : frac;
  return `${sign}${euros}.${dec} €`;
}
function cqTime(sec) {
  if (!cqHasTime(sec)) return "—";
  const d = new Date(sec * 1000);
  return Number.isNaN(d.getTime()) ? "—" : d.toLocaleString(locale(), { year: "numeric", month: "2-digit", day: "2-digit", hour: "2-digit", minute: "2-digit" });
}
function cqKind(kind) {
  if (typeof kind !== "string" || !kind) return "—";
  if (["usage", "grant", "purchase", "monthly", "refund", "correction"].includes(kind)) return t("cq.kind." + kind);
  return kind;
}
function cqCell(tag, text, cls) {
  const c = el(tag, cls || "", "");
  c.textContent = text;
  return c;
}

function cqSwitchRow(resolvedAllowed, disableEnable) {
  const ctl = el("div", "cqctl", "");
  const auth = cqAuthContext();
  const canWrite = cqCanWriteNow(auth);
  const frozen = cqIsFrozen() || !auth.key || !auth.gen;
  const uncertain = cqAuthUncertain || cqStale || resolvedAllowed === null;
  if (uncertain) {
    const badge = el("span", "hint status-warn", "");
    badge.textContent = cqBusy ? t("set.saving") : t("cq.authPending");
    const offBtn = el("button", "ghost small", "");
    offBtn.type = "button";
    offBtn.dataset.cqAction = "turn-off";
    offBtn.textContent = t("cq.turnOff");
    offBtn.disabled = frozen || cqBusy || cqPending || !canWrite;
    offBtn.addEventListener("click", () => cqSetAllowed(false));
    ctl.append(badge, offBtn);
    return row(t("cq.allow"), t("cq.allowPendingD"), ctl);
  }
  const allowed = resolvedAllowed === true;
  const badge = el("span", "hint" + (allowed ? " status-ok" : ""), "");
  badge.textContent = cqBusy ? t("set.saving") : t(allowed ? "cq.allowedOn" : "cq.allowedOff");
  const sw = check(allowed, (v) => cqSetAllowed(v));
  sw.disabled = frozen || cqBusy || cqPending || !canWrite || (!allowed && !!disableEnable);
  ctl.append(badge, sw);
  return row(t("cq.allow"), t(allowed ? "cq.allowOnD" : "cq.allowOffD"), ctl);
}

function companyQuotaTab(p) {
  cqRendering = true;
  try {
    const auth = cqAuthContext();
    const ready = !!(auth.key && auth.gen > 0);
    if (ready && !cqPending && !cqBusy && !cqOldServer && !cqUnsupported && !cqNoReply && !cqErr) {
      if ((!cqState && !cqUnavailable) || (!cqSeenProto2 && (cqState || cqAuthUncertain || cqUnavailable))) {
        cqRefresh({ silent: true });
      }
    }
    const head = el("div", "cqhead", "");
    head.appendChild(heading("cq.title"));
    const ref = el("button", "ghost small", "");
    ref.type = "button"; ref.textContent = t("cq.refresh");
    ref.disabled = !ready || cqPending || cqBusy;
    ref.addEventListener("click", () => { cqRefresh(); });
    head.appendChild(ref);
    p.appendChild(head);

    if (cqErr) {
      const n = el("div", "note err", ""); n.textContent = cqErr; p.appendChild(n);
    }
    if (!cqState) {
      if (!ready) {
        if (cqAuthUncertain) p.appendChild(cqSwitchRow(null, true));
        p.appendChild(el("p", "hint", escHtml(t("cq.offline"))));
        return;
      }
      if (cqOldServer) { p.appendChild(el("p", "hint", escHtml(t("cq.oldServer")))); return; }
      if (cqUnsupported) { p.appendChild(el("p", "hint", escHtml(t("cq.notEnabled")))); return; }
      if (cqUnavailable) {
        p.appendChild(cqSwitchRow(null, true));
        p.appendChild(el("p", "hint", escHtml(t("cq.unavailable"))));
        return;
      }
      if (cqAuthUncertain) {
        p.appendChild(cqSwitchRow(null, true));
      }
      if (cqPending) { p.appendChild(el("p", "hint", escHtml(t("cq.loading")))); return; }
      if (cqNoReply && !cqErr) { p.appendChild(el("p", "hint", escHtml(t("cq.noAnswer")))); return; }
      return;
    }

    const s = cqState;
    if (!cqStale && (s.enabled === false || cqUnsupported)) {
      p.appendChild(el("p", "hint", escHtml(t("cq.notEnabled"))));
      return;
    }
    const resolved = cqStale ? null : cqResolvedAllowed(s);
    const isClosed = !cqStale && s.closed === true;
    const isUnavailable = (!cqStale && (isClosed || s.company_quota_unavailable === true)) || cqUnavailable;
    if (isUnavailable) {
      p.appendChild(cqSwitchRow(resolved, true));
      p.appendChild(el("p", "hint", escHtml(t("cq.unavailable"))));
      return;
    }

    const hasBal = cqHasMicro(s.balance_micro);
    const hasAvail = cqHasMicro(s.available_micro);
    const hasHeld = cqHasMicro(s.held_micro);
    const hasRunning = cqHasMicro(s.running_held_micro);
    const hasUnknown = cqHasMicro(s.unknown_micro);
    const hasOwn = (k) => Object.prototype.hasOwnProperty.call(s, k);
    const hasSplitKeys = hasRunning || hasUnknown
      || hasOwn("running_held_micro") || hasOwn("unknown_micro")
      || hasOwn("running_held") || hasOwn("unknown");

    let runningMicro = null;
    let unknownMicro = null;
    let heldComplete = false;
    let totalHeldMicro = null;
    let heldConsistent = false;
    if (hasSplitKeys) {
      if (hasRunning) {
        runningMicro = s.running_held_micro;
      } else if (hasHeld && hasUnknown && !hasOwn("running_held_micro")) {
        const diff = s.held_micro - s.unknown_micro;
        if (cqHasMicro(diff) && diff >= 0) runningMicro = diff;
      }
      unknownMicro = hasUnknown ? s.unknown_micro : null;
      const heldKeyOk = !hasOwn("held_micro") || hasHeld;
      heldComplete = runningMicro !== null && unknownMicro !== null && heldKeyOk;
      if (heldComplete) {
        const splitSum = runningMicro + unknownMicro;
        const sumOk = cqHasMicro(splitSum) && runningMicro >= 0 && unknownMicro >= 0;
        heldConsistent = sumOk && (!hasHeld || s.held_micro === splitSum);
        totalHeldMicro = hasHeld ? s.held_micro : (sumOk ? splitSum : null);
      }
    } else {
      heldComplete = hasHeld;
      totalHeldMicro = hasHeld ? s.held_micro : null;
      heldConsistent = hasHeld && s.held_micro >= 0;
    }

    const hasHolds = Array.isArray(s.holds);
    const hasLines = Array.isArray(s.lines);
    const holds = hasHolds ? s.holds : [];
    const lines = hasLines ? s.lines : [];
    const holdsValid = holds.every(cqValidHold);
    const linesValid = lines.every(cqValidLine);
    const expectedAvail = (hasBal && totalHeldMicro !== null) ? (s.balance_micro - totalHeldMicro) : null;
    const availConsistent = hasAvail && expectedAvail !== null && cqHasMicro(expectedAvail) && s.available_micro === expectedAvail;
    const amountsConsistent = heldConsistent && availConsistent && holdsValid && linesValid;
    const snapshotComplete = hasBal && hasAvail && heldComplete && hasHolds && hasLines;

    if (cqStale) {
      if (!online) p.appendChild(el("p", "hint", escHtml(t("cq.offline"))));
      p.appendChild(el("p", "hint status-warn", escHtml(t("cq.staleData"))));
    }
    if (!snapshotComplete) {
      p.appendChild(el("p", "hint", escHtml(t("cq.incompleteData"))));
    } else if (!amountsConsistent) {
      p.appendChild(el("p", "hint status-warn", escHtml(t("cq.inconsistentData"))));
    } else if (!cqStale) {
      const emptyAccount = s.balance_micro === 0 && s.available_micro === 0 && totalHeldMicro === 0
        && (!hasSplitKeys || (runningMicro === 0 && unknownMicro === 0))
        && !holds.length && !lines.length;
      if (emptyAccount) {
        p.appendChild(el("p", "hint", escHtml(t("cq.emptyNotice"))));
      } else if (s.balance_micro <= 0 && totalHeldMicro === 0) {
        p.appendChild(el("p", "hint", escHtml(t("cq.zeroBalance"))));
      }
    }

    p.appendChild(cqSwitchRow(resolved, false));

    const val = (txt, cls) => { const b = el("b", "cqval" + (cls ? " " + cls : ""), ""); b.textContent = txt; return b; };
    p.appendChild(row(t("cq.balance"), t("cq.balanceD"), val(hasBal ? cqEuro(s.balance_micro) : "—")));
    p.appendChild(row(t("cq.available"), t("cq.availableD"), val(hasAvail ? cqEuro(s.available_micro) : "—", hasAvail && s.available_micro > 0 ? "status-ok" : "")));
    if (hasSplitKeys) {
      p.appendChild(row(
        t("cq.runningHeld"),
        holds.length ? t("cq.runningHeldCount", { n: holds.length }) : t("cq.runningHeldD"),
        val(runningMicro !== null ? cqEuro(runningMicro) : "—"),
      ));
      p.appendChild(row(
        t("cq.unknown"),
        t("cq.unknownD"),
        val(unknownMicro !== null ? cqEuro(unknownMicro) : "—", unknownMicro !== null && unknownMicro > 0 ? "status-warn" : ""),
      ));
    } else {
      p.appendChild(row(t("cq.held"), t("cq.heldD"), val(hasHeld ? cqEuro(s.held_micro) : "—")));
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
        if (!cqValidHold(h)) {
          tr.append(
            cqCell("td", "—", "cqtime"),
            cqCell("td", "—", "cqmodel"),
            cqCell("td", "—", "num"),
            cqCell("td", "—", "num"),
          );
        } else {
          tr.append(
            cqCell("td", cqTime(h.created_at), "cqtime"),
            cqCell("td", h.reference || "—", "cqmodel"),
            cqCell("td", cqEuro(h.amount), "num"),
            cqCell("td", cqEuro(h.spent), "num"),
          );
        }
        tbl.appendChild(tr);
      }
      wrap.appendChild(tbl);
      p.appendChild(wrap);
    }

    p.appendChild(heading("cq.lines"));
    if (!hasLines) {
      p.appendChild(el("p", "hint", escHtml("—")));
      return;
    }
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
      if (!cqValidLine(l)) {
        tr.append(
          cqCell("td", "—", "cqtime"),
          cqCell("td", "—"),
          cqCell("td", "—", "num"),
          cqCell("td", "—", "cqmodel"),
          cqCell("td", "—", "cqnote"),
        );
      } else {
        const noteText = l.note ? l.note : (l.reference ? l.reference : "—");
        const noteTd = cqCell("td", noteText, "cqnote");
        if (l.note && l.reference) noteTd.title = l.reference;
        tr.append(
          cqCell("td", cqTime(l.at), "cqtime"),
          cqCell("td", cqKind(l.kind)),
          cqCell("td", cqEuro(l.delta, true), "num" + (l.delta > 0 ? " status-ok" : "")),
          cqCell("td", l.model || "—", "cqmodel"),
          noteTd,
        );
      }
      tbl.appendChild(tr);
    }
    wrap.appendChild(tbl);
    p.appendChild(wrap);
  } finally {
    cqRendering = false;
  }
}
