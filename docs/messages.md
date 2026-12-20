# 消息参考

控制通道（plane 0）上的全部消息。每条消息是一个 JSON 对象，`t` 字段是类型（snake_case）。
可选字段不需要时**不要发**（或发 `null`）。

权威定义在开源客户端的 `crates/protocol/src/lib.rs`（`ClientMsg` / `ServerMsg`），本页是它的中文说明。

## 客户端 → 服务器

### 登录

| t | 字段 | 说明 |
|---|---|---|
| `hello` | 见 [protocol.md](protocol.md#41-hello) | 第一条消息 |
| `proof` | `signature` | 对挑战的签名 |

### 对话（详见 [chat.md](chat.md)）

| t | 字段 | 回复 |
|---|---|---|
| `chat_list` | — | `chat_sessions` |
| `chat_send` | `session?, text, id?, model?, effort?, images?, plan?, ask?, place?, folder?, agent?` | `accepted`、`created`、对话事件 |
| `chat_stop` | `session` | 这一轮结束时的 `status: idle` |
| `chat_answer` | `session, id, answer` | `answer` 事件 |
| `chat_rewind` | `session, at?, text, model?, effort?, images?, plan?` | 新对话的 `created` 和事件 |
| `chat_history` | `session, before?` | `chat_history` |
| `chat_export` | `session` | 多条 `chat_history` |
| `chat_transcript` | `session` | 多条 `chat_transcript` |
| `chat_rename` | `session, title` | 新的 `chat_sessions` |
| `chat_archive` | `session, archived` | 新的 `chat_sessions` |
| `chat_delete` | `session` | 新的 `chat_sessions` |
| `chat_delete_all` | — | `deleted_all` |
| `chat_search` | `q` | `chat_search_hits` |
| `chat_share` | `session, on` | `share` |
| `chat_refine` | `session?, text` | `refined` |

### 云端文件（详见 [files.md](files.md)）

| t | 字段 | 回复 kind |
|---|---|---|
| `file_put` | `id, seq, data, sum, last, name?, size?` | `file_part` / `file_done` / `file_error` |
| `file_cancel` | `id` | — |
| `file_list` | `id, path` | `file_list` / `file_error` |
| `file_get` | `id, path, offset` | `file_data` / `file_error` |
| `file_remove` | `id, path` | `file_removed` / `file_error` |
| `shell_run` | `id, command` | `shell_done` |
| `cloud_undo` | `id, session, step` | `undo_done {id, step, path, done}` / `undo_error {id, step, error}`：撤销 Claude 某一步对文件的修改（`step` 是 `step.id`） |
| `export_mine` | `work` | `export_chunk` / `export_error` |
| `import_chunk` | `id, seq, data, last` | `import_done` / `import_error` |
| `conv_move` / `conv_get` / `conv_stored` / `conv_cancel` / `conv_put` | 见 files.md | `conv_*` |
| `term_open` / `term_input` / `term_resize` / `term_close` / `term_list` | 见 files.md | `term_*` |
| `port_open` | `id, port` | `port_opened` / `port_error`，之后 `port_data`、`port_closed`（见 files.md「端口转发」） |
| `port_data` | `stream, data`（base64） | 无；流已不存在时回 `port_closed` |
| `port_close` | `stream` | 无 |

### Claude 账号和设置

| t | 字段 | 回复 |
|---|---|---|
| `account_get` | — | `account`，`state`：`{logged_in, method, subscription, email, login_url?, notice?}` |
| `account_login` | — | `account`，带 `login_url`：让用户在浏览器打开，登录后拿到一个码 |
| `account_code` | `code` | `account`：完成登录 |
| `account_token_login` | — | 同 `account_login`，但生成长期令牌 |
| `account_token` | `token` | 直接用用户已有的令牌登录（只存在用户自己的家目录里） |
| `account_logout` | — | `account` |
| `agents_get` | — | `agents`，`state`：`{on, agents: [{id, name, signed_in, login?, models?, efforts?, usage?}]}`。其他助手（见 [chat.md](chat.md) 第 8 节）；服务器没开放时 `on` 为 `false`、`agents` 为空 |
| `agent_login` | `agent`，可选 `code` | `agents`，那个助手带 `login: {url, code, expires_at, paste}`：让用户在自己的浏览器打开 `url`、登录自己的账号。`paste` 为 `false` 时让用户输入 `code`（15 分钟内有效）；为 `true` 时让用户把页面显示的授权码粘贴回来，再发一次 `agent_login`，带上 `code`（5 分钟内有效，见 chat.md 第 8 节）。登录完成或过期后服务器会再推一次 `agents` |
| `agent_logout` | `agent` | `agents` |
| `settings_get` | — | `settings {values}`：Claude Code 的设置 |
| `settings_set` | `values` | `settings`。某个键设为 `null` 表示恢复默认 |
| `instructions_get` | — | `instructions {text}`：用户的全局指令（CLAUDE.md） |
| `instructions_set` | `text` | `instructions` |
| `memory_get` | — | `memory`，`state`：`{files: [{project, name, size, modified, text}]}` |
| `memory_set` | `project, name, text?` | `memory`。`text` 不填表示删除 |
| `plugins_get` | `q?` | `plugins`，`state`：`{installed, found, total, q, notice}` |
| `plugin_install` / `plugin_remove` | `id`（如 `name@anthropic-plugin-directory`） | `plugins` |
| `cloud_get` | — | `cloud`，`state`：`{on, container, running, folder}`；顺便启动容器 |

### 订阅和账户

| t | 字段 | 回复 kind |
|---|---|---|
| `sub_get` | — | `sub_state`：`{expires_at, ends_on, days_left, can_renew, why_not, orders}` |
| `sub_renew` | `lang, up` | `sub_renew {url}`：续费网页链接（15 分钟有效，请在浏览器打开，不要记日志）；`up: true` 只列更大的套餐 |
| `invoice_open` | `number` | `inv_open {number, url}` |
| `redeem_card` | `code` | `card_result {ok, message, expires_at?}` |
| `redeem_month` | — | `card_result`：用一个积分换下一个月 |
| `limit_resets` | `fresh` | `limit_resets`：Anthropic 赠送的限额重置次数 |
| `limit_reset_use` | `grant_id` | `limit_resets`（带 `used`） |
| `company_quota_get` | `request_id?` | `company_quota`：`{proto: 2, request_id?, allowed, balance_micro, available_micro, held_micro, running_held_micro, unknown_micro, balance, available, held, running_held, unknown, holds, lines, offers?}`（只读，查看本人的公司额度、运行中占用、待核对和最近明细；`request_id` 缺省、`null` 或空串一律视同未提供并在序列化时省略，非空时原样带回）；失败时回 `company_quota_error`：`{proto: 2, request_id?, message}`（无 `request_id` 时省略，读取兼容 `null` 和空串；客户端要求 `proto >= 2`） |
| `company_quota_set` | `allowed, request_id?` | `company_quota`（开关本人「允许用公司额度」设置；关闭后不再开始新的公司额度调用，已开始处理的调用仍会结算；若服务器已禁用公司额度且请求 `allowed: false`，返回 `{proto: 2, request_id?, allowed: false, closed: true, company_quota_unavailable: true}`，不带余额字段；`request_id` 规则同上）；失败时回 `company_quota_error`：`{proto: 2, request_id?, message}` |
| `company_quota_accept` | `offer_id, request_id?` | 仅本人窗口。确认用公司额度继续这一步，成功返回最新 `company_quota` 快照，失败返回 `company_quota_error` |
| `company_quota_decline` | `offer_id, request_id?` | 仅本人窗口。等待个人订阅重置，应答同上 |
| `shop_get` / `shop_order` | `plan, note` | `shop` |
| `transfer_start` | — | `transfer_code {code, text}`：把账号搬到新电脑用的加入码，新电脑登录后这台被停用 |
| `mobile_pair` | — | `mobile_pair`：手机配对码 |

#### 每一步单独确认公司额度

总开关只允许提出询问。每一步都要客户本人在窗口点击确认才可使用公司额度。伴随设备、桥接（包括 full）和协调员模型均不能代为确认或拒绝。

`ChatEvent` 的 `kind` 为 `company_quota_offer`，窗口用事件的 `session` 关联父对话。`text` 是下面这样的 JSON。时间为 Unix 秒，个人重置时间未知时为 `null`。金额单位为微欧，三项单价按每百万令牌计。

```json
{"proto":2,"offer_id":"0123456789abcdef0123456789abcdef","job_id":"job-7","step":"build","agent":"codex","provider":"openai","model":"gpt-5.5","personal_reset_at":null,"price":{"input_per_m":1200000,"output_per_m":5600000,"cache_read_per_m":30000},"max_hold_micro":250000,"available_micro":4500000,"expires_at":1767000900}
```

`company_quota_get` 快照的 `offers` 列出本人所有未处理询问，元素与上例相同。旧版本可省略。推送本身没有账户字段，窗口用当前账户、连接代次和请求号匹配的快照核对并恢复卡片。过期后不可点。点击后两处按钮立即禁用，换连接或超时后状态未知，只重新读快照，不重发决定。

两种决定均传 32 位十六进制 `offer_id`，`request_id` 规则同 GET（只回显非空字符串）。成功快照带 `proto: 2`，该询问已移出 `offers`。失败为 `company_quota_error`，正文为 `{proto: 2, message, code, request_id?}`。`code` 可为 `offer_unknown`、`offer_expired`、`offer_used`、`offer_cancelled`、`closed`、`not_allowed`、`insufficient` 或 `changed`（价格或配置已变）。停用时沿用上面的 `closed` 回执。

#### 公司额度（proto 2）发布与回滚顺序

1. **发布顺序**：
   - 先保持公司额度功能关闭。
   - 升级全部服务端到支持 `proto: 2` 的版本，并验证三类回执：正常快照（含 `proto: 2`、拆分占用与完整明细）、禁用态关开关回执（`closed: true, allowed: false, company_quota_unavailable: true`，不含余额字段）以及错误回执（`company_quota_error`，含 `proto: 2` 及非空 `request_id` 回显）。
   - 升级桌面窗口端及所有桥接调用方（确保支持 `proto: 2`、`closed` 和 `company_quota_unavailable`，并通过共用发送层隔离线上 `request_id`）。
   - 淘汰或隔离不识别 `closed` 的旧客户端（旧客户端收到 `closed` 回执会误入普通快照路径并显示零余额），确认旧端已清理后再开放公司额度功能。
2. **回滚顺序**：
   - 先在服务端停用公司额度功能，阻止发起新的公司付费调用。
   - 使客户端已缓存状态和已协商标记失效（断开重连或刷新）。
   - 客户端在重连后重新发起 `company_quota_get` 协商（重新协商完成前不允许写操作），再按当前服务端能力展示状态或升级提示。

### 客服

| t | 字段 | 回复 kind |
|---|---|---|
| `ticket_list` | — | `tk_list {on, tickets}` |
| `ticket_get` | `ticket` | `tk_thread {ticket, msgs}` |
| `ticket_new` | `subject, text` | `tk_thread`（新工单） |
| `ticket_reply` | `ticket, text` | `tk_thread` |
| `ticket_close` | `ticket` | `tk_thread` |
| `report` | `text, log, version, os` | `report_ok`（text 是问题编号）。每 24 小时最多 20 次 |
| `account_ask` | — | `account_ask_ok` |

客服请求出错时回 `tk_error {error}`。

> 下列消息是服务器之间或官方 App 内部用的，第三方客户端**不要发**：`node_hello`、`node_response`、`node_stats`、
> `echo`、`local_backup`、`local_backup_done`、`local_restore_chunk`。

## 服务器 → 客户端

| t | 字段 | 说明 |
|---|---|---|
| `challenge` | `nonce, cert?, proof?` | 登录挑战 |
| `welcome` | `proto, server, session_id, member?, zip?, cert?, proof?` | 登录成功（`cert`、`proof` 只在地址带 `early=1` 时有，见 protocol.md 4.0） |
| `error` | `message` | 登录失败（随后断开），或登录后的一般错误 |
| `usage` | 见下 | 用量和账号状态 |
| `policy` | `network` | 本机命令是否允许联网（设备通道用） |
| `endpoint` | `url, pin?, alt?` | 以后该连的地址和证书指纹 |
| `release` | `manifest, signature` | 官方客户端的新版本通知，第三方可忽略 |
| `chat_event` | `session, kind, text` | 对话事件和大多数请求的回复 |
| `chat_sessions` | `sessions` | 对话列表 |
| `chat_history` | `session, events, more, before?` | 记录的一页 |
| `chat_transcript` | `session, text, done` | 原始 JSONL 的一段 |
| `chat_search_hits` | `q, hits` | 搜索结果 |
| `card_result` | `ok, message, expires_at?` | 卡密 / 积分结果 |
| `settings` / `instructions` / `account` / `cloud` / `plugins` / `memory` / `agents` | 见上 | 对应请求的回复（`agents` 在登录完成或过期时也会主动推送） |

### usage

```json
{"t": "usage",
 "today": {"requests": 12, "input": 3400, "cache_write": 0, "cache_read": 120000, "output": 5200,
           "compactions": 0, "cost_usd": 0.42},
 "week": {…}, "month": {…},
 "quota": [{"name": "five_hour", "utilization": 37.0, "resets_at": 1764780000},
           {"name": "seven_day", "utilization": 12.5, "resets_at": 1765200000}],
 "quota_at": 1764771000,
 "forecast": 1764778000,
 "expires_at": 1767225599,
 "points": 2,
 "auto_renew": true,
 "label": "S1-07",
 "cloud": true,
 "move_min": 0,
 "me": "m-884c98ea7dc5",
 "former": ["m-1a2b3c4d5e6f"],
 "locked": null,
 "budget_usd": null}
```

| 字段 | 说明 |
|---|---|
| `today` / `week` / `month` | 本设备的模型用量。`cost_usd` 按官方价格估算 |
| `quota` | Claude 订阅的用量窗口：`five_hour`、`seven_day`、各模型的周窗口；`utilization` 是百分比 |
| `forecast` | 按最近一小时的速度，5 小时窗口会在什么时候用完（unix 秒）；不会用完就没有 |
| `expires_at` | 账号到期时间（unix 秒）；没有表示不限期 |
| `points` | 还可以兑换的月数 |
| `label` | 账号编号 |
| `cloud` | `true`：对话默认在云端容器里运行 |
| `me` | 账号 ID |
| `former` | 这个账号从别的服务器搬过来之前的账号 ID（没有就不发）。本机按旧 ID 保存的对话（见 files.md 第 8 节）现在属于这个账号 |
| `locked` | 整个服务暂停时的原因 |
| `budget_usd` | 本设备 24 小时花费上限（如果有） |

### chat_sessions 里的一项

| 字段 | 说明 |
|---|---|
| `id` | 对话 ID |
| `title` | 标题 |
| `created_at` / `updated_at` | unix 秒 |
| `running` | 正在运行一轮 |
| `waiting` | `question` / `plan` / `approve` / 无 |
| `archived` | 已归档 |
| `on_computer` | 在用户电脑上运行（不是云端） |
| `agent` | 用的助手不是 Claude 时才有，例如 `codex`（见 [chat.md](chat.md) 第 8 节） |
| `folder` | 本机项目文件夹 |
| `device` | 最近一条消息来自哪台电脑 |
| `project` / `project_id` | 所属共享项目 |

### chat_history 里的一条

`{id, at, kind, text}`：`id` 用于翻页（`before`），`at` 是 unix 秒，`kind` / `text` 和实时事件相同。
