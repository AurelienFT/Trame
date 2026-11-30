# 0006. The server

- Status: **Proposed**. Nothing is built on it until Aurélien accepts it.
- Date: 2026-11-30
- Scope: the hosted server that every user's CLI, agent hooks and web app
  talk to; how it is built, in which order, and what has to be decided first
- Trame intent: 2

## Context

Decisions 0004 and 0005 fixed the frame: v1 is always online, there is no
offline mode, the `trame` binary sets a project up, the agent's hooks record
the work, and the web app is where a person reads and acts. Trame never
calls a model and must work with several agents.

On 2026-11-30 Aurélien added: **people who are not developers must be able
to do everything in the web app.** No action a person takes may need a
terminal or a repository.

What exists today:

- `trame-core`: the domain types, their rules, and the `Store` trait with
  one backend, `SqliteStore`. The schema itself refuses `UPDATE` and `DELETE`
  (decision 0003).
- The CLI, the MCP server and the hooks, all written against `dyn Store`.
  One function opens the store (`project::open` in the CLI).
- The app (`crates/ui`), which reads one `Snapshot` through the
  `ProjectClient` trait and shows sample data.

So the work is: put a server behind `Store` and `ProjectClient`, add who the
user is, and give the app the actions it lacks.

## Proposal

### 1. One server, one API, three kinds of client

```
agent session ── hooks, MCP ──▶ trame binary ──┐
                                               ├──▶ server ──▶ storage
person ──────── browser ──────▶ web app ───────┘
```

The server exposes one HTTP API with JSON bodies. The binary and the web app
are both clients of it, with the same rights for the same person. **An action
exists in the API first**; the app and the CLI are two ways to call it. This
is what keeps "everything can be done in the app" true over time: there is
no second path to forget.

The server uses `trame-core` for every rule. A write goes through the domain
types on the server, whatever the client sent.

### 2. What crosses the network

`trame-core` has no dependency and must keep building for the browser.
Deriving a decoder on the domain types would also let a client build an
object without going through the constructors that check the rules.

Proposed: a new crate, `api`, with the wire types (plain data, with `serde`)
and the conversions to and from the domain types. The conversions go through
the domain constructors. The server, the binary and the app all depend on
it.

On the client side, a new crate, `client`, implements `Store` over HTTP
(`HttpStore`). The CLI, the MCP server and the hooks then work unchanged:
only `project::open` chooses the backend. The app gets a `ProjectClient`
that fetches the snapshot from the server.

One suite of store tests is extracted from the SQLite tests and run against
both backends. That suite is the proof that the server keeps the rules.

### 3. Storage on the server

Proposed: **one SQLite database per project**, using `SqliteStore` as it is,
plus one small database for accounts, organisations, projects and tokens.

- For: the backend exists, is tested, and enforces append-only in its
  schema. "One store holds one project" (decision 0004) maps to one file.
  The server can be finished without writing a second backend.
- Against: one machine with a disk. No horizontal scaling. Backups are file
  copies (or continuous replication of the files).
- Way out, kept open: a Postgres backend implements the same `Store` trait
  and passes the same test suite; a project moves by replaying its facts.

The alternative is Postgres from the start. It costs a second backend now
and buys scaling we do not need yet. See question 1.

### 4. Who acts

Today the caller declares its actor. On the server the caller never does.

- **Sign-in.** A person signs in in the browser. Because non-developers use
  Trame, GitHub cannot be the only way: proposed, GitHub or a link sent by
  email.
- **The binary.** `trame login` opens the browser; the person confirms; the
  binary receives a token and keeps it in the machine's keychain, never in
  the repository.
- **Two kinds of credential.** A browser session acts as a *person*. A
  token held by the binary acts as *a tool of that person*: what it writes
  is recorded as coming from an agent (with the agent's declared name, for
  example "claude-code") or as work done by hand, on behalf of that user.
- **Approval needs a browser session.** Approving an intent is refused with
  a binary token. This is the first time "only a person approves" is
  actually enforced: today an agent can run `trame intent approve` itself.
  `trame intent approve 3` in a terminal then opens the approval page.

Around the store: user, organisation, project, membership. Kept minimal in
v1: a member can do everything in the organisation's projects, an owner can
also invite and remove people. Finer roles and autonomy zones (decision
0002) come after.

### 5. A project does not need a repository

A non-developer can create a project in the app and write signals and
intents before any code exists. A developer connects a repository later
with `trame init`, which signs in if needed, lets them pick the project,
writes its address in `trame.toml` (committed, so a teammate who clones is
connected to the same project) and installs the agent's hooks.

In v1 a project has zero or one repository. See question 5.

### 6. What only the binary can do

Observing the repository: branch, commit, changed files, test results. It
sends them as facts. The server never reads a user's repository in v1.

**A hook never blocks a session.** Short timeout; when the server cannot be
reached, the hook says the session was not recorded and exits cleanly.
Nothing is queued (decision 0005).

### 7. The app

- Reads: the snapshot from the server. Refreshed by polling at first.
- Writes, all needed for non-developers: create a project, invite a person,
  file a signal, write an intent and its criteria, approve an intent, record
  a decision.
- Nothing in the app starts an agent (decision 0004). Where work has to be
  run, the app shows what to run.

### 8. What the server never does

It never calls a model, never starts an agent, never holds a model
credential. It does not assume which agent is on the other side: the agent's
name is data.

## Order of the pull requests

Each one is reviewable in one sitting and leaves `main` working.

| # | Pull request | Shows that |
| --- | --- | --- |
| 1 | This record | The plan is agreed |
| 2 | `api` crate: wire types and conversions | Every domain object survives a round trip; invalid data is refused |
| 3 | Shared store test suite, extracted from the SQLite tests | One definition of "a correct store" |
| 4 | `server` crate: the API for one project, no sign-in, listening on this machine only; `client` crate with `HttpStore` | The shared suite passes over HTTP |
| 5 | Accounts, sign-in, sessions, tokens; the actor comes from the credential; approval needs a browser session | A client cannot declare itself a person |
| 6 | Organisations, projects, membership | Two people share a project; a stranger cannot read it |
| 7 | Binary: `trame login`, `trame init` connects to a project, `trame.toml` carries the address; hooks never block | An agent session writes to the server |
| 8 | App: sign-in and the real snapshot | The app shows a real project |
| 9 | App: the write actions | A non-developer does everything without a terminal |
| 10 | Deployment: container, configuration, backups | The server runs somewhere real |
| 11 | Import of a project started locally | Trame's own project moves online |

Pull requests 2 and 3 do not depend on the open questions below, apart from
question 4.

## Questions for Aurélien

1. **Storage.** SQLite per project on the server, as proposed, or Postgres
   from the start?
2. **Sign-in.** GitHub and email link, as proposed? Anything else needed on
   day one (Google, company single sign-on)?
3. **Approval only from a browser session.** It closes the hole where an
   agent approves for the person. It also means an approval always passes
   through the browser, even for a developer in a terminal. Agreed?
4. **A separate `api` crate** for what crosses the network, rather than an
   optional `serde` feature inside `core`. Agreed?
5. **One repository per project in v1.** Enough, or do you already need a
   project that spans several repositories?
6. **Hosting and domain.** Where the server runs and under which name. Not
   needed before pull request 10.
7. **Dependencies.** An HTTP server framework and an async runtime for the
   server, an HTTP client for the binary, `serde` for the wire types. Each
   is named, justified and checked against its current documentation in the
   pull request that adds it; none is chosen here from memory.

## What is not in this plan

Autonomy zones enforced by the server, finer roles, live updates pushed to
the app, CI and deploy integrations (deliveries), signals from production,
agents other than Claude Code on the binary's side, billing, a self-hosted
distribution. Each needs its own decision.
