#!/usr/bin/env bash
# Installs or updates the backup on the server, for the current user (M0-36). Never run as root.
# It starts and enables nothing, and never touches the public key, the backups or the ssh keys.
# The second machine is installed by hand: deploy/backup/README.md.
set -euo pipefail
die() { echo "install: $*" >&2; exit 1; }
[ "$(id -u)" -ne 0 ] || die "do not run as root; run it as the deploy user"

here="$(cd "$(dirname "$0")" && pwd)"
base="$HOME/vocuc"; units="$HOME/.config/systemd/user"
for f in vocuc-backup.sh vocuc-backup.service vocuc-backup.timer; do [ -f "$here/$f" ] || die "deploy/backup/$f is missing in this checkout"; done

put() {  # put MODE SOURCE TARGET: the target is the old file or the new one, never half of it
  install -m "$1" -- "$2" "$3.new"
  mv -f -- "$3.new" "$3"
}

install -d -m 700 "$base" "$base/bin" "$base/backup" "$base/backup/files"
install -d "$units"

# Hourly backups (OP-01)
install -d -m 700 "$base/backup/pitr"
for u in vocuc-backup-base vocuc-backup-wal; do for x in service timer; do
  [ -f "$here/$u.$x" ] || die "deploy/backup/$u.$x is missing in this checkout"
  put 644 "$here/$u.$x" "$units/$u.$x"
done; done

put 700 "$here/vocuc-backup.sh" "$base/bin/vocuc-backup"
put 644 "$here/vocuc-backup.service" "$units/vocuc-backup.service"
put 644 "$here/vocuc-backup.timer" "$units/vocuc-backup.timer"
# M0-37: sending to Telegram. Its settings are made by `vocuc-telegram setup`, never here.
for f in vocuc-telegram.py vocuc-telegram.service vocuc-telegram.timer; do [ -f "$here/$f" ] || die "deploy/backup/$f is missing in this checkout"; done
install -d -m 700 "$base/backup/telegram"
put 700 "$here/vocuc-telegram.py" "$base/bin/vocuc-telegram"
put 644 "$here/vocuc-telegram.service" "$units/vocuc-telegram.service"
put 644 "$here/vocuc-telegram.timer" "$units/vocuc-telegram.timer"

systemctl --user daemon-reload || die "the files are in place, but systemd did not read them: systemctl --user daemon-reload"

echo "installed; nothing was started"
[ -x "$base/bin/vdocker" ] || echo "TO DO: $base/bin/vdocker is missing: install the deploy agent first (deploy/README.md)"
[ -x "$base/bin/age" ] || echo "TO DO: age is not installed yet (deploy/backup/README.md, \"Server\")"
[ -s "$base/backup/recipient" ] || echo "TO DO: $base/backup/recipient, the public key, does not exist yet (deploy/backup/README.md, \"The key pair\")"
systemctl --user is-enabled --quiet vocuc-backup.timer 2> /dev/null \
  || echo "TO DO: after a first good run, turn on the daily backup: systemctl --user enable --now vocuc-backup.timer"
for u in vocuc-backup-base vocuc-backup-wal; do   # OP-01
  systemctl --user is-enabled --quiet "$u.timer" 2> /dev/null \
    || echo "TO DO: turn on the hourly backup (deploy/backup/README.md, \"Hourly backups\"): systemctl --user enable --now $u.timer"
done
if ! grep -qsF "$base/bin/vocuc-backup serve" "$HOME/.ssh/authorized_keys"; then
  echo "TO DO: the second machine may not collect yet. Its line in ~/.ssh/authorized_keys starts with:"
  echo "  restrict,command=\"$base/bin/vocuc-backup serve\" ssh-ed25519 …"
fi

if [ ! -f "$base/backup/telegram/settings" ]; then
  echo "Optional: send the backups to Telegram too (deploy/backup/README.md, \"Send to Telegram\")"
fi
