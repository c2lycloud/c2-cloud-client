// Titles, the archive and the customer's own categories.
//
// All of it is the server's, so that every computer and the phone page show the same.
// The package of a conversation kept on this computer is checked by its digest and never
// rewritten: what was changed since is laid over it when it is shown, and the server puts
// it on the conversation when that comes back.
let organize = null;           // {categories, moved, ask_titles} of the connected server; null: it cannot sort
let keptOf = null;             // {conn, categories, moved}: the last one seen, for reading while the server is out of reach
let titlesSent = "";           // the kept conversations as last reported to the server
const orgAsked = new Map();    // conversation id → when a change to it was last asked for
const ORG_ANSWER_MS = 15000;
const NO_CATEGORY = "-";       // the pick "in no category"
const TITLES_MAX = 500;        // as the server's own cap
const GONE_MAX = 200;

const organized = () => !!organize;

/** What the server said with the list of conversations; an older server says nothing. */
function organizeHeard(o) {
  organize = o || null;
  keptOf = { conn: connKey(), categories: (o && o.categories) || [], moved: (o && o.moved) || [] };
  storeSet("c2ly-organize", o ? JSON.stringify(keptOf) : "");
  localConvs = localConvs.map(dressed);
}
/** Another account is in use: nothing of the former one stays. */
function organizeForget() { organize = null; keptOf = null; titlesSent = ""; orgAsked.clear(); }
/** The last known changes for the account in use: this session's, else what the disk kept. */
function orgKnown() {
  const conn = connKey();
  if (!keptOf || keptOf.conn !== conn) {
    let k = null;
    try { k = JSON.parse(storeGet("c2ly-organize") || "null"); } catch {}
    keptOf = k && k.conn === conn && Array.isArray(k.moved) ? k : { conn, categories: [], moved: [] };
  }
  return keptOf;
}

/** A kept conversation as it is shown: its package's own words (`own`), with the changes over them. */
function dressed(c) {
  const o = orgKnown().moved.find((m) => m.id === c.id) || {};
  const auto = c.own.auto || c.own.title;
  return { ...c, title: o.title == null ? c.own.title : o.title || auto, archived: o.archived == null ? c.own.archived : o.archived, category: o.category || null };
}

// ---- asking the server --------------------------------------------------------
/** Sends one change. Never silent: what cannot be sent is said here, what is refused in organizeRefused. */
async function orgSend(msg) {
  if (msg.session) orgAsked.set(msg.session, Date.now());
  try { await invoke("control", { msg }); return true; }
  catch (e) {
    orgAsked.delete(msg.session);
    tell(serverText(String(e)));
    return false;
  }
}
const ORG_ERRORS = /^(only the person who started a conversation can|no such category|a category needs a name|the name of a category has at most|you already have a category with this name|you can have at most \d+ categories)/;
/** An error event that answers a change made here: said in a dialog, wherever the customer is. */
function organizeRefused(v) {
  const text = v.text || "";
  const asked = v.session && Date.now() - (orgAsked.get(v.session) || 0) < ORG_ANSWER_MS;
  if (!ORG_ERRORS.test(text) && !(asked && /^no such conversation/.test(text))) return false;
  orgAsked.delete(v.session);
  tell(serverText(text));
  return true;
}

// ---- one conversation ---------------------------------------------------------
/** Whether title, archive and category of `c` can be changed: one kept here needs a server that knows how. */
const canOrganize = (c) => !!c && !c.project_id && (!c.local || organized());

async function renameConv(c) {
  const n = await askText(t("conv.renameAsk") + (organized() ? " " + t("conv.renameEmpty") : ""), c.title || "");
  if (n === null) return;
  const title = n.trim();
  // An older server ignores an empty title; this one goes back to the automatic one.
  if (title === (c.title || "") || (!title && !organized())) return;
  await orgSend({ t: "chat_rename", session: c.id, title });
}
async function archiveConv(c) {
  const sent = await orgSend({ t: "chat_archive", session: c.id, archived: !c.archived });
  if (sent && !c.archived && c.id === current) newConversation();
}
/** The title above the conversation opens the same change as the menu. */
function drawTitle(c) {
  const h = E("convtitle"), can = canOrganize(c);
  h.classList.toggle("can", can);
  h.title = can ? t("conv.renameHint") : "";
  if (can) { h.setAttribute("role", "button"); h.setAttribute("tabindex", "0"); }
  else { h.removeAttribute("role"); h.removeAttribute("tabindex"); }
}
function titlePressed() {
  const c = listed().find((x) => x.id === current);
  if (canOrganize(c)) renameConv(c);
}

// ---- categories ---------------------------------------------------------------
const categories = () => (organize ? organize.categories || [] : []);
/** The category the list is narrowed to: "" for all, NO_CATEGORY for those in none. */
function catPick() {
  const pick = prefs.cat || "";
  if (!pick || !categories().length) return "";
  return pick === NO_CATEGORY || categories().some((k) => k.id === pick) ? pick : "";
}
function inCategory(c) {
  const pick = catPick();
  return !pick || (pick === NO_CATEGORY ? !c.category : c.category === pick);
}
function drawCategories(all) {
  const cats = categories();
  E("cathead").hidden = !organized(); E("catpick").hidden = !cats.length;
  if (organized() && prefs.cat && !catPick()) { prefs.cat = ""; savePrefs(); } // the picked one was deleted
  const box = E("catpick"); box.replaceChildren();
  if (!cats.length) return;
  const item = (key, label, icon, cat) => {
    const n = all.filter((c) => (key === "" ? true : key === NO_CATEGORY ? !c.category : c.category === key)).length;
    const b = el("button", "proj" + (catPick() === key ? " cur" : ""), `<span class='pi'>${icon}</span><span class='t'></span><span class='n'></span>` + (cat ? "<span class='more' role='button' tabindex='0'>⋯</span>" : ""));
    b.type = "button"; b.querySelector(".t").textContent = label; b.querySelector(".n").textContent = n; b.title = label;
    b.addEventListener("click", () => { prefs.cat = catPick() === key ? "" : key; savePrefs(); drawList(); });
    if (cat) {
      const menu = (ev) => {
        ev.preventDefault(); ev.stopPropagation();
        const r = b.getBoundingClientRect();
        categoryMenu(cat, ev.clientX || r.right - 20, ev.clientY || r.bottom);
      };
      const more = b.querySelector(".more");
      more.title = t("cat.menu"); more.setAttribute("aria-label", t("cat.menu"));
      more.addEventListener("click", menu);
      more.addEventListener("keydown", (ev) => { if (ev.key === "Enter" || ev.key === " ") menu(ev); });
      b.addEventListener("contextmenu", menu);
    }
    box.appendChild(b);
  };
  item("", t("cat.all"), "◎");
  for (const k of cats) item(k.id, k.name, "◆", k);
  item(NO_CATEGORY, t("cat.none"), "◇");
}
/** A small menu at a point: [[label, class, what it does]]. */
function orgMenu(items, x, y) {
  closeConvMenu();
  const m = el("div", "cmenu", "");
  for (const [label, cls, fn] of items) {
    const i = el("div", cls, ""); i.textContent = label;
    i.addEventListener("click", (e) => { e.stopPropagation(); closeConvMenu(); fn(); });
    m.appendChild(i);
  }
  document.body.appendChild(m);
  m.style.left = Math.max(8, Math.min(x, innerWidth - m.offsetWidth - 8)) + "px";
  m.style.top = Math.max(8, Math.min(y, innerHeight - m.offsetHeight - 8)) + "px";
}
function categoryMenu(cat, x, y) {
  orgMenu([
    [t("cat.rename"), "", async () => {
      const n = await askText(t("cat.renameAsk"), cat.name);
      if (n !== null && n.trim() !== cat.name) orgSend({ t: "category_rename", id: cat.id, name: n.trim() });
    }],
    [t("cat.delete"), "bad", async () => {
      if (await askConfirm(t("cat.deleteAsk", { n: cat.name }), t("conv.deleteBtn"), true)) orgSend({ t: "category_delete", id: cat.id });
    }],
  ], x, y);
}
async function newCategory(session) {
  const n = await askText(t("cat.newAsk"), "");
  if (n === null) return;
  orgSend(session ? { t: "category_new", name: n.trim(), session } : { t: "category_new", name: n.trim() });
}
/** Where one conversation goes: a category, a new one, or out of the one it is in. */
function sortMenu(c, x, y) {
  const put = (category) => orgSend({ t: "chat_categorize", session: c.id, category });
  const items = categories().map((k) => [(k.id === c.category ? "✓ " : "") + k.name, "", () => { if (k.id !== c.category) put(k.id); }]);
  if (c.category) items.push([t("cat.out"), "", () => put(null)]);
  items.push([t("cat.new"), "", () => newCategory(c.id)]);
  orgMenu(items, x, y);
}

// ---- what is kept on this computer --------------------------------------------
/** Tells the server the titles of the conversations kept here, for the phone page's list. */
async function reportTitles() {
  if (!organized() || !lineUp() || !keptFor || keptFor !== localAccount()) return; // (not read from the disk yet)
  const chats = [...localConvs].sort((a, b) => b.updated_at - a.updated_at).slice(0, TITLES_MAX).map((c) => ({
    id: c.id, title: c.own.title, ...(c.own.auto ? { auto: c.own.auto } : {}), archived: c.own.archived, updated_at: c.updated_at,
  }));
  const now = keptFor + JSON.stringify(chats);
  // Again when something changed, or when the server (started anew) asks for them.
  if (now === titlesSent && !organize.ask_titles) return;
  if (!titlesSent && !chats.length && !organize.ask_titles) return; // (nothing to say)
  titlesSent = now; organize.ask_titles = false;
  await invoke("control", { msg: { t: "chat_local_titles", chats } }).catch(() => { titlesSent = ""; });
}
/** The customer deletes the copy kept here, the only one there is; the server forgets the changes to it. */
const deleting = new Set(); // whose the copies are that are being deleted (`ownerIs` renames them)
async function deleteLocal(c) {
  const turn = acctTurn, of = { conn: connKey() }, left = () => turn !== acctTurn; // (another account may be in use by the time it is done)
  deleting.add(of);
  try { await invoke("conv_remove", { account: localAccount(), id: c.id }); }
  catch (e) { if (!left()) tell(serverText(String(e))); return; }
  finally { deleting.delete(of); }
  prefs.localGone = [...(prefs.localGone || []), { conn: of.conn, id: c.id, size: c.size }].slice(-GONE_MAX);
  savePrefs();
  if (!left() && c.id === current) newConversation();
  if (left() || !sessions.some((x) => x.id === c.id)) convsGone([c.id], of.conn); // (what was written in it goes too)
  if (left()) return;
  await loadLocal();
  tellGone();
}
/** Deletions the server has not heard of yet: said now, or when it is in reach again. */
async function tellGone() {
  if (!organized() || !lineUp()) return;
  const conn = connKey(), turn = acctTurn;
  for (const g of (prefs.localGone || []).filter((g) => g.conn === conn)) {
    if (turn !== acctTurn) return;
    try { await invoke("control", { msg: { t: "chat_local_gone", session: g.id, size: g.size } }); } catch { return; }
    prefs.localGone = prefs.localGone.filter((x) => x !== g); savePrefs();
  }
}
