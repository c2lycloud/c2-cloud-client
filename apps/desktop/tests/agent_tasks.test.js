#!/usr/bin/env node
// Multi-agent stage 1 on the desktop: the list of work a conversation handed to other
// assistants. Runs the real app.js (through the company quota harness) and checks what it
// asks the server for and what it draws from the answer.
"use strict";

const assert = require("node:assert/strict");
const fs = require("node:fs");
const path = require("node:path");
const vm = require("node:vm");
const { createAppHarness: base } = require("./company_quota.test.js");

// The page as index.html loads it for these paths: app.js (in the harness) and cards.js,
// whose expireCards runs when a turn ends and after the history.
const CARDS_SRC = fs.readFileSync(path.join(__dirname, "..", "ui", "cards.js"), "utf8");
function createAppHarness(opts) {
  const h = base(opts);
  h.ctx.document.hasFocus = () => true;
  vm.runInContext(CARDS_SRC, h.ctx, { filename: "cards.js" });
  return h;
}

const tests = [];
function test(name, fn) { tests.push({ name, fn }); }

function taskAsks(h) {
  return h.invokes
    .filter((x) => x.cmd === "control" && x.args && x.args.msg && x.args.msg.t === "agent_tasks")
    .map((x) => x.args.msg);
}
function answer(h, session, tasks) {
  h.emit("c2ly-chat", JSON.stringify({ t: "event", session: "", kind: "agent_tasks", text: JSON.stringify({ session, tasks }) }));
}
function box(h) { return h.ctx.document.getElementById("msgs").querySelector("details.tasks"); }
const task = (o) => Object.assign({ id: "t", kind: "ask", parent: "s1", child: null, agent: "codex", review: false, depth: 1, state: "running", said: "", error: null, started: 1, ended: null }, o);

async function online(h) {
  await h.ctx.connect();
  h.emit("c2ly-status", "online");
  await h.flushMicrotasks();
}

test("Opening a conversation asks for its tasks; a reconnect and a finished turn ask again", async () => {
  const h = createAppHarness();
  await online(h);
  assert.equal(taskAsks(h).length, 0, "nothing open, nothing asked");
  h.ctx.openConv("s1");
  assert.deepEqual(taskAsks(h), [{ t: "agent_tasks", session: "s1" }]);
  h.emit("c2ly-status", "offline");
  h.emit("c2ly-status", "online");
  await h.flushMicrotasks();
  assert.equal(taskAsks(h).length, 2, "asked again after the reconnect");
  h.set('sessions = [{ id: "s1", running: true, title: "x" }]');
  h.emit("c2ly-chat", JSON.stringify({ t: "event", session: "s1", kind: "status", text: "idle" }));
  assert.equal(taskAsks(h).length, 3, "asked again when the turn ended");
  h.emit("c2ly-chat", JSON.stringify({ t: "event", session: "s2", kind: "status", text: "idle" }));
  assert.equal(taskAsks(h).length, 3, "another conversation ending asks nothing");
});

test("The answer is drawn as a folded list; failed and lost are marked; a child opens", async () => {
  const h = createAppHarness();
  await online(h);
  h.ctx.openConv("s1");
  answer(h, "s1", [
    task({ id: "a", state: "done", child: "c-a" }),
    task({ id: "b", kind: "guest", agent: "gemini", state: "lost" }),
    task({ id: "c", state: "failed", error: "boom" }),
  ]);
  const b = box(h);
  assert.ok(b, "list drawn");
  assert.equal(b.open, undefined, "nothing running: folded");
  const items = b.querySelectorAll("li");
  assert.equal(items.length, 3);
  assert.match(b.textContent, /（3）/);
  assert.match(items[0].textContent, /提问 · codex · 完成/);
  assert.match(items[1].textContent, /代答 · gemini · 中断/);
  assert.ok(items[1].classList.contains("bad") && items[2].classList.contains("bad"));
  assert.equal(items[2].title, "boom");
  assert.ok(!items[1].classList.contains("go"), "no child, nothing to open");
  items[0].click();
  assert.equal(h.get("current"), "c-a");
  assert.deepEqual(taskAsks(h).at(-1), { t: "agent_tasks", session: "c-a" });
});

test("A running task opens the list; an answer for another conversation or an empty one draws nothing", async () => {
  const h = createAppHarness();
  await online(h);
  h.ctx.openConv("s1");
  answer(h, "s2", [task({})]);
  assert.equal(box(h), null, "another conversation's answer is ignored");
  answer(h, "s1", [task({ state: "running" })]);
  assert.equal(box(h).open, true);
  answer(h, "s1", []);
  assert.equal(box(h), null, "an empty answer removes the list");
  answer(h, "s1", [task({})]);
  answer(h, "s1", [task({}), task({ id: "u" })]);
  assert.equal(h.ctx.document.getElementById("msgs").querySelectorAll("details.tasks").length, 1, "redrawn, not stacked");
  h.emit("c2ly-chat", JSON.stringify({ t: "event", session: "", kind: "agent_tasks", text: "not json{" }));
  assert.ok(box(h), "a bad answer leaves the list as it was");
});

test("The list survives the history drawn after it and follows the language", async () => {
  const h = createAppHarness({ lang: "fr" });
  await online(h);
  h.ctx.openConv("s1");
  answer(h, "s1", [task({ state: "stopped", kind: "guest" })]);
  h.emit("c2ly-chat", JSON.stringify({ t: "history", session: "s1", events: [], more: false, before: null }));
  const b = box(h);
  assert.ok(b, "still there after the history");
  assert.match(b.textContent, /Réponse invitée · codex · arrêté/);
});

(async () => {
  let passed = 0;
  for (const { name, fn } of tests) {
    try { await fn(); passed += 1; console.log(`ok - ${name}`); }
    catch (err) { console.error(`FAIL - ${name}`); console.error(err); process.exitCode = 1; }
  }
  console.log(`\n${passed}/${tests.length} passed`);
})();
