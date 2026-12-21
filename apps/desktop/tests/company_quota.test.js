#!/usr/bin/env node
// Zero-dependency Node.js test suite for company quota UI state machine, timing,
// rendering, copy, and bridge confirmation dialog (uses only Node built-in modules).
"use strict";

const assert = require("node:assert/strict");
const fs = require("node:fs");
const path = require("node:path");
const vm = require("node:vm");

const UI_DIR = path.resolve(__dirname, "..", "ui");
const I18N_SRC = fs.readFileSync(path.join(UI_DIR, "i18n.js"), "utf8");
const APP_SRC = fs.readFileSync(path.join(UI_DIR, "app.js"), "utf8");
const BILLING_SRC = fs.readFileSync(path.join(UI_DIR, "billing.js"), "utf8");
const BRIDGE_JS_SRC = fs.readFileSync(path.join(UI_DIR, "bridge.js"), "utf8");

// Minimal DOM node implementation sufficient to inspect rendered controls, text, and events.
class FakeEl {
  constructor(tag, className = "") {
    this.tagName = String(tag || "div").toUpperCase();
    this.className = className;
    this.children = [];
    this.dataset = {};
    this.listeners = {};
    this.disabled = false;
    this.checked = false;
    this.hidden = false;
    this.type = "";
    this.title = "";
    this.value = "";
    this._text = "";
    this._html = "";
  }
  set textContent(v) {
    this._text = String(v ?? "");
    this._html = "";
    this.children = [];
  }
  get textContent() {
    if (this.children.length) {
      return this.children.map((c) => c.textContent).join(" ");
    }
    return this._text || this._html.replace(/<[^>]+>/g, "");
  }
  set innerHTML(v) {
    this._html = String(v ?? "");
    this._text = "";
    this.children = [];
  }
  get innerHTML() {
    return this._html;
  }
  appendChild(child) {
    if (child) this.children.push(child);
    return child;
  }
  append(...items) {
    for (const item of items) {
      if (item) this.appendChild(item);
    }
  }
  addEventListener(ev, fn) {
    (this.listeners[ev] ||= []).push(fn);
  }
  click() {
    if (this.disabled) return false;
    if (this.tagName === "INPUT" && this.type === "checkbox") {
      this.checked = !this.checked;
      for (const fn of this.listeners.change || []) fn({ target: this });
      return true;
    }
    for (const fn of this.listeners.click || []) fn({ target: this, isTrusted: true });
    return true;
  }
  querySelectorAll(pred) {
    const out = [];
    const walk = (n) => {
      for (const c of n.children) {
        if (pred(c)) out.push(c);
        walk(c);
      }
    };
    walk(this);
    return out;
  }
  find(pred) {
    return this.querySelectorAll(pred)[0] || null;
  }
  remove() {}
}

function createHarness(lang = "zh") {
  let nowMs = 1_700_000_000_000;
  let nextTimerId = 1;
  const timers = new Map();
  const sent = [];
  let pane = new FakeEl("div", "spane");
  let invokeImpl = () => Promise.resolve(null);

  const fakeDate = class extends Date {
    constructor(...args) {
      super(...(args.length ? args : [nowMs]));
    }
    static now() {
      return nowMs;
    }
  };

  const ctx = {
    console,
    Date: fakeDate,
    Number,
    String,
    Boolean,
    Array,
    Object,
    Math,
    JSON,
    RegExp,
    Promise,
    navigator: { language: lang },
    localStorage: {
      _m: new Map(),
      getItem(k) { return this._m.has(k) ? this._m.get(k) : null; },
      setItem(k, v) { this._m.set(k, String(v)); },
      key(i) { return Array.from(this._m.keys())[i] || null; },
      get length() { return this._m.size; },
    },
    prefs: { lang },
    online: true,
    settingsOpen: true,
    currentTab: "company_quota",
    account: null,
    window: {},
    document: {
      documentElement: { lang: "" },
      querySelector: () => null,
      querySelectorAll: () => [],
    },
    setTimeout(fn, ms) {
      const id = nextTimerId++;
      timers.set(id, { fn, due: nowMs + (Number(ms) || 0) });
      return id;
    },
    clearTimeout(id) {
      timers.delete(id);
    },
    setInterval() { return 0; },
    clearInterval() {},
    escHtml(s) {
      return String(s ?? "")
        .replace(/&/g, "&amp;")
        .replace(/</g, "&lt;")
        .replace(/>/g, "&gt;");
    },
    el(tag, cls = "", html = "") {
      const n = new FakeEl(tag, cls);
      if (html) n._html = html;
      return n;
    },
    E() {
      return {
        querySelector: () => null,
        classList: { toggle() {} },
      };
    },
    cloudOn: () => true,
    serverText: (s) => String(s || ""),
    heading(key) {
      const h = new FakeEl("h2");
      h.textContent = ctx.t(key);
      return h;
    },
    row(title, detail, control) {
      const r = new FakeEl("div", "setting");
      const w = new FakeEl("div", "what");
      const b = new FakeEl("b");
      b.textContent = title;
      w.appendChild(b);
      if (detail) {
        const sm = new FakeEl("small");
        sm.textContent = detail;
        w.appendChild(sm);
      }
      r.appendChild(w);
      if (control) r.appendChild(control);
      return r;
    },
    check(value, onChange) {
      const c = new FakeEl("input");
      c.type = "checkbox";
      c.checked = !!value;
      c.addEventListener("change", () => onChange(c.checked));
      return c;
    },
    invoke(cmd, args) {
      sent.push({ cmd, args: JSON.parse(JSON.stringify(args || {})) });
      return invokeImpl(cmd, args);
    },
    renderSettings() {
      pane = new FakeEl("div", "spane");
      ctx.companyQuotaTab(pane);
    },
  };
  ctx.window = ctx;
  ctx.globalThis = ctx;

  vm.createContext(ctx);
  vm.runInContext(I18N_SRC, ctx, { filename: "i18n.js" });
  ctx.setLang(lang);
  vm.runInContext(BILLING_SRC, ctx, { filename: "billing.js" });

  function advance(ms) {
    const target = nowMs + ms;
    while (true) {
      let nextId = null;
      let nextDue = Infinity;
      for (const [id, t] of timers.entries()) {
        if (t.due <= target && t.due < nextDue) {
          nextDue = t.due;
          nextId = id;
        }
      }
      if (nextId === null) break;
      const t = timers.get(nextId);
      timers.delete(nextId);
      nowMs = t.due;
      t.fn();
    }
    nowMs = target;
  }

  function lastControlMsg() {
    for (let i = sent.length - 1; i >= 0; i--) {
      if (sent[i].cmd === "control") return sent[i].args.msg;
    }
    return null;
  }

  function controlMsgs() {
    return sent.filter((x) => x.cmd === "control").map((x) => x.args.msg);
  }

  function cqMsgs() {
    return controlMsgs().filter((m) => m.t === "company_quota_get" || m.t === "company_quota_set");
  }

  function getPane() { return pane; }
  function getText() { return pane.textContent; }
  function getSwitch() { return pane.find((n) => n.tagName === "INPUT" && n.type === "checkbox"); }
  function getTurnOffBtn() { return pane.find((n) => n.tagName === "BUTTON" && n.dataset.cqAction === "turn-off"); }
  function getRefreshBtn() {
    return pane.find((n) => n.tagName === "BUTTON" && n.textContent === ctx.t("cq.refresh"));
  }
  function getValues() {
    return pane.querySelectorAll((n) => n.className.split(" ").includes("cqval")).map((n) => n.textContent);
  }
  function setInvoke(fn) { invokeImpl = fn; }

  return {
    ctx,
    sent,
    advance,
    lastControlMsg,
    controlMsgs,
    cqMsgs,
    getPane,
    getText,
    getSwitch,
    getTurnOffBtn,
    getRefreshBtn,
    getValues,
    setInvoke,
  };
}

function fullSnapshot(reqId, overrides = {}) {
  return Object.assign({
    proto: 2,
    request_id: reqId,
    allowed: false,
    balance_micro: 5_000_000,
    available_micro: 4_500_000,
    held_micro: 500_000,
    running_held_micro: 300_000,
    unknown_micro: 200_000,
    balance: "5.00 €",
    available: "4.50 €",
    held: "0.50 €",
    running_held: "0.30 €",
    unknown: "0.20 €",
    holds: [],
    lines: [{ at: 1700000000, kind: "grant", delta: 5_000_000, model: "", note: "init" }],
  }, overrides);
}

const tests = [];
function test(name, fn) { tests.push({ name, fn }); }

// 1. Bidirectional SET timeout -> pending confirmation, auto-reread once, Turn On blocked, Turn Off allowed.
test("SET enable timeout marks pending confirmation, ignores late reply, auto-rereads once, restores confirmed state", () => {
  const h = createHarness("zh");
  h.ctx.renderSettings();
  const get1 = h.cqMsgs()[0];
  assert.equal(get1.t, "company_quota_get");
  h.ctx.onCompanyQuota(JSON.stringify(fullSnapshot(get1.request_id, { allowed: false })));
  assert.ok(h.getText().includes("已关闭"));
  assert.equal(h.getSwitch().checked, false);
  assert.equal(h.getSwitch().disabled, false);

  // User turns ON.
  h.getSwitch().click();
  const set1 = h.cqMsgs()[1];
  assert.equal(set1.t, "company_quota_set");
  assert.equal(set1.allowed, true);
  assert.notEqual(set1.request_id, get1.request_id);

  // 10s timeout -> must NOT show "已关闭" or "已允许"; marks "待确认" and sends ONE confirm GET with new request_id.
  h.advance(10_000);
  const msgsAfterTimeout = h.cqMsgs();
  assert.equal(msgsAfterTimeout.length, 3);
  const reread1 = msgsAfterTimeout[2];
  assert.equal(reread1.t, "company_quota_get");
  assert.notEqual(reread1.request_id, set1.request_id);
  assert.ok(h.getText().includes("待确认"));
  assert.ok(!h.getText().includes("已关闭"));
  assert.ok(!h.getText().includes("已允许"));
  assert.equal(h.getSwitch(), null, "no checkbox that could turn on while pending confirmation");
  assert.equal(h.getTurnOffBtn().disabled, true, "turn-off disabled while confirm GET is in flight");

  // Late reply for the timed-out SET is ignored.
  h.ctx.onCompanyQuota(JSON.stringify(fullSnapshot(set1.request_id, { allowed: false })));
  assert.ok(h.getText().includes("待确认"));

  // Confirm GET returns authoritative allowed: true -> confirmed ON restored.
  h.ctx.onCompanyQuota(JSON.stringify(fullSnapshot(reread1.request_id, { allowed: true })));
  assert.ok(h.getText().includes("已允许"));
  assert.ok(!h.getText().includes("待确认"));
  assert.equal(h.getSwitch().checked, true);
  assert.equal(h.getSwitch().disabled, false);
});

test("SET disable timeout auto-rereads once; if reread also times out, stays pending with Turn Off allowed and Turn On blocked", () => {
  const h = createHarness("zh");
  h.ctx.renderSettings();
  const get1 = h.cqMsgs()[0];
  h.ctx.onCompanyQuota(JSON.stringify(fullSnapshot(get1.request_id, { allowed: true })));
  assert.ok(h.getText().includes("已允许"));

  // User turns OFF.
  h.getSwitch().click();
  const setOff = h.cqMsgs()[1];
  assert.equal(setOff.t, "company_quota_set");
  assert.equal(setOff.allowed, false);

  // SET times out -> auto-reread GET once.
  h.advance(10_000);
  assert.equal(h.cqMsgs().length, 3);
  assert.equal(h.cqMsgs()[2].t, "company_quota_get");

  // Auto-reread GET also times out -> NO second auto-reread; stays "待确认".
  h.advance(10_000);
  assert.equal(h.cqMsgs().length, 3, "must auto-reread only once");
  assert.ok(h.getText().includes("待确认"));
  assert.ok(!h.getText().includes("已允许"));
  assert.ok(!h.getText().includes("已关闭"));

  // Turn On is blocked even programmatically; Turn Off button is enabled and works.
  h.ctx.cqSetAllowed(true);
  assert.equal(h.cqMsgs().length, 3, "Turn On must be rejected while pending confirmation");

  const offBtn = h.getTurnOffBtn();
  assert.ok(offBtn);
  assert.equal(offBtn.disabled, false, "Turn Off remains available while pending confirmation");
  offBtn.click();
  assert.equal(h.cqMsgs().length, 4);
  const setOff2 = h.cqMsgs()[3];
  assert.equal(setOff2.t, "company_quota_set");
  assert.equal(setOff2.allowed, false);
  h.ctx.onCompanyQuota(JSON.stringify(fullSnapshot(setOff2.request_id, { allowed: false })));
  assert.ok(h.getText().includes("已关闭"));
});

// 2. Reconnect & connection switch: clears negotiation, blocks writes on cached snapshot, marks in-flight SET uncertain & rereads on online.
test("Disconnect during SET marks pending confirmation and auto-rereads on reconnect; cached snapshot cannot write before renegotiation", () => {
  const h = createHarness("zh");
  h.ctx.renderSettings();
  const get1 = h.cqMsgs()[0];
  h.ctx.onCompanyQuota(JSON.stringify(fullSnapshot(get1.request_id, { allowed: false })));

  // Start SET true, then lose connection.
  h.getSwitch().click();
  const set1 = h.cqMsgs()[1];
  h.ctx.online = false;
  h.ctx.billingOffline();
  assert.ok(h.getText().includes("待确认"));
  assert.ok(!h.getText().includes("已关闭"));

  // Reconnect triggers auto-reread GET with new ID; writes stay blocked until GET finishes.
  h.ctx.online = true;
  h.ctx.billingOnline();
  assert.equal(h.cqMsgs().length, 3);
  const get2 = h.cqMsgs()[2];
  assert.equal(get2.t, "company_quota_get");
  assert.notEqual(get2.request_id, set1.request_id);
  h.ctx.cqSetAllowed(false);
  assert.equal(h.cqMsgs().length, 3, "cannot write while renegotiation GET is in flight");

  // Confirm GET succeeds -> confirmed state restored.
  h.ctx.onCompanyQuota(JSON.stringify(fullSnapshot(get2.request_id, { allowed: true })));
  assert.ok(h.getText().includes("已允许"));

  // Cached snapshot across disconnect/reconnect with tab closed: cannot write before renegotiation.
  h.ctx.settingsOpen = false;
  h.ctx.online = false;
  h.ctx.billingOffline();
  h.ctx.online = true;
  h.ctx.billingOnline();
  assert.equal(h.cqMsgs().length, 4, "recover offers with GET even when the tab is closed");
  assert.equal(h.cqMsgs()[3].t, "company_quota_get");
  h.ctx.cqSetAllowed(false);
  assert.equal(h.cqMsgs().length, 4, "cached snapshot must NOT allow write before renegotiation completes");

  // Reopening tab after reconnect to a rolled-back old server triggers GET and detects old server.
  h.ctx.settingsOpen = true;
  h.ctx.renderSettings();
  assert.equal(h.cqMsgs().length, 4);
  assert.equal(h.cqMsgs()[3].t, "company_quota_get");
  h.ctx.onCompanyQuota(JSON.stringify({ allowed: true, balance_micro: 0 }));
  assert.ok(h.getText().includes("版本较旧"));
  assert.equal(h.getSwitch(), null);
});

test("Seamless reconnect (billingOnline while SET is in flight) cancels SET, marks pending, and auto-rereads", () => {
  const h = createHarness("zh");
  h.ctx.renderSettings();
  h.ctx.onCompanyQuota(JSON.stringify(fullSnapshot(h.cqMsgs()[0].request_id, { allowed: false })));
  h.getSwitch().click();
  const set1 = h.cqMsgs()[1];
  h.ctx.billingOnline();
  assert.equal(h.cqMsgs().length, 3);
  assert.equal(h.cqMsgs()[2].t, "company_quota_get");
  assert.notEqual(h.cqMsgs()[2].request_id, set1.request_id);
  assert.ok(h.getText().includes("待确认"));
});

// 3. Clicking during refresh (GET in flight) must disable switch and ignore SET.
test("Switch is disabled while GET refresh is in flight and SET cannot replace GET", () => {
  const h = createHarness("zh");
  h.ctx.renderSettings();
  h.ctx.onCompanyQuota(JSON.stringify(fullSnapshot(h.cqMsgs()[0].request_id, { allowed: true })));
  assert.equal(h.getSwitch().disabled, false);

  // Click Refresh.
  h.getRefreshBtn().click();
  const get2 = h.cqMsgs()[1];
  assert.equal(get2.t, "company_quota_get");
  assert.equal(h.getSwitch().disabled, true, "switch must be disabled during refresh");
  assert.equal(h.getRefreshBtn().disabled, true);
  h.ctx.cqSetAllowed(false);
  assert.equal(h.cqMsgs().length, 2, "SET must not replace in-flight GET");

  h.ctx.onCompanyQuota(JSON.stringify(fullSnapshot(get2.request_id, { allowed: true })));
  assert.equal(h.getSwitch().disabled, false);
});

// 4. Old/foreign/no-ID/downgrade packets (Requirement 2).
test("Foreign-ID low-proto and no-ID packets cannot terminate active SET; same-ID downgrade marks pending and rereads", () => {
  const h = createHarness("zh");
  h.ctx.renderSettings();
  const get1 = h.cqMsgs()[0];
  h.ctx.onCompanyQuota(JSON.stringify(fullSnapshot(get1.request_id, { allowed: true })));

  // Start SET false.
  h.getSwitch().click();
  const setB = h.cqMsgs()[1];
  assert.equal(setB.t, "company_quota_set");
  assert.equal(setB.allowed, false);

  // Foreign ID without proto (success and error) -> MUST be ignored.
  h.ctx.onCompanyQuota(JSON.stringify({ request_id: "foreign-1", allowed: true }));
  h.ctx.onCompanyQuotaError(JSON.stringify({ request_id: "foreign-2", message: "old err" }));
  // No-ID packets (with and without proto) during SET -> MUST be ignored, MUST NOT end waiting.
  h.ctx.onCompanyQuota(JSON.stringify({ allowed: true, balance_micro: 0 }));
  h.ctx.onCompanyQuotaError(JSON.stringify({ message: "old no-id err" }));
  h.ctx.onCompanyQuota(JSON.stringify({ proto: 2, allowed: true }));
  assert.equal(h.cqMsgs().length, 2);
  assert.ok(!h.getText().includes("版本较旧"));

  // Real matching proto-2 reply for SET B still succeeds!
  h.ctx.onCompanyQuota(JSON.stringify(fullSnapshot(setB.request_id, { allowed: false })));
  assert.ok(h.getText().includes("已关闭"));

  // Now test same-ID proto downgrade during SET: marks result unknown & triggers confirm GET with new ID.
  h.getSwitch().click();
  const setC = h.cqMsgs()[2];
  assert.equal(setC.allowed, true);
  h.ctx.onCompanyQuota(JSON.stringify({ proto: 1, request_id: setC.request_id, allowed: true }));
  assert.equal(h.cqMsgs().length, 4);
  const confirmGet = h.cqMsgs()[3];
  assert.equal(confirmGet.t, "company_quota_get");
  assert.notEqual(confirmGet.request_id, setC.request_id);
  assert.ok(h.getText().includes("待确认"));

  // Confirm GET succeeds with proto 2 -> restores confirmed state.
  h.ctx.onCompanyQuota(JSON.stringify(fullSnapshot(confirmGet.request_id, { allowed: true })));
  assert.ok(h.getText().includes("已允许"));

  // Same-ID proto downgrade via company_quota_error during SET also marks pending and rereads.
  h.getSwitch().click();
  const setD = h.cqMsgs()[4];
  assert.equal(setD.allowed, false);
  h.ctx.onCompanyQuotaError(JSON.stringify({ request_id: setD.request_id, message: "old err" }));
  assert.equal(h.cqMsgs().length, 6);
  const confirmGet2 = h.cqMsgs()[5];
  assert.equal(confirmGet2.t, "company_quota_get");
  assert.notEqual(confirmGet2.request_id, setD.request_id);
  assert.ok(h.getText().includes("待确认"));
  h.ctx.onCompanyQuota(JSON.stringify(fullSnapshot(confirmGet2.request_id, { allowed: false })));
  assert.ok(h.getText().includes("已关闭"));
});

test("Only unnegotiated first GET treats no-proto/no-ID reply as old server; proto 2 without ID cannot complete GET", () => {
  const h1 = createHarness("zh");
  h1.ctx.renderSettings();
  const get1 = h1.cqMsgs()[0];
  // Foreign ID without proto on first GET must still be ignored.
  h1.ctx.onCompanyQuota(JSON.stringify({ request_id: "other", allowed: true }));
  assert.ok(!h1.getText().includes("版本较旧"));
  // proto 2 without ID cannot complete GET.
  h1.ctx.onCompanyQuota(JSON.stringify({ proto: 2, allowed: true, balance_micro: 0 }));
  assert.ok(!h1.getText().includes("已允许"));
  assert.ok(!h1.getText().includes("版本较旧"));
  // No-ID no-proto reply on unnegotiated first GET immediately marks old server.
  h1.ctx.onCompanyQuota(JSON.stringify({ allowed: true, balance_micro: 0 }));
  assert.ok(h1.getText().includes("版本较旧"));
  assert.equal(h1.getSwitch(), null);

  // After negotiation succeeded once, a later GET ignores no-ID no-proto packets.
  const h2 = createHarness("zh");
  h2.ctx.renderSettings();
  h2.ctx.onCompanyQuota(JSON.stringify(fullSnapshot(h2.cqMsgs()[0].request_id, { allowed: true })));
  h2.getRefreshBtn().click();
  const get2 = h2.cqMsgs()[1];
  h2.ctx.onCompanyQuota(JSON.stringify({ allowed: false, balance_micro: 0 }));
  assert.ok(!h2.getText().includes("版本较旧"));
  h2.ctx.onCompanyQuota(JSON.stringify(fullSnapshot(get2.request_id, { allowed: true })));
  assert.ok(h2.getText().includes("已允许"));
});

// 5. Window records op + target value and re-reads on conflict (Requirement 3).
test("SET reply conflicting with target allowed value marks pending and re-reads with new request_id", () => {
  const h = createHarness("zh");
  h.ctx.renderSettings();
  h.ctx.onCompanyQuota(JSON.stringify(fullSnapshot(h.cqMsgs()[0].request_id, { allowed: true })));

  // Window sends SET allowed=false, but reply with same ID says allowed=true (conflict!).
  h.getSwitch().click();
  const setOff = h.cqMsgs()[1];
  assert.equal(setOff.allowed, false);
  h.ctx.onCompanyQuota(JSON.stringify(fullSnapshot(setOff.request_id, { allowed: true })));
  assert.equal(h.cqMsgs().length, 3);
  const reread = h.cqMsgs()[2];
  assert.equal(reread.t, "company_quota_get");
  assert.notEqual(reread.request_id, setOff.request_id);
  assert.ok(h.getText().includes("待确认"));

  // Re-read resolves authoritative state.
  h.ctx.onCompanyQuota(JSON.stringify(fullSnapshot(reread.request_id, { allowed: false })));
  assert.ok(h.getText().includes("已关闭"));
});

// 6. Unavailable vs Not enabled vs No reply + strict allowed boolean (Requirement 4).
test("Distinguishes no-reply timeout, temporarily unavailable (preserves confirmed OFF & disables Turn On), and not-enabled", () => {
  // 6a. First GET timeout -> "服务器没有回复", NOT "本服务器未开放" or "暂不可用".
  const h1 = createHarness("zh");
  h1.ctx.renderSettings();
  h1.advance(6_000);
  assert.ok(h1.getText().includes("服务器没有回复"));
  assert.ok(!h1.getText().includes("未开放"));
  assert.ok(!h1.getText().includes("暂不可用"));
  assert.equal(h1.getRefreshBtn().disabled, false);

  // 6b. Closed reply -> confirmed OFF, Turn On disabled, Refresh enabled, unavailable hint, no 0.00 €.
  const h2 = createHarness("zh");
  h2.ctx.renderSettings();
  h2.ctx.onCompanyQuota(JSON.stringify({
    proto: 2,
    request_id: h2.cqMsgs()[0].request_id,
    allowed: false,
    closed: true,
    company_quota_unavailable: true,
  }));
  assert.ok(h2.getText().includes("已关闭"));
  assert.ok(h2.getText().includes("暂不可用"));
  assert.ok(!h2.getText().includes("未开放"));
  assert.ok(!h2.getText().includes("0.00 €"));
  assert.equal(h2.getSwitch().checked, false);
  assert.equal(h2.getSwitch().disabled, true, "Turn On must be disabled when closed/unavailable");
  assert.equal(h2.getRefreshBtn().disabled, false);
  h2.ctx.cqSetAllowed(true);
  assert.equal(h2.cqMsgs().length, 1, "programmatic Turn On blocked while unavailable");

  // 6c. Refresh receives disabled/unavailable company_quota_error -> preserves confirmed OFF & shows unavailable (NOT notEnabled).
  h2.getRefreshBtn().click();
  h2.ctx.onCompanyQuotaError(JSON.stringify({
    proto: 2,
    request_id: h2.cqMsgs()[1].request_id,
    message: "company quota is currently disabled or unavailable",
  }));
  assert.ok(h2.getText().includes("已关闭"), "confirmed OFF state must be preserved");
  assert.ok(h2.getText().includes("暂不可用"));
  assert.ok(!h2.getText().includes("未开放"));
  assert.equal(h2.getSwitch().disabled, true);
  assert.equal(h2.getRefreshBtn().disabled, false);

  // 6d. Explicit "not enabled" error -> shows "本服务器未开放".
  const h3 = createHarness("zh");
  h3.ctx.renderSettings();
  h3.ctx.onCompanyQuotaError(JSON.stringify({
    proto: 2,
    request_id: h3.cqMsgs()[0].request_id,
    message: "company quota is not enabled on this server",
  }));
  assert.ok(h3.getText().includes("未开放"));
  assert.ok(!h3.getText().includes("暂不可用"));
  assert.ok(!h3.getText().includes("服务器没有回复"));

  // 6e. Unavailable without boolean `allowed` (and without `closed: true`) MUST NOT default to "已允许".
  const h4 = createHarness("zh");
  h4.ctx.renderSettings();
  h4.ctx.onCompanyQuota(JSON.stringify({
    proto: 2,
    request_id: h4.cqMsgs()[0].request_id,
    company_quota_unavailable: true,
  }));
  assert.ok(h4.getText().includes("待确认"));
  assert.ok(!h4.getText().includes("已允许"));
  assert.ok(!h4.getText().includes("已关闭"));
  assert.equal(h4.getSwitch(), null);
  assert.equal(h4.getTurnOffBtn().disabled, false);

  // 6f. Normal snapshot missing boolean `allowed` MUST NOT default to "已允许".
  const h5 = createHarness("zh");
  h5.ctx.renderSettings();
  const snapNoAllowed = fullSnapshot(h5.cqMsgs()[0].request_id);
  delete snapNoAllowed.allowed;
  h5.ctx.onCompanyQuota(JSON.stringify(snapNoAllowed));
  assert.ok(h5.getText().includes("待确认"));
  assert.ok(!h5.getText().includes("已允许"));
  assert.ok(!h5.getText().includes("已关闭"));
  assert.equal(h5.getSwitch(), null);
  assert.equal(h5.getTurnOffBtn().disabled, false);
});

// 7. Incomplete normal snapshots (missing, null, non-number, string-only) vs real all-zero (Requirement 5).
test("Incomplete or non-numeric amounts show em-dash and refresh prompt; only complete all-zero shows empty notice", () => {
  // 7a. Bare snapshot with no amounts or arrays.
  const h1 = createHarness("zh");
  h1.ctx.renderSettings();
  h1.ctx.onCompanyQuota(JSON.stringify({
    proto: 2,
    request_id: h1.cqMsgs()[0].request_id,
    allowed: true,
  }));
  assert.deepEqual(h1.getValues(), ["—", "—", "—"]);
  assert.ok(h1.getText().includes("不完整"));
  assert.ok(!h1.getText().includes("0.00 €"));
  assert.ok(!h1.getText().includes("余额为零"));

  // 7b. Missing single field (`unknown_micro` missing) -> em-dash & incomplete prompt, no empty notice.
  const h2 = createHarness("zh");
  h2.ctx.renderSettings();
  h2.ctx.onCompanyQuota(JSON.stringify({
    proto: 2,
    request_id: h2.cqMsgs()[0].request_id,
    allowed: true,
    balance_micro: 0,
    available_micro: 0,
    held_micro: 0,
    running_held_micro: 0,
    holds: [],
    lines: [],
  }));
  assert.deepEqual(h2.getValues(), ["0.00 €", "0.00 €", "0.00 €", "—"]);
  assert.ok(h2.getText().includes("不完整"));
  assert.ok(!h2.getText().includes("余额为零"));

  // 7c. Null and string-only values -> em-dash & incomplete prompt, never formatted string or 0.00 €.
  const h3 = createHarness("zh");
  h3.ctx.renderSettings();
  h3.ctx.onCompanyQuota(JSON.stringify({
    proto: 2,
    request_id: h3.cqMsgs()[0].request_id,
    allowed: true,
    balance_micro: null,
    available_micro: "0",
    held_micro: null,
    balance: "12.34 €",
    available: "12.34 €",
    held: "0.00 €",
    holds: [],
    lines: [],
  }));
  assert.deepEqual(h3.getValues(), ["—", "—", "—"]);
  assert.ok(!h3.getText().includes("12.34 €"));
  assert.ok(!h3.getText().includes("0.00 €"));
  assert.ok(h3.getText().includes("不完整"));
  assert.ok(!h3.getText().includes("余额为零"));

  // 7d. Missing `holds` or `lines` array -> incomplete prompt, no empty notice.
  const h4 = createHarness("zh");
  h4.ctx.renderSettings();
  h4.ctx.onCompanyQuota(JSON.stringify({
    proto: 2,
    request_id: h4.cqMsgs()[0].request_id,
    allowed: true,
    balance_micro: 0,
    available_micro: 0,
    held_micro: 0,
    running_held_micro: 0,
    unknown_micro: 0,
    holds: [],
  }));
  assert.ok(h4.getText().includes("不完整"));
  assert.ok(!h4.getText().includes("余额为零"));

  // 7e. Real complete all-zero snapshot -> shows 0.00 € and empty notice (no "not enabled").
  const h5 = createHarness("zh");
  h5.ctx.renderSettings();
  h5.ctx.onCompanyQuota(JSON.stringify({
    proto: 2,
    request_id: h5.cqMsgs()[0].request_id,
    allowed: true,
    balance_micro: 0,
    available_micro: 0,
    held_micro: 0,
    running_held_micro: 0,
    unknown_micro: 0,
    holds: [],
    lines: [],
  }));
  assert.deepEqual(h5.getValues(), ["0.00 €", "0.00 €", "0.00 €", "0.00 €"]);
  assert.ok(h5.getText().includes("余额为零"));
  assert.ok(!h5.getText().includes("不完整"));
  assert.ok(!h5.getText().includes("未开启"));
});

// 8. French wording & trilingual empty account notice (Requirement 6).
test("French allow copy replaces restent facturés and trilingual emptyNotice omits not-enabled wording", () => {
  const expectedFr = "Les appels dont le traitement a déjà commencé seront régularisés selon la consommation réelle.";
  const hFr = createHarness("fr");
  for (const key of ["cq.allowOnD", "cq.allowOffD", "cq.allowPendingD"]) {
    const val = hFr.ctx.t(key);
    assert.ok(!val.includes("restent facturés"), `${key} must not contain restent facturés`);
    assert.ok(val.includes(expectedFr), `${key} must include exact French settlement sentence`);
  }
  const emptyFr = hFr.ctx.t("cq.emptyNotice");
  assert.ok(!/non activé/i.test(emptyFr));
  assert.ok(/administrateur/i.test(emptyFr));

  const hZh = createHarness("zh");
  const emptyZh = hZh.ctx.t("cq.emptyNotice");
  assert.ok(!emptyZh.includes("未开启"));
  assert.ok(emptyZh.includes("管理员"));

  const hEn = createHarness("en");
  const emptyEn = hEn.ctx.t("cq.emptyNotice");
  assert.ok(!/not enabled/i.test(emptyEn));
  assert.ok(/administrator/i.test(emptyEn));
});

// 9. Bridge confirmation dialog shows distinct enable vs disable text (Requirement 7).
test("Bridge __bridgeAsk renders distinct localized label and danger style for enable vs disable", async () => {
  const dialogs = [];
  const ctx = {
    window: {},
    document: { documentElement: { lang: "" }, querySelector: () => null, querySelectorAll: () => [] },
    localStorage: { length: 0, key: () => null, getItem: () => null },
    navigator: { language: "zh" },
    prefs: { lang: "zh" },
    recent: [],
    setTimeout,
    clearTimeout,
    setInterval: () => 1,
    clearInterval: () => {},
    escHtml: (s) => String(s ?? ""),
    el(tag, cls = "", html = "") {
      const n = new FakeEl(tag, cls);
      if (html) n._html = html;
      return n;
    },
    notify: () => {},
    line: () => {},
    invoke: () => Promise.resolve(null),
    dialog(title, body, buttons) {
      dialogs.push({ title, text: body.textContent, buttons });
      return Promise.resolve(false);
    },
  };
  ctx.window = ctx;
  ctx.globalThis = ctx;
  vm.createContext(ctx);
  vm.runInContext(I18N_SRC, ctx, { filename: "i18n.js" });
  ctx.setLang("zh");
  vm.runInContext(BRIDGE_JS_SRC, ctx, { filename: "bridge.js" });

  await ctx.__bridgeAsk({
    kind: "call",
    name: "TestTool",
    what: "开启公司额度（可能产生公司付费） (company_quota_set allowed=true)",
    i18n: "bridge.cqAllowOn",
    danger: true,
    ask: 1,
    secs: 5,
  });
  await ctx.__bridgeAsk({
    kind: "call",
    name: "TestTool",
    what: "关闭公司额度 (company_quota_set allowed=false)",
    i18n: "bridge.cqAllowOff",
    danger: false,
    ask: 2,
    secs: 5,
  });

  assert.equal(dialogs.length, 2);
  assert.notEqual(dialogs[0].text, dialogs[1].text);
  assert.ok(dialogs[0].text.includes("开启公司额度（可能产生公司付费）"));
  assert.equal(dialogs[0].buttons[1][1], "danger");
  assert.ok(dialogs[1].text.includes("关闭公司额度"));
  assert.ok(!dialogs[1].text.includes("可能产生公司付费"));
  assert.equal(dialogs[1].buttons[1][1], "primary");
});

// 10. R-106 Fix 1: Same-ID downgrade during SET preserves cqSeenProto2; no-ID old error/snapshot during confirm GET cannot terminate waiting.
test("Same-ID downgrade during SET followed by no-ID old error keeps confirm GET alive until proto-2 snapshot arrives", () => {
  const h = createHarness("zh");
  h.ctx.renderSettings();
  const get1 = h.cqMsgs()[0];
  h.ctx.onCompanyQuota(JSON.stringify(fullSnapshot(get1.request_id, { allowed: false })));
  assert.ok(h.getText().includes("已关闭"));

  // Start SET allowed=true, receive same-ID proto-1 downgrade -> pauses writes, keeps seen-proto-2, starts confirm GET.
  h.getSwitch().click();
  const set1 = h.cqMsgs()[1];
  assert.equal(set1.t, "company_quota_set");
  assert.equal(set1.allowed, true);
  h.ctx.onCompanyQuota(JSON.stringify({ proto: 1, request_id: set1.request_id, allowed: true }));
  assert.equal(h.cqMsgs().length, 3);
  const confirm1 = h.cqMsgs()[2];
  assert.equal(confirm1.t, "company_quota_get");
  assert.notEqual(confirm1.request_id, set1.request_id);
  assert.ok(h.getText().includes("待确认"));
  assert.ok(!h.getText().includes("版本较旧"));

  // Stray no-ID old error and no-ID old snapshot during confirm GET MUST be ignored (NOT trigger oldServer or drop confirm1).
  h.ctx.onCompanyQuotaError(JSON.stringify({ message: "old no-id error" }));
  h.ctx.onCompanyQuota(JSON.stringify({ allowed: false, balance_micro: 0 }));
  assert.ok(h.getText().includes("待确认"), "must remain pending confirmation");
  assert.ok(!h.getText().includes("版本较旧"), "no-ID old error must not classify connection as old server");
  assert.equal(h.getTurnOffBtn().disabled, true, "writes remain blocked until proto-2 confirm GET succeeds");

  // Matching proto-2 snapshot for confirm1 still arrives and restores confirmed state & write capability!
  h.ctx.onCompanyQuota(JSON.stringify(fullSnapshot(confirm1.request_id, { allowed: true })));
  assert.ok(h.getText().includes("已允许"));
  assert.ok(!h.getText().includes("待确认"));
  assert.ok(!h.getText().includes("版本较旧"));
  assert.equal(h.getSwitch().checked, true);
  assert.equal(h.getSwitch().disabled, false);

  // If confirm GET after same-ID downgrade times out, writes remain blocked, and manual Refresh STILL ignores no-ID old errors.
  h.getSwitch().click();
  const set2 = h.cqMsgs()[3];
  h.ctx.onCompanyQuotaError(JSON.stringify({ proto: 1, request_id: set2.request_id, message: "downgraded" }));
  const confirm2 = h.cqMsgs()[4];
  assert.equal(confirm2.t, "company_quota_get");
  h.advance(10_000);
  assert.ok(h.getText().includes("待确认"));
  assert.equal(h.getTurnOffBtn().disabled, true, "cannot write after downgrade until proto-2 re-confirmed");
  h.ctx.cqSetAllowed(false);
  assert.equal(h.cqMsgs().length, 5, "programmatic write blocked while cqCanWrite is false");

  h.getRefreshBtn().click();
  const get3 = h.cqMsgs()[5];
  h.ctx.onCompanyQuotaError(JSON.stringify({ message: "another no-id error" }));
  assert.ok(!h.getText().includes("版本较旧"), "connection already saw proto 2; no-ID error must not fail as old server");
  h.ctx.onCompanyQuota(JSON.stringify(fullSnapshot(get3.request_id, { allowed: false })));
  assert.ok(h.getText().includes("已关闭"));
  assert.equal(h.getSwitch().disabled, false);
});

// 11. Bidirectional out-of-order success and error packets (stale/foreign error vs active success, and stale/foreign success vs active error).
test("Bidirectional out-of-order success and error replies are strictly filtered by active request_id", () => {
  // Direction A: stale error for timed-out request + foreign error arrive while active confirm GET is awaiting success.
  const h1 = createHarness("zh");
  h1.ctx.renderSettings();
  const g1 = h1.cqMsgs()[0];
  h1.ctx.onCompanyQuota(JSON.stringify(fullSnapshot(g1.request_id, { allowed: false })));

  h1.getSwitch().click();
  const s1 = h1.cqMsgs()[1];
  h1.advance(10_000); // s1 times out -> confirm GET g2 sent
  const g2 = h1.cqMsgs()[2];
  assert.equal(g2.t, "company_quota_get");

  // Out-of-order error for s1 and foreign error arrive before g2's success -> both ignored.
  h1.ctx.onCompanyQuotaError(JSON.stringify({ proto: 2, request_id: s1.request_id, message: "company quota is temporarily unavailable" }));
  h1.ctx.onCompanyQuotaError(JSON.stringify({ proto: 2, request_id: "foreign-err", message: "not enabled" }));
  assert.ok(h1.getText().includes("待确认"));
  assert.ok(!h1.getText().includes("暂不可用"));
  assert.ok(!h1.getText().includes("未开放"));

  // Real g2 success arrives -> completes cleanly.
  h1.ctx.onCompanyQuota(JSON.stringify(fullSnapshot(g2.request_id, { allowed: true })));
  assert.ok(h1.getText().includes("已允许"));
  assert.ok(!h1.getText().includes("待确认"));

  // Late error for already-completed g2 is ignored.
  h1.ctx.onCompanyQuotaError(JSON.stringify({ proto: 2, request_id: g2.request_id, message: "company quota is temporarily unavailable" }));
  assert.ok(h1.getText().includes("已允许"));
  assert.ok(!h1.getText().includes("暂不可用"));

  // Direction B: stale success for timed-out request + foreign success arrive while active confirm GET will receive an error.
  const h2 = createHarness("zh");
  h2.ctx.renderSettings();
  const g3 = h2.cqMsgs()[0];
  h2.ctx.onCompanyQuota(JSON.stringify(fullSnapshot(g3.request_id, { allowed: false })));

  h2.getSwitch().click();
  const s2 = h2.cqMsgs()[1];
  h2.advance(10_000); // s2 times out -> confirm GET g4 sent
  const g4 = h2.cqMsgs()[2];

  // Out-of-order success for s2 and foreign success arrive before g4's error -> both ignored.
  h2.ctx.onCompanyQuota(JSON.stringify(fullSnapshot(s2.request_id, { allowed: true })));
  h2.ctx.onCompanyQuota(JSON.stringify(fullSnapshot("foreign-ok", { allowed: true })));
  assert.ok(h2.getText().includes("待确认"));
  assert.ok(!h2.getText().includes("已允许"));

  // Real g4 error arrives (unavailable) -> stays pending confirmation + unavailable, never adopts s2's stale allowed=true.
  h2.ctx.onCompanyQuotaError(JSON.stringify({ proto: 2, request_id: g4.request_id, message: "company quota is temporarily unavailable" }));
  assert.ok(h2.getText().includes("待确认"));
  assert.ok(h2.getText().includes("暂不可用"));
  assert.ok(!h2.getText().includes("已允许"));

  // Late success for already-finished g4 is ignored.
  h2.ctx.onCompanyQuota(JSON.stringify(fullSnapshot(g4.request_id, { allowed: true })));
  assert.ok(h2.getText().includes("待确认"));
  assert.ok(!h2.getText().includes("已允许"));
});

// 12. R-106 Fix 2a: Non-write disconnect + another terminal changes value before reconnect.
test("Non-write disconnect immediately marks auth pending & balances historical; reconnect picks up other terminal change", () => {
  const h = createHarness("zh");
  h.ctx.renderSettings();
  const get1 = h.cqMsgs()[0];
  h.ctx.onCompanyQuota(JSON.stringify(fullSnapshot(get1.request_id, { allowed: false, balance_micro: 5_000_000, available_micro: 4_500_000 })));
  assert.ok(h.getText().includes("已关闭"));
  assert.ok(!h.getText().includes("历史数据"));

  // Disconnect while NOT writing: authorization MUST immediately become pending, old balance marked historical.
  h.ctx.online = false;
  h.ctx.billingOffline();
  assert.ok(h.getText().includes("待确认"), "must immediately mark pending confirmation on disconnect");
  assert.ok(h.getText().includes("历史数据"), "retained old balance must be marked as historical data");
  assert.ok(!h.getText().includes("已关闭"), "must not keep showing confirmed OFF across disconnect");
  assert.ok(!h.getText().includes("已允许"));
  assert.equal(h.getSwitch(), null);
  assert.equal(h.getTurnOffBtn().disabled, true);

  // Another terminal turns company quota ON while disconnected; now this client reconnects.
  h.ctx.online = true;
  h.ctx.billingOnline();
  assert.equal(h.cqMsgs().length, 2);
  const get2 = h.cqMsgs()[1];
  assert.equal(get2.t, "company_quota_get");
  assert.ok(h.getText().includes("待确认"), "remains pending while reconnect GET is in flight");
  assert.ok(h.getText().includes("历史数据"));
  assert.ok(!h.getText().includes("已关闭"));

  // New snapshot reflects other terminal's change (allowed=true, updated balance).
  h.ctx.onCompanyQuota(JSON.stringify(fullSnapshot(get2.request_id, {
    allowed: true,
    balance_micro: 4_000_000,
    available_micro: 3_500_000,
    held_micro: 500_000,
    running_held_micro: 300_000,
    unknown_micro: 200_000,
  })));
  assert.ok(h.getText().includes("已允许"));
  assert.ok(!h.getText().includes("待确认"));
  assert.ok(!h.getText().includes("历史数据"));
  assert.equal(h.getSwitch().checked, true);
  assert.equal(h.getSwitch().disabled, false);
  assert.ok(h.getValues().includes("4.00 €"));
});

// 13. R-106 Fix 2b: Reconnect GET timeout and unavailable MUST NOT reuse old ON or OFF state; explicit closed or Turn Off resolves it.
test("Non-write reconnect GET timeout and unavailable never reuse old ON/OFF; Turn Off and explicit closed resolve state", () => {
  // 13a. Read OFF -> disconnect -> reconnect -> GET times out (11s) -> must NOT show "已关闭" or "不再开始新的公司额度调用".
  const h1 = createHarness("zh");
  h1.ctx.renderSettings();
  h1.ctx.onCompanyQuota(JSON.stringify(fullSnapshot(h1.cqMsgs()[0].request_id, { allowed: false })));
  assert.ok(h1.getText().includes("已关闭"));

  h1.ctx.online = false;
  h1.ctx.billingOffline();
  h1.ctx.online = true;
  h1.ctx.billingOnline();
  assert.equal(h1.cqMsgs().length, 2);
  h1.advance(11_000);
  assert.ok(h1.getText().includes("待确认"));
  assert.ok(h1.getText().includes("服务器没有回复"));
  assert.ok(h1.getText().includes("历史数据"));
  assert.ok(!h1.getText().includes("已关闭"), "must not reuse old OFF after reconnect GET timeout");
  assert.ok(!h1.getText().includes("已允许"));
  assert.ok(!h1.getText().includes("子任务等待自己的订阅重置"));
  assert.equal(h1.getSwitch(), null);
  assert.equal(h1.getTurnOffBtn().disabled, true, "cannot write before new connection negotiates proto 2");
  assert.equal(h1.getRefreshBtn().disabled, false);

  // 13b. Read ON -> seamless reconnect -> GET times out -> must NOT reuse old ON.
  const h2 = createHarness("zh");
  h2.ctx.renderSettings();
  h2.ctx.onCompanyQuota(JSON.stringify(fullSnapshot(h2.cqMsgs()[0].request_id, { allowed: true })));
  h2.ctx.billingOnline();
  assert.equal(h2.cqMsgs().length, 2);
  h2.advance(11_000);
  assert.ok(h2.getText().includes("待确认"));
  assert.ok(h2.getText().includes("历史数据"));
  assert.ok(!h2.getText().includes("已允许"), "must not reuse old ON after reconnect GET timeout");
  assert.equal(h2.getSwitch(), null);

  // 13c. Read OFF -> disconnect -> reconnect -> GET returns unavailable -> stays pending (NOT old OFF), Turn On blocked, Turn Off allowed -> explicit closed confirms OFF.
  const h3 = createHarness("zh");
  h3.ctx.renderSettings();
  h3.ctx.onCompanyQuota(JSON.stringify(fullSnapshot(h3.cqMsgs()[0].request_id, { allowed: false })));
  h3.ctx.online = false;
  h3.ctx.billingOffline();
  h3.ctx.online = true;
  h3.ctx.billingOnline();
  const getReconn = h3.cqMsgs()[1];
  h3.ctx.onCompanyQuotaError(JSON.stringify({
    proto: 2,
    request_id: getReconn.request_id,
    message: "company quota is temporarily unavailable",
  }));
  assert.ok(h3.getText().includes("待确认"), "unavailable after reconnect must stay pending, not reuse old OFF");
  assert.ok(h3.getText().includes("暂不可用"));
  assert.ok(!h3.getText().includes("已关闭"));
  assert.ok(!h3.getText().includes("已允许"));
  assert.equal(h3.getSwitch(), null);
  h3.ctx.cqSetAllowed(true);
  assert.equal(h3.cqMsgs().length, 2, "Turn On blocked while pending/unavailable");

  // User clicks Turn Off (重新关闭) -> sends SET allowed=false -> explicit closed reply confirms OFF.
  const offBtn = h3.getTurnOffBtn();
  assert.ok(offBtn);
  assert.equal(offBtn.disabled, false, "Turn Off enabled after proto-2 reply on new connection");
  offBtn.click();
  const setOff = h3.cqMsgs()[2];
  assert.equal(setOff.t, "company_quota_set");
  assert.equal(setOff.allowed, false);
  h3.ctx.onCompanyQuota(JSON.stringify({
    proto: 2,
    request_id: setOff.request_id,
    allowed: false,
    closed: true,
    company_quota_unavailable: true,
  }));
  assert.ok(h3.getText().includes("已关闭"), "explicit closed reply restores confirmed OFF");
  assert.ok(!h3.getText().includes("待确认"));
  assert.equal(h3.getSwitch().checked, false);
  assert.equal(h3.getSwitch().disabled, true);

  // 13d. Previously closed:true -> disconnect -> reconnect -> GET returns unavailable -> must NOT reuse old closed OFF.
  h3.ctx.online = false;
  h3.ctx.billingOffline();
  assert.ok(h3.getText().includes("待确认"));
  assert.ok(!h3.getText().includes("已关闭"));
  h3.ctx.online = true;
  h3.ctx.billingOnline();
  const getReconn2 = h3.cqMsgs()[3];
  h3.ctx.onCompanyQuotaError(JSON.stringify({
    proto: 2,
    request_id: getReconn2.request_id,
    message: "company quota is currently disabled",
  }));
  assert.ok(h3.getText().includes("待确认"));
  assert.ok(!h3.getText().includes("已关闭"));
  assert.equal(h3.getSwitch(), null);
});

// 14. Confirm reread times out again after SET enable timeout, then user re-closes (回读再超时、重新关闭).
test("SET enable timeout followed by confirm reread timeout stays pending and allows re-closing to confirmed OFF", () => {
  const h = createHarness("zh");
  h.ctx.renderSettings();
  h.ctx.onCompanyQuota(JSON.stringify(fullSnapshot(h.cqMsgs()[0].request_id, { allowed: false })));

  // Enable times out -> one auto-reread GET -> reread also times out.
  h.getSwitch().click();
  assert.equal(h.cqMsgs()[1].allowed, true);
  h.advance(10_000);
  assert.equal(h.cqMsgs().length, 3);
  assert.equal(h.cqMsgs()[2].t, "company_quota_get");
  h.advance(10_000);
  assert.equal(h.cqMsgs().length, 3, "no second automatic reread");
  assert.ok(h.getText().includes("待确认"));
  assert.ok(h.getText().includes("服务器没有回复"));
  assert.ok(!h.getText().includes("已允许"));
  assert.ok(!h.getText().includes("已关闭"));
  assert.equal(h.getSwitch(), null);

  // Turn On is blocked; user re-closes via Turn Off button -> confirmed OFF.
  h.ctx.cqSetAllowed(true);
  assert.equal(h.cqMsgs().length, 3);
  const offBtn = h.getTurnOffBtn();
  assert.equal(offBtn.disabled, false);
  offBtn.click();
  const setClose = h.cqMsgs()[3];
  assert.equal(setClose.t, "company_quota_set");
  assert.equal(setClose.allowed, false);
  h.ctx.onCompanyQuota(JSON.stringify(fullSnapshot(setClose.request_id, { allowed: false })));
  assert.ok(h.getText().includes("已关闭"));
  assert.ok(!h.getText().includes("待确认"));
  assert.equal(h.getSwitch().checked, false);
});

// 15. R-106 Fix 3a: Contradictory micro-euro amounts prompt refresh and suppress empty-account notice.
test("Contradictory amounts prompt refresh and suppress empty-account notice", () => {
  // 15a. Codex exact counterexample: balance=0, available=0, held=0, running=300000, unknown=200000, empty holds/lines.
  const h1 = createHarness("zh");
  h1.ctx.renderSettings();
  h1.ctx.onCompanyQuota(JSON.stringify({
    proto: 2,
    request_id: h1.cqMsgs()[0].request_id,
    allowed: true,
    balance_micro: 0,
    available_micro: 0,
    held_micro: 0,
    running_held_micro: 300_000,
    unknown_micro: 200_000,
    holds: [],
    lines: [],
  }));
  assert.ok(h1.getText().includes("不一致"), "must flag inconsistent amounts");
  assert.ok(h1.getText().includes("刷新"), "must prompt refresh");
  assert.ok(!h1.getText().includes("余额为零"), "must NOT show empty-account notice on contradictory amounts");

  // 15b. available_micro !== balance_micro - held_micro.
  const h2 = createHarness("zh");
  h2.ctx.renderSettings();
  h2.ctx.onCompanyQuota(JSON.stringify({
    proto: 2,
    request_id: h2.cqMsgs()[0].request_id,
    allowed: true,
    balance_micro: 5_000_000,
    available_micro: 5_000_000,
    held_micro: 500_000,
    running_held_micro: 300_000,
    unknown_micro: 200_000,
    holds: [],
    lines: [],
  }));
  assert.ok(h2.getText().includes("不一致"));
  assert.ok(h2.getText().includes("刷新"));
  assert.ok(!h2.getText().includes("余额为零"));

  // 15c. Zero balance & available with non-zero consistent held (available !== balance - held).
  const h3 = createHarness("zh");
  h3.ctx.renderSettings();
  h3.ctx.onCompanyQuota(JSON.stringify({
    proto: 2,
    request_id: h3.cqMsgs()[0].request_id,
    allowed: true,
    balance_micro: 0,
    available_micro: 0,
    held_micro: 500_000,
    running_held_micro: 300_000,
    unknown_micro: 200_000,
    holds: [],
    lines: [],
  }));
  assert.ok(h3.getText().includes("不一致"));
  assert.ok(!h3.getText().includes("余额为零"));

  // 15d. Negative split hold cancelling out to 0.
  const h4 = createHarness("zh");
  h4.ctx.renderSettings();
  h4.ctx.onCompanyQuota(JSON.stringify({
    proto: 2,
    request_id: h4.cqMsgs()[0].request_id,
    allowed: true,
    balance_micro: 0,
    available_micro: 0,
    held_micro: 0,
    running_held_micro: -200_000,
    unknown_micro: 200_000,
    holds: [],
    lines: [],
  }));
  assert.ok(h4.getText().includes("不一致"));
  assert.ok(!h4.getText().includes("余额为零"));
});

// 16. R-106 Fix 3b: Fractional and unsafe-integer micro-euro amounts are rejected (never truncated), prompt refresh, and suppress empty-account notice.
test("Fractional and unsafe-integer micro-euro amounts show em-dash, prompt refresh, and suppress empty-account notice", () => {
  // 16a. Fractional top-level micro amounts.
  const h1 = createHarness("zh");
  h1.ctx.renderSettings();
  h1.ctx.onCompanyQuota(JSON.stringify({
    proto: 2,
    request_id: h1.cqMsgs()[0].request_id,
    allowed: true,
    balance_micro: 0.5,
    available_micro: 0.5,
    held_micro: 0,
    running_held_micro: 0,
    unknown_micro: 0,
    holds: [],
    lines: [],
  }));
  assert.deepEqual(h1.getValues(), ["—", "—", "0.00 €", "0.00 €"]);
  assert.ok(h1.getText().includes("刷新"));
  assert.ok(!h1.getText().includes("余额为零"));

  // 16b. Fractional split holds.
  const h2 = createHarness("zh");
  h2.ctx.renderSettings();
  h2.ctx.onCompanyQuota(JSON.stringify({
    proto: 2,
    request_id: h2.cqMsgs()[0].request_id,
    allowed: true,
    balance_micro: 1_000_000,
    available_micro: 999_800,
    held_micro: 200,
    running_held_micro: 120.5,
    unknown_micro: 79.5,
    holds: [],
    lines: [],
  }));
  assert.deepEqual(h2.getValues(), ["1.00 €", "0.9998 €", "—", "—"]);
  assert.ok(h2.getText().includes("刷新"));
  assert.ok(!h2.getText().includes("余额为零"));

  // 16c. Unsafe integers beyond Number.MAX_SAFE_INTEGER.
  const unsafe = Number.MAX_SAFE_INTEGER + 1;
  const h3 = createHarness("zh");
  h3.ctx.renderSettings();
  h3.ctx.onCompanyQuota(JSON.stringify({
    proto: 2,
    request_id: h3.cqMsgs()[0].request_id,
    allowed: true,
    balance_micro: unsafe,
    available_micro: unsafe,
    held_micro: 0,
    running_held_micro: 0,
    unknown_micro: 0,
    holds: [],
    lines: [],
  }));
  assert.deepEqual(h3.getValues(), ["—", "—", "0.00 €", "0.00 €"]);
  assert.ok(h3.getText().includes("刷新"));
  assert.ok(!h3.getText().includes("余额为零"));

  // 16d. Fractional hold/statement-line micro fields render em-dash and prompt refresh.
  const h4 = createHarness("zh");
  h4.ctx.renderSettings();
  h4.ctx.onCompanyQuota(JSON.stringify({
    proto: 2,
    request_id: h4.cqMsgs()[0].request_id,
    allowed: true,
    balance_micro: 1_000_000,
    available_micro: 1_000_000,
    held_micro: 0,
    running_held_micro: 0,
    unknown_micro: 0,
    holds: [{ created_at: 1700000000, reference: "t1", amount: 123.5, spent: 0 }],
    lines: [{ at: 1700000000, kind: "usage", delta: -0.5, model: "claude", note: "frac" }],
  }));
  assert.ok(h4.getText().includes("不一致"));
  assert.ok(h4.getText().includes("刷新"));
  assert.ok(!h4.getText().includes("0.000123 €"), "fractional hold amount must not be truncated");
  assert.equal(h4.ctx.cqEuro(123.5), "—");
  assert.equal(h4.ctx.cqEuro(unsafe), "—");
});

// Full app.js + billing.js + i18n.js VM harness to exercise real connection switching,
// active connection deletion, online URL editing, late status/quota replies, and reconnect failures.
function createAppHarness(opts = {}) {
  const lang = opts.lang || "zh";
  const connections = JSON.parse(JSON.stringify(opts.connections || [
    { id: "c1", name: "Account A", url: "wss://a.example", pin: "pin-a", root: "", profile: "pa", joined: true },
    { id: "c2", name: "Account B", url: "wss://b.example", pin: "pin-b", root: "", profile: "pb", joined: true },
  ]));
  const activeId = opts.active || connections[0].id;
  let nowMs = 1_700_000_000_000;
  let nextTimerId = 1;
  const timers = new Map();
  const invokes = [];
  const listeners = new Map();
  const elementsById = new Map();

  class AppEl {
    constructor(tag = "div", className = "") {
      this.tagName = String(tag).toUpperCase();
      this.className = className;
      this.id = "";
      this.children = [];
      this.parentElement = null;
      this.dataset = {};
      this.listeners = {};
      this.disabled = false;
      this.checked = false;
      this.hidden = false;
      this.type = "";
      this.title = "";
      this.value = "";
      this.placeholder = "";
      this.spellcheck = false;
      this.scrollTop = 0;
      this.scrollHeight = 0;
      this.files = [];
      this.options = [];
      this.selectedOptions = [];
      this.selectedIndex = 0;
      this._text = "";
      this._html = "";
      this.style = {
        _props: new Map(),
        setProperty(k, v) { this._props.set(k, String(v)); },
        removeProperty(k) { this._props.delete(k); },
      };
      this.classList = {
        _el: this,
        add(...cls) {
          const set = new Set((this._el.className || "").split(/\s+/).filter(Boolean));
          for (const c of cls) set.add(c);
          this._el.className = Array.from(set).join(" ");
        },
        remove(...cls) {
          const set = new Set((this._el.className || "").split(/\s+/).filter(Boolean));
          for (const c of cls) set.delete(c);
          this._el.className = Array.from(set).join(" ");
        },
        toggle(c, force) {
          const set = new Set((this._el.className || "").split(/\s+/).filter(Boolean));
          const on = force === undefined ? !set.has(c) : !!force;
          if (on) set.add(c); else set.delete(c);
          this._el.className = Array.from(set).join(" ");
          return on;
        },
        contains(c) {
          return (this._el.className || "").split(/\s+/).includes(c);
        },
      };
    }
    set textContent(v) { this._text = String(v ?? ""); this._html = ""; this.children = []; }
    get textContent() {
      if (this.children.length) return this.children.map((c) => c.textContent).join(" ");
      return this._text || this._html.replace(/<[^>]+>/g, "");
    }
    set innerHTML(v) {
      this._html = String(v ?? "");
      this._text = "";
      this.children = [];
      const re = /<([a-z0-9]+)\b([^>]*)>/gi;
      let m;
      while ((m = re.exec(this._html)) !== null) {
        const attrs = m[2] || "";
        const cm = /class=['"]([^'"]+)['"]/i.exec(attrs);
        const child = new AppEl(m[1], cm ? cm[1] : "");
        this.appendChild(child);
      }
    }
    get innerHTML() { return this._html; }
    get lastChild() { return this.children[this.children.length - 1] || null; }
    get firstChild() { return this.children[0] || null; }
    appendChild(child) {
      if (child) {
        if (typeof child === "string") {
          const t = new AppEl("#text"); t.textContent = child; child = t;
        }
        child.parentElement = this;
        this.children.push(child);
      }
      return child;
    }
    append(...items) { for (const i of items) if (i) this.appendChild(i); }
    prepend(...items) {
      const add = [];
      for (let i of items) {
        if (!i) continue;
        if (typeof i === "string") { const t = new AppEl("#text"); t.textContent = i; i = t; }
        if (i.parentElement) i.remove();
        i.parentElement = this; add.push(i);
      }
      this.children = add.concat(this.children);
    }
    replaceChildren(...items) { this.children = []; this._html = ""; this._text = ""; this.append(...items); }
    insertAdjacentElement(_pos, node) { if (this.parentElement) this.parentElement.appendChild(node); return node; }
    insertBefore(node) { return this.appendChild(node); }
    after(...items) { if (this.parentElement) this.parentElement.append(...items); }
    before(...items) { if (this.parentElement) this.parentElement.append(...items); }
    addEventListener(ev, fn) { (this.listeners[ev] ||= []).push(fn); }
    removeEventListener(ev, fn) {
      if (!this.listeners[ev]) return;
      this.listeners[ev] = this.listeners[ev].filter((f) => f !== fn);
    }
    setAttribute(k, v) { this[k] = v; }
    getAttribute(k) { return this[k] ?? null; }
    removeAttribute(k) { delete this[k]; }
    focus() {}
    blur() {}
    remove() {
      if (this.parentElement) {
        this.parentElement.children = this.parentElement.children.filter((c) => c !== this);
        this.parentElement = null;
      }
    }
    contains(node) {
      if (node === this) return true;
      return this.children.some((c) => c.contains(node));
    }
    closest() { return null; }
    querySelectorAll(sel) {
      const out = [];
      const parts = typeof sel === "string" ? sel.split(",").map((s) => s.trim()).filter(Boolean) : [sel];
      const matchOne = (n, s) => {
        if (typeof s === "function") return s(n);
        if (s.startsWith(".")) return n.classList.contains(s.slice(1));
        if (s.startsWith("button[data-tab='")) {
          const tab = s.slice("button[data-tab='".length, -2);
          return n.tagName === "BUTTON" && n.dataset.tab === tab;
        }
        if (s.includes(".")) {
          const [tag, cls] = s.split(".");
          return (!tag || n.tagName.toLowerCase() === tag.toLowerCase()) && n.classList.contains(cls);
        }
        return n.tagName.toLowerCase() === s.toLowerCase();
      };
      const match = (n) => parts.some((s) => matchOne(n, s));
      const walk = (n) => {
        for (const c of n.children) {
          if (match(c)) out.push(c);
          walk(c);
        }
      };
      walk(this);
      return out;
    }
    querySelector(sel) { return this.querySelectorAll(sel)[0] || null; }
    click() {
      if (this.disabled) return false;
      if (this.tagName === "INPUT" && this.type === "checkbox") {
        this.checked = !this.checked;
        return this.fire("change");
      }
      return this.fire("click");
    }
    fire(ev) {
      const fns = this.listeners[ev] || [];
      const results = [];
      for (const fn of fns) results.push(fn({ target: this, preventDefault() {}, stopPropagation() {} }));
      return results;
    }
  }

  const getEl = (id) => {
    if (!elementsById.has(id)) {
      const node = new AppEl("div");
      node.id = id;
      if (id === "arcsec") node.appendChild(new AppEl("span", "caret"));
      if (id === "r-side") node.appendChild(new AppEl("path"));
      elementsById.set(id, node);
    }
    return elementsById.get(id);
  };

  let backendRunning = false;
  let invokeHandler = opts.invokeHandler || null;

  const localStore = new Map();
  localStore.set("c2ly-prefs", JSON.stringify({
    lang,
    look: "cloud",
    theme: "system",
    autoConnect: false,
    connected: false,
    connections,
    active: activeId,
    folders: [],
    lastFolder: "",
  }));

  const fakeDate = class extends Date {
    constructor(...args) { super(...(args.length ? args : [nowMs])); }
    static now() { return nowMs; }
  };

  const docBody = new AppEl("body");
  const versionEl = new AppEl("div", "version");
  const composerEl = new AppEl("div", "composer");
  docBody.appendChild(versionEl);
  docBody.appendChild(composerEl);
  const docEl = new AppEl("html");

  const ctx = {
    console,
    Date: fakeDate,
    Number,
    String,
    Boolean,
    Array,
    Object,
    Math,
    JSON,
    RegExp,
    Promise,
    Set,
    Map,
    Error,
    TypeError,
    Uint8Array,
    TextDecoder,
    TextEncoder,
    atob,
    btoa,
    performance: { now: () => nowMs },
    navigator: { language: lang, platform: "MacIntel", clipboard: { writeText: async () => {} } },
    localStorage: {
      getItem: (k) => (localStore.has(k) ? localStore.get(k) : null),
      setItem: (k, v) => localStore.set(k, String(v)),
      removeItem: (k) => localStore.delete(k),
      key: (i) => Array.from(localStore.keys())[i] || null,
      get length() { return localStore.size; },
    },
    matchMedia: () => ({ matches: false, addEventListener() {} }),
    MutationObserver: class { observe() {} disconnect() {} },
    ResizeObserver: class { observe() {} disconnect() {} },
    Notification: { permission: "denied" },
    AudioContext: function () {},
    setTimeout(fn, ms) {
      const id = nextTimerId++;
      timers.set(id, { fn, due: nowMs + (Number(ms) || 0) });
      return id;
    },
    clearTimeout(id) { timers.delete(id); },
    setInterval() { return 0; },
    clearInterval() {},
    requestAnimationFrame(fn) { return ctx.setTimeout(fn, 0); },
    document: {
      documentElement: docEl,
      body: docBody,
      activeElement: null,
      hidden: false,
      getElementById: getEl,
      createElement: (tag) => new AppEl(tag),
      createElementNS: (_ns, tag) => new AppEl(tag),
      createTextNode: (txt) => { const n = new AppEl("#text"); n.textContent = txt; return n; },
      querySelector: (sel) => (sel === ".version" ? versionEl : docBody.querySelector(sel)),
      querySelectorAll: (sel) => docBody.querySelectorAll(sel),
      addEventListener() {},
      removeEventListener() {},
    },
    window: {},
    __TAURI__: {
      core: {
        invoke(cmd, args) {
          invokes.push({ cmd, args: args ? JSON.parse(JSON.stringify(args)) : {} });
          if (invokeHandler) {
            const handled = invokeHandler(cmd, args, {
              getBackendRunning: () => backendRunning,
              setBackendRunning: (v) => { backendRunning = !!v; },
            });
            if (handled !== undefined) return handled;
          }
          if (cmd === "is_running") return Promise.resolve(backendRunning);
          if (cmd === "start") { backendRunning = true; return Promise.resolve(null); }
          if (cmd === "stop") { backendRunning = false; return Promise.resolve(null); }
          return Promise.resolve(null);
        },
      },
      event: {
        listen(name, fn) {
          (listeners.get(name) || listeners.set(name, []).get(name)).push(fn);
          return Promise.resolve(() => {});
        },
      },
      app: { getVersion: () => Promise.resolve("0.0.0-test") },
    },
    addEventListener() {},
    removeEventListener() {},
    privacyGate(_lang, cb) { cb(_lang); },
    drawAccount() {},
    askConfirm: async () => true,
    askText: async () => null,
    tell() {},
  };
  ctx.window = ctx;
  ctx.globalThis = ctx;

  vm.createContext(ctx);
  vm.runInContext(I18N_SRC, ctx, { filename: "i18n.js" });
  ctx.setLang(lang);
  vm.runInContext(APP_SRC, ctx, { filename: "app.js" });
  vm.runInContext(BILLING_SRC, ctx, { filename: "billing.js" });
  // Ensure test-overridable helpers stay bound cleanly.
  ctx.askConfirm = async () => true;
  ctx.tell = () => {};

  function emit(name, payload) {
    for (const fn of listeners.get(name) || []) fn({ payload });
  }
  function advance(ms) {
    const target = nowMs + ms;
    while (true) {
      let nextId = null;
      let nextDue = Infinity;
      for (const [id, t] of timers.entries()) {
        if (t.due <= target && t.due < nextDue) { nextDue = t.due; nextId = id; }
      }
      if (nextId === null) break;
      const t = timers.get(nextId);
      timers.delete(nextId);
      nowMs = t.due;
      t.fn();
    }
    nowMs = target;
  }
  function cqMsgs() {
    return invokes
      .filter((x) => x.cmd === "control" && x.args && x.args.msg && /^company_quota_/.test(x.args.msg.t))
      .map((x) => x.args.msg);
  }
  function setInvokeHandler(fn) { invokeHandler = fn; }
  async function flushMicrotasks() {
    for (let i = 0; i < 8; i++) await Promise.resolve();
  }

  function get(expr) { return vm.runInContext(expr, ctx); }
  function set(code) { return vm.runInContext(code, ctx); }

  function confirmDialog() {
    const dlg = docBody.querySelector(".dlgback");
    assert.ok(dlg, "confirmation dialog should be open");
    const btn = dlg.querySelector("button.danger") || dlg.querySelector("button.primary");
    assert.ok(btn, "confirmation button should exist");
    btn.click();
  }

  return {
    ctx,
    get,
    set,
    confirmDialog,
    invokes,
    emit,
    advance,
    cqMsgs,
    setInvokeHandler,
    flushMicrotasks,
    getPane: () => getEl("spane"),
    getBackendRunning: () => backendRunning,
    setBackendRunning: (v) => { backendRunning = !!v; },
  };
}

// 20. R-108 Fix 1a: Deleting active online connection freezes ops, disconnects & confirms exit, clears cache, switches profile, and reconnects new profile.
test("Deleting active online connection freezes quota ops, confirms old exit, clears cache, and prevents writing to deleted account", async () => {
  let stopDeferred = null;
  let runningOnBackend = false;
  const h = createAppHarness({
    invokeHandler(cmd) {
      if (cmd === "start") { runningOnBackend = true; return Promise.resolve(null); }
      if (cmd === "is_running") return Promise.resolve(runningOnBackend);
      if (cmd === "stop") {
        return new Promise((resolve) => { stopDeferred = resolve; });
      }
      return undefined;
    },
  });

  // Connect Account A and authenticate online.
  await h.ctx.connect();
  h.emit("c2ly-status", "online");
  assert.equal(h.get("online"), true);
  assert.equal(h.get("prefs.active"), "c1");

  // Open company quota tab on A and negotiate proto 2 (allowed: false).
  h.ctx.openSettings("company_quota");
  assert.equal(h.cqMsgs().length, 1);
  const reqA = h.cqMsgs()[0].request_id;
  h.emit("c2ly-chat", JSON.stringify({
    t: "event",
    session: "",
    kind: "company_quota",
    text: JSON.stringify({
      proto: 2,
      request_id: reqA,
      allowed: false,
      balance_micro: 10_000_000,
      available_micro: 10_000_000,
      held_micro: 0,
      running_held_micro: 0,
      unknown_micro: 0,
      holds: [],
      lines: [],
    }),
  }));
  assert.equal(h.get("cqCanWrite"), true);

  // Switch to connection settings and trigger Delete on active Account A.
  h.ctx.openSettings("connection");
  const rows = h.getPane().querySelectorAll(".connrow");
  assert.equal(rows.length, 2);
  const delBtnA = rows[0].querySelectorAll("button").find((b) => b.className.includes("danger"));
  assert.ok(delBtnA);

  const delPromise = delBtnA.fire("click")[0];
  h.confirmDialog();
  await h.flushMicrotasks();

  // While stop is still pending (old connection has NOT exited yet):
  // 1) Operations are frozen, active profile has NOT switched yet.
  assert.equal(h.get("connSwitching"), true);
  assert.equal(h.get("online"), false);
  assert.equal(h.get("prefs.active"), "c1", "active profile must not switch before old connection exits");
  assert.ok(h.invokes.some((x) => x.cmd === "stop"), "stop must be invoked for active deletion");

  // 2) Late online status from old connection A during teardown is ignored.
  h.emit("c2ly-status", "online");
  assert.equal(h.get("online"), false);

  // 3) Company quota operations (GET and SET) are completely frozen during teardown.
  const cqCountBefore = h.cqMsgs().length;
  h.ctx.openSettings("company_quota");
  h.ctx.cqRefresh();
  h.ctx.cqSetAllowed(true);
  assert.equal(h.cqMsgs().length, cqCountBefore, "no GET or SET may be sent while freezing/disconnecting");

  // Resolve invoke("stop"), keep backend running momentarily to verify waitUntilStopped waits for exit.
  stopDeferred();
  await h.flushMicrotasks();
  assert.equal(h.get("prefs.active"), "c1", "must wait until backend confirms old connection exited");

  // Now old connection actually exits.
  runningOnBackend = false;
  h.emit("c2ly-status", "stopped");
  await delPromise;

  // Profile switched to B, A's cache cleared, and B's start invoked (not A's).
  assert.equal(h.get("connSwitching"), false);
  assert.equal(h.get("prefs.active"), "c2");
  assert.equal(h.get("prefs.connections.length"), 1);
  assert.equal(h.get("cqState"), null, "deleted account snapshot must be cleared");
  const starts = h.invokes.filter((x) => x.cmd === "start");
  assert.equal(starts.length, 2);
  assert.equal(starts[1].args.url, "wss://b.example");
  assert.equal(starts[1].args.profile, "pb");

  // Before B authenticates online, entering company quota cannot send GET or SET.
  assert.equal(h.get("online"), false);
  h.ctx.openSettings("company_quota");
  h.ctx.cqSetAllowed(true);
  assert.equal(h.cqMsgs().length, cqCountBefore, "must not send GET/SET before B is authenticated online");

  // Once B authenticates online, fresh GET goes out bound to B, and proto 2 enables writes on B.
  h.emit("c2ly-status", "online");
  assert.equal(h.get("online"), true);
  assert.equal(h.cqMsgs().length, cqCountBefore + 1);
  const reqB = h.cqMsgs()[h.cqMsgs().length - 1].request_id;
  h.emit("c2ly-chat", JSON.stringify({
    t: "event",
    session: "",
    kind: "company_quota",
    text: JSON.stringify({
      proto: 2,
      request_id: reqB,
      allowed: false,
      balance_micro: 2_000_000,
      available_micro: 2_000_000,
      held_micro: 0,
      running_held_micro: 0,
      unknown_micro: 0,
      holds: [],
      lines: [],
    }),
  }));
  assert.ok(h.getPane().textContent.includes("2.00 €"));
  h.ctx.cqSetAllowed(true);
  const last = h.cqMsgs()[h.cqMsgs().length - 1];
  assert.equal(last.t, "company_quota_set");
  assert.equal(last.allowed, true);
});

// 21. R-108 Fix 1b: Editing an online connection's URL uses the same unified freeze -> disconnect -> confirm exit -> update -> reconnect flow.
test("Editing online connection URL disconnects old server first, clears cache, and reconnects to new URL", async () => {
  let stopDeferred = null;
  let runningOnBackend = false;
  const h = createAppHarness({
    invokeHandler(cmd) {
      if (cmd === "start") { runningOnBackend = true; return Promise.resolve(null); }
      if (cmd === "is_running") return Promise.resolve(runningOnBackend);
      if (cmd === "stop") {
        return new Promise((resolve) => { stopDeferred = resolve; });
      }
      return undefined;
    },
  });

  await h.ctx.connect();
  h.emit("c2ly-status", "online");
  h.ctx.openSettings("company_quota");
  const req1 = h.cqMsgs()[0].request_id;
  h.emit("c2ly-chat", JSON.stringify({
    t: "event",
    session: "",
    kind: "company_quota",
    text: JSON.stringify({
      proto: 2,
      request_id: req1,
      allowed: true,
      balance_micro: 8_000_000,
      available_micro: 8_000_000,
      held_micro: 0,
      running_held_micro: 0,
      unknown_micro: 0,
      holds: [],
      lines: [],
    }),
  }));

  // Expose advanced URL field and change it while online.
  h.set("showServer = true;");
  h.ctx.openSettings("connection");
  const inputs = h.getPane().querySelectorAll("input");
  const urlInput = inputs.find((i) => i.value === "wss://a.example");
  assert.ok(urlInput, "URL input should be rendered when showServer is true");

  urlInput.value = "wss://new-a.example";
  const changePromise = urlInput.fire("change")[0];
  await h.flushMicrotasks();

  // Frozen while disconnecting old URL.
  assert.equal(h.get("connSwitching"), true);
  assert.equal(h.get("online"), false);
  assert.equal(h.get("activeConn().url"), "wss://a.example", "URL must not flip before old connection exits");
  const cqCount = h.cqMsgs().length;
  h.ctx.cqSetAllowed(false);
  assert.equal(h.cqMsgs().length, cqCount, "SET must be blocked while URL switch is disconnecting");

  // Confirm old connection exited.
  runningOnBackend = false;
  stopDeferred();
  h.emit("c2ly-status", "stopped");
  await changePromise;

  assert.equal(h.get("activeConn().url"), "wss://new-a.example");
  assert.equal(h.get("cqState"), null, "old server quota cache must be cleared");
  const starts = h.invokes.filter((x) => x.cmd === "start");
  assert.equal(starts[starts.length - 1].args.url, "wss://new-a.example");

  // Late reply from old URL cannot apply before new URL authenticates.
  assert.equal(h.get("online"), false);
  h.ctx.cqSetAllowed(false);
  assert.equal(h.cqMsgs().length, cqCount);
});

// 22. R-108 Fix 1c: Late quota replies and late status events from old connection/generation are dropped; mismatched generation blocks SET.
test("Late quota replies and late online status from old connection are dropped, and generation mismatch blocks SET", async () => {
  const h = createAppHarness();
  await h.ctx.connect();
  h.emit("c2ly-status", "online");
  h.ctx.openSettings("company_quota");
  assert.equal(h.cqMsgs().length, 1);
  const oldReqId = h.cqMsgs()[0].request_id;
  const oldGen = h.get("authedConnGen");
  assert.ok(oldGen > 0);

  // Disconnect Account A and verify late reply for oldReqId is dropped.
  await h.ctx.disconnect();
  h.emit("c2ly-chat", JSON.stringify({
    t: "event",
    session: "",
    kind: "company_quota",
    text: JSON.stringify({
      proto: 2,
      request_id: oldReqId,
      allowed: true,
      balance_micro: 9_000_000,
      available_micro: 9_000_000,
      held_micro: 0,
      running_held_micro: 0,
      unknown_micro: 0,
      holds: [],
      lines: [],
    }),
  }));
  assert.equal(h.get("cqState"), null);
  assert.equal(h.get("cqCanWrite"), false);

  // Stray late "online" status event after disconnect (not running) must be ignored.
  h.emit("c2ly-status", "online");
  assert.equal(h.get("online"), false);
  assert.equal(h.get("authedConnGen"), 0);

  // Reconnect and authenticate on a new generation, then simulate a stale request binding
  // and a generation mismatch between negotiated generation and current authed generation.
  await h.ctx.connect();
  h.emit("c2ly-status", "online");
  const newGen = h.get("authedConnGen");
  assert.ok(newGen > oldGen);
  const req2 = h.cqMsgs()[h.cqMsgs().length - 1].request_id;

  // Bind in-flight request to the old generation: incoming reply must be dropped.
  h.set(`cqReqConnGen = ${oldGen};`);
  h.emit("c2ly-chat", JSON.stringify({
    t: "event",
    session: "",
    kind: "company_quota",
    text: JSON.stringify({
      proto: 2,
      request_id: req2,
      allowed: true,
      balance_micro: 4_000_000,
      available_micro: 4_000_000,
      held_micro: 0,
      running_held_micro: 0,
      unknown_micro: 0,
      holds: [],
      lines: [],
    }),
  }));
  assert.equal(h.get("cqState"), null, "reply with mismatched connection generation must be dropped");

  // Restore matching generation, complete GET, then mismatch cqNegotiatedGen vs authedConnGen: SET must be blocked.
  h.set(`cqReqConnGen = ${newGen};`);
  h.emit("c2ly-chat", JSON.stringify({
    t: "event",
    session: "",
    kind: "company_quota",
    text: JSON.stringify({
      proto: 2,
      request_id: req2,
      allowed: false,
      balance_micro: 4_000_000,
      available_micro: 4_000_000,
      held_micro: 0,
      running_held_micro: 0,
      unknown_micro: 0,
      holds: [],
      lines: [],
    }),
  }));
  assert.equal(h.get("cqCanWrite"), true);
  h.set("authedConnGen += 1;");
  const countBeforeSet = h.cqMsgs().length;
  h.ctx.cqSetAllowed(true);
  h.ctx.cqSetAllowed(false);
  assert.equal(h.cqMsgs().length, countBeforeSet, "SET must be forbidden when connection generation mismatches");
});

// 23. R-108 Fix 1d: Reconnect failure after active deletion keeps quota offline/unwritable; failed stop aborts profile switch.
test("Reconnect failure after deleting active account stays offline and unwritable; failed stop aborts switch", async () => {
  let failNextStart = false;
  const h = createAppHarness({
    invokeHandler(cmd) {
      if (cmd === "start" && failNextStart) {
        return Promise.reject(new Error("dial tcp: connection refused"));
      }
      return undefined;
    },
  });

  await h.ctx.connect();
  h.emit("c2ly-status", "online");
  h.ctx.openSettings("connection");
  const delBtnA = h.getPane().querySelectorAll(".connrow")[0].querySelectorAll("button").find((b) => b.className.includes("danger"));

  failNextStart = true;
  const delP1 = delBtnA.fire("click")[0];
  h.confirmDialog();
  await delP1;

  assert.equal(h.get("prefs.active"), "c2");
  assert.equal(h.get("running"), false);
  assert.equal(h.get("online"), false);
  assert.equal(h.get("authedConnKey"), "");
  assert.equal(h.get("authedConnGen"), 0);

  // Entering company quota after failed reconnect must not send GET or SET.
  const countBefore = h.cqMsgs().length;
  h.ctx.openSettings("company_quota");
  h.ctx.cqRefresh();
  h.ctx.cqSetAllowed(true);
  h.ctx.cqSetAllowed(false);
  assert.equal(h.cqMsgs().length, countBefore);
  assert.ok(h.getPane().textContent.includes("连接服务器后查看公司额度"));

  // Late online event from deleted A after B failed to start must be ignored.
  h.emit("c2ly-status", "online");
  assert.equal(h.get("online"), false);
  assert.equal(h.cqMsgs().length, countBefore);

  // Subcase: if stop fails (old connection fails to exit), active profile must NOT switch.
  const h2 = createAppHarness({
    invokeHandler(cmd) {
      if (cmd === "stop") return Promise.reject(new Error("stop failed"));
      return undefined;
    },
  });
  await h2.ctx.connect();
  h2.emit("c2ly-status", "online");
  h2.ctx.openSettings("connection");
  const delBtn2 = h2.getPane().querySelectorAll(".connrow")[0].querySelectorAll("button").find((b) => b.className.includes("danger"));
  const delP2 = delBtn2.fire("click")[0];
  h2.confirmDialog();
  await delP2;
  assert.equal(h2.get("prefs.active"), "c1", "active profile must not switch if old connection failed to stop");
  assert.equal(h2.get("online"), false);
  assert.equal(h2.get("authedConnGen"), 0);
});

// 24. R-108 Fix 2: Same-connection GET downgrade (both error and success) keeps cqSeenProto2, pauses writes, retains uncertain/retryable state, and never shows upgrade prompt.
test("Same-connection GET downgrade (error and success) keeps cqSeenProto2, stops writes, and stays uncertain/retryable without upgrade banner", () => {
  // 24a. Exact R-108 counterexample: proto 2 -> SET proto 1 error -> confirm GET proto 1 error -> manual refresh gets no-ID old error then valid proto 2.
  const h1 = createHarness("zh");
  h1.ctx.renderSettings();
  const r1 = h1.cqMsgs()[0].request_id;
  h1.ctx.onCompanyQuota(JSON.stringify({
    proto: 2,
    request_id: r1,
    allowed: false,
    balance_micro: 10_000_000,
    available_micro: 10_000_000,
    held_micro: 0,
    running_held_micro: 0,
    unknown_micro: 0,
    holds: [],
    lines: [],
  }));
  assert.equal(vm.runInContext("cqSeenProto2", h1.ctx), true);
  assert.ok(h1.getSwitch());

  // Toggle ON -> SET receives same-ID proto 1 error -> confirm GET sent.
  h1.getSwitch().click();
  const setReq = h1.cqMsgs()[1].request_id;
  h1.ctx.onCompanyQuotaError(JSON.stringify({ proto: 1, request_id: setReq, message: "old set error" }));
  assert.equal(h1.cqMsgs().length, 3);
  const confirmGetReq = h1.cqMsgs()[2].request_id;

  // Confirm GET receives same-ID proto 1 error.
  h1.ctx.onCompanyQuotaError(JSON.stringify({ proto: 1, request_id: confirmGetReq, message: "old get error" }));
  assert.equal(vm.runInContext("cqSeenProto2", h1.ctx), true, "cqSeenProto2 must only reset on connection generation change");
  assert.equal(vm.runInContext("cqCanWrite", h1.ctx), false, "writes must be paused");
  assert.ok(!h1.getText().includes("服务器版本较旧"), "must not show old-server upgrade banner");
  assert.ok(h1.getText().includes("待确认"), "must retain uncertain state");
  assert.ok(h1.getText().includes("10.00 €"), "historical balance must not be wiped");
  assert.ok(h1.getTurnOffBtn() && h1.getTurnOffBtn().disabled, "turn-off button must be disabled while writes are paused");
  assert.ok(h1.getRefreshBtn() && !h1.getRefreshBtn().disabled, "refresh button must remain enabled for retry");

  // Direct SET attempts are blocked.
  h1.ctx.cqSetAllowed(true);
  h1.ctx.cqSetAllowed(false);
  assert.equal(h1.cqMsgs().length, 3);

  // Manual refresh: receives no-ID legacy error first (must be ignored because cqSeenProto2 is still true!), then valid same-ID proto 2.
  h1.getRefreshBtn().click();
  assert.equal(h1.cqMsgs().length, 4);
  const retryReq = h1.cqMsgs()[3].request_id;
  h1.ctx.onCompanyQuotaError(JSON.stringify({ message: "legacy no-id error" }));
  assert.ok(!h1.getText().includes("服务器版本较旧"), "no-ID old error must not abort manual refresh after proto 2 was seen");
  assert.equal(vm.runInContext("cqPending", h1.ctx), true);

  h1.ctx.onCompanyQuota(JSON.stringify({
    proto: 2,
    request_id: retryReq,
    allowed: false,
    balance_micro: 10_000_000,
    available_micro: 10_000_000,
    held_micro: 0,
    running_held_micro: 0,
    unknown_micro: 0,
    holds: [],
    lines: [],
  }));
  assert.equal(vm.runInContext("cqCanWrite", h1.ctx), true);
  assert.ok(h1.getSwitch() && !h1.getSwitch().disabled);
  assert.ok(!h1.getText().includes("待确认"));

  // 24b. Same-connection GET downgrade via proto 1 SUCCESS reply.
  const h2 = createHarness("zh");
  h2.ctx.renderSettings();
  const s1 = h2.cqMsgs()[0].request_id;
  h2.ctx.onCompanyQuota(JSON.stringify({
    proto: 2,
    request_id: s1,
    allowed: true,
    balance_micro: 5_000_000,
    available_micro: 5_000_000,
    held_micro: 0,
    running_held_micro: 0,
    unknown_micro: 0,
    holds: [],
    lines: [],
  }));
  h2.getRefreshBtn().click();
  const s2 = h2.cqMsgs()[1].request_id;
  h2.ctx.onCompanyQuota(JSON.stringify({
    proto: 1,
    request_id: s2,
    allowed: false,
    balance_micro: 0,
    available_micro: 0,
    held_micro: 0,
    running_held_micro: 0,
    unknown_micro: 0,
    holds: [],
    lines: [],
  }));
  assert.equal(vm.runInContext("cqSeenProto2", h2.ctx), true);
  assert.equal(vm.runInContext("cqCanWrite", h2.ctx), false);
  assert.ok(!h2.getText().includes("服务器版本较旧"), "proto 1 GET success after proto 2 must not show upgrade prompt");
  assert.ok(h2.getText().includes("待确认"));
  assert.ok(h2.getText().includes("5.00 €"), "historical balance must not be overwritten by proto 1 payload");
  assert.ok(h2.getRefreshBtn() && !h2.getRefreshBtn().disabled);
  h2.ctx.cqSetAllowed(false);
  assert.equal(h2.cqMsgs().length, 2, "SET must be blocked after proto 1 GET downgrade");

  // Retry succeeds even if a no-ID low-proto success packet arrives before the valid proto 2 snapshot.
  h2.getRefreshBtn().click();
  const s3 = h2.cqMsgs()[2].request_id;
  h2.ctx.onCompanyQuota(JSON.stringify({ allowed: false, balance_micro: 0 }));
  assert.ok(!h2.getText().includes("服务器版本较旧"));
  h2.ctx.onCompanyQuota(JSON.stringify({
    proto: 2,
    request_id: s3,
    allowed: true,
    balance_micro: 5_000_000,
    available_micro: 5_000_000,
    held_micro: 0,
    running_held_micro: 0,
    unknown_micro: 0,
    holds: [],
    lines: [],
  }));
  assert.equal(vm.runInContext("cqCanWrite", h2.ctx), true);
  assert.ok(h2.getSwitch() && !h2.getSwitch().disabled);

  // 24c. Connection generation change resets cqSeenProto2 so a genuinely old server on the new connection shows upgrade banner.
  h2.ctx.online = false;
  h2.ctx.billingOffline();
  assert.equal(vm.runInContext("cqSeenProto2", h2.ctx), false);
  h2.ctx.online = true;
  h2.ctx.billingOnline();
  const s4 = h2.cqMsgs()[h2.cqMsgs().length - 1].request_id;
  h2.ctx.onCompanyQuota(JSON.stringify({ proto: 1, request_id: s4, allowed: false }));
  assert.ok(h2.getText().includes("服务器版本较旧"));
});

// 25. R-108 Fix 3: Malformed holds (including null) and malformed lines render placeholders, prompt refresh, and never throw.
test("Malformed holds (null/primitive/bad fields) and lines render placeholders, prompt refresh, and never throw", () => {
  // 25a. Mixed null, primitive, array, bad-type objects, and valid rows.
  const h1 = createHarness("zh");
  h1.ctx.renderSettings();
  assert.doesNotThrow(() => {
    h1.ctx.onCompanyQuota(JSON.stringify({
      proto: 2,
      request_id: h1.cqMsgs()[0].request_id,
      allowed: true,
      balance_micro: 1_000_000,
      available_micro: 500_000,
      held_micro: 500_000,
      running_held_micro: 500_000,
      unknown_micro: 0,
      holds: [
        null,
        undefined,
        42,
        ["arr"],
        { created_at: "bad-time", reference: 123, amount: 500_000, spent: 0 },
        { created_at: 1700000000, reference: "ok-hold", amount: 500_000, spent: 100_000 },
      ],
      lines: [
        null,
        "bad-row",
        ["arr"],
        { at: {}, kind: 99, delta: "oops", model: [], note: {} },
        { at: 1700000000, kind: "usage", delta: -100_000, model: "claude", note: "ok-line" },
      ],
    }));
  });
  const text1 = h1.getText();
  assert.ok(text1.includes("不一致"), "malformed rows must trigger inconsistent-data warning");
  assert.ok(text1.includes("刷新"), "malformed rows must prompt refresh");
  assert.ok(text1.includes("ok-hold"), "valid hold row still renders");
  assert.ok(text1.includes("ok-line"), "valid line row still renders");
  assert.ok(text1.includes("—"), "bad rows render placeholder");
  assert.ok(!text1.includes("Invalid Date"), "bad timestamps must not render Invalid Date");
  assert.ok(!text1.includes("[object Object]"), "bad object fields must not stringify to [object Object]");

  // 25b. Exact R-108 counterexample: holds: [null] with zero balances must not throw and must not claim empty account.
  const h2 = createHarness("zh");
  h2.ctx.renderSettings();
  assert.doesNotThrow(() => {
    h2.ctx.onCompanyQuota(JSON.stringify({
      proto: 2,
      request_id: h2.cqMsgs()[0].request_id,
      allowed: true,
      balance_micro: 0,
      available_micro: 0,
      held_micro: 0,
      running_held_micro: 0,
      unknown_micro: 0,
      holds: [null],
      lines: [null],
    }));
  });
  assert.ok(h2.getText().includes("不一致"));
  assert.ok(h2.getText().includes("刷新"));
  assert.ok(!h2.getText().includes("余额为零"));
});

test("Real app event routing binds a push during login GET and ignores replies from a retired generation", async () => {
  const h = createAppHarness();
  await h.ctx.connect();
  h.emit("c2ly-status", "online");
  h.set('current = "parent"');
  const offer = quotaOffer();
  const emit = (kind, body, session = "") => h.emit("c2ly-chat", JSON.stringify({
    t: "event", session, kind, text: JSON.stringify(body),
  }));
  emit("company_quota_offer", offer, "parent");
  const req = h.cqMsgs()[0].request_id;
  const snapshot = fullSnapshot(req, { allowed: true, offers: [offer] });
  emit("company_quota", snapshot);
  assert.equal(h.cqMsgs().length, 1);
  assert.ok(h.get('E("cqoffers").textContent').includes(offer.model));
  assert.ok(!h.get("JSON.stringify(recent)").includes(offer.offer_id));
  h.set('E("cqoffers").querySelector("button.primary").listeners.click[0]({isTrusted: true})');
  const decision = h.cqMsgs()[1];
  assert.equal(decision.t, "company_quota_accept");
  h.emit("c2ly-status", "online");
  const refresh = h.cqMsgs()[2];
  assert.equal(refresh.t, "company_quota_get");
  emit("company_quota", fullSnapshot(decision.request_id, { offers: [] }));
  assert.ok(h.get('E("cqoffers").textContent').includes("状态未知"));
  emit("company_quota", { ...snapshot, request_id: refresh.request_id });
  assert.equal(h.get('E("cqoffers").querySelector("button.primary").disabled'), false);
  assert.equal(h.cqMsgs().length, 3);
});

function quotaOffer(overrides = {}) {
  return {
    proto: 2, offer_id: "0123456789abcdef0123456789abcdef", job_id: "job-7", step: "build",
    agent: "codex", provider: "openai", model: "gpt-5.5", personal_reset_at: null,
    price: { input_per_m: 1200000, output_per_m: 5600000, cache_read_per_m: 30000 },
    max_hold_micro: 250000, available_micro: 4500000, expires_at: 1700000900, ...overrides,
  };
}
function offerHarness(offer = quotaOffer(), lang = "zh") {
  const h = createHarness(lang);
  h.chat = new FakeEl("div");
  const E = h.ctx.E;
  h.ctx.E = id => id === "cqoffers" ? h.chat : E(id);
  h.ctx.current = "parent";
  h.answer = (offers, req = h.lastControlMsg().request_id) =>
    h.ctx.onCompanyQuota(JSON.stringify(fullSnapshot(req, { allowed: true, offers })));
  h.button = (op, root = h.getPane()) => root.find(n => n.dataset.cqAction === op);
  h.ctx.onCompanyQuotaOffer(JSON.stringify(offer), "parent");
  assert.equal(h.lastControlMsg().t, "company_quota_get");
  assert.ok(!h.getText().includes(offer.model));
  h.answer([offer]);
  return h;
}

test("Push routes to the parent chat and quota page, shows exact terms and requires one trusted click", () => {
  for (const lang of ["zh", "en", "fr"]) {
    const h = offerHarness(quotaOffer(), lang);
    for (const root of [h.chat, h.getPane()]) {
      for (const label of ["build", "codex", "openai", "gpt-5.5", "1.20 €", "5.60 €", "0.03 €", "0.25 €", "4.50 €", "15:00",
        h.ctx.t("cq.unknownTime"), h.ctx.t("cq.manual")]) assert.ok(root.textContent.includes(label), label);
    }
    assert.notEqual(h.ctx.t("cq.manual"), "cq.manual");
    h.ctx.current = "other";
    h.ctx.cqDrawChat();
    assert.equal(h.chat.hidden, true);
    h.ctx.current = "parent";
    h.ctx.cqDrawChat();
    const accept = h.button("accept", h.chat);
    const oldDecline = h.button("decline");
    accept.listeners.click[0]({ isTrusted: false });
    assert.equal(h.controlMsgs().length, 1);
    accept.click();
    oldDecline.click();
    assert.ok(accept.disabled);
    assert.equal(h.controlMsgs().length, 2);
    const msg = h.lastControlMsg();
    assert.deepEqual(msg, { t: "company_quota_accept", offer_id: quotaOffer().offer_id, request_id: msg.request_id });
    assert.ok(msg.request_id);
    h.answer([], "foreign");
    h.answer([], "");
    for (const root of [h.chat, h.getPane()]) {
      assert.ok(root.textContent.includes(h.ctx.t("cq.authPending")));
      assert.ok(h.button("accept", root).disabled && h.button("decline", root).disabled);
    }
    h.answer([]);
    assert.equal(h.chat.hidden, true);
    assert.equal(h.button("accept"), null);
  }
});

test("Disconnect, stale replies, recovery and account changes never replay a decision", () => {
  const h = offerHarness();
  h.button("decline").click();
  const msg = h.lastControlMsg();
  assert.equal(msg.t, "company_quota_decline");
  assert.equal(msg.offer_id, quotaOffer().offer_id);
  h.ctx.online = false;
  h.ctx.billingOffline();
  assert.ok(h.chat.textContent.includes("状态未知，请刷新"));
  h.ctx.settingsOpen = false;
  h.ctx.online = true;
  h.ctx.billingOnline();
  assert.equal(h.lastControlMsg().t, "company_quota_get");
  h.answer([], msg.request_id);
  assert.ok(h.button("accept", h.chat).disabled);
  h.answer([quotaOffer()]);
  assert.ok(!h.button("accept", h.chat).disabled);
  assert.equal(h.controlMsgs().filter(m => m.t === msg.t).length, 1);
  const staleButton = h.button("accept", h.chat);
  h.ctx.billingForget();
  h.ctx.prefs.active = "new";
  h.ctx.billingOnline();
  staleButton.click();
  h.answer([quotaOffer()], msg.request_id);
  assert.equal(h.chat.hidden, true);
  h.answer([]);
  h.ctx.onCompanyQuotaOffer(JSON.stringify(quotaOffer()), "parent");
  h.answer([]);
  assert.equal(h.chat.hidden, true);
  assert.ok(!h.controlMsgs().some(m => m.t === "company_quota_accept"));
});

test("Expired and malformed offers cannot be accepted, even with a delayed countdown", () => {
  const h = offerHarness(quotaOffer({ expires_at: 1700000002, personal_reset_at: 1700000010 }));
  assert.ok(h.chat.textContent.includes(h.ctx.cqTime(1700000010)));
  const old = h.button("accept", h.chat);
  h.getPane().find(n => n.className === "cqoffer").isConnected = true;
  h.advance(2000);
  assert.ok(h.getText().includes("已过期"));
  assert.ok(h.button("accept").disabled && h.button("decline").disabled);
  old.click();
  assert.equal(h.controlMsgs().length, 1);
  h.ctx.cqRefresh();
  h.answer([null, quotaOffer({ price: {} }), quotaOffer({ offer_id: "" })]);
  assert.equal(h.button("accept"), null);
});

test("Timeout, delayed success, server expiry and remote views fail closed", () => {
  const h = offerHarness();
  h.button("accept").click();
  const first = h.lastControlMsg();
  h.advance(10000);
  assert.equal(h.lastControlMsg().t, "company_quota_get");
  h.answer([], first.request_id);
  assert.ok(h.getText().includes("状态未知"));
  h.answer([quotaOffer()]);
  h.button("decline").click();
  h.ctx.onCompanyQuotaError(JSON.stringify({ proto: 2, code: "offer_expired", message: "expired", request_id: h.lastControlMsg().request_id }));
  assert.ok(h.chat.textContent.includes("已过期"));
  assert.ok(h.button("accept").disabled);
  h.ctx.__C2_REMOTE = true;
  h.ctx.cqRefresh();
  h.answer([quotaOffer()]);
  assert.ok(h.button("accept").disabled && h.button("decline").disabled);
});

test("Bridge cannot forward either quota decision to the window, even with full scope", async () => {
  const h = createHarness();
  vm.runInContext(BRIDGE_JS_SRC, h.ctx);
  for (const t of ["company_quota_accept", "company_quota_decline"]) {
    await h.ctx.__bridgeInvoke({ client: 7, id: 1, scope: "full", cmd: "control", args: { msg: { t, offer_id: quotaOffer().offer_id } } });
  }
  assert.equal(h.sent.length, 2);
  assert.ok(h.sent.every(x => x.cmd === "bridge_reply" && x.args.ok === false));
});

// agent_tasks.test.js drives the real app.js through this same harness.
module.exports = { createAppHarness };

if (require.main === module) (async () => {
  let passed = 0;
  for (const { name, fn } of tests) {
    try {
      await fn();
      passed += 1;
      console.log(`ok - ${name}`);
    } catch (err) {
      console.error(`FAIL - ${name}`);
      console.error(err);
      process.exitCode = 1;
    }
  }
  console.log(`\n${passed}/${tests.length} passed`);
})();
