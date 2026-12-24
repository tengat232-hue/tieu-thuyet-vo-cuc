#!/usr/bin/env bash
# M0-22: checks a deployed site from outside. It only reads a handful of pages.
#   BASIC_AUTH=user:password smoke-deploy.sh https://<test site>
#   smoke-deploy.sh sites < list-of-urls     prints "<status> <url>"; run before and after a deploy, then compare
set -euo pipefail
code() { curl -sS -o /dev/null --max-time 15 -w '%{http_code}' "$@" || true; }

if [ "${1:-}" = sites ]; then
  while read -r url; do [ -z "$url" ] || echo "$(code "$url") $url"; done; exit 0
fi
base="${1:?usage: BASIC_AUTH=user:password smoke-deploy.sh <base-url> | smoke-deploy.sh sites}"; base="${base%/}"
tmp="$(mktemp -d)"; trap 'rm -rf "$tmp"' EXIT
(umask 077; printf 'user = "%s"\n' "${BASIC_AUTH:?}" > "$tmp/auth")   # not on the command line, where others can read it
failed=0
check() { if [ "$2" = "$3" ]; then echo "ok   $1"; else echo "FAIL $1: expected $3, got $2"; failed=1; fi; }
page() { curl -sS -K "$tmp/auth" --max-time 20 -D "$tmp/headers" -o "$tmp/body" -w '%{http_code}' "$1" || true; }

check basic_auth_401_without_password "$(code "$base/")" 401
check basic_auth_200_with_password "$(page "$base/")" 200
check noindex_present "$(grep -ic '^x-robots-tag:.*noindex' "$tmp/headers" || true)" 1
story="$(grep -oE '/truyen/[a-z0-9-]+"' "$tmp/body" | sed -n '1s/"//p' || true)"
check story_200 "$(page "$base${story:-/no-story-on-the-home-page}")" 200
chapter="$(grep -oE "${story:-none}/[a-z0-9-]+\"" "$tmp/body" | sed -n '1s/"//p' || true)"
check chapter_200 "$(page "$base${chapter:-/no-chapter-on-the-story-page}")" 200
check chapter_has_text "$(grep -c '<p id="p-' "$tmp/body" | sed 's/^[1-9].*/some/' || true)" some
check api_via_nginx_200 "$(page "$base/api/v1/stories${story#/truyen}")" 200
check revalidate_404_from_outside "$(code -K "$tmp/auth" -X POST "$base/api/revalidate")" 404
check robots_txt_open_and_closed_to_all "$(curl -sS --max-time 15 "$base/robots.txt" | grep -cx 'Disallow: /' || true)" 1
exit "$failed"
