# 对话

本页讲怎么发消息、怎么显示 Claude 的回复、怎么处理需要用户回答的卡片。字段的完整列表见 [messages.md](messages.md)。

## 1. 列出对话

```json
→ {"t": "chat_list"}
← {"t": "chat_sessions", "sessions": [
    {"id": "4b1e…", "title": "整理发票", "created_at": 1764770000, "updated_at": 1764771234,
     "running": false, "archived": false, "waiting": null, "on_computer": false, "folder": null}
  ]}
```

登录后服务器会主动推一次列表；对话开始、结束、进入等待状态时也会再推。**收到新的 `chat_sessions` 就整体替换本地列表。**

## 2. 发消息

### 新对话

```json
→ {"t": "chat_send", "text": "帮我写一个 Python 脚本统计 csv 行数", "id": "m-1"}
```

服务器依次回：

```json
← {"t": "chat_event", "session": "", "kind": "accepted", "text": "m-1"}
← {"t": "chat_event", "session": "4b1e…", "kind": "created", "text": "帮我写一个 Python 脚本统计 csv 行数"}
← {"t": "chat_event", "session": "4b1e…", "kind": "status", "text": "running"}
← {"t": "chat_event", "session": "4b1e…", "kind": "user", "text": "帮我写一个 Python 脚本统计 csv 行数"}
← … delta / text / step / step_done …
← {"t": "chat_event", "session": "4b1e…", "kind": "status", "text": "idle"}
```

- `created` 事件的 `session` 就是新对话的 ID，`text` 是自动生成的标题。**只有发起的这台设备收得到 `created`**。
- 不填 `session` 就是新对话；填了就是在已有对话里继续。

### 消息 ID 和去重

`id` 是你自己生成的消息编号（最长 64 字符，建议用随机串）。服务器收到后立刻回 `accepted`（`text` 是这个 id）。
10 分钟内用同一个 `id` 再发，服务器只回 `accepted`、**不会执行第二次**。编号和消息内容同一步保存，服务器中途重启也一样：
内容已经写进对话记录的，不会再执行；没来得及写进去的，会照常执行。服务器读写数据库出错时例外：查不到编号就按没收到过处理。

建了新对话时，`created` 之前会再来一次 `accepted`，这次 `session` 是新对话的 ID：据此知道 `created` 是哪条消息的结果。
重发同一个 `id` 时，这两个事件也会再来一次。

被拒绝的消息（比如额度用完）会收到 `refused`（`session` 为空，`text` 是这个 id），原因随后用 `error` 说明。它不占编号，用同一个 `id` 再发会重新尝试，
所以收到 `refused` 后不要再自动重发。`accepted` 之后也可能来 `refused`：助手先结束了、对话先被停止了，或消息没能保存；这时的 `error` 带有原文。`chat_rewind` 的 `id` 规则相同，但只有 `usage` 里 `rewind_ids` 为 `true` 的服务器认它；不认的服务器会执行两次，不要重发。

所以：没收到 `accepted` 就断线了，重连后**用同一个 id 再发一次**是安全的。

### 可选字段

| 字段 | 说明 |
|---|---|
| `model` | 从这条消息起用的模型：别名（`sonnet`、`opus`、`haiku` 等）或完整模型 ID，最长 64 字符。不填用账号默认。一轮运行中不能改 |
| `effort` | `low` / `medium` / `high` / `xhigh` / `max`。不填用模型默认 |
| `images` | 图片数组 `[{"media_type": "image/png", "data": "<base64>"}]`，最多 6 张，每张不超过 5 MB；支持 PNG、JPEG、GIF、WebP |
| `plan` | `true`：计划模式，Claude 先只看不改，提出计划等你批准（见下文）；`false` 关闭；不填保持原样 |
| `ask` | `true`：Claude 在容器里改动任何东西之前都先问用户（`approve` 卡片）；`false` 关闭；不填保持原样 |
| `place` | 只对新对话有效。`"computer"`：在用户电脑上运行（需要实现设备通道）；其他或不填：云端容器 |
| `folder` | 本机项目文件夹路径。**只做云端客户端时不要填**（填了会触发设备通道调用） |
| `agent` | 只对新对话有效：用哪个助手（本机和云端都可以）。`"codex"`：ChatGPT（Codex）；不填或 `"claude"`：Claude。对话建立后不能改。服务器没开放这个助手时回错误（见第 8 节） |

消息正文最长 400 KB，更长的请当成文件上传（见 [files.md](files.md)）。

## 3. 一轮中的事件

所有事件都是：

```json
{"t": "chat_event", "session": "<对话 ID>", "kind": "<种类>", "text": "<内容>"}
```

`text` 永远是字符串；结构化内容是**JSON 字符串**，需要再解析一次。

同一个账号的所有在线设备（以及手机页面）都会收到同样的事件，所以别的设备上发的消息你也会看到。

### 显示用的主要事件

| kind | text | 怎么用 |
|---|---|---|
| `status` | `running` / `idle` | 一轮开始和结束。`idle` 时可以让输入框恢复 |
| `user` | 用户消息原文 | 显示用户这一条（包括其他设备发的） |
| `attach` | 图片数量 | 用户这条带了几张图 |
| `delta` | 文字片段 | 流式回复，**追加**到当前正在显示的回复块。不会被保存 |
| `text` | 一段完整回复 | 一个回复块结束。收到它就用它**替换**前面拼起来的 delta |
| `thinking_delta` / `thinking` | 思考过程（片段 / 完整） | 可选显示 |
| `step` | JSON | Claude 调用了一个工具（云端对话），见下 |
| `step_done` | JSON `{id, error, summary, text, lines}` | 这个工具调用结束。`id` 对应 `step.id` |
| `tool_call` / `tool_result` / `tool_error` | 一行文字 | 本机电脑上的对话里的工具调用（`name(参数…)`）和结果，最多 200 / 300 字符 |
| `tool_image` | JSON `{media_type, data}` | 工具返回的图片（如截图），不保存 |
| `todos` | JSON `{todos}` | Claude 的任务清单 |
| `web_search` | JSON `{query}` | 在搜索网页 |
| `agent` / `agent_text` / `agent_done` | JSON | 子代理开始 / 输出 / 结束：`{id, type, description, prompt}`、`{id, text}`、`{id, text, error}` |
| `resume_at` | 时间（Unix 秒） | 额度用完，到这个时间自动接着做。取消：发带 `turn` 的 `chat_stop` |
| `restarted` | 时间（Unix 秒） | 服务器重启打断了这一轮，重启后自动接着做。取消同上 |
| `resume_turn` | 轮次 | 紧接在上面两种之前：要接着做的是哪一轮 |
| `compaction` | `context compacted (N tokens before)` | 上下文被压缩了 |
| `stats` | JSON | 本轮用量：`{input, cache_write, cache_read, output, requests, ms, api_ms, cost_usd, context, …}` |
| `turn_warn` / `turn_cap` | JSON `{spent_usd, cap_usd}` | 本轮花费到了上限的 80% / 100% |
| `mark` | 一个 uuid | 一轮结束的标记，用于「从这里重来」（`chat_rewind.at`） |
| `error` | 错误文字 | 例如 `stopped by the user`、限额提示，见 [limits-errors.md](limits-errors.md) |
| `queued` | 说明文字 | 消息在排队（服务器忙或正在重启），稍后会自动执行 |
| `starting` | JSON `{on, words}` | 助手正在启动（长对话要先载入，可能要几分钟）。`words` 是等着交给它的消息原文，每次都是全部，整体替换；助手收到后会来 `user` 事件，再把它们收起来。`on: false` 且 `words` 为空：启动结束或被停止。这期间可以照常发 `chat_stop`，消息会以 `error` 退回 |
| `question` / `plan` / `approve` | JSON | 需要用户回答的卡片，见第 4 节 |
| `answer` | JSON | 卡片已被回答（可能是别的设备回答的），把卡片收起来 |

**未知的 kind 请忽略**，以后会增加新种类。

### step 的格式

```json
{"id": "toolu_01…", "name": "Bash", "title": "Bash(ls -la)", "command": "ls -la"}
{"id": "toolu_02…", "name": "Edit", "title": "Edit(src/main.py)", "path": "src/main.py",
 "old": "…", "new": "…", "added": 3, "removed": 1}
{"id": "toolu_03…", "name": "Write", "title": "Write(notes.md)", "path": "notes.md", "new": "…", "added": 12}
{"id": "toolu_04…", "name": "Read", "title": "Read(README.md)"}
```

最简单的显示方式：只显示 `title`。其他字段可以用来画命令框或差异对比。

## 4. 需要用户回答的卡片

卡片出现时，对话列表里这个对话的 `waiting` 会变成 `question` / `plan` / `approve`。
回答用 `chat_answer`，其中 `id` 是卡片 JSON 里的 `id`：

```json
→ {"t": "chat_answer", "session": "4b1e…", "id": "<卡片 id>", "answer": { … }}
```

### 选择题 `question`

```json
{"id": "q1", "questions": [
  {"header": "格式", "question": "输出用什么格式？", "multiSelect": false,
   "options": [{"label": "CSV", "description": "表格"}, {"label": "JSON"}]}
]}
```

1–4 个问题，每题 2–4 个选项（用户也可以自己写答案）。回答：

```json
"answer": {"answers": {"输出用什么格式？": "CSV"}}
```

键是问题的原文 `question`，值是一个字符串：可以是选项的 `label`，也可以是用户自己写的话；多选题把选中的几项拼成一个字符串（例如用逗号隔开）。
没回答的问题，Claude 会看到 `(no answer)`。不想回答：`{"skipped": true}`。

### 计划 `plan`

```json
{"id": "p1", "plan": "## 计划\n1. …\n2. …"}
```

`plan` 是 Markdown。批准：`{"approve": true}`（同时退出计划模式）；不批准并给意见：`{"approve": false, "feedback": "第 2 步先别做"}`。

### 操作授权 `approve`

在 `ask: true` 模式下，Claude 每次要改动东西都会先发这张卡片，字段和 `step` 一样（`id, name, title`，加上
`command` / `path` / `old` / `new` 等）。回答 `{"approve": true}` 或 `{"approve": false}`。

### 其他规则

- 卡片显示时用户直接发一条新消息（`chat_send`），这条消息就当作回答（`answer` 事件里会有 `typed: true`）。
- 停止这一轮（`chat_stop`）会关闭卡片（`answer` 里 `stopped: true`）。
- `id` 不对或卡片已经被回答：收到 `error` 事件 `Claude is no longer waiting for this answer`。

## 5. 停止、重来、历史

| 请求 | 作用 |
|---|---|
| `{"t":"chat_stop","session":"…"}` | 中断正在运行的一轮。可以加 `"turn":"…"`（来自 `chat_turn`）：只停那一轮，若对话已经到了下一轮就什么都不动。还可以加 `"ids":["…"]`：停止之前你在这个对话里发过的消息编号（`chat_send` 的 `id`，服务器还没答复的都要写上，已经 `accepted` 的写最近 32 条就够；一次最多 512 条，超过会报错，什么都不停）。它们进了哪一轮就停哪一轮，还在等的撤回，还没到的来了也不收；之后开始的下一轮不受影响，之后说的、还在等的消息也不撤回。登录后 `welcome` 里有 `"stops":true` 的服务器才认这两样；没有的话，断线时点的停止不要在重连后补发，它会停掉当时正在跑的那一轮。两样都不加，停的是当前这一轮 |
| `{"t":"chat_rewind","session":"…","at":"<mark>","text":"…","id":"…"}` | 从某个 `mark` 处分叉出一个**新对话**（记得到那里为止的内容），以 `text` 开始；原对话保留。`at` 不填则从头开始 |
| `{"t":"chat_history","session":"…"}` | 取最近一页记录；`more: true` 表示还有更早的，用 `before: <第一条的 id>` 再取 |
| `{"t":"chat_export","session":"…","id":"…"}` | 一次性取全部记录（多页连续发来，最后一页 `more: false`）。`id` 可不带；带了，服务器先回一条 `chat_export_on`（`{id}`），失败时回 `chat_export_error`（`{id, error}`），不带则失败是这个对话里的一条普通 `error` |
| `{"t":"chat_transcript","session":"…"}` | Claude Code 原始 JSONL 记录（含思考和工具输入输出），分段发来，`done: true` 是最后一段。`id` 同 `chat_export` |

`chat_history` 返回的每条记录是 `{id, at, kind, text}`，kind 和事件相同（不含 `delta` 这类只在实时中出现的种类）。

取要显示的页时请加上 `live: true`，返回里也会带着它；同时在导出这个对话时，导出的各页不带 `live`，两者不会混。

打开一个对话时要的那一页（不带 `before`）和对话事件走同一条队列，按先后排好：在它之前收到的、会存进记录的事件都已经在里面，在它之后收到的都是新的。所以做法很简单：收到事件就画，收到这一页就整页重画，不用比较，也不用先存着。

- 正在写的回答还没有存下来，已经写出的部分在 `so_far: {text?, thinking?}` 里，接着来的是 `delta`。助手还在启动时，这里是 `so_far: {starting: true, waiting: [消息原文…]}`，含义同 `starting` 事件。
- 只在实时中出现的种类（`delta`、`status`、`tool_image`、`queued` 等）不在记录里，整页重画后不会再有。对话是否正在运行，看 `chat_sessions` 里的 `running`（助手正在启动也算）。
- 服务器暂时存不下的内容也在这一页的末尾，`id` 是 0；存下以后它才有自己的 `id`。一轮结束时还没存下，会收到一条 `error`（`part of this conversation could not be saved on the server; …`），请原样告诉用户。

## 6. 对话管理

| 请求 | 说明 |
|---|---|
| `chat_rename {session, title}` | 改标题。空标题表示用自动标题 |
| `chat_archive {session, archived}` | 归档 / 取消归档 |
| `chat_delete {session}` | 删除对话和记录（运行中不能删） |
| `chat_delete_all` | 删除账号的全部对话（运行中的保留），回 `deleted_all`，text 是 `"<删除数> <保留数>"` |
| `chat_search {q}` | 搜索，回 `chat_search_hits {q, hits:[{session, snippet, at}]}` |
| `chat_share {session, on}` | 生成或关闭只读分享链接，回 `share` 事件，text 是链接（关闭时为空） |
| `chat_refine {session?, text}` | 帮用户把草稿改写清楚，回 `refined` 事件，JSON `{verdict, text}`：`clear` / `rewritten` / `missing` / `failed` |
| `category_new {name, session?}` | 新建分类；带 `session` 时顺便把它放进去 |
| `category_rename {id, name}` | 分类改名 |
| `category_delete {id}` | 删除分类，里面的对话保留 |
| `chat_categorize {session, category?}` | 放进分类；不带 `category` 表示移出 |
| `chat_local_titles {chats}` | 保存了本机对话的客户端上报标题，供手机页列出；只放内存 |
| `chat_local_gone {session, size}` | 本机副本已删除，服务器清掉为它记的改动 |

`chat_sessions` 带 `organize` 时服务器才支持分类和整理本机对话，没有就不要发上面后六条。
`organize` 是 `{categories:[{id, name}], moved:[{id, title?, archived?, category?, local?, moved_at}], ask_titles?}`：
`moved` 是已搬到电脑上的对话在服务器记下的改动（`title` 为空字符串表示用自动标题），客户端显示时盖在本机副本上；
`ask_titles` 为 `true` 时请发一次 `chat_local_titles`。
标题最多 80 字，分类名最多 30 字，每人最多 50 个分类。只有发起对话的人能整理它。

### 任务面板

主对话把活交给别的助手时，下面三条消息能看到这些任务、停掉其中一件。
只有 `chat_sessions` 带 `lead` 时服务器才支持，没有就不要发。现在默认关闭，正式服务器上还没有开放。

`lead` 是 `{auto, steps}`：`auto` 是「自动接着做」开着没有；`steps` 是 `{步骤的对话: 派它的主对话}`，列表可以据此把步骤收在主对话下面。

| 消息 | 作用 |
|---|---|
| `lead_tasks_get {session, watch?}` | 这个主对话派出的任务。`watch` 默认 `true`：以后有变化会再推送，直到发 `watch: false`、改看别的对话或断开 |
| `lead_task_stop {session, job_id}` | 只停这一件，其他任务和主对话继续 |
| `lead_auto_set {on}` | 开关「自动接着做」，对这个账号的所有主对话生效 |

全部停止用 `chat_stop`，`session` 填主对话。对步骤说一句话用 `chat_send`，`session` 填步骤的对话。

回复和推送是 `chat_event`，`kind` 为 `lead_tasks`，`text` 是 JSON `{now, tasks}`；出错时 `kind` 为 `lead_tasks_error`，`text` 是原因。
`now` 是服务器时间（Unix 秒），算用时请以它为准。`tasks` 从新到旧，最多 30 件，还没结束的总会列出：

| 字段 | 说明 |
|---|---|
| `id` | 停止时填的 `job_id` |
| `status`, `live` | 状态（`running`、`waiting_user`、`quota_wait`、`done` 等）；`live` 为 `true` 表示还没结束，可以停 |
| `started_at`, `ended_at?` | Unix 秒 |
| `parts` | 每一份活：`{task, writer, reviewer, at, write_session, review_session, reworks}`。`writer` 为 `null` 表示只审查。`at` 是 `next`、`writing`、`fixing`、`to_review`、`reviewing`、`passed`、`failed` 或 `stopped` |
| `summing_up?` | 正在汇总结果的助手 |
| `waits?` | 在等什么，看 `kind`：`ask {session, what}` 等用户回答（`what` 是 `question`、`approve` 或 `plan`），`confirm {text}` 等用户在主对话里确认，`quota {assistant, at}` 等额度恢复，`folder` 等同一文件夹里的另一件，`place` 等空位 |
| `why?` | 失败的原因 |

遇到不认识的 `at`、`status` 或 `kind`，请照普通文字处理，不要报错。

## 7. 同时运行的对话

一个账号同时运行的对话数有上限（默认 1，管理员可调到最多 8）。超过时收到
`{n} conversations are already working (your limit); wait for one or stop it first`。
另外每一轮有用量上限（默认按 5 美元折算，管理员可以改，以事件里的 `cap_usd` 为准），到了会自动停止并发 `turn_cap`。

**收到 `turn_cap` 时，请让用户能接着做：** 这不是错误，对话和做到一半的内容都在。

- 显示一句说明，再给一个「继续」按钮。官方客户端写的是「这个任务步骤比较多，先暂停一下。要继续吗？」，不显示金额。
- 按下后往同一个对话发一条普通消息：`{"t":"chat_send","session":"…","text":"继续","id":"…"}`。用户自己打字说「继续」也一样，新的一轮重新计算。
- 等这一轮的 `status` 变成 `idle` 再发；停下来最多要几秒。没等到就发也不会丢，会排在后面。
- 历史里也有这个事件：只显示说明，不要再放按钮，更不要自动发「继续」，否则打转的任务会一直用掉用户的额度。

## 8. 其他助手（ChatGPT / Codex、Gemini）

**状态：服务器端已实现，默认关闭，正式服务器上还没有开放。** 开放后这一节才对你的用户生效；现在发 `agent: "codex"` 会收到错误 `ChatGPT (Codex) is not offered on this server`。

云端容器里除了 Claude，还可以让另一个助手在同一个容器、同一份文件上工作。新对话时带上 `agent`（见第 2 节的可选字段），之后这个对话一直用它。现在有两个：`codex`（ChatGPT，用 Codex）和 `gemini`（Gemini，用 Google 的 Antigravity CLI）。服务器提供哪些，以 `agents` 回复里的列表为准。

**你的客户端几乎不用改。** 另一个助手的输出被服务器翻译成和 Claude 对话相同的事件：

| 助手做的事 | 你收到的事件 |
|---|---|
| 回答的文字 | `delta`（流式）、`text`（整段） |
| 思考 | `thinking_delta`、`thinking` |
| 运行命令、读写文件等 | `step`、`step_done`（格式同第 3 节；认不出类型的工具只有 `id`、`name`、`title`） |
| 它的任务列表 | `todos` |
| 一轮结束 | `stats`（多一个字段 `agent`；`cost_usd` 恒为 0，token 数只在助手报告时才有）、`status: idle` |
| 提问、计划、交付文件 | `question`、`plan`、`file`，回答方式不变 |
| 改动前先问（`ask: true`） | `approve` 卡片，回答方式不变 |

对话列表里这种对话多一个字段 `agent`（见 [messages.md](messages.md)），用来显示标记。

**和 Claude 对话的差别：**

- 本机和云端都能用。本机对话（`place: "computer"`）里，它在服务器上用户的容器里思考（登录也在那里），读写文件和运行命令只能用设备工具，在用户选的文件夹里，和本机对话的 Claude 一样（`tool_call` / `tool_result` 事件也一样）。它自带的命令、文件工具在本机对话里会被服务器拒绝。电脑要一直连着。
- 额度：`usage` 消息里的 `quota` 是 Claude 的额度。它的额度（用户自己账号的 5 小时和每周用量）在 `agents` 里每个已登录助手的 `usage`：`{windows: [{name, group?, used_pct, resets_at}], plan?, at}`。`name` 和 Claude 的窗口同名（`five_hour`、`seven_day`），`used_pct` 是已用的百分比，`resets_at` 是重置时间（Unix 秒，未知时为 0），`group` 是 Gemini 的模型组（同一组的模型共用额度），`plan` 是 ChatGPT 的套餐（如 `plus`），`at` 是助手报这些数的时间。服务器每个用户每个助手一分钟最多问一次；建议每轮结束后发一次 `agents_get` 取新数。还没问到时没有这个字段。
- 没有：回到之前某条消息重来（`chat_rewind`）、在终端里打开、搬到本机、插件。对这种对话发这些请求会收到错误 `this is only available in a conversation with Claude`。
- `model` 填那个助手自己的模型名，`effort` 填它自己的思考强度名（能用哪些由用户的账号决定）。可选值在 `agents` 里每个已登录助手的 `models` 和 `efforts` 里：`{id, current, options: [{value, name, description}]}`，`value` 发给服务器，`name` 显示给用户，`current` 是它的默认。第一次查询时服务器要问一下那个助手，`agents_get` 可能要等几秒；问不到时这两个字段没有。`model` 或 `effort` 填了它没有的值时，按它自己的默认，不报错。模型和强度只在对话开始时生效。
- 一轮进行中再发的消息会排队，等这一轮结束后合并成下一条发出。
- 助手用**用户自己的账号**登录（ChatGPT 订阅、有 Gemini 的 Google 账号），没登录时发消息会收到错误 `ChatGPT (Codex) is not signed in: …`。登录流程：
  1. 发 `agents_get`，看 `signed_in`。
  2. 没登录就发 `agent_login {agent: "codex"}`，回复里那个助手带 `login: {url, code, expires_at, paste}`。
  3. `paste` 为 `false`（ChatGPT）：把链接和一次性码 `code` 显示给用户。用户在**自己的浏览器**里打开链接、登录自己的账号、输入这个码（15 分钟内有效）。
  4. `paste` 为 `true`（Gemini）：`code` 是空的。用户在自己的浏览器里打开链接、登录 Google 账号，页面会显示一个授权码。让用户把它粘贴到你的界面里，然后发 `agent_login {agent: "gemini", code: "<授权码>"}`（5 分钟内有效）。登录后跳到的那个页面的完整网址也可以当作授权码发。码里不能有空格，最长 512 个字符。
  5. 两种方式下，账号密码都不经过你的客户端，也不经过我们的服务器。
  6. 登录完成（或码过期）时服务器主动推一次 `agents`，`signed_in` 变为 `true`（或 `login` 消失）。发了授权码之后，又收到 `agents`，但 `signed_in` 仍是 `false` 且 `login` 没有了，说明码不对或已过期，请用户重新点登录。
  7. 退出发 `agent_logout {agent: "codex"}`。
- 使用规则、安全守卫、计划模式对它同样生效。

**助手之间交任务：** 开放其他助手后，对话里的助手可以把一个任务交给另一个助手（服务器给它工具 `ask_agent`，再用 `agent_wait` 等结果）。交出去的任务是一个新对话，会出现在用户的对话列表里，用户可以打开、回答它的提问、停止它；停止原来的对话，它也一起停。一个对话同一时间只能交出一个任务，接任务的对话不能再往下交。

- 云端对话之间：两边在同一个容器、同一个工作文件夹里。
- 本机对话之间：交出去的任务也是本机对话，在同一台电脑、同一个文件夹里，三个助手之间都能互相交。读写都走设备工具（见 [device-tools.md](device-tools.md)），文件夹范围、改动前询问和安全拦截都照常生效；电脑要一直连着。

- 只读复核：交任务时可以要「复核」（`mode: "review"`）。接任务的对话处在计划模式，只能读、搜索、跑只读命令，不能改文件，最后交回发现的问题。原来的对话在计划模式里也能要复核（例如让另一个助手先看一遍计划）。
- 额度：对方助手在这个用户账号上的 5 小时或每周额度已经用完时，任务交不出去，交任务的助手会被告知几点重置；用到 90% 以上时照常交出，但会提醒它任务可能做不完。

你的客户端不用为此改动：新对话和普通对话一样出现在列表里。

**用户直接点名（@）：** 在一个已有的对话里，消息以 `@ChatGPT`、`@Gemini` 或 `@Claude` 开头（也可以用全角 `＠`，名字不分大小写），而点的不是这个对话自己的助手，这条消息就交给被点的助手。客户端照常用 `chat_send` 发这条消息，文字原样带上 `@名字` 即可。

- 被点的助手在它自己的一个新对话里回答（同一个地方、同一个文件夹，会出现在对话列表里）。它会先拿到这个对话最近的内容，再回答。在同一个对话里再点同一个助手，会接着用它那个对话。
- 原对话里依次出现：用户的消息（`user`），然后是 `guest` 事件。`guest` 的 `text` 是 JSON：
  - `{"agent","name","state":"running","child"}`：开始回答；`child` 是它自己那个对话的 id，可以打开看过程。
  - `{"agent","name","state":"done","text","child"}`：它的回答。用同一个 `child` 替换前面那条「正在回答」。
  - `{"agent","name","state":"failed","error"}`：没有答成。
- 用户下一条发给原助手的消息里，服务器会顺带告诉原助手刚才别人答了什么；这段话不进历史。
- 这些情况会被拒绝，错误照常返回：原对话正在工作；被点的助手还没答完；`@` 后面没有内容；消息带图片；被点的助手没有登录。
- 停止原对话时，被点的助手也一起停。

