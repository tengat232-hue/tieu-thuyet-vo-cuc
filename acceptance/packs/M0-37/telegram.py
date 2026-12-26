#!/usr/bin/env python3
"""A stand-in for the Telegram Bot API on this machine, for scripts/tests/test-telegram-backup.sh (M0-37).

PROTECTED (ADR-048): a module branch must not change it.

  telegram.py serve DIR [--tls CERT KEY] [--port N]   answers until it is killed
  telegram.py setup DIR KIND PROGRAM                  runs `PROGRAM setup` in a terminal, as the owner would
  telegram.py memory LIMIT_MB COMMAND...              runs COMMAND; exit 99 if it needs more memory

DIR/token     the right token
DIR/chat      JSON, changes the answer of getChat;  DIR/member  the same for getChatMember
DIR/updates   one JSON update per line, for getUpdates
DIR/rules     one line per fault: METHOD COUNT ACTION [VALUE]. METHOD is a name, `download` or `*`; COUNT is a
              number or `*`. The first line that still counts is used. Writing the file again starts the count again.
              pass | status N | retry S | hang | drop | redirect URL | forget | damage | cut
DIR/requests  one JSON object per request;  DIR/stored/<message>.<file name>;  DIR/raw/ everything but the files
"""
import hashlib
import json
import os
import pty
import re
import resource
import select
import socket
import ssl
import struct
import subprocess
import sys
import termios
import threading
import time
from email.parser import BytesParser
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path
from urllib.parse import parse_qsl, urlsplit

BOT = 4242
CHANNEL = -1001234567890
OTHER = -1009999999999
EVIL = "\x1b[2J\x07"  # text from Telegram must not control the terminal
CHAT = {"id": CHANNEL, "type": "channel", "title": "Sao lưu " + EVIL}
MEMBER = {"status": "administrator", "user": {"id": BOT, "is_bot": True, "first_name": "b"}, "can_be_edited": False,
          "is_anonymous": False, "can_manage_chat": True, "can_change_info": False, "can_post_messages": True,
          "can_edit_messages": False, "can_delete_messages": False, "can_invite_users": False,
          "can_restrict_members": False, "can_promote_members": False, "can_manage_video_chats": False}
lock = threading.Lock()


class State:
    def __init__(self, root: Path):
        self.root, self.rules_text, self.used = root, None, {}
        self.message, self.count = 100, 0
        for name in ("stored", "raw"):
            (root / name).mkdir(parents=True, exist_ok=True)

    def json(self, name: str, base: dict) -> dict:
        p = self.root / name
        return {**base, **json.loads(p.read_text())} if p.exists() else dict(base)

    def rule(self, method: str) -> list:
        p = self.root / "rules"
        text = p.read_text() if p.exists() else ""
        if text != self.rules_text:
            self.rules_text, self.used = text, {}
        for i, line in enumerate(x for x in text.splitlines() if x.strip()):
            name, count, *action = line.split()
            if name in (method, "*") and (count == "*" or self.used.get(i, 0) < int(count)):
                self.used[i] = self.used.get(i, 0) + 1
                return action
        return ["pass"]


class Handler(BaseHTTPRequestHandler):
    protocol_version = "HTTP/1.1"
    state: State
    timeout = 700

    def log_message(self, *args):
        pass

    def answer(self, status: int, body, headers=()):
        data = body if isinstance(body, bytes) else json.dumps(body).encode()
        self.send_response(status)
        for k, v in headers:
            self.send_header(k, v)
        self.send_header("Content-Length", str(len(data)))
        self.end_headers()
        self.wfile.write(data)

    def error(self, status: int, text: str, **more):
        self.close_connection = True
        self.answer(status, {"ok": False, "error_code": status, "description": text + EVIL, **more})

    def do_GET(self):
        self.handle_request()

    def do_POST(self):
        self.handle_request()

    def fields(self, body: bytes) -> tuple:
        """The parameters, in any form that Telegram accepts, and the document."""
        out, document = dict(parse_qsl(urlsplit(self.path).query)), None
        kind = self.headers.get("Content-Type", "")
        if kind.startswith("application/json") and body:
            out.update(json.loads(body))
        elif kind.startswith("application/x-www-form-urlencoded"):
            out.update(parse_qsl(body.decode()))
        elif kind.startswith("multipart/form-data"):
            mark = b"--" + re.search(r'boundary="?([^";]+)', kind).group(1).encode()
            at = body.index(mark)
            while body[at + len(mark):at + len(mark) + 2] == b"\r\n":
                head = body.index(b"\r\n\r\n", at)
                end = body.index(b"\r\n" + mark, head + 2)
                part = BytesParser().parsebytes(body[at + len(mark) + 2:head + 4])
                name = part.get_param("name", header="content-disposition")
                file = part.get_param("filename", header="content-disposition")
                data = body[head + 4:end]
                if file is None:
                    out[name] = data.decode()
                else:
                    document = (name, file, data)
                at = end + 2
        return out, document

    def handle_request(self):
        s = self.state
        path = urlsplit(self.path).path
        m = re.fullmatch(r"/(file/)?bot([^/]+)/(.+)", path)
        method = "download" if m and m.group(1) else m.group(3) if m else path
        with lock:
            s.count += 1
            number = s.count
            action = s.rule(method)
        entry = {"n": number, "method": method, "time": time.time(), "action": action[0]}
        length = self.headers.get("Content-Length")
        try:
            if action[0] == "hang":
                self.note(entry)
                (s.root / "hanging").touch()
                time.sleep(600)
                return
            if action[0] == "drop":
                self.note(entry)
                self.rfile.read(int(length or 0) // 2)
                self.connection.setsockopt(socket.SOL_SOCKET, socket.SO_LINGER, struct.pack("ii", 1, 0))
                self.close_connection = True
                self.connection.close()
                return
            body = self.rfile.read(int(length or 0))
            fields, document = self.fields(body)
            entry["fields"] = fields
            if document:
                entry.update(file=document[1], bytes=len(document[2]), sha256=hashlib.sha256(document[2]).hexdigest())
            self.note(entry, body if not document else body.replace(document[2], b"<the file>") if document[2] else body)
            if not m or m.group(2) != (s.root / "token").read_text().strip():
                return self.error(401, "Unauthorized")
            if self.command == "POST" and length is None:
                return self.error(411, "Length Required")
            self.reply(method, m.group(3), action, fields, document, entry)
        except (BrokenPipeError, ConnectionResetError):
            self.close_connection = True

    def note(self, entry: dict, body: bytes = b""):
        with lock:
            (self.state.root / "raw" / str(entry["n"])).write_bytes(str(self.headers).encode() + body)
            with open(self.state.root / "requests", "a") as f:
                f.write(json.dumps(entry, ensure_ascii=False) + "\n")

    def reply(self, method: str, rest: str, action: list, fields: dict, document, entry: dict):
        s, do = self.state, action[0]
        if do == "status":
            return self.error(int(action[1]), {400: "Bad Request: chat not found", 401: "Unauthorized",
                              403: "Forbidden: bot was kicked from the channel chat"}.get(int(action[1]), "Internal"))
        if do == "retry":
            return self.error(429, "Too Many Requests", parameters={"retry_after": int(action[1])})
        if do == "redirect":
            self.close_connection = True
            return self.answer(302, b"", [("Location", action[1] + self.path)])
        if method == "download":
            found = list((s.root / "stored").glob(re.sub(r"\D", "", rest.rsplit("_", 1)[-1]) + ".*"))
            if not found:
                return self.error(404, "Not Found")
            data = found[0].read_bytes()
            if do == "damage":
                data = data[:-1] + bytes([data[-1] ^ 1])
            return self.answer(200, data[:len(data) // 2] if do == "cut" else data)
        if method == "getMe":
            return self.ok({"id": BOT, "is_bot": True, "first_name": "b", "username": "vocuc_backup_bot"})
        if method == "getUpdates":
            p, end = s.root / "updates", time.time() + min(int(fields.get("timeout", 0)), 5)
            while True:
                lines = p.read_text().splitlines() if p.exists() else []
                got = [u for u in map(json.loads, lines) if u["update_id"] >= int(fields.get("offset", 0) or 0)]
                if got or time.time() >= end:
                    return self.ok(got)
                time.sleep(0.1)
        chat = s.json("chat", CHAT)
        if str(fields.get("chat_id")) != str(chat["id"]) and method != "getFile":
            return self.error(400, "Bad Request: chat not found")
        if method == "getChat":
            return self.ok(chat)
        if method == "getChatMember":
            return self.ok(s.json("member", MEMBER)) if str(fields.get("user_id")) == str(BOT) else self.error(400, "user")
        if method in ("sendMessage", "sendDocument"):
            if "parse_mode" in fields:
                return self.error(400, "the caption is plain text")
            with lock:
                s.message += 1
                number = s.message
            message = {"message_id": number, "date": int(time.time()), "chat": chat}
            if method == "sendMessage":
                return self.ok({**message, "text": fields.get("text", "")})
            if not document or document[0] != "document" or not document[2]:
                return self.error(400, "Bad Request: there is no document in the request")
            if len(document[2]) > 50_000_000:
                return self.error(413, "Request Entity Too Large")
            if len(fields.get("caption", "")) > 1024:
                return self.error(400, "Bad Request: message caption is too long")
            if do != "forget":
                (s.root / "stored" / f"{number}.{document[1].replace('/', '_')}").write_bytes(document[2])
            return self.ok({**message, "caption": fields.get("caption", ""), "document": {
                "file_id": f"id-{number}", "file_unique_id": f"u{number}", "file_name": document[1],
                "file_size": len(document[2])}})
        if method == "getFile":
            number = str(fields.get("file_id", "")).replace("id-", "")
            found = list((s.root / "stored").glob(f"{number}.*"))
            if not found:
                return self.error(400, "Bad Request: invalid file_id")
            if found[0].stat().st_size > 20_000_000:
                return self.error(400, "Bad Request: file is too big")
            return self.ok({"file_id": f"id-{number}", "file_path": f"documents/file_{number}"})
        return self.error(404, "Not Found")

    def ok(self, result):
        self.answer(200, {"ok": True, "result": result})


def serve(root: Path, *options: str) -> None:
    port = int(options[options.index("--port") + 1]) if "--port" in options else 0
    root.mkdir(parents=True, exist_ok=True)
    handler = type("H", (Handler,), {"state": State(root)})
    ThreadingHTTPServer.daemon_threads = True
    server = ThreadingHTTPServer(("127.0.0.1", port), handler)
    if "--tls" in options:
        at = options.index("--tls")
        context = ssl.SSLContext(ssl.PROTOCOL_TLS_SERVER)
        context.load_cert_chain(options[at + 1], options[at + 2])
        server.socket = context.wrap_socket(server.socket, server_side=True, do_handshake_on_connect=False)
    (root / "port.new").write_text(str(server.server_address[1]))
    (root / "port.new").rename(root / "port")
    server.serve_forever()


def setup(root: Path, kind: str, program: str) -> int:
    """KIND: channel, group, private, or typo (a token with a space in it)."""
    token = (root / "token").read_text().strip()
    typed = token[:20] + " " + token[20:] if kind == "typo" else token
    updates = root / "updates"
    first = 1 + sum(1 for _ in open(updates)) if updates.exists() else 1

    def post(number: int, chat: dict, text: str) -> None:
        key = "channel_post" if chat["type"] == "channel" else "message"
        with open(updates, "a") as f:
            f.write(json.dumps({"update_id": number, key: {"message_id": number, "date": int(time.time()),
                                                            "chat": chat, "text": text}}) + "\n")

    pid, tty = pty.fork()
    if pid == 0:
        os.execv(program, [program, "setup"])
    seen, stage, end = b"", "token", time.time() + 60
    while time.time() < end:
        if select.select([tty], [], [], 0.1)[0]:
            try:
                data = os.read(tty, 65536)
            except OSError:
                data = b""
            if not data:
                break
            seen += data
        if stage == "token" and seen and not termios.tcgetattr(tty)[3] & termios.ECHO:
            time.sleep(0.2)  # the last words of the question
            os.write(tty, typed.encode() + b"\n")
            stage = "word"
        word = re.search(rb"vocuc-[a-z0-9]{8}(?![a-z0-9])", seen)
        if stage == "word" and word:
            text = word.group().decode()
            post(first, {"id": OTHER, "type": "channel", "title": "another"}, "hello")
            post(first + 1, {"id": OTHER, "type": "channel", "title": "another"}, "vocuc-00000000")
            chat = {"id": CHANNEL, "type": {"group": "supergroup"}.get(kind, kind), "title": "x"}
            post(first + 2, chat, text)
            post(first + 3, {"id": OTHER, "type": "channel", "title": "another"}, text + "0")
            post(first + 4, {"id": OTHER, "type": "channel", "title": "another"}, "the last post is not the right one")
            stage = "done"
    else:
        os.kill(pid, 9)
        os.waitpid(pid, 0)
        sys.stdout.buffer.write(seen)
        print(f"\nsetup did not end within 60 s; it waited at: {stage}")
        return 98
    sys.stdout.buffer.write(seen)
    sys.stdout.flush()
    status = os.waitpid(pid, 0)[1]
    if stage == "token":
        print("\nsetup never asked for the token with the echo switched off")
        return 97
    return os.WEXITSTATUS(status) if os.WIFEXITED(status) else 128 + os.WTERMSIG(status)


def memory(limit: int, *command: str) -> int:
    code = subprocess.run(command).returncode
    used = resource.getrusage(resource.RUSAGE_CHILDREN).ru_maxrss // 1024
    print(f"memory: {used} MB")
    return 99 if used > limit else code


if __name__ == "__main__":
    what, *rest = sys.argv[1:]
    if what == "serve":
        serve(Path(rest[0]), *rest[1:])
    elif what == "setup":
        sys.exit(setup(Path(rest[0]), rest[1], rest[2]))
    elif what == "memory":
        sys.exit(memory(int(rest[0]), *rest[1:]))
    else:
        sys.exit(__doc__)
