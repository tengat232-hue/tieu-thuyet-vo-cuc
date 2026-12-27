# Install, update, go back

How to run the site on a server. All commands are for copying. `<…>` is a value that you fill in.

- **Who runs them:** the *deploy user*, an ordinary user without `sudo`. Only the parts marked **as root** need root, and each of them needs the owner's go-ahead.
- **Where:** in a checkout of this repository, at the commit that is released, unless a command starts with `cd`.
- How the agent works inside, and the one-time setup of the engine: [`agent/README.md`](agent/README.md).

| I want to … | Section |
|---|---|
| install the site on a new machine | [First installation](#first-installation) |
| replace the "coming soon" page | [From the placeholder](#from-the-placeholder) |
| install a new version | [Install a new release](#install-a-new-release) |
| go back to the version before | [Go back](#go-back) |
| understand a message | [Read the log](#read-the-log) |
| change `.env`, or a database password | [Change the configuration](#change-the-configuration) |
| see who can reach the database | [Networks](#networks) |
| bring back an old state of the database | [Restore a dump](#restore-a-dump) |
| have encrypted backups on a second machine, or restore from them, also to a certain minute | [`backup/README.md`](backup/README.md) |
| have the encrypted backup sent to Telegram every day | [Send to Telegram](backup/README.md#send-to-telegram) |

## First installation

1. **Engine.** Do "First-time setup" in [`agent/README.md`](agent/README.md). It ends with `deploy/agent/install.sh`, which prints what is still to do.

2. **cosign**, the program that proves where an image was built. Without it the agent starts nothing new.

   ```sh
   (
     set -e
     cd "$(mktemp -d)"
     case "$(uname -m)" in
       x86_64)  file=cosign-linux-amd64; sum=51c91de4d1a42872db0067b48518175e8cb08f6c1d53c21bdc8cb1c552f53afe ;;
       aarch64) file=cosign-linux-arm64; sum=c84ae4e7cf6e53144927a255cc74f160d737d916332d2e78eec681ec33b90977 ;;
     esac
     curl -fLO "https://github.com/sigstore/cosign/releases/download/v3.1.7/$file"
     echo "$sum  $file" | sha256sum -c -
     install -m 700 "$file" ~/vocuc/bin/cosign
   )
   ~/vocuc/bin/cosign version | grep GitVersion     # v3.1.7
   ```

3. **`.env`**, the configuration with the passwords. This makes it from the example, with new random passwords. It stops if there is one already.

   ```sh
   (
     umask 077; set -C
     while IFS= read -r line; do
       case "$line" in
         *PASSWORD= | *SECRET=) printf '%s%s\n' "$line" "$(openssl rand -hex 32)" ;;
         *) printf '%s\n' "$line" ;;
       esac
     done < .env.full.example > ~/vocuc/prod/.env
   )
   nano ~/vocuc/prod/.env
   ```

   Set these three lines in the editor:

   | Line | Value |
   |---|---|
   | `VOCUC_PUBLIC_ORIGIN=` | `https://<your-domain>`. The name of a **test site** starts with `test-` or `test.`, otherwise it accepts no test data. |
   | `VOCUC_HOST_IP=` | the private address of the machine: the first one that `hostname -I` prints. It is also the address of the refresh listener in step 4. |
   | `VOCUC_PG_OOM_SCORE_ADJ=` | `0`. A rootless engine may not set another value. |

   Then `chmod 600 ~/vocuc/prod/.env`. Keep a copy of the file in a password manager, never in the repository.

4. **nginx, as root.** [`nginx/README.md`](nginx/README.md) has the steps: the certificate, the password file (`htpasswd`), the refresh listener, the test, and the way back. The file in the repository holds another machine's domain. This writes a copy with yours, to use in those steps:

   ```sh
   file="$(ls deploy/nginx/*.conf)"
   sed "s/$(basename "$file" .conf)/<your-domain>/g" "$file" > "/tmp/<your-domain>.conf"
   ```

   Other sites on the machine use the same nginx. **Show the owner the exact commands first and wait for the go-ahead.** Save the answers of the other sites before and after, and compare them:

   ```sh
   bash scripts/tests/smoke-deploy.sh sites < my-sites.txt > before.txt     # one address per line in my-sites.txt
   # … the nginx step and the first deploy …
   bash scripts/tests/smoke-deploy.sh sites < my-sites.txt > after.txt
   diff before.txt after.txt && echo "the other sites answer as before"
   ```

5. **First deploy:** [Install a new release](#install-a-new-release).

6. **Test data, only on a test site, once.** Keep the file it writes: the load test (M0-23) needs it.

   ```sh
   ~/vocuc/bin/vdocker exec vocuc-api-1 vocuc seed --test-data --manifest - > ~/seed-manifest.json
   ```

7. **Check from another computer** (it asks for the password of step 4):

   ```sh
   read -rsp 'user:password ' BASIC_AUTH && export BASIC_AUTH
   bash scripts/tests/smoke-deploy.sh https://<your-domain>; unset BASIC_AUTH
   ```

## From the placeholder

For a machine where the old agent runs the "coming soon" page. The page stays online until the new web container starts, and stays if something fails before that.

1. Keep the old files, for the way back:

   ```sh
   mkdir -m 700 ~/vocuc/placeholder && cp -p ~/vocuc/prod/compose.yml ~/vocuc/prod/state.env ~/vocuc/prod/agent.conf ~/vocuc/placeholder/
   ```

2. Install the new agent, and its new settings. The old `agent.conf` does not know the api image, and `install.sh` never changes an existing one:

   ```sh
   deploy/agent/install.sh
   install -m 600 deploy/agent/agent.conf.example ~/vocuc/prod/agent.conf
   ```

3. Do steps 2 to 6 of [First installation](#first-installation).

**Back to the placeholder**, for as long as its image is on the machine or in GHCR:

```sh
~/vocuc/bin/vdocker stop vocuc-web-1 vocuc-worker-1 vocuc-api-1 vocuc-postgres-1
cd ~/vocuc/placeholder && ~/vocuc/bin/vdocker compose -p vocuc -f compose.yml --env-file state.env up -d web
```

The database stays in its volume. The next deploy puts the site back.

## Install a new release

1. On GitHub: Actions → **release** → *Run workflow* on `main`. Wait until it is green, and note the commit.
2. On the server:

   ```sh
   systemctl --user start vocuc-deploy; echo "exit $?"
   tail -n 20 ~/vocuc/prod/deploy.log
   ```

3. Compare the revision in the line `release … is in use` with the commit of step 1. The agent proves that an image was built by this repository, but an older release is genuine too.

If something fails, the agent goes back by itself and ends with an error. The release before keeps running. Starting the command again never does harm.

If the repository changed `deploy/compose.yml`, `deploy/postgres/` or `deploy/agent/`, run `deploy/agent/install.sh` from the new checkout first. A changed `postgresql.conf` is read only when the database starts again: `~/vocuc/bin/vdocker restart vocuc-postgres-1` (some seconds without the site).

**Since OP-01 the database archives its WAL**: up to 2.3 GB a day wait in its volume until `vocuc-backup wal` has encrypted them. So on a server that gets this `postgresql.conf` for the first time, do [Turn it on](backup/README.md#turn-it-on) on the same day. To see how much is waiting: `~/vocuc/bin/vocuc-backup wal-status`.

## Go back

```sh
~/vocuc/bin/vocuc-deploy --rollback
```

- It starts the release before, with the `compose.yml` that release ran with. It needs no network. A second time goes back one more.
- **The database is not changed.** Every release works with a database that is one release newer.
- The release you leave is marked as bad, so the next deploy does not install it again. To allow it again, delete its line, with the revision from the log:

  ```sh
  sed -i '/<revision>/d' ~/vocuc/prod/bad-releases
  ```

- If it says `the live compose.yml is not in use`, every deploy ends with exit 1 until there is a new release. That is on purpose: the new `compose.yml` does not belong to the old release.

## Read the log

```sh
tail -n 50 ~/vocuc/prod/deploy.log
journalctl --user -u vocuc-deploy -n 50        # also the messages that repeat at every start
~/vocuc/bin/vdocker ps -a                      # what runs, and whether it is healthy
~/vocuc/bin/vdocker logs --tail 50 vocuc-api-1 # also: vocuc-worker-1, vocuc-web-1, vocuc-postgres-1
```

Use `~/vocuc/bin/vdocker`, never plain `docker`: that is another engine, which runs as root.

| Message | What to do |
|---|---|
| `pull of … failed`, `not from the same commit yet` | nothing was changed. Wait for the release on GitHub, or check the network, and start again |
| `origin not proven: …` | the image was not started. `cosign is not installed`, or another version: step 2 of the first installation. `network` or `did not answer`: start again later. `no matching attestations`: **do not work around it.** Somebody else may have pushed the image; look at the packages on GitHub |
| `Compose cannot read the live .env and compose.yml` | see below |
| `vocuc check failed: … password …` | the password in `.env` is not the one in the database: [Change a database password](#change-a-database-password) |
| `not enough disk space for a dump` | free some space. Never by deleting volumes |
| `the live .env is not in use`, `the live compose.yml is not in use` | the site runs with the last good copy. Correct the file, and deploy again |
| `… is marked as bad` | the release failed, or somebody went back from it. Fix it with a new release |
| `manual action needed` | the site may be down. Look at `vdocker ps -a` and the logs of the container that is not healthy. If you corrected something: start the deploy again. Else ask for help, with the last 50 lines of `deploy.log` |

Passwords are never in `deploy.log` and in the journal of the agent, so you may send those to somebody. That is why the agent does not show messages of Compose. To see one yourself (**do not send it to anybody**: it can hold a password):

```sh
cd ~/vocuc/prod && ~/vocuc/bin/vdocker compose -p vocuc -f compose.yml --env-file .env --env-file .candidate.env config --quiet
```

## Change the configuration

Edit `~/vocuc/prod/.env`, then deploy as always: `systemctl --user start vocuc-deploy`. If the site is not healthy with it, the agent goes back to the old copy, ends with exit 1, and leaves your file as it is. Correct it and deploy again.

It does not try the same broken files twice. If the reason was somewhere else, for example a port that another program used, delete its note and deploy again:

```sh
rm ~/vocuc/prod/not-applied
```

### Change a database password

PostgreSQL reads the passwords in `.env` only once, when the database is created. So the order is: the database, then `.env`, then a deploy at once. Between them the site may answer with errors.

1. In the database. It asks for the new password twice and does not show it. Make one with `openssl rand -hex 32`; other signs than letters and digits can break the address of the database.

   ```sh
   ~/vocuc/bin/vdocker exec -it vocuc-postgres-1 psql -U postgres -d vocuc -c '\password vocuc_app'
   ```

   | Line in `.env` | Name in the command |
   |---|---|
   | `VOCUC_APP_PASSWORD` | `vocuc_app` |
   | `VOCUC_MIGRATOR_PASSWORD` | `vocuc_migrator` |
   | `VOCUC_READONLY_PASSWORD` | `vocuc_readonly` |
   | `VOCUC_PG_SUPERUSER_PASSWORD` | `postgres` |

2. The same password in `~/vocuc/prod/.env`.
3. `systemctl --user start vocuc-deploy`. Do not install a new release in the same step: if this deploy fails later, the old copy of `.env` has the old password, and the log says `manual action needed`.

## Networks

`web` is the container that talks to the outside world, so it must not reach the database (OP-01).

| Network | Containers | Way out |
|---|---|---|
| `vocuc_default` | `web`, `api`, `worker` | yes; the ports 3000 and 8080 only at `127.0.0.1` |
| `vocuc_data` | `postgres`, `api`, `worker`, `migrate` | none (`internal`) |

- **The first deploy with this file** starts `postgres`, `api` and `worker` again. The site gives errors for some seconds, longer if the release has a migration: the old `api` cannot reach the database in its new network. The data stays in its volume.
- **The way back** is the old file: [Go back](#go-back) starts the release before with its own `compose.yml`. To keep the release and change only the file, run `deploy/agent/install.sh` from the older checkout, then deploy. The empty network `vocuc_data` that is left does no harm. CI tries both directions in `scripts/tests/network.web_cannot_reach_db.sh`.
- To look yourself: `~/vocuc/bin/vdocker exec vocuc-web-1 getent hosts postgres; echo "exit $?"` prints only `exit 2`.

## Restore a dump

**This replaces what is in the database now. Everything since the dump is lost.** It is for a disaster, and never happens by itself. To undo a bad release, [go back](#go-back) instead.

The daily backups are encrypted and have their own steps, also for a new server: [`backup/README.md`](backup/README.md).

The agent makes a dump before every migration: `~/vocuc/prod/dumps/<UTC time>-<revision>.dump`. The revision is the release that was **about to be installed**; the content is the database before its migration. Dumps hold no passwords and no roles: those come from `.env` and `deploy/postgres/init/`.

1. Stop the site, but not the database:

   ```sh
   ~/vocuc/bin/vdocker stop vocuc-web-1 vocuc-worker-1 vocuc-api-1
   ```

2. Take a dump of the damaged database too, if it still starts. The agent never deletes a file with this name:

   ```sh
   (umask 077; ~/vocuc/bin/vdocker exec vocuc-postgres-1 pg_dump -U postgres -d vocuc -Fc > ~/vocuc/prod/dumps/damaged-$(date -u +%Y%m%dT%H%M%SZ).dump)
   ls -l ~/vocuc/prod/dumps
   ```

3. Choose the dump. **Was there a migration after it?** The log has `migrated for release …` after the time in its name. For a dump that the agent made, that is nearly always so. Then it does not know the newer tables, and needs an empty database: do [Empty the database](#empty-the-database) now.

4. Restore. It succeeds completely, or changes nothing:

   ```sh
   ~/vocuc/bin/vdocker exec -i vocuc-postgres-1 pg_restore -U postgres -d vocuc --clean --if-exists --exit-on-error --single-transaction < ~/vocuc/prod/dumps/<file>; echo "exit $?"
   ```

   Go on only after `exit 0`.

5. Start the release that belongs to the dump:

   - The release in the file name, or a newer one: `systemctl --user start vocuc-deploy`. It migrates the restored database again.
   - If the migration of that release did the damage: `~/vocuc/bin/vocuc-deploy --rollback` instead. It starts the release before, which fits the dump without a migration.

6. Check: `curl -s http://127.0.0.1:8080/ready; echo`, and open one chapter in the browser.

### Empty the database

**Only the owner does this.** It deletes the data in the volume `vocuc_pgdata`, after a copy into the new volume `vocuc_pgdata_old`. The machine needs free space for the copy.

1. Copy, and compare the copy. Go on **only** if the last line is `the copy is complete`:

   ```sh
   ~/vocuc/bin/vdocker stop vocuc-web-1 vocuc-worker-1 vocuc-api-1 vocuc-postgres-1
   image="$(~/vocuc/bin/vdocker inspect -f '{{.Config.Image}}' vocuc-postgres-1)"
   ~/vocuc/bin/vdocker run --rm --network none --user 0 --entrypoint sh -v vocuc_pgdata:/from:ro -v vocuc_pgdata_old:/to "$image" \
     -c 'test -z "$(ls -A /to)" && cp -a /from/. /to/ && diff -r /from /to && echo "the copy is complete"'
   ```

   It stops if `vocuc_pgdata_old` holds an older copy. Then use another name, for example `vocuc_pgdata_old2`.

2. Empty the volume, and start the database. It creates itself again, with the roles and the passwords of `.env`:

   ```sh
   ~/vocuc/bin/vdocker run --rm --network none --user 0 --entrypoint find -v vocuc_pgdata:/data "$image" /data -mindepth 1 -delete
   ~/vocuc/bin/vdocker start vocuc-postgres-1
   sleep 60; ~/vocuc/bin/vdocker ps
   ```

   Go on with step 4 when `vocuc-postgres-1` is `healthy`.
