#!/usr/bin/env bash
# More cases for the deploy agent, on the simulated engine of the acceptance test (M0-22):
#   bash deploy/agent/tests/more-cases.sh        as an ordinary user, never on a server
# It takes the engine and the helper functions from the acceptance test, up to its first case.
# shellcheck disable=SC1091,SC2012,SC2015,SC2016,SC2154  # sourced file; `fail` ends the script; the fake commands expand their variables themselves
set -euo pipefail
cd "$(dirname "$0")/../../.."
source /dev/stdin <<< "$(sed -e '/^cd "/d' -e '/^# ---- installation ---/,$d' scripts/tests/test-deploy-agent.sh)"

wrap() {  # wrap SCRIPT: runs before every engine call; $real is the simulated engine
  printf '#!/usr/bin/env bash\nreal=%q\n%s\nexec "$real" "$@"\n' "$tmp/vdocker" "$1" > "$HOME/vocuc/bin/vdocker"
}

reset a_mixture_is_repaired_without_the_network
installed; publish 1 1; keep one; deployed; publish 2 1; breaks "kill web web2"; refused
grep -q api2 "$FAKE/running" || fail "no mixture to repair"
breaks network; deployed; pinned 1; runs 1; runs_with one one; [ ! -e "$P/in-progress" ] || fail "still in progress"
breaks ""; deployed; pinned 2; runs 2
ok

reset containers_lost_before_the_release_starts_come_back
installed; publish 1 1; keep one; deployed; publish 2 1
wrap 'case "$*" in *" migrate check") sed -i "/^api /d; /^web /d" "$FAKE/running"; echo "check failed: network gone" >&2; exit 1 ;; esac'
refused; calls "up api api1,up web web1"; pinned 1; runs 1; runs_with one one
ok

reset a_migration_that_never_ends_is_removed
installed; publish 1 1; deployed; publish 2 2; sed -i 's/^STEP_TIMEOUT=.*/STEP_TIMEOUT=2/' "$P/agent.conf"
wrap 'case "$*" in *" migrate migrate") touch "$FAKE/tool"; exec sleep 60 ;; "rm -f vocuc-agent-tool") rm -f "$FAKE/tool"; exit 0 ;; rm*) echo "$*" >> "$FAKE/removed" ;; esac'
refused; pinned 1; runs 1; [ ! -e "$FAKE/tool" ] || fail "the migration still works in the database"
[ ! -e "$FAKE/removed" ] || fail "removed: $(cat "$FAKE/removed")"
ok

reset both_images_are_kept_by_their_digest
installed; publish 1 1; wrap 'case "$1" in pull) echo "${@: -1}" >> "$FAKE/pulled" ;; esac'; deployed
grep -qx "$API@sha256:api1" "$FAKE/pulled" && grep -qx "$WEB@sha256:web1" "$FAKE/pulled" || fail "pulled: $(cat "$FAKE/pulled")"
ok

reset the_shell_of_the_caller_changes_nothing
installed; publish 1 1
wrap 'env | grep -E "^(VOCUC_|COMPOSE_|WEB_PORT|DOCKER_HOST)" >> "$FAKE/seen"'
printf '#!/usr/bin/env bash\nenv | grep -E "^(COSIGN|SIGSTORE|TUF)_" >> "$FAKE/seen"\nexec %q "$@"\n' "$tmp/cosign" > "$HOME/vocuc/bin/cosign"
VOCUC_WEB_IMAGE=other/web:1 WEB_PORT=1 COMPOSE_PROJECT_NAME=other DOCKER_HOST=tcp://other COSIGN_INSECURE_IGNORE_TLOG=true \
  SIGSTORE_ROOT_FILE=/other TUF_ROOT=/other deployed
[ ! -s "$FAKE/seen" ] || fail "passed on: $(sort -u "$FAKE/seen")"
runs 1
ok

reset a_message_with_a_secret_is_withheld
installed; publish 1 1
wrap 'case "$*" in *" migrate check") echo "check failed: cannot connect with s3cret-app" >&2; exit 1 ;; esac'
refused; unleaked; grep -q "it holds a secret" "$tmp/out" || fail "does not say why"
wrap 'case "$*" in *" migrate check") echo "WARN[0000] The \"s3cret\" variable is not set" >&2; echo "check failed: no route" >&2; exit 1 ;; esac'
refused; unleaked; grep -q "check failed: no route" "$tmp/out" || fail "hides a harmless message"
ok

reset a_success_forgets_what_failed_before
installed; publish 1 1; keep good; deployed; echo "WEB_PORT=4001" >> "$P/.env"; keep second; breaks "up web"; refused; breaks ""
live good good; deploy || true; runs 1; echo "WEB_PORT=4002" >> "$P/.env"; deployed; live second second; deployed; runs_with second second
ok

reset clean_up_does_not_keep_a_release_somebody_left
installed; for i in 1 2 3 4 5 6; do publish $i 1; deployed; done; deployed --rollback; publish 7 1; deployed
[ "$(images_of "$API")" = api2,api3,api4,api5,api7 ] || fail "images: $(images_of "$API")"
ok

reset every_service_goes_back_also_if_one_fails
installed; publish 1 1; deployed; publish 2 1; breaks "up web web2" "up api api1"; refused
grep -q "^web .*web1" "$FAKE/running" || fail "web is still the broken release"
grep -q "manual action needed" "$tmp/out" || fail "does not ask for help"
ok

reset a_release_that_failed_in_a_rollback_is_not_chosen_again
installed; for i in 1 2 3; do publish $i 1; deployed; done; breaks "up web web2"; refused --rollback; runs 3
breaks ""; deployed --rollback; pinned 1; runs 1
ok

reset the_agent_conf_of_the_placeholder_is_refused
installed; publish 1 1
printf 'SERVICES="web"\nIMAGE_web=%s:main\nWAIT_TIMEOUT=120\n' "$WEB" > "$P/agent.conf"
refused; calls ""; grep -q "IMAGE_api" "$tmp/out" || fail "does not say what is missing"
install_agent || fail "install failed"; grep -q "TO DO: .*agent.conf" "$tmp/out" || fail "install.sh does not say it"
printf 'IMAGE_api="%s:main"  # comment\nIMAGE_web=%s:main\nWAIT_TIMEOUT=$(touch %s/executed)\n' "$API" "$WEB" "$tmp" > "$P/agent.conf"
cp "$tmp/vdocker" "$tmp/cosign" "$HOME/vocuc/bin/"; refused; [ ! -e "$tmp/executed" ] || fail "agent.conf was executed"
sed -i '/^WAIT/d' "$P/agent.conf"; deployed; runs 1
ok

reset wrong_arguments_and_links
installed; publish 1 1; refused --roll-back; refused --rollback now; calls ""
mv "$P/.env" "$P/other"; ln -s other "$P/.env"; refused; calls ""
ok

reset a_damaged_saved_copy_is_not_used
installed; publish 1 1; keep one; deployed; echo "WEB_PORT=1" >> "$P/saved/$(state VOCUC_ENV_SHA256).env"
deployed; grep -q "missing or damaged" "$tmp/out" || fail "silent"; runs 1; runs_with one one; [ "$(releases)" = rev1 ] || fail "history: $(releases)"
ok

reset dumps_made_by_hand_stay
installed; publish 1 1; deployed; echo mine > "$P/dumps/damaged-20260101T000000Z.dump"
for i in 2 3 4 5; do publish $i $i; deployed; sleep 1.1; done
[ -f "$P/dumps/damaged-20260101T000000Z.dump" ] && [ "$(ls "$P/dumps" | wc -l)" = 4 ] || fail "dumps: $(ls "$P/dumps")"
ok

reset a_missing_history_line_is_added_once
installed; publish 1 1; deployed; publish 2 1; deployed; sed -i '$d' "$P/history"; echo x > "$P/in-progress"
deployed; [ "$(releases)" = rev1,rev2 ] && [ ! -e "$P/in-progress" ] || fail "history: $(releases)"
ok

reset rollback_changes_nothing_when_it_cannot_work
installed; publish 1 1; deployed; echo "# two" >> "$P/compose.yml"; publish 2 1; deployed; cp "$P/state.env" "$tmp/state"
one="$(awk 'NR == 1 { print $5 }' "$P/history")"; mv "$P/saved/$one.yml" "$tmp/one.yml"
refused --rollback; calls ""; cmp -s "$tmp/state" "$P/state.env" && [ ! -s "$P/bad-releases" ] || fail "something changed"
mv "$tmp/one.yml" "$P/saved/$one.yml"; cp "$FAKE/images" "$tmp/images"; sed -i '/ web1 /d' "$FAKE/images"
refused --rollback; calls ""; [ ! -s "$P/bad-releases" ] || fail "something was marked"
cp "$tmp/images" "$FAKE/images"; deployed --rollback; runs 1
ok

reset uninstall_never_deletes_data
installed; publish 1 1; deployed
wrap 'case "$1" in compose) echo "$*" > "$FAKE/down"; exit 0 ;; esac'
bash "$agent/uninstall.sh" > "$tmp/out" 2>&1 || fail "uninstall failed"
[ "$(cat "$FAKE/down")" = "compose --project-name vocuc down" ] || fail "ran: $(cat "$FAKE/down")"
[ -f "$P/.env" ] && [ -f "$P/state.env" ] && [ ! -e "$HOME/vocuc/bin/vocuc-deploy" ] || fail "wrong files"
bash "$agent/uninstall.sh" --purge > "$tmp/out" 2>&1 || fail "purge failed"
[ "$(ls -A "$P")" = dumps ] && [ "$(ls "$P/dumps" | wc -l)" = 1 ] || fail "left: $(ls -A "$P")"
if bash "$agent/uninstall.sh" --all > "$tmp/out" 2>&1; then fail "unknown option accepted"; fi
ok

echo "more cases ok"
