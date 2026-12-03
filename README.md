# C2 Cloud client / C2 Cloud 客户端

[中文](#中文) · [English](#english)

## 中文

这是 **C2 Cloud 的客户端**：桌面 App（Tauri，macOS / Windows / Linux）和 VS Code 扩展。
C2 Cloud 让你在自己的云端工作空间里使用 Claude Code，同时把本机的文件、浏览器、MCP 工具
安全地交给它用。

- **只有客户端开源。** C2 Cloud 的服务器不开源，也不在这个仓库里。
- **需要 C2 Cloud 账号**才能使用（见 https://c2ly.cloud）。客户端本身不包含任何密钥：
  它在本机生成自己的设备密钥（存在系统钥匙串里），连接时用固定的证书指纹核对服务器。
- 正式版安装包由我们签名发布；App 只接受用我们的发布公钥（`crates/core/release.pub`）
  签过名的更新。

### 目录

| 路径 | 内容 |
|---|---|
| `crates/protocol` | 客户端和服务器之间的消息格式、隧道复用、设备身份签名 |
| `crates/core` | 无界面的客户端核心：连接、证书固定、在本机执行服务器请求（文件、命令、浏览器、MCP、屏幕）、更新校验 |
| `crates/client` | 命令行客户端（调试用） |
| `apps/desktop` | 桌面 App：`src-tauri` 是 Tauri 外壳，`ui` 是界面 |
| `apps/vscode` | VS Code 扩展：通过本机桌面 App 显示同一个界面 |
| `docs` | **开发者文档**（中文）：自己做客户端或在官方 App 上做前端，协议、消息、本机桥接、限额、兼容承诺和 Python 示例。从 [docs/README.md](docs/README.md) 开始 |

### 编译

需要 Rust（stable）和 [Tauri 2 的系统依赖](https://v2.tauri.app/start/prerequisites/)。

```bash
cargo build --workspace          # 编译全部
cargo test --workspace           # 跑测试
cargo install tauri-cli --version "^2"
cd apps/desktop/src-tauri && cargo tauri build   # 打包桌面 App
```

### 许可证和商标

代码以 [Apache License 2.0](LICENSE) 授权。「C2 Cloud」名字和图标**不随许可证授权**，
见 [TRADEMARK.md](TRADEMARK.md)。

安全问题请写信到 support@c2ly.com，不要开公开 issue。

欢迎提交 PR，要求和流程见 [CONTRIBUTING.md](CONTRIBUTING.md)（提交需带 `Signed-off-by`）。

## English

This is the **C2 Cloud client**: the desktop app (Tauri; macOS, Windows, Linux) and the
VS Code extension. C2 Cloud runs Claude Code in your own cloud workspace and safely lends
it your computer's files, browser and MCP tools.

- **Only the client is open source.** The C2 Cloud server is not open source and is not
  in this repository.
- **A C2 Cloud account is required** to use it (see https://c2ly.cloud). The client holds
  no secrets: it makes its own device key on your computer (kept in the OS keychain) and
  checks the server against a pinned certificate fingerprint.
- Official installers are signed and published by us; the app only accepts updates
  signed with our release public key (`crates/core/release.pub`).
- **Developer docs** (Chinese for now) for building your own client or a front end on
  the official app: [docs/README.md](docs/README.md).

### Layout

| Path | What |
|---|---|
| `crates/protocol` | Wire format between client and server, tunnel multiplexing, device identity signatures |
| `crates/core` | Headless client core: connection, certificate pinning, running the server's requests on this computer (files, commands, browser, MCP, screen), update verification |
| `crates/client` | Command-line client (for debugging) |
| `apps/desktop` | Desktop app: `src-tauri` is the Tauri shell, `ui` the interface |
| `apps/vscode` | VS Code extension: shows the same interface through the desktop app |

### Building

Requires Rust (stable) and the [Tauri 2 prerequisites](https://v2.tauri.app/start/prerequisites/).

```bash
cargo build --workspace
cargo test --workspace
cargo install tauri-cli --version "^2"
cd apps/desktop/src-tauri && cargo tauri build
```

### License and trademark

The code is licensed under the [Apache License 2.0](LICENSE). The "C2 Cloud" name and
icons are **not** licensed under it; see [TRADEMARK.md](TRADEMARK.md).

Please report security issues to support@c2ly.com, not in a public issue.

Pull requests are welcome; see [CONTRIBUTING.md](CONTRIBUTING.md) (commits need `Signed-off-by`).
