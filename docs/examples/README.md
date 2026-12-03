# 示例

## minimal_client.py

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
