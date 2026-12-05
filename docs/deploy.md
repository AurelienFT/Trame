# Running Tramed for real

How to put Tramed on one machine that people reach from the internet, with
HTTPS, and how to keep its data. The choices behind this are in
[decision 0008](decisions/0008-where-tramed-runs.md). To look at Tramed on
your own machine instead, see [local-deploy.md](local-deploy.md).

## What you need

- A Linux machine with Docker and its Compose plugin, reachable from the
  internet on ports 80 and 443.
- A name that leads to it. The one your hosting provider gives the machine
  can do; see "What is not known" below.
- An account with a mail provider that offers SMTP, to send the sign-in
  codes.

## First start

```sh
git clone https://github.com/AurelienFT/Trame.git && cd Trame
cp deploy/env.example deploy/.env
chmod 600 deploy/.env
```

Fill in `deploy/.env`:

| Setting | What it is |
| --- | --- |
| `TRAMED_SITE` | The name people type, without `https://` |
| `POSTGRES_PASSWORD` | The database's password: `openssl rand -hex 24` |
| `TRAMED_SMTP_URL` | The mail server, `smtps://user:password@host` |
| `TRAMED_EMAIL_FROM` | Who the codes come from, `Tramed <sign-in@example.org>` |

Then:

```sh
docker compose -f deploy/compose.yaml up --build -d
```

The first build compiles the server and the app; count several minutes.
When it is done, open `https://<TRAMED_SITE>`, type your email address, and
click the button in the email you receive (or paste the code it holds).
The button leads to `https://<TRAMED_SITE>/login`. The first person to sign in is a person like any
other: there is no administrator account.

Compose refuses to start while a setting is missing, and says which.

## Checking that it runs

```sh
curl https://<TRAMED_SITE>/v1/health          # {"status":"ok"}
docker compose -f deploy/compose.yaml ps     # server and postgres: healthy
docker compose -f deploy/compose.yaml logs server
```

`/v1/health` answers 200 when the server and its database both answer, and
503 otherwise. It needs no credential and says nothing else.

## What is served

One site: the landing page at `/`, read from the `landing/` folder of the
repository, and the app at every other address (`/login`,
`/<organisation>/<project>`). The API is under `/v1`.

## What is reachable

Only the proxy, on ports 80 and 443. Port 80 is for obtaining the
certificate and sends everything else to HTTPS. The app, the server and
Postgres have no published port.

One network on the internet may ask for 5 sign-in codes a minute after a
first 10, and send 30 other requests a second after a first 60. Above
that, the answer is "too many requests came from your network". The
numbers are in `deploy/app.nginx.conf`.

## Updating

```sh
git pull
docker compose -f deploy/compose.yaml up --build -d
```

The server brings the database up to date when it starts. It finishes the
requests it has received before stopping; for the few seconds until the
new one answers, people see "Tramed is restarting".

## Backups

```sh
deploy/backup.sh                 # writes deploy/backups/tramed-<date>.dump
```

Each run writes the whole database to one file and removes the files older
than 14 days (`KEEP_DAYS=30 deploy/backup.sh` keeps 30). To run it every
night, add it to the machine's scheduler (`crontab -e`):

```
0 2 * * * cd /path/to/Trame && deploy/backup.sh >> deploy/backups/backup.log 2>&1
```

**The files stay on the machine.** Copy them somewhere else as well: a
backup kept on the machine it protects is lost with it. This is not set
up for you.

## Restoring

```sh
deploy/restore.sh deploy/backups/tramed-20261203T020000Z.dump
```

It asks you to type `restore`, stops the server, replaces the whole
database with the backup, and starts the server again. Everything recorded
after that backup is lost. The backup is read before anything is removed,
and is put back whole or not at all.

Try a restore once before you need one.

## Stopping

```sh
docker compose -f deploy/compose.yaml down       # keeps the data
```

`down -v` also removes the volumes: every account and project is erased.

## What is not known

- **Whether a hosting provider's own name can get a certificate.**
  Certificate authorities limit how many they issue under one registered
  domain, and that name is shared with the provider's other customers.
  With a domain of your own (Tramed's is `tramed.app`) this does not
  arise.
- **How much memory the build needs.** Not measured. If the build is
  killed on a small machine, that is the likely reason.
- **Nothing watches the machine.** No alert when `/v1/health` stops
  answering, when the disk fills or when a backup fails.
- This setup was tried on a developer's machine, with a certificate the
  proxy made for itself and the sign-in codes read from the log. It has
  not run on a machine on the internet yet.
