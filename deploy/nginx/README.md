# nginx server block of the site

`thuvienvocuc.duckdns.org.conf` is the whole nginx side of the project, written for the host's nginx 1.20:
https with basic auth and noindex, the page cache, the limits, and the refresh listener on port 8008.
CI tests it in a container (`e2e/nginx/`). **Installing it changes a shared server: only as a step of M0-22,
with the owner's go-ahead.**

## Files

| File here | On the host |
|---|---|
| `thuvienvocuc.duckdns.org.conf` | `/etc/nginx/conf.d/`, unchanged |
| `maintenance.html` | `/etc/nginx/vocuc/maintenance.html` |
| `refresh-listen.conf.example` | `/etc/nginx/vocuc/refresh-listen.conf`, with the real address |
| never in the repository | `/etc/nginx/vocuc/htpasswd` |
| never in the repository, only during a load test | `/etc/nginx/vocuc/load-test-key.conf` |

## Before the installation

- The certificate exists: `/etc/letsencrypt/live/thuvienvocuc.duckdns.org/`.
- No other file in `/etc/nginx/conf.d/` has a server block for this name. An older one is moved away, not
  deleted: it is the way back. Its name must then not end in `.conf`.
- **HTTP/2 is a property of the address and port, not of one site.** In nginx 1.20, `listen 443 ssl http2` here
  turns HTTP/2 on for every site that listens on the same address and port. Tell the owner before.
- **Default server.** If no site on the host has `default_server`, the first file by name answers for unknown
  names. Check that this file does not become the first one.
- Port 8008 is free, and it is not open in the firewall.

## Install (as root)

Run from a checkout of the release that is installed.

```bash
install -d -m 755 /etc/nginx/vocuc /var/cache/nginx
install -m 644 deploy/nginx/maintenance.html /etc/nginx/vocuc/maintenance.html

# the address and the allow line: see the comments in the file
install -m 644 deploy/nginx/refresh-listen.conf.example /etc/nginx/vocuc/refresh-listen.conf
vi /etc/nginx/vocuc/refresh-listen.conf

# asks for the password, so it is not in the shell history; use a long random one
install -m 640 -g nginx /dev/null /etc/nginx/vocuc/htpasswd
printf 'owner:%s\n' "$(openssl passwd -apr1)" > /etc/nginx/vocuc/htpasswd

install -m 644 deploy/nginx/thuvienvocuc.duckdns.org.conf /etc/nginx/conf.d/
restorecon -Rv /etc/nginx/vocuc /etc/nginx/conf.d /var/cache/nginx   # SELinux hosts

nginx -t && systemctl reload nginx
```

nginx checks the password on every request, also for every small file. Do not use a slow hash such as bcrypt.

If `nginx -t` fails, nothing has changed yet: remove the file from `/etc/nginx/conf.d/` and stop. Without
`refresh-listen.conf` it fails on purpose. A `refresh-listen.conf` without a `listen` line would pass, and the
refresh listener would then sit on port 80, so look at the result:

```bash
ss -ltn | grep 8008                                                  # one line, the private address
curl -sI https://thuvienvocuc.duckdns.org/ | head -1                 # 401
curl -s https://thuvienvocuc.duckdns.org/robots.txt                  # Disallow: /
curl -s -o /dev/null -w '%{http_code}\n' -X POST https://thuvienvocuc.duckdns.org/api/revalidate   # 404
certbot renew --dry-run                                              # the renewal still works
```

Then check that the other sites on the machine still answer.

## Load test window

```bash
printf '"%s" "";\n' "$(openssl rand -hex 16)" > /etc/nginx/vocuc/load-test-key.conf
chmod 640 /etc/nginx/vocuc/load-test-key.conf && nginx -t && systemctl reload nginx
```

A request with this key in `X-Vocuc-Load-Test` has no limit. Not longer than 32 characters: a longer one can be
too much for the hash table of `map`, and nginx then refuses the configuration. Afterwards delete the file and
reload.

## Rollback

```bash
rm /etc/nginx/conf.d/thuvienvocuc.duckdns.org.conf     # and move the older file back, if there was one
nginx -t && systemctl reload nginx
```

The other files are not read without it. `/var/cache/nginx/vocuc_micro` and `/var/cache/nginx/vocuc_assets` may be
deleted after the reload.
