#!/usr/bin/env python3
"""Sends the encrypted daily backups to a private Telegram channel (M0-37). How to use it: deploy/backup/README.md.

  vocuc-telegram          sends every backup that is not in the channel yet; warns there if none arrives any more
  vocuc-telegram setup    asks for the token of the bot, finds the channel and checks it
  vocuc-telegram check    checks the bot and the channel again

It only sends what vocuc-backup (M0-36) has made and encrypted. Python 3.9, standard library only.

The token of the bot is part of the address of every request. So neither an address nor the text of an
exception of a library is ever shown; everything that is shown goes through say().
"""
import calendar
import contextlib
import fcntl
import getpass
import hashlib
import http.client
import json
import os
import re
import secrets
import ssl
import stat
import string
import sys
import time
import traceback
import warnings
from pathlib import Path
from urllib.parse import quote

BACKUP = Path.home() / "vocuc" / "backup"
FILES = BACKUP / "files"
FETCHED = BACKUP / "fetched"         # of M0-36: `vocuc-backup status` reads the last collection here
FOLDER = BACKUP / "telegram"
SETTINGS = FOLDER / "settings"       # the token and the channel
SENT = FOLDER / "sent"               # <UTC time> <name> <message numbers>; the last line is the newest
WARNED = FOLDER / "warned"           # the time of the last warning that arrived

NAME = r"vocuc-[0-9]{8}T[0-9]{6}Z\.dump\.age"
TIME = r"[0-9]{4}-[0-9]{2}-[0-9]{2}T[0-9]{2}:[0-9]{2}:[0-9]{2}Z"
TOKEN = r"[0-9]+:[A-Za-z0-9_-]+"
MARK = b"age-encryption.org/v1\n"

PART = 19_000_000                    # a bot can download 20 MB at most
MAX_PARTS = 50
PIECE = 256 * 1024                   # this much of a file is in the memory at one time
MAX_ANSWER = 10_000_000
SILENCE = 30                         # seconds without a byte: the connection is broken
PAUSES = (5, 20, 60)                 # before the next try, for each request
MAX_WAIT = 300                       # seconds that one run waits when Telegram says "too many requests"
WORD_WAIT = 600                      # seconds that setup waits for the word
WARN_AFTER = 30 * 3600
WARN_AGAIN = 24 * 3600

secret = ""                          # the second half of the token; say() never shows it


class Problem(Exception):
    """One thing went wrong. The text is for the owner."""


class Stop(Problem):
    """The next request would fail too."""


def printable(text) -> str:
    """Text from outside, without signs that could control the terminal."""
    return "".join(c if c.isprintable() else " " for c in str(text)).strip()


def say(text: str, file=None) -> None:
    if secret:
        text = text.replace(secret, "...")
    print("\n".join(printable(line) for line in text.split("\n")), file=file or sys.stdout, flush=True)


def complain(text: str) -> None:
    say(f"vocuc-telegram: {text}", sys.stderr)


# ---- Telegram -------------------------------------------------------------------------------------
def api_port():
    """None: the real Telegram. A number: the stand-in of the tests on this machine."""
    address = os.environ.get("VOCUC_TELEGRAM_API")
    if address is None:
        return None
    m = re.fullmatch(r"http://127\.0\.0\.1:([0-9]{1,5})", address)
    if not m or not 0 < int(m.group(1)) < 65536:
        raise Stop("VOCUC_TELEGRAM_API is only for tests, and must be exactly http://127.0.0.1:<port>")
    return int(m.group(1))


class Telegram:
    def __init__(self, token: str, port):
        global secret
        secret = token.split(":")[1]
        self.token, self.port, self.wait_left = token, port, MAX_WAIT

    def connect(self) -> http.client.HTTPConnection:
        """http.client follows no redirect and uses no proxy; the context checks the certificate and its name."""
        if self.port is not None:
            return http.client.HTTPConnection("127.0.0.1", self.port, timeout=SILENCE)
        return http.client.HTTPSConnection("api.telegram.org", timeout=SILENCE, context=ssl.create_default_context())

    def once(self, verb: str, path: str, body, headers: dict, read) -> tuple:
        """One request: (200, what `read` makes of the answer) or (another status, the error as a dict)."""
        with contextlib.closing(self.connect()) as connection:
            try:
                connection.request(verb, path, body() if body else None, headers)
            except (BrokenPipeError, ConnectionResetError):
                pass  # perhaps it has refused before it had read everything; if not, the next line fails
            answer = connection.getresponse()
            if answer.status == 200:
                return 200, read(answer)
            try:
                error = read_json(answer)
            except ValueError:
                error = {}
            return answer.status, error

    def request(self, verb: str, path: str, body, headers: dict, read):
        """Asks until there is an answer, within the limits, and returns what `read` makes of it."""
        pauses = iter(PAUSES)
        while True:
            try:
                status, answer = self.once(verb, path, body, headers, read)
                reason = f"error {status}"
            except ssl.SSLCertVerificationError:
                raise Stop("the certificate of api.telegram.org is not valid, so nothing was sent. Is the clock of this"
                           " machine right? If it is, somebody may stand between this machine and Telegram") from None
            except (OSError, http.client.HTTPException, ValueError) as e:
                status, reason = 0, f"no complete answer, {type(e).__name__}"
            if status == 200:
                return answer
            if status == 429:
                self.wait(answer)
            elif status == 0 or status >= 500:
                pause = next(pauses, None)
                if pause is None:
                    raise Stop(f"Telegram cannot be reached ({reason}). The next run tries again")
                complain(f"{reason}; next try in {pause} s")
                time.sleep(pause)
            else:
                raise refusal(status, str(answer.get("description", "")))

    def wait(self, answer: dict) -> None:
        parameters = answer.get("parameters")
        seconds = parameters.get("retry_after") if isinstance(parameters, dict) else None
        if type(seconds) is not int or seconds < 1:
            seconds = PAUSES[0]
        if seconds > self.wait_left:
            raise Stop(f"too many requests: Telegram wants a pause of {seconds} s. The next run tries again")
        self.wait_left -= seconds
        complain(f"too many requests; next try in {seconds} s")
        time.sleep(seconds)

    def ask(self, method: str, **fields):
        body = json.dumps(fields).encode()
        return self.request("POST", f"/bot{self.token}/{method}", lambda: body,
                            {"Content-Type": "application/json", "Content-Length": str(len(body))}, read_result)

    def upload(self, fields: dict, file: int, name: str, start: int, size: int):
        """sendDocument with `size` bytes of the open file from `start` on, never all of them in the memory."""
        mark = secrets.token_hex(24)
        head = "".join(f'--{mark}\r\nContent-Disposition: form-data; name="{key}"\r\n\r\n{value}\r\n'
                       for key, value in fields.items())
        head = (f'{head}--{mark}\r\nContent-Disposition: form-data; name="document"; filename="{name}"\r\n'
                "Content-Type: application/octet-stream\r\n\r\n").encode()
        tail = f"\r\n--{mark}--\r\n".encode()

        def body():
            yield head
            yield from pieces(file, start, size)
            yield tail

        return self.request("POST", f"/bot{self.token}/sendDocument", body,
                            {"Content-Type": f"multipart/form-data; boundary={mark}",
                             "Content-Length": str(len(head) + size + len(tail))}, read_result)

    def checksum(self, file_id: str) -> str:
        """The SHA-256 of what Telegram has stored."""
        path = self.ask("getFile", file_id=file_id).get("file_path")
        if not isinstance(path, str):
            raise Problem("Telegram does not say where the file is")
        return self.request("GET", f"/file/bot{self.token}/{quote(path)}", None, {}, read_checksum)


def refusal(status: int, text: str) -> Problem:
    said = f"Telegram says {status} {text[:100]}."
    if status == 401:
        return Stop(f"{said} The token is wrong, or no longer valid. Run: ~/vocuc/bin/vocuc-telegram setup")
    if status == 403 or (status == 400 and "chat not found" in text):
        return Stop(f"{said} The bot cannot post in the channel. Make it an administrator of the channel again, with"
                    " the right to post messages and no other. Then run: ~/vocuc/bin/vocuc-telegram check")
    if 300 <= status < 400:
        return Stop(f"Telegram answers with a redirect ({status}), and that is never followed")
    return Problem(f"{said} To check the bot and the channel, run: ~/vocuc/bin/vocuc-telegram check")


def read_json(answer: http.client.HTTPResponse) -> dict:
    data = json.loads(answer.read(MAX_ANSWER))
    if not isinstance(data, dict):
        raise ValueError
    return data


def read_result(answer: http.client.HTTPResponse):
    data = read_json(answer)
    if data.get("ok") is not True or "result" not in data:
        raise ValueError
    return data["result"]


def read_checksum(answer: http.client.HTTPResponse) -> str:
    total, size = hashlib.sha256(), 0
    while size <= PART:  # a longer file is wrong anyway
        data = answer.read(PIECE)
        if not data:
            if answer.length:  # read() does not say that the connection has ended too early
                raise ConnectionError
            break
        total.update(data)
        size += len(data)
    return total.hexdigest()


# ---- files ----------------------------------------------------------------------------------------
def now() -> str:
    return time.strftime("%Y-%m-%dT%H:%M:%SZ", time.gmtime())


def seconds_of(text: str) -> float:
    try:
        return calendar.timegm(time.strptime(text, "%Y-%m-%dT%H:%M:%SZ"))
    except ValueError:  # the 31st of February: as if it were long ago
        return 0


def longer_ago(moment: float, limit: int) -> bool:
    """A time in the future counts as long ago: a wrong clock must not silence the warning."""
    return not -300 < time.time() - moment < limit


def read_lines(path: Path) -> list:
    try:
        return path.read_text(encoding="utf-8", errors="replace").split("\n")
    except FileNotFoundError:
        return []


def sent_backups() -> list:
    """(time, name) of every backup in the channel, the newest at the end."""
    found = (re.fullmatch(rf"({TIME}) ({NAME})( [0-9]+)+", line) for line in read_lines(SENT))
    return [(m.group(1), m.group(2)) for m in found if m]


def append(path: Path, line: str) -> None:
    try:
        with open(path, "ab+") as f:
            f.seek(0, os.SEEK_END)
            if f.tell():  # after a full disk the last line can be half a line
                f.seek(-1, os.SEEK_END)
                if f.read(1) != b"\n":
                    line = "\n" + line
            f.write(f"{line}\n".encode())
            f.flush()
            os.fsync(f.fileno())
    except OSError as e:
        raise Stop(f"{path} cannot be written: {e.strerror}") from None


def replace(path: Path, text: str) -> None:
    """The file is the old one or the new one, never half of it, and only its owner can read it."""
    new = path.with_name(f".{path.name}.new")
    try:
        with contextlib.suppress(FileNotFoundError):
            new.unlink()
        try:
            with open(os.open(new, os.O_WRONLY | os.O_CREAT | os.O_EXCL, 0o600), "w", encoding="utf-8") as f:
                f.write(text)
                f.flush()
                os.fsync(f.fileno())
            os.replace(new, path)
        except BaseException:
            with contextlib.suppress(OSError):
                new.unlink()
            raise
    except OSError as e:
        raise Stop(f"{path} cannot be written: {e.strerror}") from None


def load_settings() -> tuple:
    try:
        m = re.fullmatch(rf"token=({TOKEN})\nchannel=(-?[0-9]+)\n", SETTINGS.read_text(encoding="ascii"))
    except FileNotFoundError:
        raise Stop("there are no settings yet. Run: ~/vocuc/bin/vocuc-telegram setup") from None
    except ValueError:
        m = None
    if not m:
        raise Stop(f"{SETTINGS} is damaged. Run: ~/vocuc/bin/vocuc-telegram setup")
    return m.group(1), int(m.group(2))


# ---- vocuc-telegram -------------------------------------------------------------------------------
def pieces(file: int, start: int, size: int):
    end = start + size
    while start < end:
        try:
            data = os.pread(file, min(PIECE, end - start), start)
        except OSError as e:  # not an error of the connection
            raise Problem(f"it cannot be read: {e.strerror}") from None
        if not data:
            raise Problem("it became shorter while it was read")
        yield data
        start += len(data)


def open_backup(name: str):
    """The open file, or None if it is a link, a folder or something else that vocuc-backup did not make."""
    try:
        file = os.open(FILES / name, os.O_RDONLY | os.O_NOFOLLOW | os.O_NONBLOCK | os.O_CLOEXEC)
    except OSError:
        if (FILES / name).is_symlink():
            return None
        raise
    if stat.S_ISREG(os.fstat(file).st_mode):
        return file
    os.close(file)
    return None


def send(telegram: Telegram, channel: int, file: int, name: str) -> None:
    """All parts of one backup. Only when Telegram has given back the same bytes, it counts as sent."""
    if os.pread(file, len(MARK), 0) != MARK:
        raise Problem("this file is NOT encrypted, so it was not sent. Find out who made it")
    size = os.fstat(file).st_size
    starts = range(0, size, PART)
    if len(starts) > MAX_PARTS:
        raise Problem(f"{size} bytes are more than {MAX_PARTS} parts, so it was not sent. It needs another storage")
    whole, sums = hashlib.sha256(), []
    for start in starts:
        part = hashlib.sha256()
        for data in pieces(file, start, min(PART, size - start)):
            part.update(data)
            whole.update(data)
        sums.append(part.hexdigest())

    messages = []
    for number, (start, checksum) in enumerate(zip(starts, sums), 1):
        caption = (f"{name}\nKích thước cả tệp: {size} byte\nPhần: {number}/{len(starts)}\n"
                   f"SHA-256 của phần này: {checksum}\nSHA-256 của cả tệp: {whole.hexdigest()}")
        message = telegram.upload(
            {"chat_id": channel, "disable_notification": "true", "caption": caption}, file,
            name if len(starts) == 1 else f"{name}.{number:02d}-of-{len(starts):02d}", start, min(PART, size - start))
        try:
            messages.append(str(int(message["message_id"])))
            file_id = str(message["document"]["file_id"])
        except (KeyError, TypeError, ValueError):
            raise Problem("Telegram's answer does not name the file. The next run sends it again") from None
        if telegram.checksum(file_id) != checksum:
            raise Problem(f"part {number} is damaged in the channel. The next run sends all of it again")
    append(SENT, f"{now()} {name} {' '.join(messages)}")
    append(FETCHED, f"{now()} {name}")
    say(f"sent {name}, {size} bytes, parts: {len(starts)}")


def send_all(telegram: Telegram, channel: int) -> bool:
    try:
        names = sorted(name for name in os.listdir(FILES) if re.fullmatch(NAME, name))
    except FileNotFoundError:
        names = []
    good, done = True, {name for _, name in sent_backups()}
    for name in names:
        if name in done:
            continue
        try:
            file = open_backup(name)
            if file is None:
                continue
            try:
                send(telegram, channel, file, name)
            finally:
                os.close(file)
        except Stop:
            raise
        except Problem as e:  # the other backups can still be sent
            complain(f"{name}: {e}")
            good = False
        except OSError as e:
            complain(f"{name} cannot be read: {e.strerror}")
            good = False
    return good


def watch(telegram: Telegram, channel: int) -> bool:
    """The owner hears it when no backup arrives any more, whatever the reason is."""
    sent = sent_backups()
    if not longer_ago(seconds_of(sent[-1][0]) if sent else SETTINGS.stat().st_mtime, WARN_AFTER):
        return True
    warned = read_lines(WARNED)
    if warned and re.fullmatch(TIME, warned[0]) and not longer_ago(seconds_of(warned[0]), WARN_AGAIN):
        return True
    last = f"{sent[-1][1]}, gửi lúc {sent[-1][0]} (giờ UTC)" if sent else "chưa có bản nào"
    telegram.ask("sendMessage", chat_id=channel, text=f"Sao lưu KHÔNG thành công. Bản cuối cùng: {last}.\n"
                 "Hãy xem trên máy chủ: ~/vocuc/bin/vocuc-backup status")
    replace(WARNED, now() + "\n")
    say("no backup has arrived for more than 30 hours; a warning was sent to the channel")
    return True


def attempt(step, *args) -> bool:
    try:
        return step(*args)
    except Problem as e:
        complain(str(e))
    except Exception as e:  # its text could hold the address, and with it the token
        where = traceback.extract_tb(e.__traceback__)[-1]
        complain(f"unexpected {type(e).__name__} in {where.name}, line {where.lineno}")
    return False


def run(port) -> bool:
    token, channel = load_settings()
    with open(FOLDER / ".lock", "ab") as lock:
        try:
            fcntl.flock(lock, fcntl.LOCK_EX | fcntl.LOCK_NB)
        except BlockingIOError:
            raise Stop("another run is working") from None
        telegram = Telegram(token, port)
        sent = attempt(send_all, telegram, channel)
        return attempt(watch, telegram, channel) and sent


# ---- vocuc-telegram check, setup ------------------------------------------------------------------
def check_channel(telegram: Telegram, bot: int, channel: int) -> str:
    """The title of the channel, if everything about it is right."""
    chat = telegram.ask("getChat", chat_id=channel)
    if chat.get("type") != "channel":
        raise Problem("this is not a channel. Make a new private channel")
    if chat.get("username") or chat.get("active_usernames"):
        raise Problem("the channel is public: everybody can find it. Make it private in its settings, under Channel Type")
    member = telegram.ask("getChatMember", chat_id=channel, user_id=bot)
    if member.get("status") != "administrator":
        raise Problem("the bot is not an administrator of the channel. Add it, with the right to post messages only")
    if member.get("can_post_messages") is not True:
        raise Problem("the bot may not post in the channel. Give it the right to post messages, and no other")
    for right, words in (("can_delete_messages", "delete messages of others"),
                         ("can_edit_messages", "edit messages of others"),
                         ("can_invite_users", "add subscribers"),
                         ("can_promote_members", "add administrators")):
        if member.get(right):
            raise Problem(f"the bot has too many rights: it may {words}. Take this right away from it")
    return str(chat.get("title", ""))[:100]


def check(port) -> bool:
    token, channel = load_settings()
    telegram = Telegram(token, port)
    title = check_channel(telegram, telegram.ask("getMe")["id"], channel)
    say(f'all good: the bot can post in the private channel "{title}"')
    return True


def ask_token() -> str:
    say("The token is the long line that BotFather has given you. You will not see it while you paste it.")
    try:
        with warnings.catch_warnings():
            warnings.simplefilter("error", getpass.GetPassWarning)  # it would show what is typed
            token = getpass.getpass("Token: ").strip()
    except (getpass.GetPassWarning, EOFError):
        raise Stop("setup needs a terminal in which it can ask for the token") from None
    except ValueError:
        token = ""
    if not re.fullmatch(TOKEN, token):
        raise Stop("this is not a token. It looks like <digits>:<letters and digits>, without a space. Start again")
    return token


def find_channel(telegram: Telegram) -> int:
    """The channel in which the owner writes the word. Nobody else knows it, so no other post counts."""
    word = "vocuc-" + "".join(secrets.choice(string.ascii_lowercase + string.digits) for _ in range(8))
    say(f"\nWrite this one word into the channel, as a message of its own:\n\n{word}\n\nWaiting for it, for 10 minutes ...")
    offset, end = 0, time.monotonic() + WORD_WAIT
    while time.monotonic() < end:
        updates = telegram.ask("getUpdates", offset=offset, timeout=20, allowed_updates=["message", "channel_post"])
        for update in updates:
            offset = max(offset, update["update_id"] + 1)
            post = update.get("channel_post") or update.get("message") or {}
            if post.get("text") != word:
                continue
            if post["chat"]["type"] != "channel":
                raise Problem("the word arrived in a group or a private chat. It must be a private channel. Start again")
            return int(post["chat"]["id"])
    raise Problem("the word did not arrive. Is the bot an administrator of the channel? Then start again")


def setup(port) -> bool:
    telegram = Telegram(ask_token(), port)
    bot = telegram.ask("getMe")["id"]  # a wrong token shows here
    channel = find_channel(telegram)
    title = check_channel(telegram, bot, channel)
    telegram.ask("sendMessage", chat_id=channel,
                 text="Kết nối thành công. Bản sao lưu đã mã hóa sẽ được gửi vào kênh này mỗi ngày.")
    try:
        FOLDER.mkdir(mode=0o700, parents=True, exist_ok=True)
        FOLDER.chmod(0o700)
    except OSError as e:
        raise Stop(f"{FOLDER} cannot be written: {e.strerror}") from None
    replace(SETTINGS, f"token={telegram.token}\nchannel={channel}\n")
    say(f'all good: the bot has sent a test message to the private channel "{title}". The settings are saved.')
    return True


def main() -> int:
    commands = {(): run, ("setup",): setup, ("check",): check}
    command = commands.get(tuple(sys.argv[1:]))
    if command is None:
        print("usage: vocuc-telegram [setup | check]", file=sys.stderr)
        return 2
    os.umask(0o077)
    for stream in (sys.stdout, sys.stderr):
        stream.reconfigure(errors="backslashreplace")
    if os.geteuid() == 0:
        complain("do not run as root")
        return 1
    return 0 if attempt(lambda: command(api_port())) else 1


if __name__ == "__main__":
    try:
        sys.exit(main())
    except KeyboardInterrupt:
        print("\nvocuc-telegram: stopped", file=sys.stderr)
        sys.exit(130)
