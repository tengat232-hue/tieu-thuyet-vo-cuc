#!/usr/bin/env bash
# OP-04: every new setting reaches exactly the containers that need it, an .env from before the module still works,
# a mistake in .env is found by `check` in the service migrate, and the commands of deploy/README.md do what they say.
# The real compose file, the real api image and the real README. Needs Docker and about 1 GB of memory.
# PROTECTED (ADR-048): a module branch must not change it.
# shellcheck disable=SC2015,SC2086  # `fail` ends the script; $NEW is a list of names
set -euo pipefail
if [ "${GITHUB_ACTIONS:-}" != true ] || [ "${RUNNER_ENVIRONMENT:-}" != github-hosted ]; then
  echo "only on a GitHub-hosted machine, never on a server" >&2; exit 1
fi
cd "$(dirname "$0")/../.."
T="$(mktemp -d)"; name=start; PROJECT=vocuc-settings; MEDIA=/var/lib/vocuc/media

fail() { echo "FAIL $name: $*" >&2; exit 1; }
ok() { echo "ok   $name (${SECONDS} s)"; }
# No variable of this shell may decide what Compose sees.
compose() { env -i PATH="$PATH" HOME="$HOME" docker compose -p "$PROJECT" --profile tools -f deploy/compose.yml --env-file "$@"; }
finish() {
  local code=$?
  [ "$code" = 0 ] || compose "$T/all" logs --no-color --tail 20 >&2 || true
  compose "$T/all" down -v > /dev/null 2>&1 || true
  rm -rf "$T"; exit "$code"
}
hex() { openssl rand -hex 32; }

NEW="VOCUC_SMTP_URL VOCUC_MAIL_FROM VOCUC_TELEGRAM_TOKEN VOCUC_TELEGRAM_CHAT VOCUC_TURNSTILE_SECRET VOCUC_COOKIE_KEY VOCUC_MFA_KEY VOCUC_TURNSTILE_SITE_KEY"
OLD_SECRETS="VOCUC_PG_SUPERUSER_PASSWORD VOCUC_MIGRATOR_PASSWORD VOCUC_APP_PASSWORD VOCUC_READONLY_PASSWORD VOCUC_REVALIDATE_SECRET"

# ---- three env files: from before the module, with every new setting, with every new name empty -----------------
{ for v in $OLD_SECRETS; do echo "$v=$(hex)"; done
  printf '%s\n' VOCUC_API_IMAGE=vocuc-api:settings VOCUC_WEB_IMAGE=not-started VOCUC_PUBLIC_ORIGIN=https://site.example \
    VOCUC_SUBNET=172.31.78.0/24 VOCUC_GATEWAY_IP=172.31.78.1 API_PORT=8130 WEB_PORT=3130; } > "$T/old"
{ printf '%s\n' VOCUC_SMTP_URL=smtps://op04user:S3cretMail@mail.example:465 VOCUC_MAIL_FROM=op04-sender@mail.example \
    VOCUC_TELEGRAM_TOKEN=7001:S3cretToken VOCUC_TELEGRAM_CHAT=-100700400700 VOCUC_TURNSTILE_SECRET=S3cretCaptcha \
    "VOCUC_COOKIE_KEY=$(hex)" "VOCUC_MFA_KEY=$(hex)" VOCUC_TURNSTILE_SITE_KEY=0x4OP04publicKey; } > "$T/new"
{ cat "$T/old" "$T/new"; echo VOCUC_MEDIA_DIR=/somewhere/else; } > "$T/all"   # the path is fixed: this line counts for nothing
{ cat "$T/old"; for v in $NEW; do echo "$v="; done; } > "$T/empty"
trap finish EXIT

config() {  # config ENV_FILE JSON_FILE: Compose must accept the file without a word
  compose "$1" config --format json > "$2" 2> "$T/warnings" || fail "Compose refuses the file: $(cat "$T/warnings")"
  [ ! -s "$T/warnings" ] || fail "Compose warns: $(cat "$T/warnings")"
}

name=each_setting_only_where_it_is_needed
config "$T/all" "$T/all.json"
python3 - "$T/all.json" "$T/new" "$MEDIA" << 'PY' || fail "see above"
import json, sys
services = json.load(open(sys.argv[1]))["services"]
value = dict(line.rstrip("\n").split("=", 1) for line in open(sys.argv[2]))
media = {"VOCUC_MEDIA_DIR": sys.argv[3]}
pick = lambda *names: {n: value[n] for n in names}
api = pick("VOCUC_COOKIE_KEY", "VOCUC_MFA_KEY", "VOCUC_TURNSTILE_SECRET")
worker = pick("VOCUC_SMTP_URL", "VOCUC_MAIL_FROM", "VOCUC_TELEGRAM_TOKEN", "VOCUC_TELEGRAM_CHAT")
want = {"api": api | media, "worker": worker | media, "migrate": api | worker | media,
        "web": pick("VOCUC_TURNSTILE_SITE_KEY"), "postgres": {}}
known, bad = {*value, *media}, []
if set(services) != set(want):
    bad.append(f"services: {sorted(services)}")
for name, service in services.items():
    got = {k: v for k, v in (service.get("environment") or {}).items() if k in known}
    for k in sorted(known):
        if got.get(k) != want.get(name, {}).get(k):
            bad.append(f"{name}: {k} is {'missing or wrong' if k in want.get(name, {}) else 'there, and must not be'}")
    # The value itself, under any name and in any place of the service.
    text = json.dumps(service)
    for k, v in value.items():
        if v in text and k not in want.get(name, {}):
            bad.append(f"{name}: holds the value of {k}")
print("\n".join(bad), end="\n" if bad else "")
sys.exit(bool(bad))
PY
ok

name=an_env_from_before_still_works
for file in old empty; do
  config "$T/$file" "$T/$file.json"
  python3 - "$T/$file.json" "$MEDIA" $NEW << 'PY' || fail "with the $file .env"
import json, sys
services, media, names = json.load(open(sys.argv[1]))["services"], sys.argv[2], sys.argv[3:]
bad = [f"{s}: {n} has a value" for s, d in services.items() for n in names if (d.get("environment") or {}).get(n)]
bad += [f"{s}: VOCUC_MEDIA_DIR is not {media}" for s in ("api", "worker", "migrate")
        if services[s]["environment"].get("VOCUC_MEDIA_DIR") != media]
print("\n".join(bad), end="\n" if bad else "")
sys.exit(bool(bad))
PY
done; ok

# ---- the example and the README --------------------------------------------------------------------------------
name=the_example_names_every_setting
for v in $NEW; do
  [ "$(grep -c "$v=" .env.full.example)" = 1 ] && grep -qx "$v=" .env.full.example || fail "$v= stands not exactly once, without a value"
done
if grep -q VOCUC_MEDIA_DIR= .env.full.example; then fail "VOCUC_MEDIA_DIR is fixed in compose.yml and no line of .env"; fi; ok

# Every ```sh block of the README, without its indentation; prints the only one with WORD and without OTHER.
block() {
  python3 - "$1" "${2:-}" << 'PY'
import re, sys, textwrap
word, other = sys.argv[1:]
text = open("deploy/README.md", encoding="utf-8").read()
blocks = [textwrap.dedent(b) for _, b in re.findall(r"^([ ]*)```sh\n(.*?)^\1```", text, re.M | re.S)]
found = [b for b in blocks if word in b and not (other and other in b)]
if len(found) != 1:
    sys.exit(f"deploy/README.md has {len(found)} sh blocks with {word}{' and without ' + other if other else ''}, not 1")
print(found[0], end="")
PY
}
mkdir "$T/bin"; printf '#!/bin/sh\n' > "$T/bin/nano"; chmod 755 "$T/bin/nano"   # the editor changes nothing here
copied() {  # copied HOME SCRIPT: as somebody pastes it into a shell
  (umask 022; env -i HOME="$1" PATH="$T/bin:$PATH" TERM=dumb bash -c "$2" < /dev/null > "$T/said" 2>&1)
}
home() { mkdir -p "$T/$1/vocuc/prod"; echo "$T/$1/vocuc/prod/.env"; }
last() { sed -n "s/^$2=//p" "$1" | tail -n 1; }

name=first_installation_makes_the_env
first="$(block .env.full.example)" || fail "no such block"; env="$(home first)"
copied "$T/first" "$first" || fail "the block ends with an error: $(cat "$T/said")"
[ "$(stat -c %a "$env")" = 600 ] || fail "mode $(stat -c %a "$env")"
filled=()
for v in $OLD_SECRETS VOCUC_COOKIE_KEY VOCUC_MFA_KEY; do
  [[ "$(last "$env" "$v")" =~ ^[0-9a-f]{64}$ ]] || fail "$v has no value of 64 hexadecimal digits"
  filled+=("$(last "$env" "$v")")
done
[ "$(printf '%s\n' "${filled[@]}" | sort -u | wc -l)" = 7 ] || fail "two secrets have the same value"
# Everything else is the example, line by line.
diff <(sed -E 's/^([A-Z_]+)=[0-9a-f]{64}$/\1=/' "$env") .env.full.example > "$T/diff" || fail "other lines were changed: $(cat "$T/diff")"
[ "$(grep -cE '=[0-9a-f]{64}$' "$env")" = 7 ] || fail "filled: $(sed -nE 's/^([A-Z_]+)=[0-9a-f]{64}$/\1/p' "$env" | paste -sd' ')"
cp "$env" "$T/kept"; copied "$T/first" "$first" || true
cmp -s "$env" "$T/kept" || fail "a second run replaced an existing .env"; ok

name=keys_for_a_site_that_runs
second="$(block VOCUC_COOKIE_KEY .env.full.example)" || fail "no such block"
given="$(hex)"
cat "$T/old" > "$T/case-plain"
printf '%s' "$(cat "$T/old")" > "$T/case-no-line-end"
cat "$T/empty" > "$T/case-empty-lines"
{ echo "VOCUC_COOKIE_KEY=$given"; cat "$T/old"; } > "$T/case-one-is-set"
{ cat "$T/old"; echo "VOCUC_MFA_KEY=\"$given\""; } > "$T/case-one-in-quotes"
{ cat "$T/old"; echo "# VOCUC_COOKIE_KEY=$given"; echo "OTHER_VOCUC_MFA_KEY=$given"; } > "$T/case-looks-set"
for case in plain no-line-end empty-lines one-is-set one-in-quotes looks-set; do
  env="$(home "$case")"; cat "$T/case-$case" > "$env"; chmod 600 "$env"
  copied "$T/$case" "cd /; $second" || fail "$case: the block ends with an error: $(cat "$T/said")"
  [ "$(stat -c %a "$env")" = 600 ] && [ ! -L "$env" ] || fail "$case: mode $(stat -c %a "$env")"
  # Compose is the judge of what counts, also when a name stands there twice.
  config "$env" "$T/case.json"
  read -r cookie mfa <<< "$(python3 -c 'import json, sys; e = json.load(open(sys.argv[1]))["services"]["api"]["environment"]; print(e.get("VOCUC_COOKIE_KEY") or "-", e.get("VOCUC_MFA_KEY") or "-")' "$T/case.json")"
  [[ "$cookie $mfa" =~ ^[0-9a-f]{64}\ [0-9a-f]{64}$ ]] || fail "$case: the api does not get two keys of 64 hexadecimal digits"
  [ "$cookie" != "$mfa" ] || fail "$case: both keys are the same"
  case "$case" in
    one-is-set) [ "$cookie" = "$given" ] || fail "$case: a key that was set is replaced" ;;
    one-in-quotes) [ "$mfa" = "$given" ] || fail "$case: a key that was set is replaced" ;;
    looks-set) [ "$cookie" != "$given" ] && [ "$mfa" != "$given" ] || fail "$case: a comment or another name counts as the key" ;;
  esac
  for v in $OLD_SECRETS WEB_PORT VOCUC_PUBLIC_ORIGIN; do [ "$(last "$env" "$v")" = "$(last "$T/old" "$v")" ] || fail "$case: $v was changed"; done
  if grep -qF -e "$cookie" -e "$mfa" "$T/said"; then fail "$case: a key is shown"; fi
  cp "$env" "$T/kept"; copied "$T/$case" "$second" || fail "$case: the second run ends with an error: $(cat "$T/said")"
  cmp -s "$env" "$T/kept" || fail "$case: the second run changed .env"
  if grep -qF -e "$cookie" -e "$mfa" "$T/said"; then fail "$case: the second run shows a key"; fi
done; ok

# ---- the real program ------------------------------------------------------------------------------------------
name=api_image
docker build -q -t vocuc-api:settings backend > "$T/said" 2>&1 || fail "$(tail -n 20 "$T/said")"
compose "$T/old" run --rm -T migrate migrate > "$T/said" 2>&1 < /dev/null || fail "migrate: $(tail -n 5 "$T/said")"; ok

check() { compose "$1" run --rm --no-deps -T migrate check ${2:+"$2"} > "$T/said" 2>&1 < /dev/null; }   # check ENV_FILE [--release]
silent() {  # no value of the env file, and no long part of one
  local v value
  for v in $OLD_SECRETS $NEW; do
    value="$(last "$1" "$v")"
    if [ -n "$value" ] && grep -qF -e "${value:0:24}" "$T/said"; then fail "the message shows the value of $v"; fi
  done
}
named() { grep -qE "(^|[^A-Z_])$1([^A-Z_]|\$)" "$T/said"; }   # named SETTING

name=check_accepts_what_is_right
for file in old empty all; do check "$T/$file" || fail "with the $file .env: $(tail -n 3 "$T/said")"; done
check "$T/all" --release || fail "--release with every setting: $(tail -n 3 "$T/said")"; ok

name=check_release_names_what_is_missing
if check "$T/old" --release; then fail "nothing is set, and it passes"; fi
for v in VOCUC_SMTP_URL VOCUC_MAIL_FROM VOCUC_TURNSTILE_SECRET VOCUC_COOKIE_KEY VOCUC_MFA_KEY; do named "$v" || fail "$v is not named: $(tail -n 3 "$T/said")"; done
if named VOCUC_MEDIA_DIR; then fail "VOCUC_MEDIA_DIR is always set"; fi; ok

name=check_finds_a_mistake_before_the_deploy
for pair in "VOCUC_SMTP_URL VOCUC_MAIL_FROM" "VOCUC_MAIL_FROM VOCUC_SMTP_URL" "VOCUC_TELEGRAM_TOKEN VOCUC_TELEGRAM_CHAT" "VOCUC_TELEGRAM_CHAT VOCUC_TELEGRAM_TOKEN"; do
  read -r there missing <<< "$pair"
  sed "s/^$missing=.*/$missing=/" "$T/all" > "$T/half"
  if check "$T/half"; then fail "$there without $missing passes"; fi
  named "$missing" || fail "$missing is not named: $(tail -n 3 "$T/said")"; silent "$T/half"
done
for key in VOCUC_COOKIE_KEY VOCUC_MFA_KEY; do
  sed -E "s/^($key=[0-9a-f]{63}).*/\1/" "$T/all" > "$T/short"
  if check "$T/short"; then fail "$key with 63 digits passes"; fi
  named "$key" || fail "$key is not named: $(tail -n 3 "$T/said")"; silent "$T/short"
done; ok
echo "settings ok"
