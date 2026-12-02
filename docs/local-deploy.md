# Running Trame's sites on your machine

`compose.yaml` at the repository root starts the landing page and the app
in Docker, so you can look at them in a browser. It is for looking, not for
production.

## Start

Docker must be running.

```sh
docker compose up --build -d
```

| What | Address | Source |
| --- | --- | --- |
| Landing page | http://localhost:4000 | `landing/` |
| App | http://localhost:4001 | `crates/ui`, built for the web |
| Postgres | localhost:4003 | `postgres:18-alpine`, user and password `trame` |

All listen on this machine only (`127.0.0.1`).

The first build downloads the Rust image and compiles the app; count a few
minutes. Later builds reuse the downloaded crates and the compiled
dependencies.

## Postgres, for the server's tests

The server keeps projects in Postgres (decision 0006). Its tests need a real
one and are ignored without it, so `cargo test` reports them as not run:

```sh
docker compose up -d postgres
TRAME_TEST_POSTGRES_URL=postgres://trame:trame@127.0.0.1:4003/postgres \
    cargo test -p trame-server -- --include-ignored
```

Each test creates its own database and drops it at the end. The container
has no volume: its data goes away with it.

## The server

The server is not in `compose.yaml` yet. Run it from the sources, against
the Postgres above:

```sh
docker compose up -d postgres
TRAME_DATABASE_URL=postgres://trame:trame@127.0.0.1:4003/postgres \
TRAME_SIGN_IN_CODES=log \
    cargo run -p trame-server
```

It creates its tables on first start, brings an older database up to date,
and listens on http://127.0.0.1:4002 (`TRAME_PORT` changes the port).

The server cannot send email yet. `TRAME_SIGN_IN_CODES=log` makes it write
each sign-in code to its log instead, and it refuses to start without it.
That is for development only: whoever reads the log can sign in as anyone.
For the same reason, and because there is no TLS, it listens on this
machine only and that cannot be changed.

Sign in, then send the secret with every request:

```sh
api=http://127.0.0.1:4002
json='content-type: application/json'

curl -X POST $api/v1/sign-in -H "$json" -d '{"email":"you@example.org"}'
# The server's log now shows: sign-in code for you@example.org: trame_code_…
curl -X POST $api/v1/sign-in/confirm -H "$json" -d '{"code":"trame_code_…"}'
# {"secret":"trame_session_…","person":{"id":1,"name":"you",…}}

session='authorization: Bearer trame_session_…'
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

# A token, as the `trame` binary holds one. It cannot approve an intent.
curl -X POST $api/v1/tokens -H "$session" -H "$json" -d '{"label":"this laptop"}'
```

### A repository connected to it

With an organisation created as above:

```sh
cargo install --path crates/cli        # or use `cargo run -p trame-cli --`
trame login --server http://127.0.0.1:4002   # type the code from the server's log
cd some-repository
trame init --server http://127.0.0.1:4002 --new "my project"
trame claude-code install
```

`trame.toml` now names the server and the project; commit it. The token is
in `~/.config/trame/credentials.toml`, never in the repository. From then
on `trame intent …`, the MCP server and the session hooks write to the
server. A repository without a `[server]` section keeps using its local
database.

## After a change

- **Landing page:** nothing to do. The files are read from `landing/` as
  they are; reload the browser.
- **App:** rebuild it.

```sh
docker compose up --build -d app
```

## Stop

```sh
docker compose down
```

## What to know

- The app shows sample data. There is no server yet; when the `server`
  crate exists it becomes a third service on port 4002 (the place is marked
  in `compose.yaml`).
- The Dioxus CLI version in `docker/app.Dockerfile` must be the `dioxus`
  version in `Cargo.lock`. When the app moves to a new Dioxus
  version, update `DX_VERSION` and its two checksums in that file.
- For work on the app itself, `dx serve --web` in `crates/ui` is faster:
  it reloads on each change. This setup is for seeing everything together.
- The Markdown notes in `landing/` are not served.
