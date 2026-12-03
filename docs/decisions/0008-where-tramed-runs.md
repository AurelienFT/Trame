# 0008. Where Tramed runs: one machine, Docker Compose

- Status: **Accepted** for the three answers Aurélien gave on 2026-12-02.
  The choices the agent made to build on them are listed under "To
  confirm".
- Date: 2026-12-03
- Scope: how the hosted server of decision 0006 is put on the internet.
  Pull request 11 of that decision.
- Tramed intent: 2

## Context

Decision 0006 left hosting and the domain for later. Everything else is
there: the server, its Postgres store, sign-in by email, the app on the
same address as the API (decision 0007). What was missing is a way to run
them where people can reach them, without losing what they record.

## Answered by Aurélien (2026-12-02)

1. **Hosting: one virtual machine, with Docker Compose.** Not a managed
   platform.
2. **Sign-in codes: any SMTP provider** (pull request 47).
3. **Address: the name the hosting provider gives the machine.** No domain
   of Tramed's own for now.

Changed on 2026-12-03: Aurélien took the domain `tramed.app`, and the
project was renamed to match (decision 0009). Answer 3 no longer holds, and
with a domain of its own the doubt below about a certificate for a
provider's machine name goes away.

Said the same day: **one name for everything, as Linear does.** The landing
page is at `tramed.app`, and a project is at
`tramed.app/<organisation>/<project>`, by name. Decision 0010 says how; not
built yet. Today the
app is the whole site and a project's address holds its number
(`/projects/7`). It needs, in a pull request of its own:

- a name for addresses on each organisation and each project, unique where
  it must be, and what happens when one is renamed;
- the landing page and the app served under one name, and what `/` shows
  to someone signed in;
- the words an address cannot use (`v1`, `assets`, the app's own pages).

## What follows from them

Everything is in `deploy/`, and `docs/deploy.md` says how to use it.

- **Four containers, one reachable.** A proxy (Caddy) takes HTTPS on ports
  80 and 443 and gets its certificate by itself. Behind it: the app's
  nginx, which serves the app's files and passes `/v1` to the server; the
  server; Postgres. None of these three is published on a port.
- **The name is a setting** (`TRAMED_SITE`), so moving to a domain later is
  one line and a restart.
- **Secrets are in `deploy/.env`**, on the machine, never in the
  repository: the database's password and the mail provider's address
  with its credentials.
- **The database is on a named volume.** `docker compose down` keeps it.
- **Backups are a script run by the machine's own scheduler**
  (`deploy/backup.sh`): one file per run, the last 14 days kept.
  `deploy/restore.sh` puts one back, whole or not at all. Sending the
  files to another machine is left to whoever runs Tramed.
- **The server says whether it works** (`GET /v1/health`): it answers, and
  so does its database. No credential, no detail. Docker uses it to wait
  for the server, and anything outside can watch it.
- **The server stops cleanly.** Asked to stop, it takes no new request and
  answers those it has. An update costs a few seconds during which the
  proxy answers "Tramed is restarting".
- **A limit per network, at the proxy.** Asking for a sign-in code: 5 a
  minute after a first 10. The rest of the API: 30 a second after a first
  60. Above, the answer is a refusal the app and the binary can read
  (`too_many_requests`). This is the limit per caller that pull request 47
  left open; the cap of five waiting codes per address stays.
- **The images are built on the machine**, from the sources.

## To confirm

1. **Caddy as the proxy**, for the certificate it gets and renews without
   anything to set up. The limits are in nginx, which the app already has,
   because Caddy needs a plugin for them.
2. **The numbers of the limits**, above. They are a first guess: nothing
   measures real use yet.
3. **Fourteen days of backups, on the same machine.** A second place for
   them is not set up.
4. **Building on the machine.** It needs no registry and no secret in CI,
   but compiling takes memory and minutes. The other way is for CI to
   publish images and for the machine to pull them.
5. ~~The landing page is not part of this.~~ Since decision 0010 the
   machine serves it at `/`, from the `landing/` folder of the repository.
   Before that: it stays where it is hosted
   today.

## Not known yet

- Whether a certificate can be obtained for a provider's machine name.
  Certificate authorities limit how many certificates they issue under one
  registered domain, and a provider's name is shared by all its
  customers. If it is refused, the way out is a domain. To check on the
  real machine.
- How much memory the build needs.
- Nothing watches the machine: no alert when the health route stops
  answering, when the disk fills, or when a backup fails.

## Alternatives considered

### A managed platform (containers and Postgres as services)

- For: backups, certificates and restarts are someone else's work.
- Against: one more provider to depend on, and its way of doing things in
  the repository.
- Verdict: not chosen by Aurélien.

### nginx alone, with a separate tool for the certificate

- For: one program less in front.
- Against: obtaining and renewing the certificate becomes a script and a
  schedule to keep.
- Verdict: rejected.

### Caddy alone, serving the app's files too

- For: one program less behind.
- Against: no limit per network without a plugin, so a Caddy image of our
  own to build and keep up to date.
- Verdict: rejected for now.
