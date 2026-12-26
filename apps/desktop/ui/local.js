// Conversations that moved to this computer (C2 Cloud).
//
// A finished conversation does not stay on the rented server: after the delay the
// administrator set, this app pulls its package, writes it to disk, tells the server
// the SHA-256 of what the disk holds, and the server removes it only then. From then
// on the conversation is read from this computer; typing in it sends it back first.
// The customer does nothing for any of this and can switch the automatic move off.
let localConvs = [];             // those kept here for the account in use: {id, title, updated_at, created_at, folder, archived, category, size, own, local: true}
let keptFor = "";                // the account localConvs was read for
let moving = null;               // the conversation on its way right now (one at a time)
let returning = null;            // the conversation going back right now
let localEvents = null;          // { id, events, from }: the open local conversation's timeline and how much of it is drawn
const convWait = {};             // conversation id → the answer its request is waiting for
const moveLater = new Map();     // conversation id → { at, wait }: not tried again by itself before then
const MOVE_WAIT_MS = 10 * 60 * 1000, MOVE_WAIT_MAX_MS = 4 * 3600 * 1000;
const LOCAL_PAGE = 400;          // events drawn at once
const MOVE_EVERY_MS = 2 * 60 * 1000;

// The account conversations are kept under: the owner's id on the server, remembered so that they
// can be read while the server is out of reach. The one the screen is (see `connKey`), whatever
// the settings name by now and also when the server could not look them up this once.
const localAccount = () => (connKey().startsWith("?") ? "" : connKey());
let ownerNamed = ""; // the last one named, with their former numbers
/** The server has just said whose account the line in use is: that of the key and address it was
 *  begun with, whatever the settings name by now. */
function noteAccount(me = lastUsage && lastUsage.me) {
  const c = activeConn(), key = lineKey(), former = ((lastUsage && lastUsage.me === me && lastUsage.former) || []).filter((x) => x !== me);
  const named = key + ":" + me + ":" + former.join(","); if (!me || !key || ((c.me || {})[key] === me && named === ownerNamed && shownOwner === me)) return;
  ownerNamed = named;
  // (The same employee's keys before this one are not used any more.)
  c.me = Object.fromEntries(Object.entries(c.me || {}).filter(([k, m]) => k === idKey(c) || (m !== me && !former.includes(m))));
  c.me[key] = me;
  // What was written before it was known whose it is, or under a former number, is theirs.
  for (const from of ["?" + key, ...former]) ownerIs(from, me);
  shownWho = c.id + "\n" + key; shownOwner = me;
  savePrefs();
}
const isLocal = (id) => !!id && keptFor === localAccount() && !sessions.some((c) => c.id === id) && localConvs.some((c) => c.id === id);
// The list the side bar shows: what is on the server, then what is only here.
function allConvs() {
  const there = new Set(sessions.map((c) => c.id));
  if (keptFor !== localAccount()) return sessions; // (read for another account)
  return sessions.concat(localConvs.filter((c) => !there.has(c.id)));
}
// The account was brought here from another server: what this computer keeps under
// its former id there is put under this one (the server names the former ids).
let adopted = "";
async function adoptFormer() {
  const me = lastUsage && lastUsage.me, former = (lastUsage && lastUsage.former) || [];
  const key = me + ":" + former.join(",");
  if (!me || !former.length || adopted === key) return;
  adopted = key;
  for (const from of former) await invoke("conv_adopt", { account: me, from }).catch(() => 0);
}

/** Another account is in use: nothing chosen or read for the former one stays. */
function localForget() {
  localConvs = []; keptFor = ""; localEvents = null; localFor = ""; // (read again, also for the same account)
  for (const w of Object.values(convWait)) w.reject(Object.assign(new Error("another account is in use now"), { refused: true }));
}
async function loadLocal() {
  const turn = acctTurn;
  await adoptFormer();
  if (turn !== acctTurn) return;
  const account = localAccount();
  let all = [];
  if (account) all = await invoke("conv_list", { account }).catch(() => []);
  if (turn !== acctTurn || localAccount() !== account) return; // another account is in use by now
  // `own`: as its package says; what is shown has the later changes over it (organize.js).
  localConvs = all.map((c) => dressed({ id: c.id, own: { title: c.head.title || "", auto: c.head.auto || "", archived: !!c.head.archived }, updated_at: c.head.updated_at || 0, created_at: c.head.created_at || 0,
    folder: c.head.folder || null, size: c.size, on_computer: !!c.head.on_computer, local: true }));
  keptFor = account;
  drawList();
  reportTitles();
  if (settingsOpen && currentTab === "backup") renderSettings();
}

// One request about a conversation and its answer; asked again when no answer comes.
// The server's steps can all be repeated, so a lost answer costs only the asking.
function onConvAnswer(kind, text) {
  let a; try { a = JSON.parse(text); } catch { return; }
  const w = convWait[a.session]; if (!w) return;
  if (kind === "conv_error") w.reject(Object.assign(new Error(a.error || ""), { refused: true, kept: a.kept === true }));
  else if (w.kinds.includes(kind) && (kind !== "conv_data" || a.offset === w.offset)) w.resolve({ kind, ...a });
}
async function convAsk(msg, kinds, turn = acctTurn) {
  for (let tries = 0; ; tries++) {
    // Another account came into use: nothing of the former one goes over its line.
    if (turn !== acctTurn) throw Object.assign(new Error("another account is in use now"), { refused: true });
    let timer;
    try {
      const answer = new Promise((resolve, reject) => {
        convWait[msg.session] = { kinds, offset: msg.offset, resolve, reject };
        timer = setTimeout(() => reject(new Error("no answer from the server")), 60000);
      });
      answer.catch(() => {});
      await invoke("control", { msg });
      return await answer;
    } catch (e) {
      // Offline: the part waits for the link (the server keeps a half-sent file ten
      // minutes) instead of failing; tries count only answers missed while online.
      if (!lineUp() && !(e && e.refused)) { if (!(await whenOnline(9 * 60 * 1000))) throw e; tries--; continue; }
      if ((e && e.refused) || tries >= 7) throw e;
      await new Promise((r) => setTimeout(r, 3000));
    } finally { clearTimeout(timer); delete convWait[msg.session]; }
  }
}

// A conversation leaves the server for this computer. `by`: "hand" says what happened.
async function moveConv(id, by) {
  const account = localAccount(), turn = acctTurn;
  if (moving || returning || !account || !cloudOn()) return false;
  moving = id; drawList();
  let begun = false, whole = false;
  try {
    const made = await convAsk({ t: "conv_move", session: id }, ["conv_ready"], turn);
    await invoke("conv_begin", { account, id }); begun = true;
    for (let offset = 0; ;) {
      const p = await convAsk({ t: "conv_get", session: id, offset }, ["conv_data"], turn);
      const bytes = b64bytes(p.data);
      if (await sha256hex(bytes) !== p.sum) throw new Error("a part arrived damaged");
      await invoke("conv_write", { account, id, data: p.data });
      offset += bytes.length;
      if (p.last) break;
      if (!bytes.length) throw new Error("the package ended early");
    }
    // What the disk holds, read back by the Rust side after the sync: that is what is confirmed.
    const held = await invoke("conv_end", { account, id, ok: true }); begun = false; whole = true;
    if (held.digest !== made.digest || held.size !== made.size) throw Object.assign(new Error("what was written is not what the server sent"), { refused: true, kept: true });
    await convAsk({ t: "conv_stored", session: id, digest: held.digest }, ["conv_cleared"], turn);
    moveLater.delete(id);
    if (turn !== acctTurn) return true;
    await loadLocal();
    if (by === "hand") add(el("div", "note", escHtml(t("local.moved"))));
    return true;
  } catch (e) {
    // Mostly for now only (it goes on by itself there, a task of it is not done): asked again
    // later, less and less often.
    const wait = Math.min((moveLater.get(id)?.wait || MOVE_WAIT_MS / 2) * 2, MOVE_WAIT_MAX_MS);
    moveLater.set(id, { at: Date.now() + wait, wait });
    if (begun) invoke("conv_end", { account, id, ok: false }).catch(() => {});
    // The server says it has the conversation (`kept`): the copy here is not needed. Anything
    // else, an error too: the copy may be the only one, and stays until the server says which
    // of the two it is (reconcile).
    if (e && e.kept && whole) await invoke("conv_remove", { account, id }).catch(() => {});
    if (turn !== acctTurn) return false; // (its server drops the half-taken package by itself)
    if (!whole) invoke("control", { msg: { t: "conv_cancel", session: id } }).catch(() => {});
    if (by === "hand") add(el("div", "note err", escHtml(t("local.notMoved", { err: serverText(String((e && e.message) || e)) }))));
    return false;
  } finally { moving = null; drawList(); }
}

// A whole copy here of a conversation the server still lists: a move whose last answer
// was lost, or a return this app did not see the end of. The server is asked again;
// if it does not take the confirmation it has the conversation, and the copy here goes.
let reconciling = false;
async function reconcileLocal() {
  const account = localAccount(), turn = acctTurn;
  if (reconciling || !online || !account) return;
  reconciling = true;
  try {
    let changed = false;
    for (const c of localConvs.filter((c) => c.id !== moving && c.id !== returning && sessions.some((s) => s.id === c.id))) {
      try {
        const held = await invoke("conv_digest", { account, id: c.id });
        await convAsk({ t: "conv_stored", session: c.id, digest: held.digest }, ["conv_cleared"], turn);
      } catch (e) {
        if (turn !== acctTurn) return;
        if (e && e.kept) { await invoke("conv_remove", { account, id: c.id }).catch(() => {}); changed = true; }
      }
    }
    if (changed && turn === acctTurn) await loadLocal();
  } finally { reconciling = false; }
}

// The conversation goes back to the server (to be continued there). The copy here is
// removed once the server says it has the conversation again.
async function sendBack(id) {
  const account = localAccount(), turn = acctTurn;
  if (!account) throw new Error("not connected to the server");
  returning = id; drawList();
  try {
    const held = await invoke("conv_digest", { account, id });
    for (let offset = 0, rounds = 0; ; rounds++) {
      if (rounds > 8192) throw new Error("the server keeps asking for the same part");
      const data = await invoke("conv_read", { account, id, offset, len: UP_CHUNK });
      const bytes = b64bytes(data), end = offset + bytes.length;
      const a = await convAsk({ t: "conv_put", session: id, offset, data, sum: await sha256hex(bytes), last: end >= held.size }, ["conv_part", "conv_back"], turn);
      if (a.kind === "conv_back") break;
      offset = Math.min(typeof a.next === "number" ? a.next : end, held.size); // where the server goes on from
    }
    await invoke("conv_remove", { account, id }).catch(() => {});
    if (turn !== acctTurn) return;
    // Listed as the server's until its own list arrives: where it runs and its folder stay the same.
    const back = localConvs.find((c) => c.id === id);
    if (back && !sessions.some((c) => c.id === id)) { const { local, size, ...rest } = back; sessions = sessions.concat([rest]); }
    localConvs = localConvs.filter((c) => c.id !== id);
    if (localEvents && localEvents.id === id) localEvents = null;
  } finally { returning = null; drawList(); }
}
// Before anything is sent to a conversation: if it is kept here, it goes back first.
async function ensureOnServer(id) {
  if (!id || !isLocal(id)) return true;
  // Files encrypted with the customer's own key: nothing moves between the two (ownkey.js).
  if (typeof vaultOn === "function" && vaultOn()) { add(el("div", "note err", escHtml(vt("localOnly")))); return false; }
  const note = add(el("div", "note", escHtml(t("local.returning"))));
  try { await sendBack(id); note.remove(); return true; }
  catch (e) { note.remove(); add(el("div", "note err", escHtml(t("local.notBack", { err: serverText(String((e && e.message) || e)) })))); return false; }
}

// A conversation kept here is drawn from its file: the newest events, older ones on demand.
async function openLocal(id) {
  const account = localAccount(), turn = acctTurn;
  resetChat(null);
  let events;
  try { events = await invoke("conv_events", { account, id }); }
  catch (e) { if (current === id && turn === acctTurn) add(el("div", "note err", escHtml(t("chat.loadFailed", { err: String(e) })))); return; }
  if (current !== id || turn !== acctTurn) return; // another conversation was opened meanwhile, or another account
  localEvents = { id, events, from: events.length };
  drawLocalPage(false);
  closeTurn();
  add(el("div", "note", escHtml(typeof vaultOn === "function" && vaultOn() ? vt("localOnly") : t("local.note"))));
  follow = true; keepBottom();
}
function drawLocalPage(older) {
  const l = localEvents; if (!l) return;
  const to = l.from, from = Math.max(0, to - LOCAL_PAGE);
  l.from = from;
  msgs.querySelector("button.more")?.remove();
  const keepTurn = turn; turn = null; lastMark = undefined;
  if (older) sink = document.createElement("div");
  for (const [at, kind, text] of l.events.slice(from, to)) { renderAt = at; render(kind, text); }
  renderAt = 0;
  if (older) {
    closeTurn();
    const box = sink; sink = null; turn = keepTurn;
    const height = msgs.scrollHeight;
    msgs.prepend(...box.childNodes);
    msgs.scrollTop += msgs.scrollHeight - height;
  }
  if (from > 0) {
    const b = el("button", "ghost small more"); b.type = "button"; b.textContent = t("chat.more");
    b.addEventListener("click", () => drawLocalPage(true));
    msgs.prepend(b);
  }
}

// By itself: the oldest conversation that has been idle for the administrator's delay.
// Never one that is working, pinned, a shared project's, or being typed in.
async function moveTick() {
  const minutes = (lastUsage && lastUsage.move_min) || 0;
  if (!minutes || prefs.autoMove === false || !online || moving || returning || !cloudOn() || !localAccount()) return;
  if (typeof vaultOn === "function" && vaultOn()) return; // the server would refuse each one
  const before = Date.now() / 1000 - minutes * 60;
  const typing = current && E("input").value.trim();
  const next = sessions.filter((c) => !c.project_id && !c.running && c.updated_at < before && !prefs.pinned.includes(c.id)
    && !(moveLater.get(c.id)?.at > Date.now()) && !(c.id === current && (typing || handoff))).sort((a, b) => a.updated_at - b.updated_at)[0];
  if (next && await moveConv(next.id, "auto")) setTimeout(moveTick, 2000);
}
setInterval(moveTick, MOVE_EVERY_MS);

// The server's list arrived, or the account is known now.
let localTimer = null, localFor = "";
function localSync() {
  // Again when the server names a former id of the account (brought from another server).
  const account = localAccount() + "|" + ((lastUsage && lastUsage.former) || []).join(",");
  if (account !== localFor) { localFor = account; loadLocal(); }
  clearTimeout(localTimer);
  localTimer = setTimeout(() => { reconcileLocal().then(moveTick); }, 4000);
}

// The section of the settings: the switch, what the administrator set, what is kept here.
function localSection(p) {
  if (!cloudOn() && !localConvs.length) return;
  p.appendChild(heading("local.title"));
  p.appendChild(el("div", "hint", escHtml(t("local.hint"))));
  const minutes = (lastUsage && lastUsage.move_min) || 0;
  p.appendChild(row(t("local.auto"), minutes ? t("local.autoD", { n: minutes }) : t("local.autoOff"),
    check(prefs.autoMove !== false && minutes > 0, (v) => { prefs.autoMove = v; savePrefs(); if (v) moveTick(); })));
  if (!minutes) p.lastChild.querySelector("input").disabled = true;
  const size = localConvs.reduce((n, c) => n + (c.size || 0), 0);
  p.appendChild(row(t("local.kept"), localConvs.length ? t("local.keptD", { n: localConvs.length, size: sz(size) }) : t("local.keptNone")));
}
