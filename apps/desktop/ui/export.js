// Export a conversation as a Markdown file: the server sends every page of its stored
// transcript at once (newest page first); they are joined, turned into Markdown and
// saved where the owner picks. Tool
// calls are kept as one line each; thinking, streaming pieces and step results are left
// out, so the file reads like the conversation. The full export instead takes Claude
// Code's own record of it from the server (thinking, tool inputs and results, all of
// it), as Markdown or as the raw JSONL. A conversation kept on this computer is read
// from its file here (offline too); the server has no full record of it any more, so it
// has the short forms only. Loaded after app.js and uses its helpers.
let exporting = null; // { id, session, events, named } while pages are being fetched
let fullJob = null; // { id, session, fmt, parts, named } while a full record is coming
// `named`: the server has said that it names what fails of it.

E("exportbtn").addEventListener("click", () => { if (current) exportConv(current); });

// Export one conversation (the open one, or one picked from its menu in the list).
async function exportConv(id) {
  if (exporting || fullJob) return;
  const local = isLocal(id);
  const kinds = [["Markdown", "primary", "md"], [t("export.html"), "ghost", "html"]]
    .concat(local ? [] : [[t("export.full"), "ghost", "full"], [t("export.raw"), "ghost", "raw"]])
    .concat([[t("export.copy"), "ghost", "copy"], [t("rewind.cancel"), "ghost", null]]);
  const fmt = await dialog(t("export.fmt"), el("div", "note", escHtml(t(local ? "export.helpLocal" : "export.help"))), kinds);
  if (!fmt) return;
  if (isLocal(id)) {
    let events; const turn = acctTurn;
    try { events = (await invoke("conv_events", { account: localAccount(), id })).map(([at, kind, text]) => ({ at, kind, text })); }
    catch (err) { add(el("div", "note err", escHtml(t("export.failed", { err: String(err) })))); return; }
    if (turn !== acctTurn) return; // another account is in use now
    exportDone(fmt, localConvs.find((c) => c.id === id) || {}, events);
    return;
  }
  if (fmt === "full" || fmt === "raw") {
    // The full record comes from Claude Code's own file on the server, in parts.
    const job = newId("t"); fullJob = { id: job, session: id, fmt, parts: [] };
    E("exportbtn").disabled = true;
    invoke("control", { msg: { t: "chat_transcript", session: id, id: job } }).catch((err) => { if (fullJob && fullJob.id === job) transcriptFailed(String(err)); });
    return;
  }
  const job = newId("e"); exporting = { id: job, session: id, events: [], fmt };
  E("exportbtn").disabled = true;
  invoke("control", { msg: { t: "chat_export", session: id, id: job } }).catch((err) => { if (exporting && exporting.id === job) exportFailed(String(err)); });
}
/** The server on an export by its name: that it has begun, or why it comes to nothing. */
function exportWord(kind, text) {
  let v; try { v = JSON.parse(text); } catch { return; }
  for (const [job, failed] of [[exporting, exportFailed], [fullJob, transcriptFailed]]) if (job && job.id === v.id) { if (kind === "chat_export_on") job.named = true; else failed(v.error || ""); }
}
/** An error of this conversation, from a server that does not say what of: the export's, if one is under way. */
function exportRefused(session, text) {
  if (fullJob && !fullJob.named && fullJob.session === session) return transcriptFailed(text);
  return !!(exporting && !exporting.named && exporting.session === session) && exportFailed(text);
}

/** The rest of an export was to come over a line that is gone (`why`), or was another account's. */
function exportsOver(why) {
  if (why) { exportFailed(why); transcriptFailed(why); }
  else if (exporting || fullJob) { exporting = fullJob = null; E("exportbtn").disabled = false; }
}

// The server could not send the transcript (an error event for the conversation).
function exportFailed(err) {
  if (!exporting) return false;
  exporting = null;
  E("exportbtn").disabled = false;
  add(el("div", "note err", escHtml(t("export.failed", { err: serverText(err) }))));
  return true;
}

// A history page for the export (true) or for the window (false). The pages come on
// their own, newest first, until one says no more exist.
function exportPage(v) {
  if (!exporting || v.session !== exporting.session) return false;
  exporting.events = v.events.concat(exporting.events);
  if (v.more && v.events.length) return true;
  const job = exporting; exporting = null;
  E("exportbtn").disabled = false;
  exportDone(job.fmt, sessions.find((c) => c.id === job.session) || {}, job.events);
  return true;
}

// The whole timeline is here ({at, kind, text} each): saved or copied as asked.
function exportDone(fmt, conv, events) {
  const title = conv.title || t("conv.untitled");
  if (fmt === "copy") {
    navigator.clipboard.writeText(toMarkdown(title, conv, events))
      .then(() => add(el("div", "note", escHtml(t("export.copied")))))
      .catch((err) => add(el("div", "note err", escHtml(t("export.failed", { err: String(err) })))));
    return;
  }
  const html = fmt === "html";
  invoke("save_text", { name: fileName(title) + (html ? ".html" : ".md"), text: html ? toHtml(title, conv, events) : toMarkdown(title, conv, events) })
    .then((path) => { if (path) add(el("div", "note", escHtml(t("export.saved", { p: path })))); })
    .catch((err) => add(el("div", "note err", escHtml(t("export.failed", { err: String(err) })))));
}

function fileName(title) {
  return title.replace(/[\\/:*?"<>|\n\r\t]+/g, " ").trim().slice(0, 80) || "conversation";
}

function toMarkdown(title, conv, events) {
  const when = (s) => new Date(s * 1000).toLocaleString(locale());
  const code = (s) => { s = s.replace(/\s+/g, " "); return s.includes("`") ? "`` " + s + " ``" : "`" + s + "`"; };
  const out = ["# " + title, ""];
  const meta = [conv.folder ? t("export.folder", { f: conv.folder }) : "", t("export.at", { t: when(Date.now() / 1000) })].filter(Boolean);
  out.push("> " + meta.join(" · "), "");
  let who = null; // who the last heading was for
  const head = (w, at) => {
    if (who === w) return;
    who = w;
    out.push("## " + t(w === "user" ? "export.you" : "export.claude") + (at ? " · " + when(at) : ""), "");
  };
  for (const r of withAuto(events)) {
    switch (r.kind) {
      case "user": if (r.auto) { out.push("_" + t("auto." + r.auto) + "_", "", "> " + r.text.split("\n").join("\n> "), ""); who = null; break; } head("user", r.at); who = "user"; out.push(r.text, ""); break;
      case "attach": head("user", r.at); out.push("_" + t("attach.note", { n: r.text }) + "_", ""); break;
      case "text": head("claude", r.at); out.push(r.text, ""); break;
      case "tool_call": head("claude", r.at); out.push("- 🔧 " + code(toolLine(r.text)), ""); break;
      case "tool_error": out.push("  - ⚠️ " + code(r.text.slice(0, 300)), ""); break;
      case "question": {
        let v; try { v = JSON.parse(r.text); } catch { break; }
        head("claude", r.at);
        for (const q of v.questions || []) {
          out.push("**" + t("q.question") + "：** " + q.question, "");
          for (const o of q.options || []) out.push("- " + o.label + (o.description ? " — " + o.description : ""));
          out.push("");
        }
        break;
      }
      case "plan": {
        let v; try { v = JSON.parse(r.text); } catch { break; }
        head("claude", r.at);
        out.push("**" + t("plan.title") + "**", "", v.plan, "");
        break;
      }
      case "answer": {
        let v; try { v = JSON.parse(r.text); } catch { break; }
        out.push("> " + cardEnd(v), "");
        break;
      }
      case "compaction": out.push("_" + t("chat.compacted") + "_", ""); break;
      case "error": case "budget": case "locked": out.push("> ⚠️ " + serverText(r.text), ""); break;
      default: break;
    }
  }
  // Steps in a row form one tight list.
  return out.join("\n").replace(/\n{3,}/g, "\n\n").replace(/^((?:- 🔧|  - ⚠️).*)\n\n(?=- 🔧|  - ⚠️)/gmu, "$1\n").trimEnd() + "\n";
}

// The same conversation as one self-contained web page (its own styles, no scripts):
// for colleagues who read neither Markdown nor the app. Answers are rendered as in the
// window; the rest as in the Markdown export.
function toHtml(title, conv, events) {
  const when = (s) => new Date(s * 1000).toLocaleString(locale());
  const meta = [conv.folder ? t("export.folder", { f: conv.folder }) : "", t("export.at", { t: when(Date.now() / 1000) })].filter(Boolean);
  const out = [];
  const bubble = (cls, html) => out.push(`<div class="m ${cls}">${html}</div>`);
  const steps = []; // tool calls in a row form one list
  const flush = () => { if (steps.length) { out.push("<ul class='steps'>" + steps.join("") + "</ul>"); steps.length = 0; } };
  for (const r of withAuto(events)) {
    if (r.kind !== "tool_call" && r.kind !== "tool_error") flush();
    switch (r.kind) {
      case "user": if (r.auto) { bubble("user note", escHtml(t("auto." + r.auto)) + "<br>" + escHtml(r.text)); break; } bubble("user", escHtml(r.text) + `<time>${escHtml(when(r.at))}</time>`); break;
      case "attach": bubble("user note", escHtml(t("attach.note", { n: r.text }))); break;
      case "text": bubble("ai", md(r.text)); break;
      case "tool_call": steps.push("<li>🔧 <code>" + escHtml(toolLine(r.text)) + "</code></li>"); break;
      case "tool_error": steps.push("<li class='err'>⚠️ <code>" + escHtml(r.text.slice(0, 300)) + "</code></li>"); break;
      case "question": {
        let v; try { v = JSON.parse(r.text); } catch { break; }
        for (const q of v.questions || []) bubble("ai", "<b>" + escHtml(t("q.question")) + "：</b> " + escHtml(q.question) +
          "<ul>" + (q.options || []).map((o) => "<li>" + escHtml(o.label) + (o.description ? " — " + escHtml(o.description) : "") + "</li>").join("") + "</ul>");
        break;
      }
      case "plan": { let v; try { v = JSON.parse(r.text); } catch { break; } bubble("ai", "<b>" + escHtml(t("plan.title")) + "</b>" + md(v.plan || "")); break; }
      case "answer": {
        let v; try { v = JSON.parse(r.text); } catch { break; }
        bubble("user note", escHtml(cardEnd(v))); break;
      }
      case "compaction": out.push("<p class='sys'>" + escHtml(t("chat.compacted")) + "</p>"); break;
      case "error": case "budget": case "locked": out.push("<p class='sys err'>⚠️ " + escHtml(serverText(r.text)) + "</p>"); break;
      default: break;
    }
  }
  flush();
  const css = `body{margin:0;background:#f4f4f6;color:#1d1e22;font:15px/1.65 -apple-system,"Segoe UI",system-ui,"PingFang SC","Microsoft YaHei",sans-serif}
main{max-width:820px;margin:0 auto;padding:28px 20px 60px}h1{font-size:22px;margin:0 0 4px}.meta{color:#6b6e78;font-size:13px;margin:0 0 24px}
.m{margin:14px 0;white-space:pre-wrap;word-break:break-word}.m.user{background:#e8e9f0;border-radius:16px;padding:10px 14px;margin-left:18%;position:relative}
.m.user time{display:block;font-size:11px;color:#8a8d97;margin-top:4px}.m.note{background:none;color:#6b6e78;font-style:italic;padding:0}
.m.ai b.h{display:block;font-size:16px;margin-top:6px}pre{background:#fff;border:1px solid #dcdde3;border-radius:8px;padding:10px 12px;overflow-x:auto;font-size:13px}
code{font-family:ui-monospace,Menlo,Consolas,monospace;font-size:13px;background:#eceef3;border-radius:4px;padding:0 4px}pre code{background:none;padding:0}
table.md{border-collapse:collapse;margin:6px 0}table.md th,table.md td{border:1px solid #dcdde3;padding:4px 8px}.li{display:block}.li.n::before{content:attr(data-n)" "}.li:not(.n)::before{content:"• "}
.quote{display:block;border-left:3px solid #c9cbd3;padding-left:10px;color:#555}.steps{list-style:none;padding:0;margin:6px 0;color:#6b6e78;font-size:13px}.steps li.err{color:#c0392b}
.sys{text-align:center;color:#8a8d97;font-size:13px}.sys.err{color:#c0392b}a{color:#d9731f}s{opacity:.6}
pre[data-lang]{position:relative;padding-top:24px}pre[data-lang]::before{content:attr(data-lang);position:absolute;top:5px;left:12px;font-size:10px;color:#9a9da6;text-transform:uppercase;letter-spacing:.05em}
@media (prefers-color-scheme:dark){body{background:#1b1c20;color:#e8e9ec}.meta,.m.note,.steps,.sys{color:#8d9099}.m.user{background:#2e3036}pre{background:#26282e;border-color:#33353d}code{background:#2b2d34}
table.md th,table.md td{border-color:#33353d}.quote{border-color:#44464e;color:#b0b3bb}a{color:#ff8a3d}}`;
  return `<!doctype html>
<html lang="${escHtml(prefs.lang || "zh")}"><head><meta charset="utf-8"><meta name="viewport" content="width=device-width,initial-scale=1"><title>${escHtml(title)}</title><style>${css}</style></head>
<body><main><h1>${escHtml(title)}</h1><p class="meta">${escHtml(meta.join(" · "))}</p>
${out.join("\n")}
</main></body></html>
`;
}

// A part of a full record (true when it belonged to an export).
function transcriptPart(v) {
  if (!fullJob || v.session !== fullJob.session) return false;
  fullJob.parts.push(v.text);
  if (!v.done) return true;
  const job = fullJob; fullJob = null;
  E("exportbtn").disabled = false;
  const conv = sessions.find((c) => c.id === job.session) || {};
  const title = conv.title || t("conv.untitled");
  const raw = job.parts.join("");
  const name = fileName(title) + (job.fmt === "raw" ? ".jsonl" : t("export.fullSuffix") + ".md");
  invoke("save_text", { name, text: job.fmt === "raw" ? raw : fullMarkdown(title, conv, raw) })
    .then((path) => { if (path) add(el("div", "note", escHtml(t("export.saved", { p: path })))); })
    .catch((err) => add(el("div", "note err", escHtml(t("export.failed", { err: String(err) })))));
  return true;
}

// The server could not send the full record (an error event for the conversation).
function transcriptFailed(err) {
  if (!fullJob) return false;
  fullJob = null;
  E("exportbtn").disabled = false;
  add(el("div", "note err", escHtml(t("export.failed", { err: serverText(err) }))));
  return true;
}

// Claude Code's JSONL as Markdown: every message, Claude's thinking and each tool call
// with its whole input and result (folded, so the file still reads as a conversation).
function fullMarkdown(title, conv, jsonl) {
  const when = (s) => new Date(s * 1000).toLocaleString(locale());
  const fence = (s, lang) => { let f = "```"; while (s.includes(f)) f += "`"; return f + (lang || "") + "\n" + s + "\n" + f; };
  const fold = (summary, body) => "<details><summary>" + escHtml(summary) + "</summary>\n\n" + body + "\n\n</details>";
  const meta = [conv.folder ? t("export.folder", { f: conv.folder }) : "", t("export.at", { t: when(Date.now() / 1000) }), t("export.fullNote")].filter(Boolean);
  const out = ["# " + title, "", "> " + meta.join(" · "), ""];
  let who = null;
  const head = (w, at, side) => {
    if (who === w) return;
    who = w;
    out.push("## " + (side ? "🧩 " : "") + t(w === "user" ? "export.you" : "export.claude") + (at ? " · " + when(at) : ""), "");
  };
  for (const line of jsonl.split("\n")) {
    let e; try { e = JSON.parse(line); } catch { continue; }
    if (!e || e.isMeta || (e.type !== "user" && e.type !== "assistant") || !e.message) continue;
    const at = e.timestamp ? Date.parse(e.timestamp) / 1000 : 0;
    const mine = e.type === "user";
    const side = !!e.isSidechain; // a sub-agent's work
    const c = e.message.content;
    if (typeof c === "string") { if (c.trim()) { head(mine ? "user" : "claude", at, side); out.push(c, ""); } continue; }
    for (const b of c || []) {
      switch (b.type) {
        case "text": if (b.text && b.text.trim()) { head(mine ? "user" : "claude", at, side); out.push(b.text, ""); } break;
        case "thinking": if (b.thinking && b.thinking.trim()) { head("claude", at, side); out.push(fold("💭 " + t("export.thinking"), b.thinking), ""); } break;
        case "tool_use": head("claude", at, side); out.push("**🔧 " + b.name + "**", "", fence(JSON.stringify(b.input, null, 2), "json"), ""); break;
        case "tool_result": {
          const body = typeof b.content === "string" ? b.content
            : (b.content || []).map((x) => x.type === "text" ? x.text : "[" + x.type + "]").join("\n");
          head("claude", at, side);
          out.push(fold((b.is_error ? "⚠️ " : "📄 ") + t("export.result"), fence(body || "")), "");
          break;
        }
        case "image": head(mine ? "user" : "claude", at, side); out.push("_[image]_", ""); break;
        default: break;
      }
    }
  }
  return out.join("\n").replace(/\n{3,}/g, "\n\n").trimEnd() + "\n";
}
/** Each message the server wrote by itself knows it (`auto`: why), from the event before it. */
function withAuto(events) {
  let why = null;
  return events.map((r) => { const a = r.kind === "user" && why ? { ...r, auto: why } : r; why = r.kind === "auto" && AUTO.includes(r.text) ? r.text : null; return a; });
}
