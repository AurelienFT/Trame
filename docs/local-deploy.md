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
    cargo run -p trame-server
```

It creates its tables on first start and listens on http://127.0.0.1:4002
(`TRAME_PORT` changes the port). It has no sign-in yet, so it listens on
this machine only and that cannot be changed.

```sh
curl -X POST http://127.0.0.1:4002/v1/projects        # {"id":1}
curl http://127.0.0.1:4002/v1/projects/1/signals      # []
```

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
