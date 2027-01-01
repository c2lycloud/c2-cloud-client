# 协议：连接和登录

本页讲方式 B（直接连服务器）的底层：怎么连、帧长什么样、怎么登录。登录之后有哪些消息见 [messages.md](messages.md)。

## 1. 连接地址

服务器有两个入口，都是 WebSocket over TLS：

| 入口 | 地址 | 说明 |
|---|---|---|
| 主入口 | `wss://<服务器>:8443` | 服务器自签证书，**按指纹固定**，不看域名、不看 CA |
| 备用入口 | `wss://<域名>/link`（443 端口） | 给只放行 443 的网络（公司、学校）。外层是域名的公开证书，见下文 |

地址和指纹都在完整加入文字 `c2ly1.…` 里（`u`、`p`、`a` 三个字段，见 [concepts.md](concepts.md#加入码)）。
登录成功后服务器还会推一条 `Endpoint{url, pin, alt}`，地址变了时以它为准，保存下来下次用。

### 证书固定

- 指纹 = 服务器证书（叶子证书 DER 原始字节）的 **SHA-256**，64 个小写十六进制字符。
  给你的指纹如果带冒号或是大写，去掉冒号、转小写再比较。
- TLS 握手时**关掉 CA 和主机名校验，改为比较指纹**；指纹不一致就立刻断开。TLS 1.2 / 1.3 都可以。
- 服务器证书长期不变（重启也不变）。真要换证书时我们会提前通知，并通过 `Endpoint.pin` 下发新指纹。

Python 示例：

```python
ctx = ssl.create_default_context()
ctx.check_hostname = False
ctx.verify_mode = ssl.CERT_NONE          # 不用 CA，下面自己核对指纹
ws = await websockets.connect(url, ssl=ctx, max_size=None)
der = ws.transport.get_extra_info("ssl_object").getpeercert(binary_form=True)
if hashlib.sha256(der).hexdigest() != pin:
    raise SystemExit("证书指纹不对，拒绝连接")
```

> 先连上再核对指纹是可以的：核对通过之前，不要发送任何东西。

### 备用入口（443）

只有主入口连不上时才需要。两种用法：

1. **推荐：** 连 `wss://<域名>/link?tls=1`（外层用正常的公开证书校验）。连上后把这条 WebSocket 当成字节流：
   你发出的每个**二进制消息**都是字节流的一段，收到的二进制消息按顺序拼起来是对面的字节流。
   在这条字节流上**再做一次 TLS**（SNI 写 `link.c2ly`，用上面的指纹固定），然后在里面再走一次 WebSocket 握手
   （`ws://link.c2ly/link`），之后就和主入口完全一样了。这样中间的代理只能看到加密数据。
2. 不加 `?tls=1`：外层 WebSocket 直接就是协议连接，只靠域名的公开证书保护，中间的代理（以及任何拿到该域名证书的人）
   能看到明文。登录签名仍然要用 v2（用加入码里的指纹）。**不推荐**，以后可能关掉。

官方客户端的做法：先单独试主入口 4 秒，连不上再两个入口同时试，先连上的赢；上次是 443 赢就先试 443，网络变化后重置。

## 2. 帧格式

- 只用 WebSocket **二进制帧**。文本帧会被忽略。
- 每个二进制帧 = **1 个字节的通道号** + **JSON 内容**（UTF-8）：

  | 第一个字节 | 含义 |
  |---|---|
  | `0x00` | 控制通道 |
  | `0x01` | 设备通道 |
  | `0x80` 位为 1 | 后面的内容是 raw deflate 压缩（RFC 1951，无 zlib 头），通道号是低 7 位 |

- **压缩是可选的。** 你在 `Hello` 里写 `"zip": true`，服务器在 `Welcome` 里回 `"zip": true` 之后，
  服务器会把 1 KB 以上、压缩后更小的帧压缩发送。不写 `zip` 就永远收不到压缩帧。
  你发给服务器的帧可以压缩也可以不压缩（登录之后），服务器都认。解压后最大 64 MiB。
- JSON 都是对象，用字段 `"t"` 区分类型，值是 snake_case，例如 `{"t":"chat_send","text":"你好"}`。
- 服务器不认识的字段会忽略；服务器回给你的消息里也可能出现文档里没写的新字段，**请忽略不认识的字段和类型**（见 [compatibility.md](compatibility.md)）。

### 心跳

服务器每 15 秒发一次 WebSocket ping，45 秒什么都没收到就断开。标准 WebSocket 库会自动回 pong，
你不需要自己写心跳。你自己也可以发 ping 来尽早发现断线。

## 3. 设备密钥

- 算法：**Ed25519**。私钥 32 字节种子由客户端自己生成，**永远不离开本机**。
- `public_key` = 公钥 32 字节的**标准 base64**（带 `=` 填充）。
- `device_id` = 公钥 32 字节的**小写十六进制**（64 字符）。服务器会核对两者一致。
- 签名结果用标准 base64。

一台电脑一个密钥。同一台电脑想登录两个账号，就用两个密钥（官方客户端叫 profile）。

## 4. 登录握手

```
客户端                                      服务器
  |  hello {proto, device_id, public_key,     |
  |         invite?, name?, zip?, server_nonce,|
  |         takeover?, member_name?}          |
  | ----------------------------------------> |
  |                challenge {nonce, cert?, proof?}
  | <---------------------------------------- |
  |  （可选）核对 cert 和 proof                 |
  |  proof {signature}                        |
  | ----------------------------------------> |
  |          welcome {proto, server, session_id, member, zip}
  |       或 error {message}，然后断开          |
  | <---------------------------------------- |
```

每一步服务器最多等 **20 秒**。登录前每帧不能超过 64 KB、不能压缩、只能走控制通道，否则直接断开。

### 4.0 快速登录：`early=1`（可选，建议）

上面的握手要等 2 个来回（Hello → Challenge，Proof → Welcome）。在 WebSocket 地址里加上查询参数
`early=1`（例如 `wss://服务器:8443/?early=1`，或 `wss://名字/link?early=1`），服务器会在 WebSocket
升级的回复后面**马上**发 Challenge，不等 Hello。这样客户端连上后可以把 Hello 和 Proof 一起发出去，
登录只要 1 个来回：

```
客户端                                      服务器
  |  WebSocket 升级（地址带 early=1）         |
  | ----------------------------------------> |
  |       101 升级完成 + challenge {nonce}     |
  | <---------------------------------------- |
  |  hello {…, server_nonce}                  |
  |  proof {signature}（紧接着发，不用等）     |
  | ----------------------------------------> |
  |  welcome {…, cert?, proof?} 或 error      |
  | <---------------------------------------- |
```

- 这时 Challenge 里没有 `cert` 和 `proof`（服务器还没收到你的 `server_nonce`）；它们改放在 Welcome 里，
  核对方法和 4.2 一样。
- Proof 的签法不变（4.3）。
- 旧服务器不认识 `early=1`，会忽略它，照旧在收到 Hello 后才发 Challenge。所以客户端的写法是：
  连上后先发 Hello，然后读第一条 Challenge、签名、发 Proof。这样新旧服务器都能用，新服务器上自动省一个来回。
  不要在收到 Challenge 之前就发 Proof。

### 4.0b 升级请求里直接登录：`x-c2ly-login`（可选，建议，0.1.51 起）

再快一步：把 Hello 和一个**不用等 Challenge** 的签名放进 WebSocket 升级请求的请求头 `x-c2ly-login`，
服务器回 101 的同时就发 Welcome，登录不再单独占一个来回：

```
客户端                                              服务器
  |  WebSocket 升级（地址带 early=1，请求头 x-c2ly-login） |
  | ------------------------------------------------> |
  |  hello {…}（升级完成后照样发一帧，见下）              |
  | ------------------------------------------------> |
  |        101 升级完成 + welcome {…, cert?, proof?}     |
  | <------------------------------------------------ |
```

请求头的值是下面这个 JSON 的 base64url（不带 `=`），总长不超过 8192：

```json
{
  "hello": { "t": "hello", "proto": 2, "device_id": "…", "public_key": "…", "server_nonce": "…", "zip": true },
  "nonce": "（你自己生成的 32 个随机字节的 base64）",
  "at": 1764864000,
  "signature": "（设备私钥对下面这串的 Ed25519 签名，base64）"
}
```

签名内容（login v3），`\0` 是零字节，`pin` 是你钉住的证书指纹（64 位小写十六进制，去掉冒号）：

```
"c2ly login v3" \0 pin \0 nonce \0 at \0 device_id
```

`at` 是签名时的 Unix 秒。服务器只在以下条件都满足时直接放行：`at` 和服务器时钟相差不超过 5 分钟；
这个 `nonce` 没用过；签名对得上 `hello` 里的公钥和服务器自己的证书。否则它当作没有这个请求头，
照 4.0 发 Challenge。所以客户端这样写，新旧服务器都能用：

1. 升级请求带 `early=1` 和 `x-c2ly-login`（只在内层：走 443 时放在内层 `ws://link.c2ly/link` 的升级请求里，
   不要放在给 Caddy 的外层请求里）。
2. 升级完成后照样发一帧 Hello（旧服务器要靠它；新服务器放行过的会忽略它）。
3. 读第一条消息：是 `welcome` 就登录完成（核对 `cert`/`proof`，同 4.4）；是 `challenge` 就照 4.0 签名、发 Proof，
   再读 Welcome。

电脑时钟差太多的客户会自动退回 4.0，只是慢一个来回。

### 4.1 Hello

```json
{
  "t": "hello",
  "proto": 2,
  "device_id": "3f1c…（64 位十六进制）",
  "public_key": "Pxw…=",
  "invite": "ABCD-EFGH",
  "name": "小王的 MacBook",
  "zip": true,
  "server_nonce": "（32 个随机字节的 base64）"
}
```

| 字段 | 必填 | 说明 |
|---|---|---|
| `proto` | 是 | 必须是 `2`，不一致直接拒绝 |
| `device_id` | 是 | 见上 |
| `public_key` | 是 | 见上 |
| `invite` | 首次 | 只在设备还没注册时需要。填短码（`ABCD-EFGH`），**不要**填整段 `c2ly1.…`：请先自己解出 `c` 字段 |
| `name` | 否 | 这台电脑的名字，管理员后台显示用，最多 64 字符 |
| `zip` | 否 | 你能读压缩帧就写 `true` |
| `server_nonce` | 建议 | 1–128 字符的随机串。写了，服务器会在 Challenge 里证明自己的身份 |
| `stops` | 建议 | 你发 `chat_stop` 时会写明停的是哪一轮（`turn` 或 `ids`）就写 `true`。不写的客户端在线时，服务器升级不会把正在干活的对话带过去，要等它做完 |
| `takeover` | 否 | 用户**亲手**点连接时写 `true`，自动重连时不要写。见下文「第二台电脑」 |
| `member_name` | 否 | 只在用座位卡开新账号时用：新账号的名字，最多 40 字符 |

### 4.2 Challenge

```json
{"t": "challenge", "nonce": "（base64）", "cert": "（base64 DER）", "proof": "（base64）"}
```

`cert` 和 `proof` 只在你发了 `server_nonce` 时才有。核对方法（可选，但建议做；走备用入口时尤其有用）：

1. `sha256(base64decode(cert))` 必须等于你固定的指纹；
2. 用 `cert` 里的公钥（ECDSA P-256）验证 `proof`（ASN.1 DER 格式，SHA-256），被签的内容是：

   ```
   "c2ly server proof v1" + "\0" + server_nonce + "\0" + device_id
   ```

### 4.3 Proof

用设备私钥对下面这串字节签名（v2）：

```
"c2ly login v2" + "\0" + pin + "\0" + nonce + "\0" + device_id
```

- `pin`：你固定的证书指纹，小写、无冒号。
- `nonce`：Challenge 里的 `nonce` 原样（base64 字符串本身，**不要**先解码）。
- `\0` 是一个零字节。

```json
{"t": "proof", "signature": "（base64 的 64 字节 Ed25519 签名）"}
```

把证书指纹签进去，是为了防止一个假服务器把真服务器的挑战转给你签：那样签出来的指纹是假服务器的，真服务器不认。

> **旧方式 v1**：直接对 `nonce` 字符串的字节签名。目前服务器仍然接受，但已计划关闭（关闭后会回
> `signature verification failed (this server needs C2 Cloud 0.1.47 or later)`）。新客户端请只用 v2。

### 4.4 Welcome

```json
{"t": "welcome", "proto": 2, "server": "c2ly-rs", "session_id": "…", "member": "张三", "zip": true}
```

用了 `early=1` 时，Welcome 里还会有 `cert` 和 `proof`（见 4.0）。

`session_id` 是这次连接的编号，不是对话 ID。`zip: true` 表示从下一帧起服务器可能发压缩帧。

登录失败时收到 `{"t": "error", "message": "…"}`，随后连接被关闭。所有错误文字见 [limits-errors.md](limits-errors.md#登录)。

### 4.5 登录后服务器主动发的消息

依次是：

1. `usage`：用量、到期时间、账号编号等（见 [messages.md](messages.md#usage)）
2. `release`：有新版官方客户端时才发（第三方客户端可以忽略）
3. `policy`：`{network: bool}`，管理员是否允许本机命令联网（只和设备通道有关）
4. `endpoint`：`{url, pin, alt}`，以后该连哪里
5. `chat_sessions`：这个账号的对话列表
6. 服务器重启期间排队的消息（如果有）

之后 `usage` 和 `chat_sessions` 会在变化时再次推送。

## 5. 第二台电脑

一个账号可以在两台电脑上保持登录（比如公司和家里），但同一时间只有一台在线。

- **同一台设备**连第二次：服务器先探测旧连接（最多约 14 秒），旧连接还活着就拒绝新连接
  （`device already has an active session`）。所以掉线重连时可能要等一下，请按下面的退避策略重试。
- **同一账号的另一台设备**：
  - 新设备用加入码注册成功后，它和账号上一次用过的那台设备都保持登录；更早的设备被停用
    （收到 `this account moved to another computer; this one is signed out`）。
    用「换电脑」的一次性码注册时，原来的设备全部停用。
  - 这两台设备轮流在线：用户亲手连接（`takeover: true`）的一台把另一台踢下线，
    被踢的一台收到 `this account was signed in on another computer; this one is signed out`。
    它**没有被停用**，下次亲手连接时照样能连上（并把另一台踢下线），不需要再输加入码。
  - 自动重连（`takeover: false`）时另一台在线，会被拒绝：
    `this account is online on another computer; connect here by hand to sign it out there`。
  - 不属于这两台的已注册设备抢着在线时，服务器会比较「资历」决定留哪台，输的一台被封。
  - **不要在自动重连时写 `takeover: true`**，否则两台电脑会互相踢个不停。
    官方客户端只在打开 App 自动连接和用户点「连接」时写 `true`。

## 6. 重连策略

建议和官方客户端一样：

- 断开后等 1 秒重连，失败就翻倍，最多等 10 秒；每次等待加 ±25% 随机抖动。
- 连上并正常结束后，等待时间重置为 1 秒。
- 收到下面这些错误时**不要自动重连**，要让用户处理：`device is disabled`、`this computer was blocked…`、
  `this account was signed in on another computer…`、`unknown device — …`、`protocol mismatch…`。
- 重连后对话不会丢：正在运行的一轮会继续，事件会推给新连接。用 `chat_history` 补上断线期间错过的内容。

## 7. 终端专用设备（Companion）

客户可以在自己的终端软件里用 `c2ly-client term` 直接连接云端容器里的官方 Claude Code，而不挤下桌面端 App。

- **配对**：桌面端（设置 → 账户 →「添加终端设备」）发送 `{"t": "companion_pair_start"}`，服务器回 `event`（`kind: "companion_pair"`，内容 JSON `{code, text?, until}`）：
  - `code` 为一次性短码（如 `TERM-XXXXX-XXXXX`），有效期 10 分钟；服务器只存其 SHA-256 哈希，不存明文。
  - `text`（配置了 `C2LY_PUBLIC_URL` 时）为完整 `c2ly1.` 邀请串，内含地址与证书指纹。
  - 命令行运行 `c2ly-client pair <code-or-invite>`，以独立 Ed25519 密钥完成 `Hello`（`invite` 填配对码）→ `Challenge` → `Proof` → `Welcome`，登记为该账号的终端设备。
- **命令从哪里来**：安装包自带 `c2ly-client`，放在 App 程序旁边（macOS：`C2 Cloud.app/Contents/MacOS/`；Windows：安装目录；Linux .deb：`/usr/bin`；AppImage：第一次添加终端设备时放到 App 数据目录的 `bin/`，App 更新后跟着更新）。App 显示的就是本机可以直接粘贴的整行命令（Windows 的写法给 PowerShell 用）。自己编译的客户端用 `cargo build --release -p c2ly-client`。
- **Windows**：控制台切到逐键输入和虚拟终端模式，需要 Windows 10 1809 以上；窗口大小每半秒看一次，退出时恢复原来的模式。
- **并发与名额**：终端设备**不占**两台电脑的名额（不受 `keep_two` / 换电脑影响），**可以与 App 同时在线**，不触发第二台电脑接手或拉黑。
- **权限白名单（服务端强制）**：终端设备登录后仅允许发送 `hello`、`echo`、`term_open`、`term_input`、`term_resize`、`term_close`、`term_list`；其他一切消息（聊天、文件、导出、备份、登录码、续费、工单、端口转发、设置、设备管理等）均在服务端拒绝并返回 `{"t": "error", "message": "terminal devices may only use terminal commands"}`。
- **列表与撤销**：桌面端可发 `{"t": "companion_list"}`（回 `kind: "companion_list"`，`{companions: [{device_id, label, created_at, last_seen, online}]}`）和 `{"t": "companion_revoke", "device_id": "..."}`（撤销后立即断开该终端设备并拒绝再次登录）。账号停用、暂停或到期时，终端设备同样被拒。
- **终端输出过滤（客户端）**：`c2ly-client term` 对 `term_out` 实施有状态流式控制字符白名单过滤（支持跨包切分），仅放行颜色、光标、清屏、备用屏幕、括号粘贴、鼠标、同步输出与经可见字符正名单清洗截断（丢弃全部 Unicode `Cf` 格式符与行/段分隔符 `U+2028`/`U+2029`）的窗口标题（OSC 0/2），丢弃 OSC 52/7/8/1337、DCS/APC/PM/SOS、ENQ 及各类终端回写查询（DSR/CPR、DA、XTWINOPS、XTVERSION、DECRQM、DECID 等）。脱离键为 `Ctrl-]` 后按 `d`（本地退出，云端终端保持运行，可用 `c2ly-client term <终端号>` 接回）。
- **原始模式恢复**：进入原始模式前已注册 `SIGHUP`、`SIGTERM`、`SIGQUIT`、`SIGINT` 信号处理，退出前均先恢复本地 `termios`（正常原始模式下键盘 `Ctrl-C` 直接作为 `0x03` 字节发给容器内的 Claude Code）。操作系统层面 `SIGKILL`（`kill -9`）不可捕获，若被 `SIGKILL` 强制结束，请在本地终端运行 `reset`（或 `stty sane`）恢复显示。
