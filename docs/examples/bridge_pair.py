#!/usr/bin/env python3
"""通过官方 C2 Cloud App 的本机桥接（bridge 第 2 版）配对、登录、列对话、发消息。

    pip install websockets
    python3 bridge_pair.py                       # 第一次：申请配对，在 C2 Cloud 窗口里点「允许」
    python3 bridge_pair.py                       # 以后：用保存的 key 登录，列出对话
    python3 bridge_pair.py --say '你好'           # 新建对话发一条消息，打印回复
    python3 bridge_pair.py --forget              # 删掉本机保存的 key（App 里也请移除这个程序）

key 存在 ~/.c2ly-example/bridge.key（权限 600）。正式产品请存进系统钥匙串。
说明见 ../bridge.md。只用于学习，没有完整的错误处理。
"""
from __future__ import annotations

import argparse
import asyncio
import json
import os
import platform
import sys
from pathlib import Path

import websockets

KEY_FILE = Path.home() / ".c2ly-example" / "bridge.key"
APP_ID = "com.c2ly.cloud"


def bridge_file() -> Path:
    """bridge.json 的位置，见 bridge.md 第 1 节。"""
    system = platform.system()
    if system == "Darwin":
        return Path.home() / "Library" / "Application Support" / APP_ID / "bridge.json"
    if system == "Windows":
        return Path(os.environ["APPDATA"]) / APP_ID / "bridge.json"
    base = os.environ.get("XDG_CONFIG_HOME") or str(Path.home() / ".config")
    return Path(base) / APP_ID / "bridge.json"


def read_bridge() -> dict:
    p = bridge_file()
    try:
        info = json.loads(p.read_text())
    except FileNotFoundError:
        sys.exit(f"找不到 {p}：C2 Cloud App 没有在运行？")
    if info.get("bridge", 1) < 2:
        sys.exit(f"这个 App 是 {info.get('version')}，桥接第 1 版，没有配对。请升级到 0.1.48 或以上。")
    return info


def load_key() -> str | None:
    try:
        return KEY_FILE.read_text().strip() or None
    except FileNotFoundError:
        return None


def save_key(key: str) -> None:
    KEY_FILE.parent.mkdir(parents=True, exist_ok=True)
    fd = os.open(KEY_FILE, os.O_WRONLY | os.O_CREAT | os.O_TRUNC, 0o600)
    with os.fdopen(fd, "w") as f:
        f.write(key + "\n")


async def recv(ws, timeout: float) -> dict:
    return json.loads(await asyncio.wait_for(ws.recv(), timeout))


async def sign_in(ws, info: dict, name: str, scope: str) -> dict:
    """用保存的 key 登录；没有 key 或 key 被移除了就申请配对。返回 App 的 hello。"""
    key = load_key()
    if key:
        await ws.send(json.dumps({"t": "hello", "key": key}))
        m = await recv(ws, 10)
        if m.get("t") == "hello":
            return m
        if "unknown key" not in m.get("error", ""):
            sys.exit(f"登录失败：{m}")
        # 用户在「设置 → 权限 → 已连接的程序」里把我们移除了：删掉旧 key，重新配对。
        print("保存的 key 已失效，重新申请配对。")
        KEY_FILE.unlink(missing_ok=True)
        return None

    await ws.send(json.dumps({"t": "pair", "token": info["token"], "name": name, "scope": scope}))
    print(f"已申请配对（{scope}），请在 C2 Cloud 窗口里点「允许」（2 分钟内）……")
    m = await recv(ws, 150)  # App 等用户最多 2 分钟
    if m.get("t") != "paired":
        # 被拒绝或超时：不要自动重试，等用户自己再运行。
        sys.exit(f"没有配对成功：{m.get('error', m)}")
    save_key(m["key"])
    print(f"配对成功，权限 {m['scope']}，key 已保存到 {KEY_FILE}")
    return await recv(ws, 10)


class Bridge:
    """一条已登录的桥接连接：发调用、按 id 等回复，事件放进队列。"""

    def __init__(self, ws):
        self.ws = ws
        self.next_id = 0
        self.replies: dict[int, asyncio.Future] = {}
        self.events: asyncio.Queue = asyncio.Queue()

    async def pump(self):
        async for raw in self.ws:
            m = json.loads(raw)
            if m.get("t") == "reply" and m.get("id") in self.replies:
                self.replies.pop(m["id"]).set_result(m)
            elif m.get("t") == "event":
                await self.events.put(m)
            elif m.get("t") == "error":
                print(f"App：{m.get('error')}")
        await self.events.put(None)  # 连接断了（例如用户移除了这个程序）

    async def invoke(self, cmd: str, args: dict | None = None, timeout: float = 150):
        self.next_id += 1
        fut = asyncio.get_running_loop().create_future()
        self.replies[self.next_id] = fut
        await self.ws.send(json.dumps({"t": "invoke", "id": self.next_id, "cmd": cmd, "args": args or {}}))
        r = await asyncio.wait_for(fut, timeout)
        if not r["ok"]:
            raise RuntimeError(f"{cmd}: {r['value']}")
        return r["value"]

    async def chat(self, timeout: float = 30):
        """下一条 c2ly-chat 事件（已解析的 JSON）。"""
        while True:
            e = await asyncio.wait_for(self.events.get(), timeout)
            if e is None:
                raise ConnectionError("App 断开了连接")
            if e["name"] == "c2ly-chat":
                return json.loads(e["payload"])


async def list_chats(b: Bridge):
    await b.invoke("chat_list")
    while True:
        m = await b.chat()
        if m.get("t") == "sessions":
            break
    sessions = [s for s in m.get("sessions", []) if not s.get("archived")]
    print(f"\n对话 {len(sessions)} 个（最近 10 个）：")
    for s in sorted(sessions, key=lambda s: -s.get("updated_at", 0))[:10]:
        flag = " · 运行中" if s.get("running") else ""
        print(f"  {s['id'][:8]}  {s.get('title') or '（无标题）'}{flag}")


async def say(b: Bridge, text: str):
    await b.invoke("chat_send", {"text": text})
    session = None
    while True:
        m = await b.chat(timeout=600)
        if m.get("t") != "event":
            continue
        kind, body = m["kind"], m["text"]
        if session is None:
            if kind == "created" and body == text:  # 我们刚发的消息开的新对话
                session = m["session"]
                print(f"\n新对话 {session[:8]}\n")
            continue
        if m["session"] != session:
            continue
        if kind == "delta":
            print(body, end="", flush=True)
        elif kind == "text":
            print()
        elif kind in ("question", "plan", "approve"):
            print(f"\n[需要回答：{kind}]（本示例不处理卡片，请在 App 里回答）")
        elif kind == "error":
            print(f"\n[错误] {body}")
        elif kind == "status" and body == "idle":
            return


async def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--name", default="桥接示例程序", help="配对时显示给用户的程序名")
    ap.add_argument("--scope", default="normal", choices=["normal", "full"])
    ap.add_argument("--say", help="新建对话发这条消息")
    ap.add_argument("--forget", action="store_true", help="删掉本机保存的 key")
    a = ap.parse_args()
    if a.forget:
        KEY_FILE.unlink(missing_ok=True)
        print("已删除本机的 key。也请在 C2 Cloud「设置 → 权限 → 已连接的程序」里移除它。")
        return

    hello = None
    for _ in range(2):  # 第二次只在 key 失效、需要重新配对时用到
        # 每次连接前都重新读 bridge.json：App 每次启动端口和 token 都会变。
        info = read_bridge()
        ws = await websockets.connect(f"ws://127.0.0.1:{info['port']}", max_size=None)
        hello = await sign_in(ws, info, a.name, a.scope)
        if hello:
            break
        await ws.close()
    state = {s["name"]: s["payload"] for s in hello.get("state", [])}
    print(f"已登录 App {hello.get('version')}，权限 {hello.get('scope')}，"
          f"账号 {state.get('c2ly-member', '?')}，状态 {state.get('c2ly-status', '?')}")

    b = Bridge(ws)
    pump = asyncio.create_task(b.pump())
    try:
        if not await b.invoke("is_running"):
            print("App 还没连上服务器。")
            return
        if a.say:
            await say(b, a.say)
        else:
            await list_chats(b)
    finally:
        pump.cancel()
        await ws.close()


if __name__ == "__main__":
    asyncio.run(main())
