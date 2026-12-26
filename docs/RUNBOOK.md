# Runbook: when something goes wrong

For the owner, and for an AI agent that helps. Start with the table, go to one part, follow it from top to bottom. The exact commands for deploying, going back and restoring stand in [`deploy/README.md`](../deploy/README.md) and [`deploy/backup/README.md`](../deploy/backup/README.md); they are not repeated here, so that there is only one place to correct.

| What you see | Part | Try to be done in |
|---|---|---|
| The site does not open, or shows the maintenance page | [1](#1-the-site-is-down) | 15 min |
| The site is broken since a new release | [2](#2-a-bad-release) | 15 min |
| The disk is nearly full | [3](#3-the-disk-is-full) | 1 h |
| Data is wrong or gone; the server is gone | [4](#4-data-is-lost) | 4 h |
| No backup came | [5](#5-no-backup) | 1 day |
| Many strange requests, the site is slow | [6](#6-too-many-requests) | 1 h |
| A password, key or token was shown to somebody | [7](#7-a-secret-has-leaked) | 1 h |
| Somebody else may be on the server | [8](#8-somebody-else-is-on-the-server) | at once |
| Somebody has seen, or may have seen, personal data | [9](#9-personal-data-has-leaked) | at once |
| A letter about copyright or from an authority | [10](#10-a-letter-about-copyright-or-from-an-authority) | 1 day |

**Always**
- Write down the time (UTC) of what you see and of what you do. After a leak this list is needed.
- Look before you change. Do one thing at a time.
- **Never** paste a password, the private key, a bot token, `.env` or data of readers into a chat, an issue or a log. An AI agent does not need them.
- An agent shows each command first and waits for your yes. Other sites on the machine, their nginx files, the kernel and the system's Docker stay as they are.

## 1. The site is down

1. Open the site with mobile data. If it works there, the fault is in your own network.
2. On the server, as the deploy user: `~/vocuc/bin/vdocker ps -a` and `curl -s http://127.0.0.1:8080/ready; echo`

| Result | Means | Do |
|---|---|---|
| the engine does not answer | the rootless engine is not running | `systemctl --user status docker`, then `systemctl --user start docker` |
| a container is not `healthy`, or restarts | its log says why | `~/vocuc/bin/vdocker logs --tail 50 <name>`; since a release: part 2 |
| `vocuc-postgres-1` does not start | disk full, or damaged data | `df -h ~`; full: part 3; else part 4. **Never delete a volume** |
| all healthy, `ready` is good, but the site does not open | nginx, certificate, address or firewall | the administrator of the machine: `sudo nginx -t`, `sudo journalctl -u nginx -n 50`. Test before each reload; other sites use the same nginx |

## 2. A bad release

[Go back](../deploy/README.md#go-back). It takes less than a minute and does not touch the database. Look for the reason afterwards. If the release has damaged data, stop the site first and go to part 4.

## 3. The disk is full

1. `df -h ~` and `du -xhd1 ~/vocuc | sort -h`
2. Safe to remove: images that no container uses and that are not one of the last 5 releases, and old files `damaged-*.dump` that you no longer need.
3. **Never:** volumes, `~/vocuc/prod/.env`, the newest dump, a backup that the second machine or the channel does not have yet.
4. Something of another program fills the disk: tell its owner. Do not delete it.

## 4. Data is lost

Every restore replaces what is there. So the first question is always: **is a part of it still good?**
1. Stop the site, but not the database, and make a dump of the damaged state: steps 1 and 2 of [Restore a dump](../deploy/README.md#restore-a-dump).
2. One story or one account is wrong: do not restore everything. Restore the backup into a separate database ([trial restore](../deploy/backup/README.md#trial-restore)) and copy the missing part with help.
3. Everything is wrong: [Restore a dump](../deploy/README.md#restore-a-dump).
4. The server is gone: [Restore on a new server](../deploy/backup/README.md#restore-on-a-new-server).
5. Afterwards: say on the site from when to when things are missing. **Accounts that were deleted after the backup are back:** delete them again, from the list in the audit log and the mails.

Lost at most: one day with the daily backup, one hour from OP-01 on.

## 5. No backup

[Is everything all right?](../deploy/backup/README.md#is-everything-all-right) explains each message. Until it is solved, make one by hand every day, and install no release with a migration.

## 6. Too many requests

1. Which addresses, and which pages? The administrator looks into the nginx log. It holds full addresses: do not copy it out of the machine.
2. The limits of nginx and of the program already refuse most of it with 429. If the pages still open, wait.
3. One network causes it: the administrator refuses this network **in the file of this site only**.
4. Many networks: switch on the protection of the CDN, if there is one. Else switch off what costs most with the flags of the control room: `registration`, `uploads`, `comments`. Reading stays possible.
5. A search engine or an AI crawler: `robots.txt` first, then point 3.

## 7. A secret has leaked

Make the new one **first**, then end the old one, then look whether it was used.

| Secret | New one | Afterwards |
|---|---|---|
| Password of the database | [Change a database password](../deploy/README.md#change-a-database-password) | |
| `VOCUC_REVALIDATE_SECRET` | new value in `.env`, deploy | |
| Password or 2FA of a staff member | they change it; lost 2FA of the owner: `vocuc admin reset-2fa` | read the audit log of this person since the leak |
| Key for 2FA secrets (`VOCUC_MFA_KEY`) | new value; all staff set up 2FA again | treat it as part 9 if the database may be out, too |
| Telegram token | `/revoke` in BotFather, then `vocuc-telegram setup` | the messages of the channel can have been read; they are encrypted |
| Private key of the backups | [Take a key back](../deploy/backup/README.md#take-a-key-back) | all old backups count as readable: part 9 |
| ssh key | remove its line in `authorized_keys`, from a session that stays open until the new key works | part 8, if it may have been used |
| GitHub account or token | change the password, end all sessions, delete the token | look at releases, packages and workflows since then; deploy nothing until it is clear |

It was in the public repository: it counts as known to everybody, even if it was there for a minute. Removing it from the history does not help.

## 8. Somebody else is on the server

Signs: an unknown login, an unknown process or key, `origin not proven … no matching attestations`, a changed list on the second machine.

1. **Do not restart and do not clean up:** that destroys the traces.
2. Cut it off from outside, in the web page of the provider: allow only your own address. The other sites of the machine are then offline as well. That is right.
3. On the second machine: `sudo systemctl disable --now vocuc-fetch.timer`. What was collected stays safe; the server cannot delete it.
4. Make a snapshot of the disk at the provider, as evidence.
5. **Do not repair this machine.** Set up a new one, with a backup from **before** the first sign, a new pair of backup keys and only new secrets: every line of part 7. Never put the private key on the old machine.
6. End all logins, once there are accounts: `~/vocuc/bin/vdocker exec vocuc-postgres-1 psql -U postgres -d vocuc -c 'delete from identity.sessions'`, then restart `vocuc-api-1`.
7. Personal data was on it: part 9 as well, at the same time.

## 9. Personal data has leaked

E-mail addresses, password hashes, networks of logins, private comments, shelves, copyright forms, backups together with their key. An encrypted file **without** its key is no leak, but write it down.

**The clock starts when you notice it, not when you are sure.** Plan with **72 hours** for the notice to the authority.

1. **Hour 0: stop it.** Switch off the function that shows the data, or stop the site: `~/vocuc/bin/vdocker stop vocuc-web-1 vocuc-worker-1 vocuc-api-1`. nginx goes on showing pages that it has stored, also when the site is stopped. For data on a public page the administrator therefore empties `/var/cache/nginx/vocuc_micro` and reloads nginx, too.
2. **Hour 0 to 2: keep the evidence.** Times, the log of the containers into a file (mode 600, it stays on the server), what the attacker could reach. Delete nothing.
3. **Hour 2 to 12: how bad is it?** Fill in:

   | Question | Answer |
   |---|---|
   | What happened, and when did it begin and end? | |
   | When was it noticed, and by whom? | |
   | Which data, of how many people? | |
   | Could passwords be used? (Argon2id hashes: slowly, one by one) | |
   | What can happen to these people? | |
   | What has been done, what comes next? | |

4. **Call a lawyer**, with this table. The lawyer decides whom to tell and with which form.
5. **Before hour 72: the notice to the authority**, also if some answers are still missing.
6. **Tell the people concerned** as soon as it is known who they are, in simple words, with the text below. Passwords concerned: end all logins (part 8, point 6), and everybody sets a new one.
7. **Afterwards:** the written record stays, with the table and the times. One issue in the repository about the cause, **without** data, names or a way to repeat it before it is repaired.

Text for the people concerned, to be checked by the lawyer:

> Chào bạn, ngày … chúng tôi phát hiện một sự cố trên Tiểu Thuyết Vô Cực. Dữ liệu của bạn có thể đã bị người khác xem: … Mật khẩu của bạn được lưu dưới dạng mã hóa một chiều, nhưng bạn vẫn nên đổi mật khẩu, cả ở những nơi khác nếu bạn dùng chung. Chúng tôi đã … Chúng tôi sẽ không bao giờ hỏi mật khẩu của bạn qua thư. Nếu cần hỏi, hãy viết cho … Chúng tôi xin lỗi bạn.

### To be confirmed by a lawyer before accounts open
This part was written from summaries. **The official text of the articles named here has not been read**, and nobody should rely on it before a lawyer has confirmed each line.

| Point | What the summaries say |
|---|---|
| Law in force | Law 91/2025/QH15 and Decree 356/2025/ND-CP since 2026-01-01; the decree replaces Decree 13/2023 |
| Notice to the authority | Law article 23: at most 72 hours after noticing; to the agency for the protection of personal data of the Ministry of Public Security, with the form of the decree |
| Which leaks | not clear: serious ones only, or every one |
| Telling the people | a general duty and its deadline were not found, only cases such as biometric, location or bank data. We tell them anyway |
| Exceptions for small operators | seem **not** to cover this notice |
| Files in Telegram and on servers abroad | whether this counts as a transfer abroad, although encrypted |

## 10. A letter about copyright or from an authority

1. Do not answer at once and promise nothing. Note the date, the sender and the deadline.
2. **Is it real?** Do not use the links or numbers in the letter. Look up the number of the office yourself.
3. Copyright: does it name a work, an address on our site, and the right of the sender? Then hide the content (control room, legal takedown). Hidden is not deleted: it can come back. Until MO-01 is built, ask for help.
4. An authority asks for data of a reader: never by telephone, only against a written order, only what it names, and after a lawyer has seen it.
5. Keep the letter and the answer together.

## Practise

Before accounts open, and then every six months: part 2 and the trial restore of part 4 for real; parts 8 and 9 at a table, with the clock. Note the date, how long it took, and what was missing in this file.
