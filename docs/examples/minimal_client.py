#!/usr/bin/env python3
"""C2 Cloud 最小客户端示例：连接、核对证书、登录、列出对话、发一条消息并打印回复。

依赖：pip install websockets cryptography   （Python 3.9+）

第一次（用加入码注册这台电脑）：
    python3 minimal_client.py --invite 'c2ly1.……' --say '你好'
以后（设备密钥已保存，不用加入码）：
    python3 minimal_client.py --say '继续'
只连接、列出对话：
    python3 minimal_client.py

设备密钥和服务器地址保存在 ~/.c2ly-example/（可用 --home 改），密钥文件权限 600。
"""
import argparse
import asyncio
import base64
import hashlib
import json
import os
import ssl
import sys
import uuid
import zlib
from pathlib import Path

import websockets
from cryptography import x509
from cryptography.hazmat.primitives import hashes, serialization
from cryptography.hazmat.primitives.asymmetric import ec
from cryptography.hazmat.primitives.asymmetric.ed25519 import Ed25519PrivateKey

PROTO = 2
PLANE_CONTROL, PLANE_DEVICE, ZIPPED = 0, 1, 0x80


# ---------- 加入码、设备密钥、配置 ----------

def parse_invite(text):
    """`c2ly1.<base64url JSON {u,p,c,a?}>` → (url, pin, code, alt)；短码 → (None, None, code, None)。"""
    text = text.strip()
    if not text.startswith("c2ly1."):
        return None, None, text, None
    body = text[len("c2ly1."):]
    body += "=" * (-len(body) % 4)
    v = json.loads(base64.urlsafe_b64decode(body))
    return v["u"], v.get("p"), v["c"], v.get("a")


def norm_pin(pin):
    return pin.strip().replace(":", "").lower()


def load_key(home: Path):
    path = home / "device.key"
    if path.exists():
        seed = base64.b64decode(path.read_text().strip())
        return Ed25519PrivateKey.from_private_bytes(seed)
    key = Ed25519PrivateKey.generate()
    seed = key.private_bytes(serialization.Encoding.Raw, serialization.PrivateFormat.Raw,
                             serialization.NoEncryption())
    home.mkdir(parents=True, exist_ok=True)
    fd = os.open(path, os.O_WRONLY | os.O_CREAT | os.O_EXCL, 0o600)
    with os.fdopen(fd, "w") as f:
        f.write(base64.b64encode(seed).decode())
    return key


def public_raw(key):
    return key.public_key().public_bytes(serialization.Encoding.Raw, serialization.PublicFormat.Raw)


# ---------- 帧 ----------

def frame(plane, msg):
    return bytes([plane]) + json.dumps(msg, ensure_ascii=False).encode()


def unframe(buf: bytes):
    plane, payload = buf[0], buf[1:]
    if plane & ZIPPED:
        plane &= ~ZIPPED
        payload = zlib.decompress(payload, -15)  # raw deflate
    return plane, json.loads(payload)


class Link:
    def __init__(self, ws):
        self.ws = ws

    async def send(self, msg, plane=PLANE_CONTROL):
        await self.ws.send(frame(plane, msg))

    async def recv(self):
        """下一条消息：(plane, dict)。文本帧忽略。"""
        while True:
            buf = await self.ws.recv()
            if isinstance(buf, bytes) and buf:
                return unframe(buf)


# ---------- 连接和登录 ----------

async def connect(url, pin):
    ctx = None
    if url.startswith("wss://"):
        if not pin:
            raise SystemExit("wss:// 连接必须有证书指纹（加入码里的 p，或 --pin）")
        ctx = ssl.create_default_context()
        ctx.check_hostname = False
        ctx.verify_mode = ssl.CERT_NONE  # 不用 CA，下面自己核对指纹
    ws = await websockets.connect(url, ssl=ctx, max_size=None, open_timeout=20)
    if ctx:
        der = ws.transport.get_extra_info("ssl_object").getpeercert(binary_form=True)
        if hashlib.sha256(der).hexdigest() != pin:
            await ws.close()
            raise SystemExit("证书指纹不对，拒绝连接")
    return ws


async def login(link: Link, key, pin, invite=None, name="minimal_client.py"):
    pub = public_raw(key)
    device_id = pub.hex()
    server_nonce = base64.b64encode(os.urandom(32)).decode()
    hello = {"t": "hello", "proto": PROTO, "device_id": device_id,
             "public_key": base64.b64encode(pub).decode(),
             "name": name, "zip": True, "server_nonce": server_nonce}
    if invite:
        hello["invite"] = invite
    await link.send(hello)

    _, msg = await link.recv()
    if msg["t"] == "error":
        raise SystemExit("登录被拒绝：" + msg["message"])
    assert msg["t"] == "challenge", msg
    nonce = msg["nonce"]

    # 可选：核对服务器的身份证明
    if pin and msg.get("cert") and msg.get("proof"):
        cert_der = base64.b64decode(msg["cert"])
        if hashlib.sha256(cert_der).hexdigest() != pin:
            raise SystemExit("Challenge 里的证书和固定的指纹不一致")
        cert = x509.load_der_x509_certificate(cert_der)
        signed = f"c2ly server proof v1\0{server_nonce}\0{device_id}".encode()
        cert.public_key().verify(base64.b64decode(msg["proof"]), signed, ec.ECDSA(hashes.SHA256()))
        print("[服务器身份已核对]")

    # v2 签名：证书指纹 + 挑战 + 设备 ID（无 TLS 的本机测试服务器只认 v1：直接签 nonce）
    signed = f"c2ly login v2\0{pin}\0{nonce}\0{device_id}".encode() if pin else nonce.encode()
    await link.send({"t": "proof", "signature": base64.b64encode(key.sign(signed)).decode()})

    _, msg = await link.recv()
    if msg["t"] == "error":
        raise SystemExit("登录被拒绝：" + msg["message"])
    assert msg["t"] == "welcome", msg
    return msg


# ---------- 登录之后 ----------

async def run(link: Link, say):
    msg_id = str(uuid.uuid4())
    session = None
    sent = False
    streamed = False
    running = False
    while True:
        plane, msg = await link.recv()

        if plane == PLANE_DEVICE:
            # 本示例不实现设备工具：对每个请求回错误，免得服务器后面的调用卡住
            if msg.get("id"):
                await link.send({"id": msg["id"], "error": {"code": -1, "message": "not supported by this client"}},
                                plane=PLANE_DEVICE)
            continue

        t = msg["t"]
        if t == "usage":
            print(f"[账号] 编号 {msg.get('label')}，到期 {msg.get('expires_at')}")
        elif t == "endpoint":
            print(f"[服务器] 以后连 {msg['url']}")
        elif t == "chat_sessions":
            if not sent:
                print(f"[对话] 共 {len(msg['sessions'])} 个")
                for s in msg["sessions"][:5]:
                    print(f"   - {s['title']}  {'(运行中)' if s['running'] else ''}")
                if not say:
                    return
                await link.send({"t": "chat_send", "text": say, "id": msg_id})
                sent = True
        elif t == "chat_event":
            kind, text = msg["kind"], msg["text"]
            if kind == "accepted" and text == msg_id:
                print("[已收到消息]")
            elif kind == "created":
                session = msg["session"]
                print(f"[新对话] {session}")
            elif session and msg["session"] != session:
                continue  # 别的对话（例如其他设备上的）
            elif kind == "delta":
                print(text, end="", flush=True)
                streamed = True
            elif kind == "text":
                if not streamed:
                    print(text, end="")
                print()
                streamed = False
            elif kind == "step":
                print(f"\n  ⚙ {json.loads(text).get('title')}")
            elif kind in ("question", "plan", "approve"):
                print(f"\n[需要回答：{kind}] {text}\n（本示例不处理卡片，用官方 App 或自己实现 chat_answer）")
            elif kind == "error":
                print(f"\n[错误] {text}")
                if not running:
                    return  # 这一轮没开始就失败了，不会再有 idle
            elif kind == "queued":
                print(f"[排队] {text}")
            elif kind == "status" and text == "running":
                running = True
            elif kind == "status" and text == "idle" and session:
                print("\n[这一轮结束]")
                return
        elif t == "error":
            print("[服务器错误]", msg.get("message"))
        # 其他类型（release、policy……）忽略


async def main():
    ap = argparse.ArgumentParser(description="C2 Cloud 最小客户端示例")
    ap.add_argument("--invite", help="加入码：c2ly1.… 整段，或短码（短码需同时给 --url 和 --pin）")
    ap.add_argument("--url", help="服务器地址，如 wss://example:8443")
    ap.add_argument("--pin", help="服务器证书 SHA-256 指纹")
    ap.add_argument("--say", help="要发给 Claude 的消息")
    ap.add_argument("--home", default=str(Path.home() / ".c2ly-example"))
    a = ap.parse_args()

    home = Path(a.home)
    conf_path = home / "server.json"
    conf = json.loads(conf_path.read_text()) if conf_path.exists() else {}
    code = None
    if a.invite:
        url, pin, code, _alt = parse_invite(a.invite)
        conf["url"], conf["pin"] = url or conf.get("url"), pin or conf.get("pin")
    if a.url:
        conf["url"] = a.url
    if a.pin:
        conf["pin"] = a.pin
    if not conf.get("url"):
        raise SystemExit("不知道服务器地址：请给 --invite 'c2ly1.…'，或 --url 和 --pin")
    pin = norm_pin(conf["pin"]) if conf.get("pin") else None

    key = load_key(home)
    ws = await connect(conf["url"], pin)
    try:
        link = Link(ws)
        welcome = await login(link, key, pin, invite=code)
        print(f"[已登录] 账号：{welcome.get('member')}")
        home.mkdir(parents=True, exist_ok=True)
        conf_path.write_text(json.dumps(conf))
        await run(link, a.say)
    finally:
        await ws.close()


if __name__ == "__main__":
    try:
        asyncio.run(main())
    except KeyboardInterrupt:
        sys.exit(130)
