// C2 Cloud: the subscription bought on the website, its invoices, and support tickets,
// as two settings tabs ("subscription", "support"). Everything comes from the server
// over the app's own connection; links the server sends (a renewal, an invoice) are
// opened at once and kept nowhere (app.js hands these events here before its log).
// Loaded after app.js and uses its helpers. Globals here start with sub/tk/billing.
let subState = null, subBusy = false, subNote = "", subNoteErr = false;
let tkList = null, tkThread = null, tkBusy = false, tkErr = "", tkNew = false;
const tkDraft = { subject: "", text: "", reply: "" };

function billingOnline() {
  invoke("control", { msg: { t: "sub_get" } }).catch(() => {});
  invoke("control", { msg: { t: "ticket_list" } }).catch(() => {});
}
/** The answer was to come over a line that is gone. What was written stays; whether it arrived shows
 *  in the list, which is asked for again on the new line. */
function billingCut(why) {
  const was = tkBusy; subBusy = tkBusy = tkNew = false;
  if (was && why) { tkErr = why; billingRedraw("support"); }
}
// Another account: nothing of the one before stays on screen.
function billingForget() {
  subState = null; subBusy = false; subNote = ""; subNoteErr = false;
  tkList = null; tkThread = null; tkBusy = false; tkErr = ""; tkDraft.subject = tkDraft.text = tkDraft.reply = "";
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
    const when = (o.paid_at ? dayText(o.paid_at) : "") + (o.test ? " · TEST" : "") + (o.state === "held" ? " · " + t("sub.held") : o.state === "review" ? " · " + t("sub.review") : o.state === "refunded" ? " · " + t("sub.refunded") : o.end ? " · " + t("sub.until", { d: dayText(o.end) }) : "");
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
