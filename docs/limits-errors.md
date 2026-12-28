# 限额和错误

所有限额都在服务器上执行。数值是当前默认值，管理员可能调整；请按错误文字处理，不要在客户端写死这些数字。

错误文字目前是英文。客户端可以按下面的文字（或开头部分）匹配并翻译给用户，匹配不上就原样显示。

## 登录

服务器回 `{"t": "error", "message": "…"}` 后关闭连接。

| 错误文字 | 含义 | 客户端怎么做 |
|---|---|---|
| `protocol mismatch: server 2, client N` | 协议版本不对 | 提示升级客户端，不要重连 |
| `device_id does not match public key` | `device_id` 和 `public_key` 不一致 | 客户端 bug |
| `device is registered with a different key` | 这个设备 ID 已用别的密钥注册 | 客户端 bug |
| `device is disabled` | 设备被停用（账号换了电脑，或管理员停用） | 提示用户，需要新加入码 |
| `unknown device — a valid invite is required to register` | 新设备没给加入码 | 让用户输入加入码 |
| `unknown device — no such invite (it was mistyped or revoked)` | 加入码不存在 | 让用户检查 |
| `unknown device — this invite expired on YYYY-MM-DD without being used` | 过期了（12 小时） | 找管理员要新码 |
| `unknown device — this invite was already used…` | 已被用过 | 找管理员要新码 |
| `unknown device — this invite is for another server: c2ly1.…` | 码属于另一台服务器 | 用后面给的 `c2ly1.…` 连那台服务器（官方客户端会自动换） |
| `unknown device — too many codes were refused; try again in 10 minutes` | 输错太多次 | 等 10 分钟 |
| `unknown device — a card key has 16 letters and digits…` 等 | 座位卡相关 | 原样显示 |
| `unknown device — no free seat right now; ask your administrator` | 没有空位 | 原样显示 |
| `signature verification failed` | 签名不对 | 检查签名内容（见 protocol.md 4.3） |
| `signature verification failed (this server needs C2 Cloud 0.1.47 or later)` | 用了旧的 v1 签名，服务器已只收 v2 | 改用 v2 |
| `device already has an active session` | 同一设备的旧连接还在 | 稍等后重连（退避） |
| `this account is online on another computer; connect here by hand to sign it out there` | 账号在另一台电脑在线 | 让用户手动连接（`takeover: true`） |
| `this account is already in use on another computer; this one has been blocked — ask your administrator` | 被判定为另一台电脑的账号被冒用 | 不要重连，提示用户 |
| `no Hello in time` / `no Proof in time` | 20 秒内没发 | 客户端 bug 或网络太慢 |

已在线的设备可能收到下面这些，随后被断开，**不要自动重连**：

- `this account moved to another computer; this one is signed out`
- `this account was signed in on another computer; this one is signed out`：账号的另一台电脑接手了。这台设备没有被停用，
  用户想回到这台时再亲手连接（`takeover: true`）即可，不需要加入码
- `this computer was blocked: the account's own computer connected; ask your administrator`

### 登录前的连接限制

服务器限制同一网络地址未登录连接的数量和接收的数据量，超过时直接断开、不给原因。正常客户端不会碰到；
如果你在写测试脚本，请不要并发开很多连接。

## 对话

以 `chat_event`、`kind: "error"` 返回，`session` 是相关对话。

| 错误文字 | 限额 |
|---|---|
| `the message is too long (400 KB at most); send the text as a file` | 消息正文 400 KB |
| `empty message` | 不能为空 |
| `at most 6 images per message` | 每条最多 6 张图 |
| `images must be PNG, JPEG, GIF or WebP` | 图片格式 |
| `an image is larger than 5 MB; send a smaller one` | 每张 5 MB |
| `unknown model name` | 模型名最长 64 字符，只能是普通名字 |
| `N conversations are already working (your limit); wait for one or stop it first` | 同时运行的对话数（默认 1） |
| `the model or effort can change once Claude has finished this turn` | 运行中不能换模型 |
| `this conversation is working on another of your computers; …` | 这个对话正在另一台电脑上运行 |
| `no such conversation` | 对话不存在或不属于这个账号 |
| `this device has used its 24 h budget ($x of $y)` | 设备 24 小时花费上限 |
| `the service is locked: …` / `paused: …` | 服务暂停或账号暂停（例如到期） |
| `the server is busy (memory); try again in a moment` | 服务器内存紧张，等了 2 分钟仍不够 |
| `Claude is no longer waiting for this answer` | 卡片已关闭 |
| `this message was blocked: it breaks the company's usage rules (原因). Warning N of M: at M your use is paused` | 违反使用规则，这条消息没有发给 Claude；到第 M 次账号被暂停 |
| `this message was blocked: it breaks the company's usage rules (原因). Your use is now paused; ask your administrator` | 违规次数已满，账号暂停，需要管理员恢复 |
| `nothing answers on port N in your cloud computer (…)` | 端口转发：容器里没有程序在这个端口上监听 |
| `your cloud computer is not running; start a conversation or a terminal first` | 端口转发：容器没在运行 |
| `too many connections are open through forwarded ports (32); close some first` | 端口转发：同时打开的流到了上限 |
| `ports below 1024 are not forwarded` | 端口转发：端口号太小 |
| `forwarding ports is turned off on this server` | 端口转发：管理员关闭了这个功能 |
| `too many new conversations in an hour; wait before starting another` | 一小时内新开的对话太多（见下面「使用规则」） |

### 使用规则

服务器在每条消息发给 Claude 之前检查，命中的消息不会发出去，并记一次违规。括号里的原因是下面之一：

| 原因（英文原文） | 含义 |
|---|---|
| `asking to get around Claude's safety rules` | 要求 Claude 或正在对话的助手绕过安全规则（破限、越狱）。比较、部署别的开源模型，或手机越狱这类话题不算 |
| `sexual content` | 色情内容 |
| `model distillation or collecting training data` | 模型蒸馏：批量抓取模型输出、构造合成训练数据、SFT/RL 数据采集、评测刷题 |
| `relaying or sharing the account` | 把 Claude 账号接入中转、号池、分发池，或转售、共享 |
| `conversations started in bulk by a script` | 脚本批量开对话：一小时内新开太多，或开了马上删、反复循环 |
| `a word the company does not allow` | 管理员另加的禁用词 |

写第三方客户端或自动化脚本时请注意「脚本批量开对话」这一条：不要用「发一条消息、立刻删掉对话、再新开」的方式循环调用。
同一个对话里连续发消息、正常地开新对话、长时间写代码跑测试都不受影响。具体数量由服务器管理员设置。

不是错误、但要显示给用户的：

| kind | 文字 | 含义 |
|---|---|---|
| `queued` | `the server is busy; your message waits for memory` | 排队中，会自动开始 |
| `queued` | `the server is restarting for an update; your message goes as soon as it is back` | 服务器更新中，消息已保存，回来后自动发送 |
| `turn_warn` | `{spent_usd, cap_usd}` | 这一轮花费到了上限的 80% |
| `turn_cap` | `{spent_usd, cap_usd}` | 到了上限（默认 5 美元，以 `cap_usd` 为准），这一轮被停止。请给用户一个「继续」按钮，做法见 [chat.md 第 7 节](chat.md) |

服务器更新期间每台设备最多保存 5 条消息，再多会收到
`too many messages are waiting for the update to finish; send this again in a moment`。

## 并发上限（每台设备）

同类请求同时进行的数量超过上限时，回
`busy: the same request is still running; try again when it ends`，请等前面的完成再发。

| 请求 | 同时最多 | 「忙」以什么形式回 |
|---|---|---|
| `file_put` | 3 | `file_error` |
| `file_list` / `file_get` / `file_remove` / `skill_list` | 8 | `file_error` |
| `conv_*` | 4 | `conv_error` |
| `chat_refine` | 2 | `refined`，`verdict: failed` |
| `chat_export` / `chat_transcript` | 各 2 | `error`；带 `id` 时 `chat_export_error` |
| 账号、设置、插件、记忆类请求 | 4 | `error` |

## 其他限额

| 项目 | 限额 |
|---|---|
| 上传文件块 | 解码后 1 MiB；建议 512 KB |
| 单个文件 | 200 MB |
| 云端存储 | 5 GB（含家目录全部内容） |
| 同时上传的文件（每账号） | 3 |
| 上传中断 | 10 分钟没有下一块就作废 |
| 目录列表 | 最多 1000 项 |
| `shell_run` | 2 分钟；命令 4000 字符；每账号一次一条；输出保留开头 24 KB 和结尾 40 KB |
| 终端 | 每账号 4 个 |
| 终端专用设备（Companion） | 每账号最多 2 台（不占两台电脑名额，可与桌面端同时在线） |
| 终端设备配对码 | 有效期 10 分钟，一次性使用，只存哈希；每账号每 10 分钟最多生成 5 个 |
| 终端设备权限 | 仅允许 `term_*` 与登录心跳，其余全部在服务端拒绝；账号停用/暂停/到期时拒绝登录和使用 |
| 问题报告 | 每 24 小时 20 次 |
| 消息去重 `id` | 最长 64 字符，记住 10 分钟 |
| 单帧解压后 | 64 MiB |
| 心跳 | 45 秒无任何数据即断开 |
