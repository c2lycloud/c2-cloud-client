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
| `file_list` / `file_get` / `file_remove` | 8 | 同上 |

## 7. 其他数据操作

| 请求 | 说明 |
|---|---|
| `shell_run {id, command}` | 在容器的工作文件夹里运行一条用户自己输入的命令（最多 2 分钟，一次一条，命令最长 4000 字符）。回 `shell_done`：`{id, code, out, timed_out, cut}`，没运行成功则 `{id, error}` |
| `export_mine {work}` | 把账号自己的数据（对话、记忆、指令、设置；不含 Claude 登录）打包导出，分块发回 `export_chunk`：`{name, seq, data, last, size}`。`work: true` 连工作文件夹一起（最多 1 GB） |
| `import_chunk {id, seq, data, last}` | 把导出包传回来导入，最后一块之后回 `import_done` 或 `import_error` |
| `term_open {id, term?, session?, cols, rows}` | 打开终端模式（容器里的 Claude Code 全屏界面），之后 `term_input` / `term_resize` / `term_close`，输出以 `term_out`（base64）发来。每个账号最多 4 个终端 |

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
