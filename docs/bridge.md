# 方式 A：官方 App 的本机桥接（bridge）

官方 C2 Cloud 桌面 App 运行时，会在本机开一个 WebSocket 接口，让别的程序（编辑器插件、你自己的界面、脚本）
**借用 App 已经建立好的连接和登录**。官方 VS Code 扩展就是这样做的。

好处：不用自己实现证书固定、设备密钥、登录、重连、设备通道。
限制：用户电脑上必须装着并开着官方 App，而且 App 的主窗口要开着。

> 本页说明的是桥接第 2 版（`bridge.json` 里 `"bridge": 2`，官方 App 0.1.48 起）：**程序要先配对**，
> 并按权限级别受限。第 1 版（0.1.47 及以前）没有配对，见文末。

## 1. 找到接口

App 启动时在本机随机端口监听（只监听 `127.0.0.1`），并写一个文件：

| 系统 | 路径 |
|---|---|
| macOS | `~/Library/Application Support/com.c2ly.cloud/bridge.json` |
| Windows | `%APPDATA%\com.c2ly.cloud\bridge.json` |
| Linux | `$XDG_CONFIG_HOME/com.c2ly.cloud/bridge.json`（默认 `~/.config/…`） |

内容：

```json
{"port": 52731, "token": "<64 位十六进制>", "pid": 12345, "version": "0.1.48", "bridge": 2}
```

- 每次 App 启动端口和 `token` 都会变，请**每次连接前重新读文件**；连不上就隔几秒再读（VS Code 扩展每 5 秒读一次）。
- `token` **只能用来申请配对**，不能直接调用任何命令。
- macOS / Linux 上这个文件权限是 600，只有当前用户能读。

## 2. 配对和登录

可运行的完整示例：[examples/bridge_pair.py](examples/bridge_pair.py)。

连接 `ws://127.0.0.1:<port>`，用**文本帧**收发 JSON。10 秒内必须发第一条消息。

### 第一次：配对

```json
→ {"t": "pair", "token": "<bridge.json 里的 token>", "name": "我的编辑器插件", "scope": "normal"}
```

- `name`：你的程序名，会显示给用户看，最长 60 字符。请如实填写。
- `scope`：要的权限，`normal`（普通）或 `full`（完全控制），见第 3 节。**第三方程序请用 `normal`**。

App 会弹窗问用户「XX 想连接 C2 Cloud，允许吗？」。用户 2 分钟内同意：

```json
← {"t": "paired", "key": "<64 位十六进制>", "scope": "normal"}
← {"t": "hello", "version": "0.1.48", "scope": "normal", "state": [ … ]}
```

**把 `key` 保存好**（系统钥匙串或 VS Code 的 SecretStorage 之类，不要写进日志）。这是你的程序自己的钥匙，
App 那边只存它的哈希。拒绝或超时则收到 `{"t": "error", "error": "the owner did not allow this app"}`，连接关闭。
**被拒绝后不要自动重试**，等用户在你的界面里主动点「重新连接」再申请。

### 以后：用 key 登录

```json
→ {"t": "hello", "key": "<配对时拿到的 key>"}
← {"t": "hello", "version": "0.1.48", "scope": "normal", "state": [
    {"name": "c2ly-status",   "payload": "…"},
    {"name": "c2ly-member",   "payload": "…"},
    {"name": "c2ly-endpoint", "payload": "…"},
    {"name": "c2ly-policy",   "payload": "…"},
    {"name": "c2ly-usage",    "payload": "…"}
  ]}
```

`state` 是这几类事件的最新一条，用来让你的界面一打开就显示当前状态。

key 无效（用户在 App 的「设置 → 权限 → 已连接的程序」里把你移除了）时收到
`{"t": "error", "error": "unknown key: pair again"}`：删掉保存的 key，重新配对。用户移除程序时，它的连接会被立刻断开。

## 3. 权限

App 在执行每个调用之前检查权限。

| | `normal`（普通） | `full`（完全控制） |
|---|---|---|
| 对话：发消息、停止、回答 Claude 的问题和计划、历史、搜索、改名、归档 | ✅ | ✅ |
| 云端文件：上传、下载、列目录；读取状态、用量、设置、订阅、公司额度；终端模式 | ✅ | ✅ |
| 删除对话或文件、分享对话、导出数据、改 Claude 设置/指令/记忆、装删插件、在容器里运行命令、续费、卡密、工单、开关公司额度 | ⚠️ 每次弹窗问用户 | ✅ |
| 本机命令和本机文件、本机对话备份、删除全部对话、导入数据、App 的其他本机命令 | ❌ | ✅ |
| 确认或拒绝本步公司额度询问 | ❌ | ❌ 只能由客户本人在窗口点击 |
| 改连接地址和证书指纹、改安全开关（运行命令前先问、只写项目文件夹、网络、项目文件夹、MCP、hooks）、**替用户回答本机操作授权**（`consent_reply`）、搬账号、换 Claude 登录、手机配对、装更新、管理桥接本身 | ❌ | ❌ 只能在 App 窗口里操作 |

- ⚠️ 的调用会等用户在 App 窗口里点「允许」（2 分钟内），然后才执行；拒绝或超时回 `ok: false`，`"the owner did not allow this"`。
  等待期间你的其他调用照常进行。
- ❌ 的调用立刻回 `ok: false`，`"not allowed over the bridge: <cmd>; do this in the C2 Cloud window"`。
- `full` 只给官方 VS Code 扩展这类要显示 App 完整界面的程序。配对时 App 会用醒目的警告问用户。
- 本机操作授权（`c2ly-consent`）**任何程序都不能代答**，只能在 App 窗口里点。你可以显示「请在 C2 Cloud 窗口里允许或拒绝」。

## 4. 收事件

App 窗口收到的每个事件都会转发给你：

```json
{"t": "event", "name": "c2ly-chat", "payload": "…"}
```

| name | 内容 |
|---|---|
| `c2ly-status` | 连接状态（连接中、已连接、已断开……） |
| `c2ly-chat` | 服务器的对话类消息，见下表 |
| `c2ly-usage` | 服务器的 `usage` |
| `c2ly-member` | 登录的账号名 |
| `c2ly-endpoint` | 服务器地址 |
| `c2ly-policy` | 管理员策略 |
| `c2ly-activity` | 本机正在执行的设备调用 |
| `c2ly-consent` | 需要用户允许的本机操作：`{id, tool, summary}`。只能在 App 窗口里回答 |
| `c2ly-update` | 有新版本 |
| `c2ly-log` | App 日志 |

`payload` 都是**字符串**。`c2ly-chat`、`c2ly-usage` 和 `c2ly-update` 的字符串是 JSON，要再解析一次。
`c2ly-chat` 里的 `t` 和服务器原消息的对应关系（字段和 [messages.md](messages.md) 相同）：

| `c2ly-chat` 的 t | 服务器原消息 |
|---|---|
| `event` | `chat_event`（`session, kind, text`） |
| `sessions` | `chat_sessions` |
| `history` | `chat_history` |
| `transcript` | `chat_transcript` |
| `settings` / `instructions` / `account` / `cloud` / `plugins` / `memory` | 同名消息 |
| `card` | `card_result` |

`c2ly-usage` 的 JSON 就是服务器 `usage` 消息去掉 `t` 后的全部字段。

## 5. 调用

```json
→ {"t": "invoke", "id": 1, "cmd": "chat_send", "args": {"text": "你好"}}
← {"t": "reply", "id": 1, "ok": true, "value": null}
```

`id` 是你自己定的数字，回复里原样带回。`ok: false` 时 `value` 是错误文字。
App 主窗口没开时回 `ok: false`，`"the C2 window is not open"`。

### `normal` 程序能用的命令

| cmd | args | 说明 |
|---|---|---|
| `control` | `{msg: <ClientMsg>}` | 把一条控制消息发给服务器，例如 `{"msg": {"t": "chat_list"}}`。回复以 `c2ly-chat` 事件到达。消息类型按第 3 节的表检查 |
| `chat_send` | `{session?, text, model?, effort?}` | 发消息 |
| `chat_stop` | `{session}` | 停止 |
| `chat_list` | — | 刷新对话列表 |
| `chat_history` | `{session}` | 取历史 |
| `is_running` | — | App 是否连着服务器 |
| `__version` | — | App 版本 |
| `__prefs` | — | App 界面设置（`c2ly-` 开头的本地设置） |

`control` 能发的消息：
- **直接执行**：`chat_list`、`chat_send`、`chat_stop`、`chat_answer`、`chat_rewind`、`chat_history`、`chat_export`、`chat_transcript`、`chat_search`、`chat_rename`、`chat_archive`、`chat_refine`、`file_put`、`file_cancel`、`file_list`、`file_get`、`cloud_undo`、`sub_get`、`account_get`、`settings_get`、`instructions_get`、`memory_get`、`plugins_get`、`cloud_get`、`limit_resets`、`company_quota_get`、`ticket_list`、`ticket_get`、`shop_get`、`term_*`、`report`、`account_ask`
- **先问用户**：`chat_delete`、`chat_share`、`file_remove`、`export_mine`、`shell_run`、`settings_set`、`instructions_set`、`memory_set`、`plugin_install`、`plugin_remove`、`sub_renew`、`invoice_open`、`limit_reset_use`、`company_quota_set`、`ticket_new`、`ticket_reply`、`ticket_close`、`redeem_card`、`redeem_month`、`shop_order`
- 其他一律拒绝（包括以后新增、还没归类的消息）。
- 桥接可看到 `company_quota_offer` 事件和快照中的 `offers`。开关只控制是否允许询问。使用公司额度前，每一步都要本人在桌面窗口点击确认。`company_quota_accept` 和 `company_quota_decline` 对所有权限（含 `full`）直接拒绝，不弹窗代批。
- `company_quota_get` / `company_quota_set` 支持可选字段 `request_id`（非空字符串；缺省、`null` 或空串一律视同未提供）；服务器回复的 `company_quota` 和失败事件 `company_quota_error`（`{proto: 2, request_id?, message}`）带 `proto: 2`，并在提供了非空 `request_id` 时原样带回；若服务器已禁用公司额度且请求 `allowed: false`，会回 `{proto: 2, request_id?, allowed: false, closed: true, company_quota_unavailable: true}`（不含余额字段）。桌面端共用发送层会为窗口和桥接请求统一分配线上唯一的 `request_id`，并按来源把应答映射回原请求方和原始 `request_id`（未提供则省略），避免多方共用连接时同号冲突；`normal` 权限请求 `company_quota_set` 必须带布尔值 `allowed`，确认框会明确区分「开启公司额度（可能产生公司付费）」与「关闭公司额度」。

App 的其他命令（本机文件、备份、MCP 等）只对 `full` 程序开放，名字和参数见开源客户端
`apps/desktop/src-tauri/src/main.rs` 末尾的命令列表。

## 6. 注意

- 你的调用和用户在 App 窗口里操作是同一个身份、同一个连接、同一套设置。
- App 自己的界面也在运行，两边都能看到同样的对话事件。
- 桥接只在本机可用，不要把端口转发到网络上。
- 用户在 App 设置里能看到你的程序名、权限和最近使用时间，随时可以移除。

## 第 1 版（App 0.1.47 及以前）

`bridge.json` 里没有 `bridge` 字段。第一条消息是 `{"t": "hello", "token": "<token>"}`，没有配对，
持有令牌的程序可以调用 App 窗口能做的**所有**事。新版 App 收到这种登录会回
`{"t": "error", "error": "pair first: …"}`。请按 `bridge` 字段判断用哪种方式。
