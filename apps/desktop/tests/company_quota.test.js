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
    for (const fn of this.listeners.click || []) fn({ target: this });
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
  assert.equal(h.cqMsgs().length, 3, "tab closed, no GET sent yet");
  h.ctx.cqSetAllowed(false);
  assert.equal(h.cqMsgs().length, 3, "cached snapshot must NOT allow write before renegotiation completes");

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

(async () => {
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
