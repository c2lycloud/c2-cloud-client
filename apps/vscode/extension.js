// C2 Cloud for VS Code: the C2 Cloud desktop app's own conversation UI in a side bar view. It talks
// to the running desktop app over its local bridge (bridge.json beside the app's
// settings), so the device identity, the connection and every setting are the app's.
const vscode = require("vscode");
const fs = require("fs");
const os = require("os");
const path = require("path");

const APP_ID = "com.c2ly.cloud";

function bridgeFile() {
  const dir = process.platform === "darwin" ? path.join(os.homedir(), "Library", "Application Support", APP_ID)
    : process.platform === "win32" ? path.join(process.env.APPDATA || path.join(os.homedir(), "AppData", "Roaming"), APP_ID)
    : path.join(process.env.XDG_CONFIG_HOME || path.join(os.homedir(), ".config"), APP_ID);
  return path.join(dir, "bridge.json");
}
function readBridge() {
  try { return JSON.parse(fs.readFileSync(bridgeFile(), "utf8")); } catch { return null; }
}

// The key the desktop app gave this extension when the owner allowed it (pairing): kept
// in VS Code's secret storage, never in a file of ours.
const KEY = "c2ly.bridgeKey";

class ChatView {
  constructor(ctx) { this.ctx = ctx; this.view = null; }
  async resolveWebviewView(view) {
    this.view = view;
    const media = vscode.Uri.joinPath(this.ctx.extensionUri, "media");
    view.webview.options = { enableScripts: true, localResourceRoots: [media] };
    const key = (await this.ctx.secrets.get(KEY)) || "";
    view.webview.html = page(view.webview, media, readBridge(), key);
    view.webview.onDidReceiveMessage(async (m) => {
      if (m && m.t === "key") {
        if (m.key) await this.ctx.secrets.store(KEY, String(m.key));
        else await this.ctx.secrets.delete(KEY);
      }
    });
    // The desktop app may start (or restart, with a new port) after the view opened.
    const watch = setInterval(() => {
      const cfg = readBridge();
      if (cfg && this.view) this.view.webview.postMessage({ t: "bridge", cfg });
    }, 5000);
    view.onDidDispose(() => { clearInterval(watch); this.view = null; });
  }
}

function page(webview, media, cfg, key) {
  const ui = vscode.Uri.joinPath(media, "ui");
  const uri = (f) => webview.asWebviewUri(vscode.Uri.joinPath(ui, f)).toString();
  let html;
  try { html = fs.readFileSync(vscode.Uri.joinPath(ui, "index.html").fsPath, "utf8"); }
  catch { return `<!doctype html><body style="font-family:sans-serif;padding:16px">The extension is missing its UI files (media/ui). Run scripts/sync-ui.sh before packaging.</body>`; }
  const scripts = [];
  html = html.replace(/<script src="([^"]+)"><\/script>\s*/g, (_, f) => { scripts.push(uri(f)); return ""; });
  html = html.replace(/href="style\.css"/, `href="${uri("style.css")}"`);
  const csp = `<meta http-equiv="Content-Security-Policy" content="default-src 'none'; img-src ${webview.cspSource} data: blob:; style-src ${webview.cspSource} 'unsafe-inline'; font-src ${webview.cspSource} data:; script-src ${webview.cspSource}; connect-src ws://127.0.0.1:* http://127.0.0.1:*;">`;
  const shim = webview.asWebviewUri(vscode.Uri.joinPath(media, "vsshim.js")).toString();
  const attrs = `data-port="${cfg ? cfg.port : ""}" data-token="${cfg ? cfg.token : ""}" data-bridge="${cfg && cfg.bridge ? +cfg.bridge : 0}" data-key="${esc(key || "")}" data-app="${esc(String(vscode.env.appName || "VS Code"))}" data-scripts='${JSON.stringify(scripts).replace(/'/g, "&#39;")}'`;
  const lang = String(vscode.env.language || "en").toLowerCase();
  const note = lang.startsWith("zh") ? "请先打开 C2 Cloud 桌面版：这个面板通过它工作。"
    : lang.startsWith("fr") ? "Ouvrez d'abord l'application C2 Cloud : ce panneau fonctionne à travers elle."
    : "Open the C2 Cloud desktop app first: this view works through it.";
  const pairNote = lang.startsWith("zh") ? "请在 C2 Cloud 窗口里允许 VS Code 连接。"
    : lang.startsWith("fr") ? "Autorisez VS Code dans la fenêtre C2 Cloud."
    : "Allow VS Code in the C2 Cloud window.";
  const deniedNote = lang.startsWith("zh") ? "C2 Cloud 没有允许这次连接。点这里重新请求。"
    : lang.startsWith("fr") ? "C2 Cloud n'a pas autorisé la connexion. Cliquez ici pour redemander."
    : "C2 Cloud did not allow the connection. Click here to ask again.";
  const off = `<div id="c2off" class="c2off" hidden data-wait="${esc(note)}" data-pair="${esc(pairNote)}" data-denied="${esc(deniedNote)}"><div><b>C2 Cloud</b><p>${esc(note)}</p></div></div>
<style>.c2off{position:fixed;inset:0;z-index:999;display:flex;align-items:center;justify-content:center;background:var(--bg,#1b1c20);color:var(--fg,#e8e9ec);font-family:system-ui,sans-serif;text-align:center;padding:24px}.c2off b{font-size:22px}.c2off p{opacity:.8;margin-top:8px}</style>
<script src="${shim}" ${attrs}></script>`;
  html = html.replace("<head>", "<head>" + csp).replace("</body>", off + "</body>");
  return html;
}
const esc = (s) => s.replace(/[&<>"]/g, (c) => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;" })[c]);

function activate(ctx) {
  const view = new ChatView(ctx);
  ctx.subscriptions.push(
    vscode.window.registerWebviewViewProvider("c2ly.chat", view, { webviewOptions: { retainContextWhenHidden: true } }),
    vscode.commands.registerCommand("c2ly.open", () => vscode.commands.executeCommand("c2ly.chat.focus")),
    vscode.commands.registerCommand("c2ly.new", async () => {
      await vscode.commands.executeCommand("c2ly.chat.focus");
      view.view?.webview.postMessage({ t: "new" });
    }),
  );
}
function deactivate() {}
module.exports = { activate, deactivate };
