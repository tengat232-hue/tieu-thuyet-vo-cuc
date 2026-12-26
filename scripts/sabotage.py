"""Throwaway: break the reference in one way at a time; the pack must notice each."""
import pathlib, subprocess, sys
P = pathlib.Path("deploy/backup/vocuc-telegram.py"); good = P.read_text()
def r(a, b):
    assert good.count(a) == 1, (good.count(a), a)
    return lambda s: s.replace(a, b)
C = [
 ("parts without zeros", "sizes", r('"%s.%02d-of-%02d"', '"%s.%d-of-%d"')),
 ("reads the whole file", "sizes", r("        f.seek(start)\n", "        f.read(); f.seek(start)\n")),
 ("parts too large to download", "sizes", r("PART, PIECE, MAX_PARTS = 19_000_000", "PART, PIECE, MAX_PARTS = 20_000_001")),
 ("no limit of parts", "sizes", r("if count > MAX_PARTS", "if count > 51")),
 ("newest first", "sizes", r("sorted(os.listdir(FILES))", "sorted(os.listdir(FILES), reverse=True)")),
 ("trusts the name", "only_encrypted", r("encrypted = f.read(len(MARK)) == MARK", "encrypted = True")),
 ("line break in a name", "only_encrypted", lambda s: r("NAME.fullmatch(name)", "NAME.match(name)")(r(r'\.dump\.age")', r'\.dump\.age$")')(s))),
 ("follows links", "only_encrypted", r("os.lstat(FILES / name)", "os.stat(FILES / name)")),
 ("stops at the plain dump", "only_encrypted", r("            bad = True\n            continue\n", "            bad = True\n            break\n")),
 ("no proof", "proof", r("if telegram.hash_of(file_id) != part:", "if False:")),
 ("proves the first part only", "proof", r("for file_id, part in proofs:", "for file_id, part in proofs[:1]:")),
 ("401 like 500", "errors_quick", r("elif status == 401:", "elif status == 418:")),
 ("403 without advice", "errors_quick", r("? vocuc-telegram check", "?")),
 ("tries 401 again", "errors_quick", r("elif status >= 500 and pauses:", "elif (status >= 500 or status == 401) and pauses:")),
 ("tries for ever", "error_500", r("time.sleep(pauses.pop(0))", "time.sleep(pauses[0])")),
 ("gives up at once", "error_heals", r("PAUSES, WAIT_429 = (5, 20, 60), 300", "PAUSES, WAIT_429 = (), 300")),
 ("no pauses", "error_500", r("(5, 20, 60)", "(1, 1, 1)")),
 ("waits as long as it is told", "retry_budget", r("self.waited + wait > WAIT_429", "wait > WAIT_429")),
 ("waits without a limit of time", "no_answer", lambda s: s.replace("timeout=30", "timeout=None")),
 ("shows the mistyped token", "channel", r('"this is not a token"', 'token + " is not a token"')),
 ("token in an argument", "errors_quick", r("    path = FILES / name\n", '    __import__("subprocess").Popen(["sleep", "9", telegram.token])\n    path = FILES / name\n')),
 ("token is echoed", "nothing_to_do", r('getpass.getpass("Token of the bot (not shown): ")', 'input("Token: ")')),
 ("compares the start of the address", "address", r('re.fullmatch(r"http://127\\.0\\.0\\.1:([0-9]{1,5})", api)', 're.match(r"http://127\\.0\\.0\\.1:([0-9]{1,5})", api)')),
 ("proxy of the environment", "address", r('        if self.port:\n', '        if os.environ.get("http_proxy"):\n            return http.client.HTTPConnection("127.0.0.1", int(os.environ["http_proxy"].rsplit(":", 1)[1]), timeout=30)\n        if self.port:\n')),
 ("follows redirects", "address", r("            return r.status, r.read(65536)", '            if r.status == 302:\n                c = http.client.HTTPConnection("127.0.0.1", int(r.getheader("Location").split(":")[2].split("/")[0]), timeout=30); c.request("GET", "/x"); c.getresponse()\n            return r.status, r.read(65536)')),
 ("trusts every certificate", "real_address", r("ssl.create_default_context()", "ssl._create_unverified_context()")),
 ("does not compare the host", "real_address", (lambda s: s.replace("ssl.create_default_context()", "lax()").replace("class Telegram:", "def lax():\n    c = ssl.create_default_context()\n    c.check_hostname = False\n    return c\n\n\nclass Telegram:"))),
 ("public channel", "channel", r('if chat.get("username"):', "if False:")),
 ("too many rights: delete", "channel", r('("can_delete_messages", "can_edit', '("can_edit')),
 ("too many rights: promote", "channel", r(', "can_promote_members")', ")")),
 ("may not post", "channel", r(' or not m.get("can_post_messages")', "")),
 ("settings before the test message", "channel", r("    check(telegram, channel)\n    telegram.call", '    HOME.mkdir(mode=0o700, exist_ok=True)\n    write(SETTINGS, json.dumps({"token": token, "channel": channel}) + "\\n")\n    check(telegram, channel)\n    telegram.call')),
 ("any post counts", "nothing_to_do", r('if post.get("text") == word:', "if post:")),
 ("takes a word that only starts right", "nothing_to_do", r('if post.get("text") == word:', 'if (post.get("text") or "").startswith(word):')),
 ("asks although there is nothing", "nothing_to_do", r("    telegram, chat = load()\n", '    telegram, chat = load()\n    telegram.call("getMe")\n')),
 ("shows control characters", "errors_quick", r('"".join(c if c == "\\n" or c.isprintable() else "?" for c in str(text))', "str(text)")),
 ("settings for everybody", "watch", r("SETTINGS, json.dumps({\"token\": token, \"channel\": channel}) + \"\\n\")\n", "SETTINGS, json.dumps({\"token\": token, \"channel\": channel}) + \"\\n\")\n    os.chmod(SETTINGS, 0o644)\n")),
 ("no line in fetched", "full_cycle", r('    append(BACKUP / "fetched", now() + " " + name)\n', "")),
 ("good files make a sound", "full_cycle", r('("disable_notification", "true")', '("x", "true")')),
 ("silent after a failure", "watch", r("    watch(telegram, chat)\n    return", "    bad or watch(telegram, chat)\n    return")),
 ("notes a warning before it arrived", "watch", r('    telegram.call("sendMessage", chat_id=chat, text="Sao', '    write(WARNED, now() + "\\n")\n    telegram.call("sendMessage", chat_id=chat, text="Sao')),
 ("oldest line counts", "watch", r("seconds(old[-1][0])", "seconds(old[0][0])")),
 ("warns every hour", "watch", r("30 * 3600, 24 * 3600", "30 * 3600, 3600")),
 ("warns after 31 hours", "watch", r("30 * 3600, 24 * 3600", "31 * 3600, 24 * 3600")),
 ("never sent is forgotten", "watch", r("SETTINGS.stat().st_mtime", "time.time()")),
]
k, n, missed = int(sys.argv[1]), int(sys.argv[2]), 0
for name, part, change in C[k::n]:
    bad = change(good); assert bad != good, name
    P.write_text(bad)
    x = subprocess.run(["bash", "scripts/tests/test-telegram-backup.sh"], env={**__import__("os").environ, "ONLY": part}, capture_output=True, text=True)
    P.write_text(good)
    why = next((l for l in (x.stdout + x.stderr).splitlines() if l.startswith("FAIL ")), "")
    ok = x.returncode == 1 and why.startswith(f"FAIL {part}:")
    print(("caught " if ok else f"MISSED({x.returncode}) ") + name, "|", why[:170], flush=True); missed += not ok
sys.exit(1 if missed else 0)
