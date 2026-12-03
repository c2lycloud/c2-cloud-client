# 示例

## bridge_pair.py（方式 A：通过官方 App）

约 200 行，演示[本机桥接](../bridge.md)第 2 版：

1. 读 App 写的 `bridge.json`（macOS、Windows、Linux 三个位置），App 太旧（没有 `bridge: 2`）时提示升级；
2. 第一次运行发 `pair` 申请配对，等用户在 C2 Cloud 窗口里点「允许」，把拿到的 key 存到
   `~/.c2ly-example/bridge.key`（权限 600）；被拒绝就退出，不自动重试；
3. 以后用 `hello{key}` 登录；key 被用户移除了（`unknown key`）就删掉旧 key 重新配对；
4. 列出最近的对话，或者用 `--say` 新建对话发一条消息，把回复流式打印出来。

需要电脑上开着 C2 Cloud App 0.1.48 或以上。

```bash
pip install websockets
python3 bridge_pair.py                      # 第一次：在 C2 Cloud 窗口里点「允许」
python3 bridge_pair.py --say '你好'          # 发消息
python3 bridge_pair.py --forget             # 删掉本机的 key
```

想收回权限：C2 Cloud「设置 → 权限 → 已连接的程序」→ 移除。

## minimal_client.py（方式 B：直接连服务器）

一个约 250 行的 Python 客户端，演示方式 B 的完整流程：

1. 读加入码（`c2ly1.…`），得到服务器地址和证书指纹；
2. 生成并保存 Ed25519 设备密钥（`~/.c2ly-example/device.key`，权限 600）；
3. 连接、**按指纹核对证书**；
4. 登录：Hello → Challenge（核对服务器身份证明）→ Proof（v2 签名）→ Welcome；
5. 收到账号信息和对话列表；
6. 新建一个对话发一条消息，把 Claude 的回复流式打印出来，这一轮结束就退出；
7. 设备通道上的请求一律回「不支持」，所以这个示例只适合云端对话。

```bash
pip install websockets cryptography
python3 minimal_client.py --invite 'c2ly1.……' --say '你好，用一句话介绍你自己'   # 第一次
python3 minimal_client.py --say '再讲个笑话'                                    # 以后
python3 minimal_client.py                                                      # 只列对话
```

可以在这个基础上加：

- 断线重连（见 [protocol.md](../protocol.md#6-重连策略)）；
- 卡片回答（`chat_answer`，见 [chat.md](../chat.md#4-需要用户回答的卡片)）；
- 文件上传下载（见 [files.md](../files.md)）；
- 把密钥存进系统钥匙串（例如 Python 的 `keyring` 库），而不是文件。

> 这个示例只用于学习，没有做完整的错误处理。正式产品请参考开源的官方客户端（Rust）。
