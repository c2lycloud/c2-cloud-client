# 设备通道：在用户电脑上执行

设备通道（plane 1）是**反方向**的：服务器向客户端发请求，客户端在本机执行后回复。
它只在两种情况下使用：

1. 对话的运行位置是**本机电脑**（新建时 `place: "computer"`）：Claude 的所有工具调用都在用户电脑上执行。
2. 云端对话指定了本机项目文件夹（`folder`）：对话开始前同步该文件夹里的 `CLAUDE.md` / `AGENTS.md`，
   以及 Claude 用 `c2-remote` 命令访问用户电脑。

**只做云端的客户端可以不实现设备通道**：不发 `place` 和 `folder`，服务器就不会发设备请求。
但为了稳妥，建议至少对收到的每个请求回一个错误（见第 4 节），因为**服务器一次只发一个请求、等到回复才发下一个**，
不回复会让后面的调用全部卡住。

## 1. 格式

服务器发（plane 1）：

```json
{"id": 17, "method": "tools/call", "params": {"name": "fs_read", "arguments": {"path": "src/main.py"},
                                              "access": "project", "timeout": 120, "root": "/Users/wang/proj"}}
```

客户端回（plane 1），`result` 和 `error` 二选一：

```json
{"id": 17, "result": {"text": "…文件内容…", "start_line": 1, "end_line": 120, "total_lines": 120}}
{"id": 17, "error": {"code": -1, "message": "no such file"}}
```

- `id` 必须原样带回，**按收到的顺序回复**。`id` 对不上，服务器会关闭设备通道。
- `id` 为 0 的是通知，不用回复。目前只有 `cancel`：用户停止了这一轮，请中止正在执行的调用，
  并对它们回 `{"code": -2, "message": "stopped by the user"}`。
- 设备通道上没有统一的超时：一个调用不回复，后面的都会等着。只有断线能结束它们
  （断线后服务器最多等 60 秒让设备重连，只读调用会重试一次）。

## 2. 方法

| method | params | 说明 |
|---|---|---|
| `initialize` | — | **必须回复**。回 `{"name": "<你的客户端名>", "version": 1, "os": "macos"/"windows"/"linux", "root": "<默认文件夹>", "bash": true/false, "desktop": true/false}`；`desktop` 可不填（见下面的鼠标键盘） |
| `tools/call` | `{name, arguments, access, timeout, root}` | 执行一个工具，见第 3 节 |
| `mcp/list` | — | 可选。列出用户本机配置的 MCP 工具：`{tools: [{name, original, description, inputSchema}], errors: [{server, error}]}`。回错误表示没有 |
| `mcp/call` | `{name, tool, arguments}` | 可选。调用一个本机 MCP 工具，回 MCP 标准内容 |
| `cancel` | `{}`（id 为 0） | 见上 |

## 3. 工具

`root` 是这个对话的项目文件夹（用户在客户端里选定的）。`access` 是管理员给的权限：

| access | 读 | 写 |
|---|---|---|
| `project` | 只能 `root` 里面 | 只能 `root` 里面 |
| `read` | 任何地方 | 只能 `root` 里面 |
| `full` | 任何地方 | 任何地方 |

**这些限制必须由客户端执行**（服务器无法替你检查用户电脑上的路径）。相对路径以 `root` 为准；
`..` 和符号链接跳出 `root` 都要拒绝。另外请核对 `root` 确实是用户自己选定的文件夹之一。

| 工具 | arguments | 返回 |
|---|---|---|
| `fs_read` | `path, offset=1, limit=400` | `{text, start_line, end_line, total_lines, truncated?, next_offset?}`，每页最多 64 KB |
| `fs_write` | `path, text` | 写入整个文件 |
| `fs_edit` | `path, old_text, new_text, replace_all` 或 `path, edits:[…]` | 文本替换 |
| `fs_list` | `path, depth=1` | 目录列表 |
| `fs_search` | `path=".", pattern, literal, ignore_case, glob, context≤10, mode="content", max` | 按内容搜索（遵守 `.gitignore`） |
| `fs_glob` | `path, pattern, max` | 按文件名匹配 |
| `read_bytes` | `path` | 图片原样（最多 4 MB），其他文件 3 KB 预览 |
| `exec` | `command`（一行 shell）或 `cmd` + `args[]`；`background`、`max_output`、`shell:"bash"` | `{code, stdout, stderr, sandboxed, truncated?}`；超时 `{timed_out, …}`；后台 `{job, pid, sandboxed}` |
| `job_output` / `job_kill` | `job`（及 `max_output`、`forget`） | 后台命令的输出 / 结束它 |
| `bytes_get` / `bytes_put` | `path, offset`（及 `data, sum, size, last`） | 分块复制文件（`c2-remote get/put` 用） |
| `browser_open` / `browser_read` / `browser_click` / `browser_type` / `browser_screenshot` / `browser_close` | 见开源客户端 `crates/core/src/browser.rs` | 控制本机浏览器，可选 |
| `screen_capture` | — | 截屏（JPEG，最长边 1600 px），可选 |
| `desktop_apps` | — | `{text}`：屏幕上的窗口，从前到后，位置按上一张截屏的坐标；只看，可选 |
| `desktop_read` | `app`（不填就是最前面的窗口）、`find`（只留提到这个词的控件） | `{text}`：窗口里的控件，一行一个、编号 `[n]`：角色、名字、值、在上一张截屏里的中心点；密码框不给值；只看，可选 |
| `desktop_click` / `desktop_scroll` | `x, y`（上一张截屏的像素）或 `ref`（上一次 `desktop_read` 的编号，只有点击能用），`button:"right"`、`double`／`direction, amount` | `{text}`；动手前要问用户，可选 |
| `desktop_type` / `desktop_key` | `text`／`keys`（如 `cmd+shift+t`） | `{text}`；动手前要问用户，可选 |
| `desktop_focus` / `desktop_clipboard` | `app`／`text`（不填就是读） | `{text}`；动手前要问用户，可选 |

### 鼠标和键盘（`desktop_*`，可选）

`initialize` 回了 `"desktop": true` 或 `false`，服务器就把 `desktop_*` 工具交给 Claude；不回这个字段，就不提供。
`false` 表示这台电脑支持、但用户还没打开，Claude 会告诉用户去哪里打开。
官方客户端在 macOS 和 Windows 上提供（Windows 用 SendInput；`initialize` 回 `"os": "windows"` 时，服务器会告诉 Claude 快捷键用 ctrl、以管理员身份运行的程序够不着），并且：默认打开（用户可在 App 设置里关掉，只能在 App 窗口里改）；除 `desktop_apps` 外每一步都先问用户（可选 10 分钟内都允许）；
不操作系统密码和权限弹窗（Windows 的 UAC、登录凭据框）、钥匙串、密码管理器、系统设置（Windows 的设置和 Windows 安全中心）和自己的窗口。自己写客户端时请至少做到这些。

`initialize` 再回 `"desktop_read": true`，服务器才提供 `desktop_read`，并允许 `desktop_click` 用 `ref` 代替坐标。
官方客户端（0.1.60 起）在 macOS 用辅助功能接口（AXUIElement）、在 Windows 用 UI Automation 读控件，并且：
密码框（macOS 的 AXSecureTextField、Windows 的 IsPassword）只给名字不给值；不读上面那些不让操作的窗口；
按编号点之前，先重新读一遍那个窗口，确认同一个控件（同角色、同名字、位置差不超过 6 点）还在，也没有被别的窗口挡住，否则报错让 Claude 重新读。

`result` 是一个 JSON 对象，服务器把它交给 Claude。**请沿用官方客户端的字段**（见开源客户端
`crates/core/src/lib.rs` 的 `call_tool`），服务器和 Claude 的提示词都按那些字段写的。
（`mcp/call` 例外，它回的是 MCP 标准内容 `{"content": [...]}`。）

### 不支持的工具

回一个错误即可，例如 `{"code": -1, "message": "this client does not support browser_open"}`。
Claude 会看到这条错误、换别的办法，对话继续。

## 4. 最小实现

只想让「本机电脑」对话能读写文件、运行命令：实现 `initialize`、`tools/call` 里的 `fs_*` 和 `exec`、`cancel`，
其他一律回错误。

只做云端客户端：对每个请求回 `{"id": <id>, "error": {"code": -1, "message": "not supported"}}`（`id` 为 0 的除外）。

## 5. 安全责任（重要）

设备通道等于让服务器上的 Claude 操作用户的电脑。客户端是最后一道关：

- **路径限制**：按上面的 `access` 和 `root` 严格检查。
- **用户确认**：建议提供「运行命令前先问我」「写文件前先问我」的选项（官方客户端的 `consent` 模式），
  超过 2 分钟没回答就当作拒绝。
- **沙箱**：官方客户端在 macOS 用 `sandbox-exec`、Linux 用 `bwrap`，让命令只能写 `root`；
  `policy.network = false` 时还要断网。做不到沙箱又被要求断网时，应拒绝执行命令。
- **环境变量**：执行命令前去掉名字里带 `KEY`、`TOKEN`、`SECRET`、`PASSWORD`、`CREDENTIAL` 的环境变量。
- 服务器会把每个工具调用显示给用户（`tool_call` 事件），但真正能挡住它的只有客户端。
