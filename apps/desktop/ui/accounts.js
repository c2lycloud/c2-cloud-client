// Accounts: switching who this computer signs in as, in one click. Each account is a
// connection with its own device key (see c2ly_core::identity); the sidebar button
// shows the current one and opens the list. Adding an account always makes a new
// connection from a pasted invite, so an existing account is never overwritten.
// Loaded after app.js and uses its helpers.
/** The account's number at the server (`S2-07`), which no other account ever has. It is kept with
 *  whose the connection is (`c.me`), by key and server: another invite's, or another server's, is
 *  not shown before that server has said its own. */
const acctNo = (c) => (!c.invite && (c.no || {})[idKey(c)]) || "";
/** An account as the administrator's console writes it, its number first: `S2-07 · name` (the
 *  name can be changed, or be had twice). */
const acctTitle = (c) => (acctNo(c) ? acctNo(c) + " · " : "") + (c.name || "C2 Cloud");
function drawAccount() {
  const n = E("acctname");
  n.textContent = n.title = acctTitle(activeConn());
}
/** The number the server says with its figures, on a line that is surely this account's (none: a
 *  server of before, and none is shown). */
function acctNumber(label) {
  const c = activeConn(), key = lineKey(), is = /^S\d{1,4}-\d{2,7}$/.test(label || "") ? label : "";
  if (!key || ((c.no || {})[key] || "") === is) return;
  c.no = { ...c.no, [key]: is }; if (!is) delete c.no[key];
  savePrefs(); drawAccount();
  if (settingsOpen && (currentTab === "account" || currentTab === "connection")) renderSettingsSoft();
}

/** The only way another account comes into use: what the former one said, chose and typed is put
 *  away first, so that nothing of it is taken for this one's. The caller has disconnected. */
/** (`key`: that of the line in use, when the settings name another by now.) */
function useAccount(id, key = "") {
  keepDraft(); // the former one's, under its own name
  accountLeft(); lastUsage = null; ownerNamed = ""; // (named again, what the other one wrote meanwhile comes along)
  prefs.active = id; shownWho = key ? id + "\n" + key : whoNow(); shownOwner = key ? ownerAt(activeConn(), key) : ownerOf(activeConn()); savePrefs(); syncFolders();
  // The new account has its own conversations: show none until its list arrives.
  sessions = []; current = null; localForget(); organizeForget(); leadForget(); searchForget(); newConversation();
  if (typeof vaultForget === "function") vaultForget();
  if (typeof termForget === "function") termForget();
  if (typeof billingForget === "function") billingForget(); // the other account's subscription and tickets
  if (typeof cqForget === "function") cqForget();
  drawAccount(); drawQuota();
}
async function switchAccount(id) {
  closeMenu();
  // The one in use stays as it is on the screen; it connects again if it had stopped.
  if (id === prefs.active) { if (!running) await connect(); return; }
  if (running) await disconnect();
  useAccount(id);
  await connect();
}

E("acctbtn").addEventListener("click", (ev) => {
  ev.stopPropagation();
  if (document.querySelector(".menu")) return closeMenu();
  const m = el("div", "menu acctmenu");
  for (const c of prefs.connections) {
    const b = el("button", c.id === prefs.active ? "cur" : "", "<span></span><small></small>"); b.type = "button";
    b.querySelector("span").textContent = (c.id === prefs.active ? "✓ " : "") + acctTitle(c);
    if (c.id === prefs.active) b.querySelector("small").textContent = t(online ? "sw.online" : "sw.current"); else b.querySelector("small").remove();
    b.addEventListener("click", () => switchAccount(c.id));
    m.appendChild(b);
  }
  const addB = el("button", "pick"); addB.type = "button"; addB.textContent = t("sw.add");
  addB.addEventListener("click", () => { closeMenu(); addAccount(); });
  const cardB = el("button"); cardB.type = "button";
  const pts = lastUsage && lastUsage.points != null;
  cardB.textContent = pts ? t("points.menu", { n: lastUsage.points }) : t("card.menu");
  cardB.addEventListener("click", () => { closeMenu(); if (pts) invoke("control", { msg: { t: "redeem_month" } }).catch((e) => tell(serverText(String(e)))); else enterCard(); });
  // The phone version: a QR code to pair a phone with this account.
  const phoneB = el("button"); phoneB.type = "button"; phoneB.textContent = t("phone.menu");
  phoneB.addEventListener("click", () => { closeMenu(); invoke("control", { msg: { t: "mobile_pair" } }).catch((e) => tell(serverText(String(e)))); });
  const manage = el("button"); manage.type = "button"; manage.textContent = t("sw.manage");
  manage.addEventListener("click", () => { closeMenu(); openSettings("connection"); });
  m.append(addB, cardB, phoneB, manage);
  E("acctbtn").parentElement.appendChild(m);
});

// A small dialog: paste the invite, name the account, sign in. `code`: one the
// installer was downloaded with, filled in.
function addAccount(code) {
  document.querySelector(".dlgback")?.remove();
  const back = el("div", "dlgback", `<div class="dlg"><b></b><div class="hint"></div><textarea rows="3" spellcheck="false"></textarea>
    <input type="text" spellcheck="false"><div class="dlgerr hint status-err"></div><div class="row"><span class="grow"></span>
    <button type="button" class="ghost"></button><button type="button" class="primary"></button></div></div>`);
  const [title, hint] = [back.querySelector("b"), back.querySelector(".hint")];
  const area = back.querySelector("textarea"), name = back.querySelector("input"), err = back.querySelector(".dlgerr");
  const [cancel, go] = back.querySelectorAll("button");
  title.textContent = t("sw.addTitle"); hint.textContent = t("sw.addHint") + " " + t("seat.addHint");
  area.placeholder = "K7QM-3XPA / ABCD-EFGH-JKLM-NPQR"; name.placeholder = t("sw.namePh");
  const seats = el("div", "hint"); hint.after(seats); seatLine(seats);
  cancel.textContent = t("sw.cancel"); go.textContent = t("sw.signIn");
  const close = () => back.remove();
  cancel.addEventListener("click", close);
  back.addEventListener("click", (ev) => { if (ev.target === back) close(); });
  back.addEventListener("keydown", (ev) => { if (ev.key === "Escape") close(); });
  go.addEventListener("click", () => {
    const text = area.value.replace(/\s+/g, "");
    if (isCardKey(text)) {
      // A seat card: a new employee joins the company's server under their own name.
      const who = name.value.trim();
      if (!who) { err.textContent = t("seat.needName"); name.focus(); return; }
      if (prefs.connections.some((c) => (c.invites || []).includes(text))) { err.textContent = t("sw.used"); return; }
      const id = "c" + Date.now();
      prefs.connections.push({ id, name: who, url: HOME_SERVER.u, pin: HOME_SERVER.p, root: activeConn().root || "",
        invite: text, joinName: who, profile: "p" + Date.now(), from: prefs.active });
      savePrefs(); close();
      switchAccount(id);
      return;
    }
    const inv = parseInvite(text);
    if (!inv) { err.textContent = t("conn.invite.bad"); return; }
    if (prefs.connections.some((c) => (c.invites || []).includes(inv.c))) { err.textContent = t("sw.used"); return; }
    const id = "c" + Date.now();
    prefs.connections.push({
      id, name: name.value.trim() || t("conn.newName", { n: prefs.connections.length + 1 }),
      url: inv.u, pin: inv.p || "", alt: inv.a || "", root: activeConn().root || "",
      invite: inv.c, profile: "p" + Date.now(), from: prefs.active,
    });
    savePrefs(); close();
    switchAccount(id);
  });
  document.body.appendChild(back);
  if (code) {
    area.value = code;
    hint.textContent = t("sw.fromInstaller") + " " + (isCardKey(code) ? t("seat.addHint") : "");
    (isCardKey(code) ? name : go).focus();
  } else area.focus();
}
// The first start of a new install: the activation key from the purchase email (or a
// join code), put into this very connection (not a second one), with the name to go by.
function firstKey(why) {
  document.querySelector(".dlgback")?.remove();
  const back = el("div", "dlgback", `<div class="dlg"><b></b><div class="hint"></div><textarea rows="2" spellcheck="false"></textarea>
    <input type="text" spellcheck="false"><div class="dlgerr hint status-err"></div><div class="row"><span class="grow"></span>
    <button type="button" class="ghost"></button><button type="button" class="primary"></button></div></div>`);
  const [title, hint] = [back.querySelector("b"), back.querySelector(".hint")];
  const area = back.querySelector("textarea"), name = back.querySelector("input"), err = back.querySelector(".dlgerr");
  const [later, go] = back.querySelectorAll("button");
  title.textContent = t("key.title"); hint.textContent = t("key.hint");
  area.placeholder = "ABCD-EFGH-JKLM-NPQR"; name.placeholder = t("key.namePh");
  err.textContent = why || "";
  later.textContent = t("key.later"); go.textContent = t("key.go");
  const close = () => back.remove();
  later.addEventListener("click", () => { close(); openSettings("connection"); });
  go.addEventListener("click", () => {
    const text = area.value.replace(/\s+/g, "");
    const c = activeConn();
    if (isCardKey(text)) {
      const who = name.value.trim();
      if (!who) { err.textContent = t("seat.needName"); name.focus(); return; }
      c.url = HOME_SERVER.u; c.pin = HOME_SERVER.p; c.alt = HOME_SERVER.a; c.invite = text; c.joinName = who;
    } else {
      const inv = parseInvite(text);
      if (!inv) { err.textContent = t("key.bad"); area.focus(); return; }
      c.url = inv.u; c.pin = inv.p || ""; c.alt = inv.a || ""; c.invite = inv.c;
    }
    delete c.needInvite; savePrefs(); close();
    connect();
  });
  document.body.appendChild(back);
  area.focus();
}
// A Windows installer downloaded from the company's join page carries the code in its
// name: offered once, on the first start after installing.
invoke("installer_code").then((code) => { if (code) setTimeout(() => addAccount(code), 600); }).catch(() => {});


// A renewal card key: 16 letters and digits (an invite has 8).
const isCardKey = (s) => s.replace(/[^A-Za-z0-9]/g, "").length === 16 && !s.startsWith("c2ly1.");

// A small dialog: paste the card key, renew. The server answers with a `card` message.
let cardDlg = null;
function enterCard() {
  document.querySelector(".dlgback")?.remove();
  const back = el("div", "dlgback", `<div class="dlg"><b></b><div class="hint"></div><input type="text" spellcheck="false" autocomplete="off">
    <div class="dlgerr hint status-err"></div><div class="row"><span class="grow"></span><button type="button" class="ghost"></button><button type="button" class="primary"></button></div></div>`);
  const input = back.querySelector("input"), err = back.querySelector(".dlgerr");
  const [cancel, go] = back.querySelectorAll("button");
  back.querySelector("b").textContent = t("card.title"); back.querySelector(".hint").textContent = t("card.hint");
  input.placeholder = "ABCD-EFGH-JKLM-NPQR"; cancel.textContent = t("sw.cancel"); go.textContent = t("card.go");
  const close = () => { back.remove(); cardDlg = null; };
  cancel.addEventListener("click", close);
  back.addEventListener("click", (ev) => { if (ev.target === back) close(); });
  back.addEventListener("keydown", (ev) => { if (ev.key === "Escape") close(); if (ev.key === "Enter" && !imeBusy(ev)) go.click(); });
  go.addEventListener("click", () => {
    const code = input.value.trim();
    err.className = "dlgerr hint status-err";
    if (!online) { err.textContent = t("card.offline"); return; }
    if (/^[A-Za-z0-9]{4}-?[A-Za-z0-9]{4}$/.test(code.replace(/\s+/g, "")) || code.startsWith("c2ly1.")) { err.textContent = t("card.isInvite"); return; }
    if (!isCardKey(code)) { err.textContent = t("card.hint"); return; }
    go.disabled = true; err.textContent = "";
    invoke("control", { msg: { t: "redeem_card", code } }).catch((e) => { go.disabled = false; err.textContent = serverText(String(e)); });
  });
  cardDlg = { back, go, err };
  document.body.appendChild(back);
  input.focus();
}
/** No answer comes any more: the line it was asked over is gone (`why`), or another account is in use. */
function cardCut(why) {
  if (!cardDlg) return;
  if (!why) { cardDlg.back.remove(); cardDlg = null; return; }
  if (cardDlg.go.disabled) { cardDlg.go.disabled = false; cardDlg.err.textContent = why; }
}
function cardResult(v) {
  const when = v.expires_at ? new Date(v.expires_at * 1000).toLocaleString(locale()) : "";
  if (!cardDlg) { tell(v.ok ? t("points.ok", { t: when }) : serverText(v.message)); return; }
  cardDlg.go.disabled = false;
  if (v.ok) {
    cardDlg.err.className = "dlgerr hint status-ok"; cardDlg.err.textContent = v.expires_at ? t("card.ok", { t: when }) : serverText(v.message);
    const b = cardDlg.back; setTimeout(() => { b.remove(); if (cardDlg && cardDlg.back === b) cardDlg = null; }, 1800);
  } else cardDlg.err.textContent = serverText(v.message);
}
// The "enter card key" link under an expiring account's date.
E("quota").addEventListener("click", (ev) => {
  if (ev.target.closest(".cardlink")) { ev.preventDefault(); enterCard(); }
  if (ev.target.closest(".pointslink")) { ev.preventDefault(); invoke("control", { msg: { t: "redeem_month" } }).catch((e) => tell(serverText(String(e)))); }
  if (ev.target.closest(".shoplink")) { ev.preventDefault(); openSettings("account"); }
  if (ev.target.closest(".sublink")) { ev.preventDefault(); openSettings("subscription"); }
});

drawAccount();
