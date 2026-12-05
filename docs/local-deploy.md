# Running Tramed on your machine

`compose.yaml` at the repository root starts the landing page, the app, the
server and its Postgres in Docker, so you can look at them in a browser. It is for looking, not for
production.

To run Tramed for real, on a machine reachable from the internet, see
[deploy.md](deploy.md).

## Start

Docker must be running.

```sh
docker compose up --build -d
```

| What | Address | Source |
| --- | --- | --- |
| Landing page | http://localhost:4001 | `landing/` |
| App | http://localhost:4001/login, and every address but `/` | `crates/ui`, built for the web |
| API, as the app reaches it | http://localhost:4001/v1 | passed on to the server |
| Server | http://localhost:4002 | `crates/server` |
| Postgres | localhost:4003 | `postgres:18-alpine`, user and password `tramed` |

All listen on this machine only (`127.0.0.1`).

The landing page, the app and the API are one site, as they are at
`tramed.app` (decisions 0008 and 0010): the landing page is at `/`, the app
is everywhere else.

The app and the API share one address: the browser talks to one site, and
its session is kept in a cookie the page's code cannot read (decision 0007).

The first build downloads the Rust image and compiles the app and the
server; count a few minutes. Later builds reuse the downloaded crates and the compiled
dependencies.

## Postgres, for the server's tests

The server keeps projects in Postgres (decision 0006). Its tests need a real
one and are ignored without it, so `cargo test` reports them as not run:

```sh
docker compose up -d postgres
TRAMED_TEST_POSTGRES_URL=postgres://tramed:tramed@127.0.0.1:4003/postgres \
    cargo test -p tramed-server -- --include-ignored
```

Each test creates its own database and drops it at the end. The container
has no volume: its data goes away with it.

## The server

`docker compose up` starts it with the rest. Its sign-in codes are in its
log:

```sh
docker compose logs server | grep "sign-in code"
```

To run it from the sources instead, stop the one in Docker first, since
both use port 4002:

```sh
docker compose stop server
docker compose up -d postgres
TRAMED_DATABASE_URL=postgres://tramed:tramed@127.0.0.1:4003/postgres \
TRAMED_SIGN_IN_CODES=log \
    cargo run -p tramed-server
```

It creates its tables on first start, brings an older database up to date,
and listens on http://127.0.0.1:4002 (`TRAMED_PORT` changes the port).

`TRAMED_SIGN_IN_CODES` says how a sign-in code reaches a person, and the
server refuses to start without it:

- `log` writes each code to the server's log. That is for development
  only: whoever reads the log can sign in as anyone. `compose.yaml` uses it.
- `email` sends the code by email over SMTP, through any mail provider:

  ```sh
  TRAMED_SIGN_IN_CODES=email \
  TRAMED_SMTP_URL='smtps://user:password@smtp.example.org' \
  TRAMED_EMAIL_FROM='Tramed <sign-in@example.org>' \
  TRAMED_APP_URL='http://localhost:4001' \
      cargo run -p tramed-server
  ```

  The connection must be encrypted (`smtps://…`, or
  `smtp://…?tls=required`), except to a mail server on this machine.
  The message has a button that opens the app's sign-in page at
  `TRAMED_APP_URL`, and the code alone, to paste in the terminal or in
  another browser. `TRAMED_APP_URL` must be `https://…` unless the app is
  on this machine.

No more than five codes wait for one address at a time: asking for a sixth
is refused until one is used or fifteen minutes have passed.
For the same reason, and because there is no TLS, it listens on this
machine only. `TRAMED_HOST` changes the address it listens on; that is for a
container, whose port is then published on this machine only, as
`compose.yaml` does.

A browser signs in with `"cookie": true` and gets its session in a cookie
instead of a secret:

```sh
curl -i -X POST http://localhost:4001/v1/sign-in/confirm \
    -H 'content-type: application/json' -d '{"code":"tramed_code_…","cookie":true}'
# set-cookie: tramed_session=…; Path=/v1; Max-Age=2592000; HttpOnly; SameSite=Strict
```

The cookie is marked `Secure` unless `TRAMED_COOKIES=plain-http` is set,
which `compose.yaml` does: not every browser takes `http://localhost` for
safe. A write that rides on the cookie must be JSON or carry the
`x-tramed-request` header, which a form on another site cannot send.

Sign in, then send the secret with every request:

```sh
api=http://127.0.0.1:4002
json='content-type: application/json'

curl -X POST $api/v1/sign-in -H "$json" -d '{"email":"you@example.org"}'
# The server's log now shows: sign-in code for you@example.org: tramed_code_…
curl -X POST $api/v1/sign-in/confirm -H "$json" -d '{"code":"tramed_code_…"}'
# {"secret":"tramed_session_…","person":{"id":1,"name":"you",…}}

session='authorization: Bearer tramed_session_…'
curl $api/v1/me -H "$session"

# A project lives in an organisation; only its members reach it.
curl -X POST $api/v1/organisations -H "$session" -H "$json" -d '{"name":"Mine"}'
# {"id":1,"name":"Mine"}
curl -X POST $api/v1/organisations/1/projects -H "$session" -H "$json" \
    -d '{"name":"first"}'                                    # {"id":1,…}
curl $api/v1/projects/1/signals -H "$session"                # []
# The whole project in one answer, with the state of each criterion and
# the commit and date of the proof that decides it. This is what the app
# will read.
curl $api/v1/projects/1/snapshot -H "$session"
curl -X POST $api/v1/organisations/1/members -H "$session" -H "$json" \
    -d '{"email":"teammate@example.org"}'

# A token, as the `tramed` binary holds one. It cannot approve an intent.
curl -X POST $api/v1/tokens -H "$session" -H "$json" -d '{"label":"this laptop"}'
```

### A repository connected to it

With an organisation created as above:

```sh
cargo install --path crates/cli        # or use `cargo run -p tramed-cli --`
tramed login --server http://127.0.0.1:4002   # type the code from the server's log
cd some-repository
tramed init --server http://127.0.0.1:4002 --new "my project"
tramed claude-code install
```

To start the project with what the repository already recorded on this
machine (`.tramed/`), add `--import`:

```sh
tramed init --server http://127.0.0.1:4002 --new "my project" --import
```

Intents, criteria, plans, runs, proofs, decisions and signals keep their
numbers, authors and dates. Approvals are not moved: approve again in the
app.

`tramed.toml` now names the server and the project; commit it. The token is
in `~/.config/tramed/credentials.toml`, never in the repository. From then
on `tramed intent …`, the MCP server and the session hooks write to the
server. A repository without a `[server]` section keeps using its local
database.

## After a change

- **Landing page:** nothing to do. The files are read from `landing/` as
  they are; reload the browser.
- **App or server:** rebuild it.

```sh
docker compose up --build -d app
docker compose up --build -d server
```

## Stop

```sh
docker compose down
```

## What to know

- The app shows real projects. Open http://localhost:4001, type an email
  address, and paste the code from `docker compose logs server`. From
  there you create an organisation and a project, invite people, write
  an intent and its criteria, approve it, and file a signal. Nothing of
  this needs a terminal or a repository.
- An open project page stays up to date: when anyone writes to the
  project (you in another tab, an agent's session, CI), the page shows it
  within a moment, without being reloaded.
- A project's address reads like its name:
  http://localhost:4001/<organisation>/<project> (decision 0010). Signing in
  and choosing a project is at http://localhost:4001/login.
- The sample project is still there, at http://localhost:4001/sample,
  without an account.
- The server's data lives in the Postgres container, which has no volume:
  `docker compose down` erases every account and project.
- The Dioxus CLI version in `docker/app.Dockerfile` must be the `dioxus`
  version in `Cargo.lock`. When the app moves to a new Dioxus
  version, update `DX_VERSION` and its two checksums in that file.
- For work on the app itself, `dx serve --web` in `crates/ui` is faster:
  it reloads on each change. This setup is for seeing everything together.
- The Markdown notes in `landing/` are not served.
- The app's image holds no landing page: `compose.yaml` gives it the
  `landing/` folder. Started without it, `/` is the app's first page.
