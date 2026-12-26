#!/usr/bin/env python3
"""THROWAWAY reference for the acceptance pack of M0-37. Never merged."""
import datetime
import getpass
import hashlib
import http.client
import json
import os
import re
import secrets
import ssl
import stat
import sys
import time
from pathlib import Path

BACKUP = Path(os.environ["HOME"]) / "vocuc/backup"
FILES, HOME = BACKUP / "files", BACKUP / "telegram"
SETTINGS, SENT, WARNED = HOME / "settings", HOME / "sent", HOME / "warned"
NAME = re.compile(r"vocuc-[0-9]{8}T[0-9]{6}Z\.dump\.age")
MARK = b"age-encryption.org/v1"
PART, PIECE, MAX_PARTS = 19_000_000, 1 << 16, 50
PAUSES, WAIT_429 = (5, 20, 60), 300
LATE, AGAIN = 30 * 3600, 24 * 3600


class Problem(Exception):
    pass


class Broken(Exception):
    pass


def say(text):
    print("".join(c if c == "\n" or c.isprintable() else "?" for c in str(text)), flush=True)


def now():
    return datetime.datetime.now(datetime.timezone.utc).strftime("%Y-%m-%dT%H:%M:%SZ")


def seconds(text):
    return datetime.datetime.strptime(text, "%Y-%m-%dT%H:%M:%SZ").replace(tzinfo=datetime.timezone.utc).timestamp()


def write(path, text):
    new = path.with_name(path.name + ".new")
    fd = os.open(str(new), os.O_WRONLY | os.O_CREAT | os.O_TRUNC, 0o600)
    with os.fdopen(fd, "w") as f:
        f.write(text)
        f.flush()
        os.fsync(f.fileno())
    os.replace(str(new), str(path))


def append(path, line):
    fd = os.open(str(path), os.O_WRONLY | os.O_CREAT | os.O_APPEND, 0o600)
    with os.fdopen(fd, "w") as f:
        f.write(line + "\n")
        f.flush()
        os.fsync(f.fileno())


class Telegram:
    def __init__(self, token):
        self.token, self.waited, self.port = token, 0, None
        api = os.environ.get("VOCUC_TELEGRAM_API")
        if api is not None:
            m = re.fullmatch(r"http://127\.0\.0\.1:([0-9]{1,5})", api)
            if not m or not 0 < int(m.group(1)) < 65536:
                raise Problem("VOCUC_TELEGRAM_API is not a test address on this machine")
            self.port = int(m.group(1))

    def connect(self):
        if self.port:
            return http.client.HTTPConnection("127.0.0.1", self.port, timeout=30)
        return http.client.HTTPSConnection("api.telegram.org", timeout=30, context=ssl.create_default_context())

    def once(self, verb, path, headers, body, read):
        c = self.connect()
        try:
            c.putrequest(verb, path)
            for k, v in headers.items():
                c.putheader(k, v)
            c.endheaders()
            for piece in body():
                c.send(piece)
            r = c.getresponse()
            if r.status == 200:
                return 200, read(r)
            return r.status, r.read(65536)
        except (OSError, http.client.HTTPException, ValueError):
            raise Broken from None
        finally:
            c.close()

    def request(self, verb, path, headers, body, read):
        pauses = list(PAUSES)
        while True:
            try:
                status, answer = self.once(verb, path, headers, body, read)
            except Broken:
                status, answer = 599, b""
            if status == 200:
                return answer
            try:
                info = json.loads(answer)
                text = info.get("description", "")
            except ValueError:
                info, text = {}, ""
            if status == 429:
                wait = int(info.get("parameters", {}).get("retry_after", 5))
                if self.waited + wait > WAIT_429:
                    raise Problem("Telegram asks to wait longer than five minutes; the next run tries again")
                self.waited += wait
                time.sleep(wait)
            elif status >= 500 and pauses:
                time.sleep(pauses.pop(0))
            elif status >= 500:
                raise Problem("Telegram does not answer; the next run tries again")
            elif status == 401:
                raise Problem("Telegram refuses the token: get a new one from BotFather, then run: vocuc-telegram setup")
            elif status in (400, 403):
                raise Problem("Telegram refuses (%s): is the bot still administrator of the channel? vocuc-telegram check" % text)
            else:
                raise Problem("unexpected answer %d from Telegram" % status)

    def call(self, method, **fields):
        data = json.dumps(fields).encode()
        headers = {"Content-Type": "application/json", "Content-Length": str(len(data))}
        answer = self.request("POST", "/bot%s/%s" % (self.token, method), headers, lambda: [data], lambda r: r.read())
        return json.loads(answer)["result"]

    def send_part(self, chat, path, start, size, name, caption):
        edge = secrets.token_hex(16)
        head = b""
        for k, v in (("chat_id", chat), ("caption", caption), ("disable_notification", "true")):
            head += ('--%s\r\nContent-Disposition: form-data; name="%s"\r\n\r\n%s\r\n' % (edge, k, v)).encode()
        head += ('--%s\r\nContent-Disposition: form-data; name="document"; filename="%s"\r\n'
                 "Content-Type: application/octet-stream\r\n\r\n" % (edge, name)).encode()
        tail = ("\r\n--%s--\r\n" % edge).encode()

        def body():
            yield head
            yield from pieces(path, start, size)
            yield tail

        headers = {"Content-Type": "multipart/form-data; boundary=" + edge, "Content-Length": str(len(head) + size + len(tail))}
        answer = self.request("POST", "/bot%s/sendDocument" % self.token, headers, body, lambda r: r.read())
        return json.loads(answer)["result"]

    def hash_of(self, file_id):
        path = self.call("getFile", file_id=file_id)["file_path"]

        def read(r):
            h = hashlib.sha256()
            while True:
                piece = r.read(PIECE)
                if not piece:
                    return h.hexdigest()
                h.update(piece)

        return self.request("GET", "/file/bot%s/%s" % (self.token, path), {}, lambda: [], read)


def pieces(path, start, size):
    with open(path, "rb") as f:
        f.seek(start)
        while size:
            piece = f.read(min(PIECE, size))
            if not piece:
                raise Broken
            size -= len(piece)
            yield piece


def digest(path, start, size):
    h = hashlib.sha256()
    for piece in pieces(path, start, size):
        h.update(piece)
    return h.hexdigest()


def sent_lines():
    return [x.split(" ") for x in SENT.read_text().splitlines()] if SENT.exists() else []


def send(telegram, chat, name):
    path = FILES / name
    size = path.stat().st_size
    count = max(1, -(-size // PART))
    if count > MAX_PARTS:
        raise Problem("%s is too large for Telegram" % name)
    whole, messages, proofs = digest(path, 0, size), [], []
    for i in range(count):
        start, length = i * PART, min(PART, size - i * PART)
        part = digest(path, start, length)
        label = name if count == 1 else "%s.%02d-of-%02d" % (name, i + 1, count)
        caption = "%s\n%d bytes\npart %d of %d\nSHA-256 of this part: %s\nSHA-256 of the whole file: %s" % (name, size, i + 1, count, part, whole)
        m = telegram.send_part(chat, path, start, length, label, caption)
        messages.append(str(m["message_id"]))
        proofs.append((m["document"]["file_id"], part))
    for file_id, part in proofs:
        if telegram.hash_of(file_id) != part:
            raise Problem("%s did not arrive complete; the next run sends it again" % name)
    append(SENT, " ".join([now(), name] + messages))
    append(BACKUP / "fetched", now() + " " + name)
    say("sent " + name)


def watch(telegram, chat):
    old = sent_lines()
    last = seconds(old[-1][0]) if old else SETTINGS.stat().st_mtime
    if time.time() - last <= LATE:
        return
    if WARNED.exists() and time.time() - seconds(WARNED.read_text().strip()) < AGAIN:
        return
    telegram.call("sendMessage", chat_id=chat, text="Sao lưu KHÔNG thành công. Bản cuối cùng: "
                  + (old[-1][1] + ", " + old[-1][0] if old else "chưa có"))
    write(WARNED, now() + "\n")


def run():
    telegram, chat = load()
    done, bad = {x[1] for x in sent_lines()}, False
    for name in sorted(os.listdir(FILES)):
        if not NAME.fullmatch(name) or name in done or not stat.S_ISREG(os.lstat(FILES / name).st_mode):
            continue
        with open(FILES / name, "rb") as f:
            encrypted = f.read(len(MARK)) == MARK
        if not encrypted:
            say(name + " is not encrypted and is never sent")
            bad = True
            continue
        try:
            send(telegram, chat, name)
        except Problem as e:
            say(e)
            bad = True
            break
    watch(telegram, chat)
    return 1 if bad else 0


def load():
    if not SETTINGS.exists():
        raise Problem("not set up yet; run: vocuc-telegram setup")
    s = json.loads(SETTINGS.read_text())
    return Telegram(s["token"]), s["channel"]


def check(telegram, channel):
    bot = telegram.call("getMe")["id"]
    chat = telegram.call("getChat", chat_id=channel)
    if chat["type"] != "channel":
        raise Problem("this is not a channel")
    if chat.get("username"):
        raise Problem("the channel is public: make it private")
    m = telegram.call("getChatMember", chat_id=channel, user_id=bot)
    if m["status"] != "administrator" or not m.get("can_post_messages"):
        raise Problem("the bot must be an administrator that may post")
    for right in ("can_delete_messages", "can_edit_messages", "can_invite_users", "can_promote_members"):
        if m.get(right):
            raise Problem("the bot has a right that it must not have: " + right)


def setup():
    token = getpass.getpass("Token of the bot (not shown): ").strip()
    if not re.fullmatch(r"[0-9]+:[A-Za-z0-9_-]+", token):
        raise Problem("this is not a token")
    telegram = Telegram(token)
    telegram.call("getMe")
    word = "vocuc-" + "".join(secrets.choice("abcdefghijklmnopqrstuvwxyz0123456789") for _ in range(8))
    say("Write this word into the channel: " + word)
    offset, end, channel = 0, time.time() + 600, None
    while channel is None:
        if time.time() > end:
            raise Problem("the word did not arrive")
        for u in telegram.call("getUpdates", offset=offset, timeout=20):
            offset = u["update_id"] + 1
            post = u.get("channel_post") or u.get("message") or {}
            if post.get("text") == word:
                if post["chat"]["type"] != "channel":
                    raise Problem("this is not a channel")
                channel = post["chat"]["id"]
    check(telegram, channel)
    telegram.call("sendMessage", chat_id=channel, text="Kiểm tra: bot sao lưu gửi được vào kênh này.")
    HOME.mkdir(mode=0o700, exist_ok=True)
    write(SETTINGS, json.dumps({"token": token, "channel": channel}) + "\n")
    say("set up")
    return 0


def main(args):
    os.umask(0o077)
    if args == ["setup"]:
        return setup()
    if args == ["check"]:
        check(*load())
        say("all good")
        return 0
    if args:
        say("usage: vocuc-telegram [setup | check]")
        return 2
    return run()


if __name__ == "__main__":
    try:
        sys.exit(main(sys.argv[1:]))
    except Problem as e:
        say(e)
        sys.exit(1)
    except KeyboardInterrupt:
        sys.exit(130)
    except Exception as e:  # never the text of it: it can hold the address
        say("unexpected problem: " + type(e).__name__)
        sys.exit(1)
