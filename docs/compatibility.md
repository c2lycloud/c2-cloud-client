# 兼容和版本

## 我们的承诺

以下承诺自 2026-12-03 起生效。在协议版本 2 之内：

1. **不删除、不改名**文档里写的消息类型和字段，不改变它们的含义。
2. **可以增加**新的消息类型、新字段、新的 `chat_event` kind、新的错误文字。
3. 新增的**请求字段**一律可选，不填时行为和以前一样。
4. 确实必须做的不兼容改动（例如安全原因），会**提前至少 30 天**通知，期间新旧两种方式都接受。
   例：登录签名 v1 → v2，v2 上线后 v1 继续接受了一段时间。
5. 需要整体不兼容时，协议版本号加一（`PROTOCOL_VERSION = 3`），并提前通知。

**不在承诺范围内：**

- 错误文字的具体措辞（可能改写、可能翻译）。请把它们当作给人看的文字。
- 限额的具体数值。
- 标为「内部」的消息（[messages.md](messages.md) 末尾列出的那些）。
- 管理员后台接口。
- 官方 App 桥接里除 `control`、`chat_send`、`chat_stop`、`chat_list`、`chat_history`、`is_running`、`__version`、`__prefs` 以外的命令，以及权限的具体分级（只会更严，不会更松）。

## 你的客户端要做到

- **忽略不认识的字段**（JSON 解析时不要因为多一个字段就报错）。
- **忽略不认识的消息类型**和 `chat_event` kind。
- 字段缺失时按「没有」处理：服务器省略值为空、为 0、为 false 的可选字段。
- 不要依赖消息到达的精确顺序，除非文档明确写了顺序（登录握手、文件块、设备通道的 id 顺序）。

## 怎么知道有改动

- 本文档放在 [c2lycloud/c2-cloud-client](https://github.com/c2lycloud/c2-cloud-client) 仓库的 `docs/` 下，
  改动随仓库提交，可以 Watch 仓库。
- 协议定义的权威版本是同一仓库的 `crates/protocol/src/lib.rs`。
- 不兼容改动会另外写在下面的「改动记录」里。

## 改动记录

| 日期 | 改动 | 影响 |
|---|---|---|
| 2026-12-13 | 新增 `desktop_read`（按控件读窗口）和 `desktop_click` 的 `ref`；客户端在 `initialize` 回 `"desktop_read": true` 才提供 | 无；不回这个字段，照旧只有截屏加坐标 |
| 2026-12-12 | Windows 电脑也可以回 `"desktop": true/false`，服务器给 Windows 上的 Claude 多一段说明（ctrl 快捷键、管理员程序够不着） | 无；不回 `desktop` 照旧不提供鼠标键盘 |
| 2026-12-12 | `agents` 里已登录的助手多了 `usage`：用户自己账号的 5 小时和每周用量（见 chat.md 第 8 节） | 无；新加的字段，不读也照常工作 |
| 2026-12-11 | `agent` 不再限于云端：ChatGPT、Gemini 的对话也能放在本机（`place: "computer"`），用设备工具在用户选的文件夹里工作；本机对话交出的任务也在本机，三个助手都能互相交，不再经过 `c2-remote` | 无；设备收到的还是已有的工具调用。老客户端选这两个助手时仍会自动切到云端 |
| 2026-12-11 | 本机对话里的 Claude 也能用 `ask_agent` 把任务交给 ChatGPT、Gemini；它们在云端，通过 `c2-remote` 调用设备的 `bytes_get`、`bytes_put`、`exec` 读写本机对话的文件夹（见 chat.md 第 8 节） | 无；设备收到的还是这三个已有的调用 |
| 2026-12-11 | 设备的 `initialize` 可回 `desktop`（true/false）；回了的话服务器多给 Claude 7 个鼠标键盘工具 `desktop_*`（见 device-tools.md）| 无；不回这个字段就没有这些工具 |
| 2026-12-10 | `agents` 里已登录的助手新增字段 `models`、`efforts`（它给这个用户的模型和思考强度，见 chat.md 第 8 节）；其他助手的对话里 `effort` 可以是它自己的强度名 | 无；不认识的客户端照旧不显示，助手用自己的默认 |
| 2026-12-10 | 新增助手 `gemini`（Gemini，用 Antigravity CLI）；`agent_login` 新增可选字段 `code`，`agents` 里的 `login` 新增字段 `paste`（粘贴授权码的登录方式，见 chat.md 第 8 节）。服务器默认关闭 | 无；不认识 `paste` 的客户端照旧显示链接，但用户没法把授权码交回来，只能在支持的客户端里登录 Gemini |
| 2026-12-09 | `chat_send` 新增可选字段 `agent`，`chat_sessions` 的每一项新增可选字段 `agent`；新增请求 `agents_get`、`agent_login`、`agent_logout` 和回复 `agents`（其他助手，见 chat.md 第 8 节）。服务器默认关闭，正式服务器尚未开放 | 无；不填就是 Claude |
| 2026-12-03 | 官方 App 桥接第 2 版（0.1.48 起）：程序要先配对拿到自己的 key，按 `normal` / `full` 权限受限，`consent_reply` 不再开放 | 用桥接的程序要改成先配对 |
| 2026-12-03 | 聊天消息正文上限 400 KB；文件、对话搬运等请求按设备限制并发，超过回 `busy: …` | 正常客户端无影响 |
| 2026-12-02 | 登录签名 v2（签名里带证书指纹）。v1 仍接受，**计划关闭** | 请改用 v2 |
