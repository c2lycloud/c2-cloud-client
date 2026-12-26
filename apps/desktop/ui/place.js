// The project folder of the conversation being shown.
//
// Where a conversation is and which folder it works in both come from one list: listed(),
// one entry per id (what is on the server, then what only this computer keeps). The chip,
// @ files, dropped files, ! commands and the panel all take the folder from here. A
// conversation without a usable folder has none: another project's is never lent to it.
let pendingFolder = null;  // chosen by the owner for the next message; wins over everything
const sentFolders = {};    // conversation id ("" = the one being created) → { folder, at }: sent, not yet in the list
const SENT_FOLDER_MS = 15000;

const samePath = (a, b) => a.replace(/[\\/]+$/, "") === b.replace(/[\\/]+$/, "");
// Only folders the owner added here: a conversation of another computer names one that
// means nothing on this one.
const folderKnown = (f) => !!f && [...prefs.folders, activeConn().root].some((x) => x && samePath(x, f));

// A new conversation can also go without a folder (just talking): prefs.noFolder, chosen
// in the chip's menu, until a folder is chosen again.
const newWithoutFolder = () => !current && !pendingFolder && !!prefs.noFolder;
function shownFolder() {
  if (newWithoutFolder()) return "";
  if (pendingFolder) return pendingFolder;
  if (!current) return prefs.lastFolder || activeConn().root || "";
  const conv = listed().find((c) => c.id === current);
  const f = sentFolders[current] ? sentFolders[current].folder : conv && conv.folder;
  return folderKnown(f) ? f : "";
}

// What a message just took along, until the server's list says the same.
function folderSent(id, folder) { if (folder) sentFolders[id || ""] = { folder, at: Date.now() }; else if (!id) delete sentFolders[""]; }
function folderNotSent(id) { delete sentFolders[id || ""]; }
function folderCreated(id) { const s = sentFolders[""]; if (s) { sentFolders[id] = s; delete sentFolders[""]; } }
function foldersListed() {
  for (const c of sessions) {
    const s = sentFolders[c.id];
    if (s && (samePath(c.folder || "", s.folder) || Date.now() - s.at > SENT_FOLDER_MS)) delete sentFolders[c.id];
  }
}

// The same folder once the device itself agreed to read it (it exists and is allowed).
// "" when there is none; null when the owner opened something else while it was checked.
async function workRoot() {
  const id = current, root = shownFolder();
  if (!root) return "";
  let there = true;
  try { await invoke("list_dir", { root, rel: "" }); } catch { there = false; }
  if (current !== id || shownFolder() !== root) return null;
  return there ? root : "";
}

// The files an answer names, and the panel's list of them: a conversation on a computer that
// was given no folder writes into the connection's own ("C2 Cloud" in the home folder). Only
// to look at; the chip still says that none was chosen, and nothing is sent along. One that
// has a folder this computer does not know is another computer's: nothing here is its own.
let ownFolder = "";
// The connection's own folder as it was last started with (kept with it, so the window knows it
// when it is loaded again): one written in the settings since counts from the next start on.
const connRoot = () => activeConn().startedAt || activeConn().root || ownFolder;
function filesRoot() {
  const f = shownFolder();
  if (f || !current || convCloud()) return f;
  const conv = listed().find((c) => c.id === current);
  // Before the server has said what it is, one that is not on a computer may be in its container.
  if (!conv || conv.folder || sentFolders[current] || (!lastUsage && conv.on_computer === false)) return "";
  return connRoot();
}
const noFolderNote = () => add(el("div", "note err", escHtml(t("folder.again"))));
