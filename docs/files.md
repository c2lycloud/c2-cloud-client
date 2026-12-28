# 云端文件

每个账号的云端容器里有一个**工作文件夹** `~/c2ly-work`，Claude 在里面干活。客户端可以往里传文件、列目录、
下载、删除。以下请求只在服务器开了云端容器时有效（C2 Cloud 都开了）。

所有回复都是 `chat_event`，`session` 为空，`text` 是 JSON 字符串。每个请求带一个你自己定的 `id`
（最长 40 个字符，只能是字母、数字和 `-`），回复里会带回这个 `id`，用来对应。

## 1. 上传文件

文件切成小块按顺序发送，**一块收到回复后再发下一块**：

```json
→ {"t": "file_put", "id": "up-7f3a", "seq": 0, "name": "发票.pdf", "size": 1234567,
   "data": "<这一块的 base64>", "sum": "<这一块原始字节的 SHA-256 十六进制>", "last": false}
← {"t": "chat_event", "session": "", "kind": "file_part", "text": "{\"id\":\"up-7f3a\",\"seq\":0}"}
→ {"t": "file_put", "id": "up-7f3a", "seq": 1, "data": "…", "sum": "…", "last": true}
← {"t": "chat_event", "session": "", "kind": "file_done",
   "text": "{\"id\":\"up-7f3a\",\"name\":\"发票.pdf\",\"path\":\"uploads/发票.pdf\",\"size\":1234567}"}
```

规则：

- `seq` 从 0 开始连续编号；`name` 和 `size`（整个文件的字节数）只在第 0 块里给。
- 每块解码后最多 **1 MiB**，建议 512 KB。
- 文件放在工作文件夹的 `uploads/` 下；重名时自动改名（`file_done.path` 是最终路径）。
- 单个文件最大 200 MB（管理员可调），整个家目录有容量上限（默认 5 GB）。
- 同一账号最多同时上传 **3 个**文件；超过 10 分钟没有下一块，上传作废。
- 出错回 `file_error`：`{"id": "...", "error": "原因"}`，此时整个文件要从头重发。
- 放弃上传：`{"t": "file_cancel", "id": "up-7f3a"}`。

### 让 Claude 看到上传的文件

上传完成后，在消息末尾加一行（和官方客户端相同的约定），Claude 就知道去看哪些文件：

```
帮我把这两个文件里的金额汇总一下

[uploaded files] uploads/发票.pdf | uploads/账单.xlsx
```

格式：一个空行，然后 `[uploaded files] ` 加路径，多个路径用 ` | ` 隔开。路径就是 `file_done.path`。

## 2. 列目录

```json
→ {"t": "file_list", "id": "ls-1", "path": "uploads"}
← kind "file_list"，text：
  {"id": "ls-1", "path": "uploads", "more": false,
   "entries": [{"name": "发票.pdf", "dir": false, "size": 1234567, "at": 1764771234}]}
```

`path` 相对工作文件夹，`""` 表示工作文件夹本身。最多返回 1000 项，`more: true` 表示还有更多没列出。
`at` 是最后修改时间（unix 秒）。

## 3. 下载文件

```json
→ {"t": "file_get", "id": "dl-1", "path": "report.xlsx", "offset": 0}
← kind "file_data"，text：
  {"id": "dl-1", "offset": 0, "data": "<base64>", "sum": "<这一块的 SHA-256>", "last": false,
   "size": 2048000, "at": 1764771234}
```

收到一块后，用 `offset` = 已收字节数再请求下一块，直到 `last: true`。每块 512 KB。
如果文件在下载过程中被改了，会收到 `file_error`：`the file changed while it was being read; download it again`。

## 4. 删除

```json
→ {"t": "file_remove", "id": "rm-1", "path": "uploads/旧文件.zip"}
← kind "file_removed"，text：{"id": "rm-1", "path": "uploads/旧文件.zip", "dir": false}
```

可以删文件夹（连同里面的全部内容）。**请先让用户确认。**

## 4.1 「/」菜单：云端的技能和命令

```json
→ {"t": "skill_list", "id": "sk-1"}
← kind "skill_list"，text：
  {"id": "sk-1", "skills": [{"name": "pdf", "desc": "Fill in forms", "kind": "skill", "from": "home"},
                            {"name": "tools:fmt", "desc": "Format", "kind": "skill", "from": "plugin"}]}
```

列出 Claude Code 在云端能用的技能（`skills/<名字>/SKILL.md`）和命令（`commands/<名字>.md`）：主目录的 `.claude`、
工作文件夹的 `.claude`、已启用的插件（名字是 `插件:技能`）。最多 300 个；命令子文件夹里的、标了
`user-invocable: false` 的不列。
使用时把 `/名字 参数` 当普通消息发给 **Claude 的云端对话**；ChatGPT 和 Gemini 不认识这些名字。
`name` 和 `desc` 是用户自己写的文字，显示时请转义。0.1.70 之前的服务器不回答这个请求。

## 5. Claude 主动交给用户的文件

Claude 做好一个成品文件（报告、表格、压缩包）时会发一个 `file` 事件（在对话里，`session` 是对话 ID）：

```json
{"t": "chat_event", "session": "4b1e…", "kind": "file",
 "text": "{\"path\":\"out/report.xlsx\",\"name\":\"report.xlsx\",\"size\":20480,\"note\":\"本月汇总\"}"}
```

显示一个下载按钮，点了用第 3 节的 `file_get` 下载 `path`。

## 6. 并发上限

| 请求 | 每台设备同时最多 | 超过时 |
|---|---|---|
| `file_put` | 3 | `file_error`，`busy: the same request is still running; try again when it ends` |
| `file_list` / `file_get` / `file_remove` / `skill_list` | 8 | 同上 |

## 7. 其他数据操作

| 请求 | 说明 |
|---|---|
| `shell_run {id, command}` | 在容器的工作文件夹里运行一条用户自己输入的命令（最多 2 分钟，一次一条，命令最长 4000 字符）。回 `shell_done`：`{id, code, out, timed_out, cut}`，没运行成功则 `{id, error}` |
| `export_mine {work, id?}` | 把账号自己的数据（对话、记忆、指令、设置；不含 Claude 登录）打包导出，分块发回 `export_chunk`：`{name, seq, data, last, size}`。`work: true` 连工作文件夹一起（最多 1 GB）。建议带一个自己取的 `id`：每一块都会带回来，出错时 `export_error` 是 `{id, error}`（不带 `id` 时只有一句话），这样上一次没收完的不会混进这一次。收完请核对字节数和 `size` 一致再保存 |
| `import_chunk {id, seq, data, last}` | 把导出包传回来导入，最后一块之后回 `import_done` 或 `import_error` |
| `term_open {id, term?, session?, cols, rows}` | 打开终端模式（容器里的 Claude Code 全屏界面），之后 `term_input` / `term_resize` / `term_close`，输出以 `term_out`（base64）发来。每个账号最多 4 个终端 |
| `port_open {id, port}` | 端口转发：连到容器里 `port` 端口的一条连接，见下面「端口转发」 |

### 端口转发：在用户电脑上打开容器里的网页

用户在容器里启动的服务（开发服务器、Notebook 等）只在容器内部能访问：容器没有对外端口，
ngrok、cloudflared 这类公开隧道也被禁止。端口转发让**用户自己的电脑**访问它，不产生任何公网地址。

做法：客户端在本机 `127.0.0.1` 上监听一个端口；浏览器每连上来一条连接，客户端就向服务器开一条流：

1. 发 `port_open {id, port}`（`id` 自己取，用来对上回复；`port` 是容器里的端口，1024 到 65535）。
2. 收到 `port_opened {id, stream, port}`：连上了，`stream` 是这条流的编号。
   失败则收到 `port_error {id, port, error}`。
3. 浏览器发来的字节：`port_data {stream, data}`（`data` 是 base64，一条消息的 base64 不超过 256 KB，
   建议每次 32 KB 原始数据）。
4. 容器里的程序回的字节：服务器发来 `port_data {stream, data}`（base64）。
5. 任何一边关闭：客户端发 `port_close {stream}`；服务器发来 `port_closed {stream, error?}`。

`port_opened`、`port_error`、`port_data`、`port_closed` 都是 `chat_event`（`session` 为空，`kind` 是这个名字，
`text` 是 JSON）。

规则和限制：

- 只能连**自己账号**的容器，服务器按登录的设备判断，请求里没有、也不能指定别人。
- 服务器连的是容器的回环地址（`127.0.0.1` 或 `::1`），所以只监听 localhost 的开发服务器也能用。
- 容器没在运行时不会为此启动它（`your cloud computer is not running…`）：先开一个对话或终端。
- 有流开着时容器不会因闲置被停。
- 每个账号同时最多 32 条流（浏览器打开一个页面通常用 6 条）。
- 流属于发起它的那条连接：连接断开（关掉客户端、电脑休眠）流就结束，重连后要重新 `port_open`。
- 账号被暂停或到期，流立即结束（容器也会被停）。Claude 的用量额度用完**不影响**端口转发：看自己的网页不消耗 Claude。
- 客户端**必须只监听 `127.0.0.1`**，不要监听 `0.0.0.0`：把它开放给别的机器等于自己搭了一条公开隧道，
  属于使用规则禁止的中转。
- 容器里的程序长时间不读数据（10 秒），服务器会结束这条流。
- 管理员可以整台服务器关闭这个功能（`forwarding ports is turned off on this server`）。

参考实现：`crates/core/src/forward.rs`（监听、开流、收发），命令行客户端的 `/fwd <端口>`。

## 8. 对话搬到本机（可选）

官方客户端会把闲置的云端对话搬到用户电脑上保存，以节省云端空间。第三方客户端**不需要实现**；
如果要做，流程是：

1. `conv_move {session}` → `conv_ready {session, size, digest}`（打包好，digest 是 SHA-256）
2. 反复 `conv_get {session, offset}` → `conv_data {session, offset, data, sum, last, size}`
3. 写到本机磁盘、核对 SHA-256 后：`conv_stored {session, digest}` → `conv_cleared {session}`，此时服务器才删掉对话
4. 中途放弃：`conv_cancel {session}`
5. 搬回云端：按块 `conv_put {session, offset, data, sum, last}` → `conv_part {session, next}` …… → `conv_back {session}`。
   只能搬回当初从这台服务器搬走的那个包，一字节都不能改。
6. 账号被管理员从别的服务器搬过来时，`usage` 里会有 `former`（旧账号 ID）。原来从旧服务器搬到本机的对话包，
   可以照第 5 步原样传回新服务器；客户端应把按旧 ID 保存的对话归到新账号下面。

每台设备同时最多 4 个 `conv_*` 请求。
