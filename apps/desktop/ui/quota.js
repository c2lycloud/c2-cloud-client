// The company quota: when the customer's own subscription is used up, one waiting step of the
// coordinator may go on at a price, if the customer presses the button for that very step. Here:
// the card that asks, above the message box, and the settings tab with the balance, the limits and
// what was charged. The server decides and counts; nothing here is believed by it.
// Loaded after app.js and uses its helpers. Globals here start with cq.
let cqSnap = null; // what the server said last ({allowed, balance_micro, caps, offers, lines, …})
let cqFresh = false; // it was said over this line, after the last thing that was asked for
let cqAsk = null; // the one request on its way: {id, op: "get" | "set" | "accept" | "decline", offer, allowed, timer}
let cqMore = false; // a card was announced meanwhile: ask again
let cqNote = "", cqLate = null; // what was said last, in their words; the next look by itself
let cqWhat = ""; // what that is about: "press" (what became of one), "unsure" (that is not known), "get" (only the looking failed)
let cqEnds = null; // when the next question of another conversation runs out
let cqHere = null, cqFade = null; // the conversation whose card that is about, though the card be gone; when it goes
const cqFrom = new Map(); // offer id -> the conversation that waits
const CQ_WAIT_MS = 10000;

const cqMicro = (v) => Number.isSafeInteger(v);
const cqTime = (v) => Number.isSafeInteger(v) && v > 0;
function cqOfferOk(o) {
  return !!o && typeof o === "object" && /^[a-f0-9]{32}$/i.test(o.offer_id) && cqTime(o.expires_at)
    && [o.step, o.agent, o.model].every((x) => typeof x === "string" && x) && !!o.price
    && [o.price.input_per_m, o.price.output_per_m, o.price.cache_read_per_m, o.max_hold_micro, o.available_micro].every((x) => cqMicro(x) && x >= 0);
}
/** The whole answer makes sense, or none of it is shown. */
function cqSnapOk(v) {
  return v.proto === 2 && typeof v.allowed === "boolean" && [v.balance_micro, v.available_micro, v.held_micro].every(cqMicro)
    && v.balance_micro - v.held_micro === v.available_micro && Array.isArray(v.lines) && v.lines.every((l) => l && cqMicro(l.delta))
    && Array.isArray(v.offers) && v.offers.every(cqOfferOk);
}
const cqEmpty = (s) => !s.balance_micro && !s.held_micro && !s.lines.length && !s.offers.length;

// ---- asking, one thing at a time ----
function cqSend(op, more = {}) {
  // What decides is not left waiting for the line: it goes now, or the person presses again.
  if (!online || cqAsk || (op !== "get" && (!lineKnown || window.__C2_REMOTE))) return false;
  clearTimeout(cqLate); cqLate = null;
  const ask = cqAsk = { id: "cq-" + crypto.randomUUID(), op, ...more };
  if (op !== "get") { cqFresh = false; cqSay(""); cqHere = ask.offer ? { of: cqFrom.get(ask.offer) || current } : null; }
  ask.timer = setTimeout(() => { if (cqAsk === ask) cqLost(t("cq.noAnswer")); }, CQ_WAIT_MS);
  const msg = { t: "company_quota_" + op, request_id: ask.id };
  if (op === "set") msg.allowed = ask.allowed;
  if (ask.offer) msg.offer_id = ask.offer;
  invoke("control", { msg }).catch((e) => { if (cqAsk === ask) { cqEnd(); cqFresh = false; const why = serverText(String(e)); if (op === "get") cqSayGet(why); else cqSay(why); cqDraw(); } });
  cqDraw();
  return true;
}
/** Say it, until something else is said; with `ms`, for so long. */
function cqSay(text, ms, what = "press") {
  clearTimeout(cqFade); cqFade = null; cqNote = text; cqWhat = text ? what : "";
  if (!text) cqHere = null;
  else if (ms) cqFade = setTimeout(() => { cqSay(""); cqDraw(); }, ms);
}
const cqUnsure = () => cqSay(t("cq.unsure"), 0, "unsure");
/** Looking failed. What became of a press matters more: that stays. */
function cqSayGet(why) { if (!cqNote || cqWhat === "get") { cqSay(why, 0, "get"); cqHere = null; } }
/** Nothing more is to be read: what became of a press is still said for a while. */
function cqSayLast() { if (cqWhat === "get") cqSay(""); else if (cqNote && !cqFade) cqSay(cqNote, 15000, cqWhat); }
function cqEnd() { const ask = cqAsk; if (ask) clearTimeout(ask.timer); cqAsk = null; return ask; }
/** No word came. Whether a press got there shows in what the server says next: nothing is sent twice. */
function cqLost(why) {
  const ask = cqEnd();
  cqFresh = false;
  if (ask && ask.op !== "get") cqUnsure(); else cqSayGet(why);
  if (ask && ask.op !== "get" && online) { cqSend("get"); return; }
  cqDraw();
}
/** `text`: the server's answer. Only the one that was asked for counts. */
function onCompanyQuota(text, failed) {
  let v = null; try { v = JSON.parse(text); } catch {}
  if (!v || typeof v !== "object" || !cqAsk || v.request_id !== cqAsk.id) return;
  const ask = cqEnd();
  if (failed) {
    // It says no; what is so now is asked for, except when asking is what failed.
    cqFresh = false;
    if (ask.op === "get") {
      const why = String(v.message || "");
      // Not offered here: as if there were no such thing. Else it could not tell now.
      if (/disabled or unavailable|belongs to no employee|unknown variant/.test(why)) { cqSnap = null; cqSayLast(); }
      else { cqSayGet(serverText(why)); if (cqSnap || cqMore) cqLate = setTimeout(() => cqSend("get"), 15000); }
      cqDraw(); return;
    }
    cqSay(v.code && t("cq.no." + v.code) !== "cq.no." + v.code ? t("cq.no." + v.code) : serverText(String(v.message || "")));
    cqSend("get");
    return;
  }
  if (v.closed === true) { cqSnap = null; cqFresh = false; cqSayLast(); cqDraw(); return; }
  const wrong = !cqSnapOk(v) || (ask.op === "set" && v.allowed !== ask.allowed) || (ask.offer && v.offers.some((o) => o.offer_id === ask.offer));
  if (wrong) {
    cqFresh = false; if (ask.op !== "get") cqUnsure(); else cqSayGet(t("cq.unsure"));
    if (ask.op !== "get") { cqSend("get"); return; }
    if (cqSnap) cqLate = setTimeout(() => cqSend("get"), 15000);
    cqDraw(); return;
  }
  const before = new Set((cqSnap ? cqSnap.offers : []).map((o) => o.offer_id));
  cqSnap = v; cqFresh = true; cqSnap.at = Date.now();
  // What was said about the press stays long enough to be read, card or no card.
  if (ask.op === "accept") cqSay(t("cq.goesOn"), 8000);
  else if (cqWhat === "unsure") cqSay(t("cq.reread"), 15000);
  else if (cqWhat === "get") cqSay("");
  // Its time runs already: it gets no more, and it is not left standing under a new question.
  else if (cqFade) { if (v.offers.some((o) => !before.has(o.offer_id))) cqSay(""); }
  else if (cqNote) cqSay(cqNote, 15000);
  for (const o of v.offers) if (typeof o.session === "string" && o.session) cqFrom.set(o.offer_id, o.session);
  const open = new Set(v.offers.map((o) => o.offer_id));
  for (const id of [...cqFrom.keys()]) if (!open.has(id) && !cqMore) cqFrom.delete(id);
  if (cqMore) { cqMore = false; cqSend("get"); return; }
  if (v.offers_unchecked) cqLate = setTimeout(() => cqSend("get"), 5000);
  cqDraw();
}
/** A step waits for an answer. What the card says is read from the server, not from this. */
function onCompanyQuotaOffer(text, session) {
  let o = null; try { o = JSON.parse(text); } catch {}
  if (!cqOfferOk(o)) return;
  if (session) cqFrom.set(o.offer_id, session);
  notify("question", t("cq.ntf", { a: agentName(o.agent) }));
  if (!cqSend("get")) cqMore = !!cqAsk;
}
function cqOnline() { cqMore = false; cqSend("get"); }
/** The line is gone, and with it what was asked over it. */
function cqCut() {
  clearTimeout(cqLate); cqLate = null; cqMore = false;
  const ask = cqEnd();
  if (ask && ask.op !== "get") cqUnsure(); else if (cqWhat === "get") cqSay("");
  cqFresh = false; cqDraw();
}
/** Another account: nothing of the one before stays. */
function cqForget() { cqCut(); cqSnap = null; cqSay(""); cqFrom.clear(); cqDraw(); }

// ---- showing ----
function cqDraw() {
  // The tab is there for those who have something to see in it.
  const b = E("snav").querySelector('[data-tab="company_quota"]');
  if (b) b.hidden = !cqSnap || (cqEmpty(cqSnap) && cqSnap.allowed);
  cqCards();
  if (settingsOpen && currentTab === "company_quota") renderSettings();
}
/** `exact`: a price, or the most a step may cost: never said to be less than it is. */
function cqEuro(micro, signed, exact) {
  const abs = Math.abs(micro), cents = Math.floor(abs / 1e4);
  // What is less than a cent is not said to be nothing.
  const digits = (abs && !cents) || (exact && abs % 1e4) ? 6 : 2;
  const s = (digits === 2 ? cents / 100 : abs / 1e6).toLocaleString(locale(), { style: "currency", currency: "EUR", minimumFractionDigits: 2, maximumFractionDigits: digits });
  return (micro < 0 ? "−" : signed && micro > 0 ? "+" : "") + s;
}
const cqWhen = (sec) => new Date(sec * 1000).toLocaleString(locale(), { month: "2-digit", day: "2-digit", hour: "2-digit", minute: "2-digit" });
const cqText = (tag, text, cls = "") => { const n = el(tag, cls); n.textContent = text; return n; };

/** The cards of this conversation, and those of which it is not known whose they are; of the others, that they wait. */
function cqCards() {
  clearTimeout(cqEnds); cqEnds = null;
  const box = E("cqoffers");
  box.textContent = "";
  const all = cqSnap ? cqSnap.offers : [], mine = all.filter((o) => !cqFrom.has(o.offer_id) || cqFrom.get(o.offer_id) === current);
  for (const o of mine) box.appendChild(cqCard(o));
  if (cqNote && (cqHere ? cqHere.of === current : mine.length)) box.appendChild(cqText("div", cqNote, "hint"));
  const skewed = (o) => o.expires_at * 1000 <= (cqSnap.at || 0);
  const there = all.filter((o) => !mine.includes(o) && (skewed(o) || o.expires_at * 1000 > Date.now()));
  if (there.length) {
    const line = el("div", "cqthere"), go = cqText("button", t("cq.go"), "ghost small");
    go.type = "button"; go.addEventListener("click", () => { openConv(cqFrom.get(there[0].offer_id)); if (!cqSend("get")) cqMore = !!cqAsk; });
    line.append(cqText("span", t("cq.there"), "hint"), go); box.appendChild(line);
    // Its own card, which would count down, is not drawn here.
    const ends = there.filter((o) => !skewed(o)).map((o) => o.expires_at * 1000);
    if (ends.length) cqEnds = setTimeout(() => { if (!cqSend("get")) cqCards(); }, Math.max(0, Math.min(...ends) - Date.now()));
  }
  box.hidden = !box.childNodes.length;
}
function cqCard(o) {
  const card = el("section", "cqoffer"), left = cqText("div", "", "cqleft"), acts = el("div", "cqacts");
  card.append(
    cqText("b", t("cq.ask", { a: agentName(o.agent) })),
    cqText("div", t("cq.askH", { s: o.step, m: o.model }), "hint"),
    cqText("div", t("cq.most", { h: cqEuro(o.max_hold_micro, false, true), b: cqEuro(o.available_micro) })),
    cqText("div", t("cq.price", { i: cqEuro(o.price.input_per_m, false, true), o: cqEuro(o.price.output_per_m, false, true), c: cqEuro(o.price.cache_read_per_m, false, true) }), "hint"));
  if (cqTime(o.personal_reset_at)) card.append(cqText("div", t("cq.reset", { t: cqWhen(o.personal_reset_at) }), "hint"));
  // The phone's page and other places the window is shown in may not decide: the server refuses them.
  const may = () => !window.__C2_REMOTE && online && lineKnown && cqFresh && !cqAsk && cqSnap.allowed && cqSnap.offers.includes(o);
  const buttons = [["accept", "primary small"], ["decline", "ghost small"]].map(([op, cls]) => {
    const b = cqText("button", t("cq." + op), cls);
    b.type = "button"; b.dataset.cq = op;
    // Only a person's own press: nothing that a program sets off.
    b.addEventListener("click", (ev) => { if (ev.isTrusted && !b.disabled && may()) cqSend(op, { offer: o.offer_id }); });
    acts.appendChild(b);
    return b;
  });
  card.append(left, acts);
  // This computer's clock may be wrong: what the server still listed after "the end" is open.
  const skewed = o.expires_at * 1000 <= (cqSnap.at || 0);
  const tick = () => {
    const secs = Math.ceil(o.expires_at - Date.now() / 1000), over = !skewed && secs <= 0;
    left.textContent = cqAsk && cqAsk.offer === o.offer_id ? t("cq.wait") : over ? t("cq.over") : skewed ? "" : t("cq.left", { t: Math.floor(secs / 60) + ":" + String(secs % 60).padStart(2, "0") });
    for (const b of buttons) b.disabled = over || !may();
    if (over || skewed) return;
    setTimeout(() => { if (card.isConnected) { tick(); if (Date.now() >= o.expires_at * 1000) cqSend("get"); } }, 1000);
  };
  tick();
  return card;
}
function companyQuotaTab(p) {
  const head = el("div", "cqhead"), again = cqText("button", t("cq.refresh"), "ghost small");
  again.type = "button"; again.disabled = !online || !!cqAsk;
  again.addEventListener("click", () => { cqSay(""); cqSend("get"); });
  head.append(heading("set.company_quota"), again); p.appendChild(head);
  p.appendChild(cqText("p", t("cq.what"), "hint"));
  if (cqNote) p.appendChild(cqText("div", cqNote, "note"));
  const s = cqSnap;
  if (!s) { p.appendChild(cqText("p", t(online ? (cqAsk ? "cq.loading" : "cq.none") : "cq.offline"), "hint")); return; }
  if (!cqFresh && !cqAsk) p.appendChild(cqText("p", t("cq.stale"), "hint status-warn"));
  for (const o of s.offers) p.appendChild(cqCard(o));
  const sw = check(s.allowed, (v) => { if (!cqSend("set", { allowed: v })) renderSettings(); });
  sw.disabled = !!window.__C2_REMOTE || !online || !lineKnown || !cqFresh || !!cqAsk;
  p.appendChild(row(t("cq.allow"), t("cq.allowD"), sw));
  const val = (x) => cqText("b", x, "cqval");
  p.appendChild(row(t("cq.balance"), t("cq.balanceD"), val(cqEuro(s.available_micro))));
  if (s.held_micro) p.appendChild(row(t("cq.held"), t("cq.heldD"), val(cqEuro(s.held_micro))));
  for (const c of Array.isArray(s.caps) ? s.caps : []) {
    if (![c.secs, c.cap_micro, c.used_micro].every(cqMicro)) continue;
    const name = c.secs === 18000 ? "cq.five" : c.secs === 604800 ? "cq.week" : "";
    if (!name) continue;
    p.appendChild(row(t(name), c.used_micro && cqTime(c.frees_at) ? t("cq.frees", { t: cqWhen(c.frees_at) }) : t("cq.capD"), val(cqEuro(c.used_micro) + " / " + cqEuro(c.cap_micro))));
  }
  p.appendChild(heading("cq.lines"));
  if (!s.lines.length) { p.appendChild(cqText("p", t("cq.noLines"), "hint")); return; }
  const wrap = el("div", "cqwrap"), tbl = el("table", "usage");
  const line = (tag, cells) => { const tr = el("tr"); cells.forEach((x, i) => tr.appendChild(cqText(tag, x, i === 2 ? "num" : ""))); tbl.appendChild(tr); };
  line("th", ["When", "Kind", "Amount", "Model"].map((k) => t("cq.col" + k)));
  for (const l of s.lines) line("td", [cqTime(l.at) ? cqWhen(l.at) : "", t("cq.k." + l.kind) === "cq.k." + l.kind ? String(l.kind || "") : t("cq.k." + l.kind), cqEuro(l.delta, true), String(l.model || l.note || "")]);
  wrap.appendChild(tbl); p.appendChild(wrap);
}
cqDraw();
