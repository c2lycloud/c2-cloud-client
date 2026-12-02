# C2 Cloud for VS Code

The C2 Cloud conversation in a VS Code side bar: the very UI of the C2 Cloud desktop app, talking to
the desktop app running on the same computer. The device identity, the connection, the
sign-in and every setting stay in the desktop app; nothing is configured here.

- Needs the C2 Cloud desktop app (0.1.18 or later) open on this computer. When it is not, the
  view says so and connects by itself once it is.
- `C2 Cloud: Open` and `C2 Cloud: New conversation` in the command palette; the C2 Cloud icon in the
  activity bar. Drag the view to the secondary side bar or the panel for more room.

## Packaging

The desktop app carries this extension (its build packs it, with the app's version and UI,
in `apps/desktop/src-tauri/build.rs`): Settings > General > VS Code extension installs it
into VS Code, Cursor or Windsurf, and the app updates it after an app update. By hand:

```sh
cd apps/vscode
npm run package      # copies ../desktop/ui into media/ui, then builds c2ly-0.1.0.vsix
code --install-extension c2ly-0.1.0.vsix
```

## How it works

The desktop app listens on a loopback port (`bridge.json` beside its settings, with a
token only this user can read). The extension's webview loads the desktop UI with a
small shim (`media/vsshim.js`) in place of Tauri: `invoke` calls go over the bridge to
the desktop window, which runs them and answers; events the window gets are forwarded.
Calls that set up the device (connecting, permissions, MCP servers) are the desktop
app's and are not made from here.
