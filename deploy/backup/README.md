# Daily encrypted backup

Every day the server makes an encrypted copy of the database. A **second machine** of yours fetches it. If the server breaks, is lost or is taken over by an intruder, you lose about one day of stories at most.

All commands are for copying, in this order. `<…>` is a value that you fill in, without the signs `<` and `>`. Copy one grey block at a time, and wait until it has finished. Each step says what you should see. **If you see something else, stop there**; nothing before the last step starts by itself.

| I want to … | Section |
|---|---|
| set it up | [1. The key pair](#1-the-key-pair) to [5. First run](#5-first-run) |
| know if it works | [Is everything all right?](#is-everything-all-right) |
| test a backup, every three months | [Trial restore](#trial-restore) |
| start again on a new server | [Restore on a new server](#restore-on-a-new-server) |
| lose minutes instead of a day | [Hourly backups](#hourly-backups) |
| go back to a certain minute, or start again with the newest state | [Restore to a minute](#restore-to-a-minute) |
| get the backups in Telegram, with or without a second machine | [Send to Telegram](#send-to-telegram) |
| stop the second machine from collecting, or change a key | [Take a key back](#take-a-key-back) |

## The two keys

| Key | What it does | Where it is |
|---|---|---|
| **private key** | opens the backups | in your password manager, and one copy offline (on paper, or on a USB stick in a drawer). **Never on the server or the second machine for longer than one task** |
| public key | makes backups, cannot open them | on the server, `~/vocuc/backup/recipient`. Not secret |

**If you lose the private key, all backups become unreadable, for ever. Nobody can help then.** So keep both copies, and do the trial restore.

An intruder on the server can neither read the old backups nor delete those on the second machine. The ssh key of the second machine can list and fetch backups, and nothing else.

What is **not** in a backup: the passwords in `.env` (a new server gets new ones) and everything outside the database.

## 1. The key pair

**On the second machine**, as your own user, who may use `sudo`. It needs Linux with systemd, and 5 GB more free disk space than the backups take.

Before you start here, and later before each block with `sudo` if some minutes have passed, run `sudo -v` and enter your password. Otherwise the question for the password swallows the rest of the block.

1. Install [`age`](https://github.com/FiloSottile/age), the program that encrypts:

   ```sh
   (
     set -e
     cd "$(mktemp -d)"
     case "$(uname -m)" in
       x86_64)  file=age-v1.4.0-linux-amd64.tar.gz; sum=63d2f666efd5456eff86c956449ecb322f2b6eb6c5a5af4714ebb318650867cd ;;
       aarch64) file=age-v1.4.0-linux-arm64.tar.gz; sum=2d6f8a8c3eb30f365103993601a71fce71e57eeccf6a4c43c42192f899eab436 ;;
     esac
     curl -fLO "https://github.com/FiloSottile/age/releases/download/v1.4.0/$file"
     echo "$sum  $file" | sha256sum -c -
     tar xzf "$file"
     sudo install -m 755 age/age age/age-keygen /usr/local/bin/
   )
   age --version
   ```

   You see `…tar.gz: OK` and `v1.4.0`.

2. Make the key pair. `/dev/shm` is a folder in the memory, not on the disk:

   ```sh
   (umask 077; age-keygen -o /dev/shm/vocuc-key && age-keygen -y /dev/shm/vocuc-key > ~/vocuc-recipient)
   cat /dev/shm/vocuc-key
   ```

   You see three lines. The last one starts with `AGE-SECRET-KEY-`: that is the private key.

3. Save all three lines in your password manager. Make the offline copy too.

4. Check the saved copy. Copy the three lines **from the password manager**, run this, paste, then press Enter and Ctrl+D:

   ```sh
   (umask 077; cat > /dev/shm/vocuc-key-check)
   ```

   Then compare:

   ```sh
   age-keygen -y /dev/shm/vocuc-key-check | cmp - ~/vocuc-recipient && echo "the saved key is right"
   ```

   Go on **only** after `the saved key is right`.

5. Delete the private key from this machine, and show the public key:

   ```sh
   rm /dev/shm/vocuc-key /dev/shm/vocuc-key-check
   cat ~/vocuc-recipient; sha256sum < ~/vocuc-recipient
   ```

   You see one very long line (about 1,960 signs) that starts with `age1`, and a checksum. Keep this window open for the next step.

## 2. The server

**On the server**, as the deploy user (the user that runs the site, not root), in a checkout of this repository.

1. Install the backup program. This starts nothing:

   ```sh
   deploy/backup/install.sh
   ```

   You see `installed; nothing was started`, and a list of what is still to do. The next steps do it.

2. Install `age`:

   ```sh
   (
     set -e
     cd "$(mktemp -d)"
     case "$(uname -m)" in
       x86_64)  file=age-v1.4.0-linux-amd64.tar.gz; sum=63d2f666efd5456eff86c956449ecb322f2b6eb6c5a5af4714ebb318650867cd ;;
       aarch64) file=age-v1.4.0-linux-arm64.tar.gz; sum=2d6f8a8c3eb30f365103993601a71fce71e57eeccf6a4c43c42192f899eab436 ;;
     esac
     curl -fLO "https://github.com/FiloSottile/age/releases/download/v1.4.0/$file"
     echo "$sum  $file" | sha256sum -c -
     tar xzf "$file"
     install -m 700 age/age ~/vocuc/bin/age
   )
   ~/vocuc/bin/age --version
   ```

   You see `…tar.gz: OK` and `v1.4.0`.

3. Put the **public** key there. Run this, paste the long line that starts with `age1`, then press Enter and Ctrl+D:

   ```sh
   cat > ~/vocuc/backup/recipient
   ```

   Then show its checksum:

   ```sh
   sha256sum < ~/vocuc/backup/recipient
   ```

   You see the same checksum as in step 1.5. If not, do this step again.

4. Make the first backup:

   ```sh
   ~/vocuc/bin/vocuc-backup
   ls -l ~/vocuc/backup/files
   ```

   You see `backup vocuc-….dump.age, … bytes`, and the file.

5. Show the key by which the second machine will recognise this server:

   ```sh
   echo "<server> $(cut -d' ' -f1,2 /etc/ssh/ssh_host_ed25519_key.pub)"
   ```

   `<server>` is the name or address of the server, as the second machine reaches it. If ssh uses another port than 22, write `[<server>]:<port>` instead of `<server>`. You see one line with `ssh-ed25519`. You need it in step 3.3.

## 3. The second machine

**On the second machine**, as your own user. First get the files of this repository:

```sh
git clone https://github.com/tengat232-hue/tieu-thuyet-vo-cuc && cd tieu-thuyet-vo-cuc
```

1. Make a user without a login, a folder for the settings, and the program:

   ```sh
   sudo useradd --system --user-group --no-create-home --home-dir /var/lib/vocuc-fetch --shell /usr/sbin/nologin vocuc-fetch
   sudo install -d -m 750 -o root -g vocuc-fetch /etc/vocuc-fetch
   sudo install -m 755 deploy/backup/vocuc-fetch.sh /usr/local/bin/vocuc-fetch
   sudo install -m 644 deploy/backup/vocuc-fetch.service deploy/backup/vocuc-fetch.timer /etc/systemd/system/
   sudo systemctl daemon-reload
   ```

   You see nothing. That is right.

2. Make the ssh key of this machine, and show its public part:

   ```sh
   sudo ssh-keygen -q -t ed25519 -N '' -C vocuc-fetch -f /etc/vocuc-fetch/key
   sudo chown vocuc-fetch: /etc/vocuc-fetch/key && sudo chmod 400 /etc/vocuc-fetch/key
   sudo cat /etc/vocuc-fetch/key.pub
   ```

   You see one line: `ssh-ed25519 … vocuc-fetch`. You need it in step 4.

3. Tell this machine which server is the right one. Run this, paste the line of step 2.5, then press Enter and Ctrl+D:

   ```sh
   sudo tee /etc/vocuc-fetch/known_hosts
   ```

4. Write the settings. Fill in the first two lines before you copy; `<user>` is the deploy user of the server, `<server>` exactly as in step 2.5 (without brackets and port):

   ```sh
   sudo tee /etc/vocuc-fetch/settings << 'END'
   VOCUC_FETCH_FROM=<user>@<server>
   VOCUC_FETCH_PORT=22
   VOCUC_FETCH_KEY=/etc/vocuc-fetch/key
   VOCUC_FETCH_KNOWN_HOSTS=/etc/vocuc-fetch/known_hosts
   VOCUC_FETCH_DIR=/var/lib/vocuc-fetch
   END
   ```

   If your terminal keeps waiting, type `END` alone at the start of a line and press Enter.

The backups go to `/var/lib/vocuc-fetch`. For a folder on another disk: make it, `sudo chown vocuc-fetch: <folder>`, change `VOCUC_FETCH_DIR`, and allow the folder with `sudo systemctl edit vocuc-fetch.service`, where you write the two lines `[Service]` and `ReadWritePaths=<folder>`. A folder below `/home` does not work.

## 4. Allow the second machine to collect

**On the server**, as the deploy user. Put the line of step 3.2 in place of `<line of step 3.2>`. Stay logged in until you have seen in a second window that your own login still works.

```sh
(
  umask 077; mkdir -p ~/.ssh; touch ~/.ssh/authorized_keys
  [ -z "$(tail -c 1 ~/.ssh/authorized_keys)" ] || echo >> ~/.ssh/authorized_keys
  echo "restrict,command=\"$HOME/vocuc/bin/vocuc-backup serve\" <line of step 3.2>" >> ~/.ssh/authorized_keys
)
tail -n 1 ~/.ssh/authorized_keys
```

You see one line that starts with `restrict,command="/…/vocuc/bin/vocuc-backup serve" ssh-ed25519`. **The part before `ssh-ed25519` matters:** without it this key could do everything on the server.

Now test that. **On the second machine**, this asks for something that is not allowed:

```sh
sudo -u vocuc-fetch ssh -F /dev/null -i /etc/vocuc-fetch/key -p 22 -o UserKnownHostsFile=/etc/vocuc-fetch/known_hosts -o StrictHostKeyChecking=yes <user>@<server> id; echo "exit $?"
```

You see `vocuc-backup: only 'list', 'list-wal' and 'get <name>'` and `exit 2`. If you see `uid=…`, the line is wrong: delete it at once, and do this step again.

## 5. First run

1. **On the second machine**, collect the first backup:

   ```sh
   sudo systemctl start vocuc-fetch.service; echo "exit $?"
   sudo journalctl -u vocuc-fetch.service -n 20 --no-pager
   sudo ls -l /var/lib/vocuc-fetch
   ```

   You see `exit 0`, `stored vocuc-…`, `all good: 1 backups stored, 1 of them new`, and the file.

2. **On the server**, look at both sides:

   ```sh
   ~/vocuc/bin/vocuc-backup status; echo "exit $?"
   ```

   You see two lines that end with `ok`, and `exit 0`.

3. Do the [trial restore](#trial-restore) now. A backup that nobody has opened is only a hope.

4. Turn on both timers. From here on it works by itself: a backup every day at 19:30 UTC, a collection every 6 hours. What was missed while a machine was off is done when it is on again.

   ```sh
   systemctl --user enable --now vocuc-backup.timer      # on the server, as the deploy user
   sudo systemctl enable --now vocuc-fetch.timer         # on the second machine
   ```

   To see the next times: `systemctl --user list-timers vocuc-backup.timer` and `systemctl list-timers vocuc-fetch.timer`.

## Is everything all right?

Nothing sends you a message yet (that comes with OP-02). So look once a week, **on the second machine**:

```sh
systemctl --failed
sudo journalctl -u vocuc-fetch.service -n 20 --no-pager
```

Good: `vocuc-fetch.service` is **not** in the first list, and the last line of the second is `all good: …`. A failed unit stays in the list until a later run is good. After you have solved the problem, start a run by hand: `sudo systemctl start vocuc-fetch.service`.

| The log of the second machine says | What it means, and what to do |
|---|---|
| `the server gave no complete list (exit 255…)` | No connection. The server or the network is down, or the ssh key is not allowed. The line `from ssh:` above it says more. |
| `from ssh: Host key verification failed` | Another machine answers in place of the server. If you have **not** set up the server again, this can be an attack: do not change `known_hosts`, and look for the reason. |
| `the newest stored backup is … hours old, more than 48`, or `no backup is stored …` | The server makes no backups. Look at `status` on the server. |
| `… is not the encrypted file that the server announced`, `its date is after today`, `… lines of the list are not …` | A damaged file, a wrong clock, **or somebody has changed something on the server.** If it comes again, treat the server as taken over. |
| `… must stay free` | The disk is nearly full. Make room; 5 GB always stay free. |
| `exit 124` | The server was too slow. If it comes again, look at the server and the network. |
| `another run is working` | Two runs at the same time. Nothing to do. |

**On the server:**

```sh
~/vocuc/bin/vocuc-backup status; echo "exit $?"
tail -n 20 ~/vocuc/backup/backup.log
```

| `status` says | What it means, and what to do |
|---|---|
| both lines end with `ok`, `exit 0` | all good |
| `newest backup: PROBLEM …` | No backup for more than 26 hours. The reason is in `backup.log`. Then try `~/vocuc/bin/vocuc-backup` by hand. |
| `last collection: PROBLEM …` | The second machine has fetched nothing for more than 48 hours. Is it on? Look at its log. |

| `backup.log` says, after `no backup was made:` | What to do |
|---|---|
| `… is not installed`, `… is missing`, `… must hold one public key`, `age does not accept the key` | Do step 2.2 or 2.3 again. The public key is in the password manager, in the line `# public key:`. |
| `the database does not answer` | Is the site running? `~/vocuc/bin/vdocker ps` |
| `the dump failed, was cut off, or was not encrypted` | The line above says which part. Look at the free disk space with `df -h ~`. If it comes again, the database can be damaged: get help before you change anything. |

**What is kept.** On the server: the 14 newest backups. On the second machine, which takes one backup a day (a second one made by hand on the same day stays on the server only): all of the last 14 days, the first one of each of the last 8 weeks, and the first one of each of the last 12 months. The second machine deletes only in a run that has stored something new.

## Trial restore

**Every three months**, and after each change here. Put it in your calendar. It runs **on the second machine**, in a throwaway database without a network. **It never touches the live database or the server.** It needs Docker there, and more free memory than the database is big, because nothing unencrypted goes to the disk. Run `sudo -v` first, and enter your password.

1. Put the private key into the memory. Copy it from the password manager, run this, paste, then press Enter and Ctrl+D. Use the **offline copy** every second time, so that you know it works too.

   ```sh
   (umask 077; cat > /dev/shm/vocuc-key)
   ```

2. Start an empty throwaway database:

   ```sh
   sudo docker run -d --rm --name vocuc-trial --network none --shm-size 128m --tmpfs /var/lib/postgresql -e POSTGRES_PASSWORD=trial -e POSTGRES_DB=vocuc postgres:18
   sleep 20; sudo docker exec vocuc-trial pg_isready -h 127.0.0.1 -U postgres -d vocuc
   ```

   You see `accepting connections`. If not, wait and repeat the second line.

3. Restore the newest backup into it:

   ```sh
   file="$(sudo ls /var/lib/vocuc-fetch | grep '^vocuc-.*\.dump\.age$' | tail -n 1)"; echo "$file"
   sudo cat "/var/lib/vocuc-fetch/$file" | age -d -i /dev/shm/vocuc-key | sudo docker exec -i vocuc-trial pg_restore -U postgres -d vocuc --no-owner --no-privileges --exit-on-error --single-transaction; echo "exit ${PIPESTATUS[*]}"
   ```

   You see the name of the newest file, and `exit 0 0 0`.

4. Look inside:

   ```sh
   sudo docker exec vocuc-trial psql -U postgres -d vocuc -c 'select (select count(*) from catalog.stories) as stories, (select count(*) from catalog.chapters) as chapters'
   sudo docker exec vocuc-trial psql -U postgres -d vocuc -c 'select title, updated_at from catalog.stories order by updated_at desc limit 5'
   ```

   The numbers and the newest stories fit the website, as it was at the time in the file name (UTC).

5. Clean up, also if a step failed:

   ```sh
   sudo docker rm -f vocuc-trial; rm /dev/shm/vocuc-key; ls /dev/shm
   ```

   `vocuc-key` is no longer in the list.

## Restore on a new server

For the day when the old server is gone. You need the second machine, the private key, and a new server.

1. **Set up the new server** with [First installation](../README.md#first-installation), up to and including the first deploy. It gets new passwords, and an empty site. Then do step 2.2 above on it: it needs `age`.

2. **Choose the backup, on the second machine.** Normally the newest one. If an intruder was on the old server, take one from before that day.

   ```sh
   sudo ls -l /var/lib/vocuc-fetch
   sudo install -m 600 -o "$USER" "/var/lib/vocuc-fetch/<file>" ~/
   ```

3. **Copy it to the new server.** The file is encrypted, so the way does not matter. For example, on the computer from which you log in to both machines:

   ```sh
   scp -3 "<you>@<second machine>:<file>" "<user>@<new server>:"
   ```

4. **On the new server, stop the site and empty the database.** The first command stops the site. Then do [Empty the database](../README.md#empty-the-database): the backup can come from an older version, and must not be mixed with the new tables.

   ```sh
   ~/vocuc/bin/vdocker stop vocuc-web-1 vocuc-worker-1 vocuc-api-1
   ```

5. **Put the private key into the memory of the new server.** Never do this on a server that an intruder may still use. Run this, paste, then press Enter and Ctrl+D:

   ```sh
   (umask 077; cat > /dev/shm/vocuc-key)
   ```

6. **Restore.** It succeeds completely, or changes nothing:

   ```sh
   ~/vocuc/bin/age -d -i /dev/shm/vocuc-key ~/<file> | ~/vocuc/bin/vdocker exec -i vocuc-postgres-1 pg_restore -U postgres -d vocuc --clean --if-exists --exit-on-error --single-transaction; echo "exit ${PIPESTATUS[*]}"
   rm /dev/shm/vocuc-key
   ```

   Go on only after `exit 0 0`. Otherwise read the message, and do steps 5 and 6 again.

7. **Start the site.** This also brings an older backup up to the installed version:

   ```sh
   systemctl --user start vocuc-deploy.service; echo "exit $?"
   curl -s http://127.0.0.1:8080/ready; echo
   ```

   Open one chapter in the browser.

8. **Turn the backup on again:** steps 2 and 4 above on the new server, step 3.3 (the new server has another host key) and `VOCUC_FETCH_FROM` on the second machine, then step 5. Use the same public key. If the old server was taken over, make a [new key pair](#take-a-key-back).

## Hourly backups

The daily backup above stays as it is: any later PostgreSQL can read it, and it is the second way back. This part adds the changes in between (OP-01): once a day a **base backup**, a copy of the whole database, and all the time the **WAL**, the journal of every change. From both the database can be restored to any minute of the last 7 days.

**You lose less than 20 minutes** if the server is gone: a WAL file is closed after 10 minutes at the latest, encrypted within 1 minute, and collected within 5. This holds only while the second machine is on. Every minute it is off is added.

| Where | What is kept |
|---|---|
| server, `~/vocuc/backup/pitr` | 3 days, collected or not, and always the newest base |
| second machine, `/var/lib/vocuc-fetch/pitr` | the 7 newest bases and all WAL since the oldest of them; the first base of each of the last 4 weeks and of the last 3 months. It takes one base for each day (UTC), and deletes only after it has stored a new one |

The keys, the ssh key and the settings are those of the daily backup. **That one must work first** (steps 1 to 5 above).

**Only Telegram, no second machine?** [Telegram](#send-to-telegram) gets the daily backup only, never the files of this part. So if the server is gone, you still lose up to about one day. But PostgreSQL writes the WAL in any case, and without step 3 below it fills the disk: do steps 1 to 3, and leave out 4 to 6. `vocuc-backup wal-status` then always says `last WAL collection: PROBLEM`; look only at its other two lines.

### Turn it on

1. **On the server**, as the deploy user, in the new checkout. This starts nothing:

   ```sh
   deploy/backup/install.sh
   ```

2. **PostgreSQL must write its WAL to the folder `archive`.** Check it:

   ```sh
   ~/vocuc/bin/vdocker exec vocuc-postgres-1 psql -U postgres -Atc 'show archive_mode'
   ```

   If you see `off`, run `deploy/agent/install.sh`, and then `~/vocuc/bin/vdocker restart vocuc-postgres-1` (some seconds without the site). Then check again: you see `on`.

   **Do the next step at once.** From now on up to 2.3 GB a day wait in the database volume until they are encrypted.

3. Encrypt what is waiting, make the first base, and turn on both timers:

   ```sh
   ~/vocuc/bin/vocuc-backup wal; echo "exit $?"
   ~/vocuc/bin/vocuc-backup base; echo "exit $?"
   systemctl --user enable --now vocuc-backup-wal.timer vocuc-backup-base.timer
   ls -l ~/vocuc/backup/pitr
   ```

   You see `exit 0` twice, a line `base base-….tar.zst.age, … bytes`, and the files.

4. **On the second machine**, as your own user, in the new checkout:

   ```sh
   sudo install -m 755 deploy/backup/vocuc-fetch.sh /usr/local/bin/vocuc-fetch
   sudo install -m 644 deploy/backup/vocuc-fetch-wal.service deploy/backup/vocuc-fetch-wal.timer /etc/systemd/system/
   sudo systemctl daemon-reload
   sudo systemctl start vocuc-fetch-wal.service; echo "exit $?"
   sudo journalctl -u vocuc-fetch-wal.service -n 20 --no-pager
   ```

   You see `exit 0` and `all good: 1 base backups and … WAL segments stored`. If you use a folder on another disk, allow it for `vocuc-fetch-wal.service` too (end of step 3 above). To run it by hand is `vocuc-fetch wal`, with the same settings.

5. Turn on the timer there: `sudo systemctl enable --now vocuc-fetch-wal.timer`

6. **On the server:** `~/vocuc/bin/vocuc-backup wal-status; echo "exit $?"`. You see three lines that end with `ok`, and `exit 0`.

**Turn it off again:** `systemctl --user disable --now vocuc-backup-wal.timer vocuc-backup-base.timer` on the server and `sudo systemctl disable --now vocuc-fetch-wal.timer` on the second machine. Then also stop the archiving, or the waiting files fill the disk: run `deploy/agent/install.sh` from a checkout before OP-01, restart the database as in step 2, and check that you see `off`. The daily backup does not change.

### Is it all right?

`vocuc-backup wal-status` on the server, and `sudo journalctl -u vocuc-fetch-wal.service -n 20 --no-pager` on the second machine.

| It says | What it means, and what to do |
|---|---|
| `newest base: PROBLEM` | No base for more than 26 hours. The reason is in `backup.log`. Try `vocuc-backup base` by hand. |
| `last WAL collection: PROBLEM` | The second machine has not asked for 30 minutes, or did not take all files. Is it on? Look at its log. |
| `waiting WAL: … PROBLEM` | 1 GB or more waits, because nothing encrypts it or PostgreSQL cannot archive. Nothing is lost yet, but the disk fills. Try `vocuc-backup wal` by hand; `df -h ~`; `~/vocuc/bin/vdocker logs --tail 50 vocuc-postgres-1`. |
| `wal: … exists with another content` | Two databases with the same past have written the same file. It stays in the folder `archive`, and nothing old is deleted until it is gone. Get help. |
| second machine: `WAL segment … is missing` | The time that the line names cannot be restored; every other time can. It happens when the second machine was off for more than 3 days. The message stays until the bases from before are no longer among the 7. **If the machine was on, look for the reason.** |
| second machine: `… has another content on the server than here` | The stored file stays. After a crash of the server this can happen once; otherwise somebody has changed files on the server. |

## Restore to a minute

For the day when the server is gone, or when somebody has deleted something by mistake. `restore.sh` puts the new database in the place of the one in the container `vocuc-postgres-1`. It is made for a **new server with an empty site**. Before it replaces anything, it opens and checks every file and starts the restored database beside the running one. If anything is wrong, it says what, ends with exit 1, and nothing has changed.

1. **Set up the new server** with [First installation](../README.md#first-installation), up to and including the first deploy, then steps 1 and 2 of [The server](#2-the-server) above. It needs free space for twice the database and its WAL.

2. **Copy the folder from the second machine.** Everything in it is encrypted, so the way does not matter. For example, on the second machine:

   ```sh
   sudo tar c -C /var/lib/vocuc-fetch pitr | ssh <user>@<new server> 'tar x -C ~ --no-same-permissions'
   ```

3. **On the new server, stop the site**, but not the database:

   ```sh
   ~/vocuc/bin/vdocker stop vocuc-web-1 vocuc-worker-1 vocuc-api-1
   ```

4. **Put the private key into the memory.** Never do this on a server that an intruder may still use. Run this, paste, then press Enter and Ctrl+D:

   ```sh
   (umask 077; cat > /dev/shm/vocuc-key)
   ```

5. **Restore**, in the checkout of this repository. Without `--until` you get everything that was collected:

   ```sh
   VOCUC_RESTORE_KEY=/dev/shm/vocuc-key deploy/backup/restore.sh ~/pitr; echo "exit $?"
   ```

   Or the state at a certain moment, for example one minute before a mistake. The time is **UTC**, in exactly this form:

   ```sh
   VOCUC_RESTORE_KEY=/dev/shm/vocuc-key deploy/backup/restore.sh ~/pitr --until 2026-01-31T18:00:00Z; echo "exit $?"
   ```

   Go on only after `exit 0`. It says up to when the changes are restored. For another try, or another time, run it again.

   For a weekly or monthly base there is no WAL. Give exactly the time in its name: `base-…-20260105T200012Z-….tar.zst.age` is `--until 2026-01-05T20:00:12Z`.

6. Delete the key: `rm /dev/shm/vocuc-key; ls /dev/shm`

7. **Start the site.** This also brings an older database up to the installed version:

   ```sh
   systemctl --user start vocuc-deploy.service; echo "exit $?"
   curl -s http://127.0.0.1:8080/ready; echo
   ```

   Open one chapter in the browser. The passwords are those of the new server.

8. Do [Accounts that exist again](#accounts-that-exist-again).

9. **Turn the backups on again:** step 8 of [Restore on a new server](#restore-on-a-new-server), then [Turn it on](#turn-it-on). The new files go into the same folder on the second machine. It takes one base for each day, so if it already has one of today, the first new one follows tomorrow; until then a restore starts from the base before, which works too.

10. When everything is right, delete the database that was replaced. The last lines of `restore.sh` show the command.

**The way back:** as long as step 10 is not done, the replaced database is still there. Put the time from the message in place of `<time>`. The restored database then lies in the folder `undone`:

```sh
~/vocuc/bin/vdocker stop vocuc-web-1 vocuc-worker-1 vocuc-api-1 vocuc-postgres-1
image="$(~/vocuc/bin/vdocker inspect -f '{{.Config.Image}}' vocuc-postgres-1)"
~/vocuc/bin/vdocker run --rm --network none --user 999:999 --volumes-from vocuc-postgres-1 --entrypoint sh "$image" -c \
  'cd /var/lib/postgresql && test -d replaced-<time>/data && mkdir undone && mv 18/docker undone/data && mv replaced-<time>/data 18/docker'
~/vocuc/bin/vdocker start vocuc-postgres-1
```

### Accounts that exist again

After a restore to an earlier moment, accounts that were deleted since then **exist again**. Their owners have asked for the deletion, so delete them again before the site opens to readers. `restore.sh` prints the time: `accounts deleted after … exist again`.

1. After `--until`: find them by comparing with the complete state. Run `restore.sh` first without `--until`, and write down the accounts:

   ```sh
   ~/vocuc/bin/vdocker exec vocuc-postgres-1 psql -U postgres -d vocuc -Atc 'select id from identity.users order by id' > ~/accounts-complete
   ```

   Then run `restore.sh` with `--until`, do the same into `~/accounts-restored`, and compare. Each line that you see is an account that exists again:

   ```sh
   LC_ALL=C comm -13 <(LC_ALL=C sort ~/accounts-complete) <(LC_ALL=C sort ~/accounts-restored)
   ```

2. Also after a restore without `--until`: go through the requests for deletion (e-mail) since the time that `restore.sh` printed.
3. Delete each of these accounts **in the way in which the site deletes accounts**, never only its line in the database. Then `rm ~/accounts-complete ~/accounts-restored`.

As long as the site has no accounts, there is no table `identity.users`, and nothing to do here.

## Send to Telegram

A bot of yours sends every new backup into a private Telegram channel. This works alone, or together with a second machine. The files are encrypted: whoever reads the channel cannot open them without the private key, which is never on the server and **must never be in Telegram either**.

| What happens | Are you protected? |
|---|---|
| The disk or the whole server is lost | yes; at most about one day is missing |
| Somebody reads the channel | yes, the files are encrypted |
| An intruder on the server | **only in part.** He can take the token of the bot, delete messages of the last 48 hours, and perhaps exchange older files. Against that: the [monthly forward](#once-a-month) |
| You lose your Telegram account | no. Turn on two-step verification in Telegram, under Settings, Privacy and Security |

**Without a second machine**, do step 1 above on any Linux computer of yours, then step 2 without 2.5, then go on here. You do not need steps 3 to 5.

### Set it up

1. **Make the bot.** In Telegram, open the chat with `@BotFather` (it has a blue check mark). Send `/newbot`, then a name, then a user name that ends with `bot`. BotFather answers with the **token**, a long line like `<digits>:<letters>`. Whoever has it controls the bot, so give it to nobody. Use this bot for nothing else, and never take the bot of another program.

2. **Make the channel.** New Channel, any name, no subscribers, **Private Channel**.

3. **Make the bot an administrator of the channel.** In the channel: Administrators, Add Administrator, search for the user name of the bot. Switch on **only "Post Messages"**, and switch everything else off: above all editing and deleting messages of others, adding subscribers, and adding administrators.

4. **On the server**, as the deploy user, in a checkout of this repository. The first command starts nothing; the second one asks for the token, which you do not see while you paste it:

   ```sh
   deploy/backup/install.sh
   ```

   ```sh
   ~/vocuc/bin/vocuc-telegram setup
   ```

   It shows a word like `vocuc-a1b2c3d4`. Write this word into the channel, as a message of its own. You see `all good: …`, and a test message in the channel. If you see something else, it says what to change; then run it again.

5. Send what is there now, up to 14 backups:

   ```sh
   ~/vocuc/bin/vocuc-telegram; echo "exit $?"
   ~/vocuc/bin/vocuc-backup status; echo "exit $?"
   ```

   You see one line `sent vocuc-…` for each backup, then two lines that end with `ok`, and `exit 0` twice. The program has downloaded each file again and compared it.

6. Do a [trial restore](#trial-restore) with a [file from the chat](#restore-from-a-file-of-the-chat).

7. Turn it on. It looks every hour for a new backup:

   ```sh
   systemctl --user enable --now vocuc-telegram.timer
   ```

### What arrives every day

- **One new backup, without a sound**, soon after 19:45 UTC (02:45 in Vietnam). Up to 19 MB it is one file. A larger one comes in parts, `vocuc-….dump.age.01-of-03` and so on; you need all of them.
- **A message with a sound, "Sao lưu KHÔNG thành công"**, if nothing new has arrived for 30 hours; at most one a day. Look at the [table below](#if-something-is-wrong).
- **If the whole server is dead, no message comes.** You only notice that the daily file is missing. So look into the channel now and then.
- The same file twice does no harm: a run was interrupted, and the next one sent all of it again.

**From 10 parts a day on** (about 180 MB), it is time for real storage or a second machine. More than 50 parts (950 MB) are not sent at all.

`vocuc-backup status` shows the copy in Telegram as "last collection". If you also have a second machine, the line shows only the last one of the two; so look at the log of the second machine as before.

### Once a month

**Forward the newest backup, with all its parts, to "Saved Messages"**, and do it before every larger change too. The forwarded copy is yours: neither the bot nor an intruder with its token can change it. Put it in your calendar.

### Restore from a file of the chat

1. Download the file, or all parts of it, on a Linux computer into an empty folder. If an intruder was on the server, take a file from "Saved Messages" from before that day.

2. Only if it came in parts, join them:

   ```sh
   ls vocuc-*-of-*
   cat <name>.dump.age.*-of-* > <name>.dump.age
   ```

   `ls` must show every part exactly once, from `01` to the last one, for one backup only.

3. Compare the checksum:

   ```sh
   sha256sum <name>.dump.age
   ```

   You see the same signs as after `SHA-256 của cả tệp` below the file in the chat.

4. **For a new server:** do [Restore on a new server](#restore-on-a-new-server), but instead of its step 2 use this file, and copy it to the new server in step 3. In step 8 there, do step 2 above and then "Set it up" from step 4 on, instead of the steps for the second machine.

   **For a trial:** do the [trial restore](#trial-restore) on this computer, but in its step 3 run this:

   ```sh
   age -d -i /dev/shm/vocuc-key <name>.dump.age | sudo docker exec -i vocuc-trial pg_restore -U postgres -d vocuc --no-owner --no-privileges --exit-on-error --single-transaction; echo "exit ${PIPESTATUS[*]}"
   ```

   You see `exit 0 0`.

### If something is wrong

```sh
~/vocuc/bin/vocuc-telegram check; echo "exit $?"
~/vocuc/bin/vocuc-backup status
journalctl --user -u vocuc-telegram.service -n 20 --no-pager
```

| It says | What it means, and what to do |
|---|---|
| `all good`, but no file arrives | `status` says whether there is a new backup at all. Is the timer on? `systemctl --user list-timers` |
| `there are no settings yet`, `The token is wrong, or no longer valid` | Run `~/vocuc/bin/vocuc-telegram setup`. |
| `The bot cannot post in the channel` | Do step 3 of "Set it up" again, then `check`. If the channel is gone, make a new one and run `setup`. |
| `the bot has too many rights`, `the channel is public` | Change it in the settings of the channel, then `check`. |
| `Telegram cannot be reached`, `too many requests` | The next run, within an hour, tries again. |
| `this file is NOT encrypted` | Somebody has put a file into `~/vocuc/backup/files` that `vocuc-backup` did not make. Find out who. It was not sent. |
| `… is damaged in the channel` | The next run sends it again. |
| `the certificate of api.telegram.org is not valid` | Check the clock of the server with `date -u`. If it is right, get help: somebody may be listening. |

### The token has leaked, or an intruder was on the server

1. In the chat with `@BotFather`, send `/revoke` and choose the bot. The old token stops working at once, and you get a new one.
2. On the server, after it is clean again:

   ```sh
   ~/vocuc/bin/vocuc-telegram setup
   ```

3. Do not trust the files in the channel any more: somebody with the token could exchange older ones too. Use the copies in "Saved Messages" from before the leak.

### Another channel

Make it as in "Set it up", and run `setup` again with the same token. Only new backups go there. The old channel stays as it is until you delete it.

### Switch it off

```sh
systemctl --user disable --now vocuc-telegram.timer
rm ~/vocuc/backup/telegram/settings
```

The second line removes the token from the server. The files in the channel stay. To delete the bot too, send `/deletebot` to `@BotFather`.

## Take a key back

**The second machine may no longer collect** (it is lost, sold or stolen). On the server, as the deploy user:

```sh
cp -p ~/.ssh/authorized_keys ~/.ssh/authorized_keys.old
sed -i '/vocuc-backup serve/d' ~/.ssh/authorized_keys
grep -c 'vocuc-backup serve' ~/.ssh/authorized_keys
```

You see `0`. Your own login does not change. A transfer that is running at this moment may still finish. The backups on the lost machine stay encrypted. Set up another second machine with steps 3 to 5.

**A new ssh key for the same machine:** the commands above, then `sudo rm /etc/vocuc-fetch/key /etc/vocuc-fetch/key.pub` on the second machine, then steps 3.2 and 4.

**Somebody else has, or may have, the private key:** he can read every backup that he can get. Make a new key pair with step 1, and put the new public key on the server with step 2.3. **Keep the old private key too**: the old backups open only with it. Name both in the password manager with their dates. After 12 months the last old backup is gone from the second machine.

**Stop everything:** `systemctl --user disable --now vocuc-backup.timer` on the server, and `sudo systemctl disable --now vocuc-fetch.timer` on the second machine. The backups stay where they are.
