# 0006. The server

- Status: **Accepted**
- Date: 2026-11-30 (proposed by the agent; Aurélien answered the questions
  the same day, see "Questions, answered")
- Scope: the hosted server that every user's CLI, agent hooks and web app
  talk to; how it is built, in which order, and what has to be decided first
- Tramed intent: 2

## Context

Decisions 0004 and 0005 fixed the frame: v1 is always online, there is no
offline mode, the `tramed` binary sets a project up, the agent's hooks record
the work, and the web app is where a person reads and acts. Tramed never
calls a model and must work with several agents.

On 2026-11-30 Aurélien added: **people who are not developers must be able
to do everything in the web app.** No action a person takes may need a
terminal or a repository.

What exists today:

- `tramed-core`: the domain types, their rules, and the `Store` trait with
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
agent session ── hooks, MCP ──▶ tramed binary ──┐
                                               ├──▶ server ──▶ storage
person ──────── browser ──────▶ web app ───────┘
```

The server exposes one HTTP API with JSON bodies. The binary and the web app
are both clients of it, with the same rights for the same person. **An action
exists in the API first**; the app and the CLI are two ways to call it. This
is what keeps "everything can be done in the app" true over time: there is
no second path to forget.

The server uses `tramed-core` for every rule. A write goes through the domain
types on the server, whatever the client sent.

### 2. What crosses the network

`tramed-core` has no dependency and must keep building for the browser.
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

**Postgres.** Decided by Aurélien: a second SQL backend, different from the
first, is what tests that the `Store` trait does not depend on one database.

- A `PostgresStore` implements `Store`. It lives outside `tramed-core`, which
  keeps no network dependency: in the `server` crate, or in a crate of its
  own if the server grows a second user of it.
- One Postgres database holds every project. "One store holds one project"
  (decision 0004) still holds for the code: a `PostgresStore` value is bound
  to one project and cannot see another. Identifiers stay short numbers
  counted per project, so intent 3 of one project is not intent 3 of
  another.
- Facts stay append-only (decision 0003): the Postgres schema refuses
  `UPDATE` and `DELETE` on fact tables, as the SQLite schema does.
- The shared suite of store tests runs against both backends. In CI the
  Postgres tests run against a real Postgres. Without one they must not
  pass silently: they are reported as not run.
- `SqliteStore` stays for tests and for working on Tramed itself.
- The accounts, organisations, projects and tokens live in the same
  Postgres database.

The `Store` trait is synchronous (decision 0004). How the server calls it
from asynchronous request handlers is settled in the pull request that adds
the backend, with the driver's current documentation in hand.

### 4. Who acts

Today the caller declares its actor. On the server the caller never does.

- **Sign-in.** A person signs in in the browser, with GitHub or with a link
  sent by email. Non-developers use Tramed, so GitHub cannot be the only
  way. Signing in with an Anthropic account was asked for "if it exists":
  see "Signing in with an Anthropic account" below.
- **The binary.** `tramed login` opens the browser; the person confirms; the
  binary receives a token and keeps it in the machine's keychain, never in
  the repository.
- **Two kinds of credential.** A browser session acts as a *person*. A
  token held by the binary acts as *a tool of that person*: what it writes
  is recorded as coming from an agent (with the agent's declared name, for
  example "claude-code") or as work done by hand, on behalf of that user.
- **Approval needs a browser session**, for now. Approving an intent is refused with
  a binary token. This is the first time "only a person approves" is
  actually enforced: today an agent can run `tramed intent approve` itself.
  `tramed intent approve 3` in a terminal then opens the approval page.

Around the store: user, organisation, project, membership. Kept minimal in
v1: a member can do everything in the organisation's projects, an owner can
also invite and remove people. Finer roles and autonomy zones (decision
0002) come after.

### 5. A project does not need a repository

A non-developer can create a project in the app and write signals and
intents before any code exists. A developer connects a repository later
with `tramed init`, which signs in if needed, lets them pick the project,
writes its address in `tramed.toml` (committed, so a teammate who clones is
connected to the same project) and installs the agent's hooks.

In v1 a project has zero or one repository.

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
| 4 | `PostgresStore`, and Postgres in CI and in `compose.yaml` | The shared suite passes on a second SQL database |
| 5 | `server` crate: the API for one project, no sign-in, listening on this machine only; `client` crate with `HttpStore` | The shared suite passes over HTTP |
| 6 | Accounts, sign-in, sessions, tokens; the actor comes from the credential; approval needs a browser session | A client cannot declare itself a person |
| 7 | Organisations, projects, membership | Two people share a project; a stranger cannot read it |
| 8 | Binary: `tramed login`, `tramed init` connects to a project, `tramed.toml` carries the address; hooks never block | An agent session writes to the server |
| 9 | App: sign-in and the real snapshot | The app shows a real project |
| 10 | App: the write actions | A non-developer does everything without a terminal |
| 11 | Deployment: container, configuration, backups | The server runs somewhere real |
| 12 | Import of a project started locally | Tramed's own project moves from SQLite to Postgres |

## Signing in with an Anthropic account

Checked on 2026-11-30 with two web searches, not with a prototype.

- No general "Sign in with Claude" for third-party products was found.
- Anthropic's legal and compliance page for Claude Code says it "does not
  permit third-party developers to offer Claude.ai login into their own
  applications".
- Anthropic documents OAuth apps on its developer platform. From the search
  results they are tied to API accounts and billing, which is not what
  Tramed's users have: they use a subscription. This was not read in detail.

So it is not built. Sign-in is written so that a provider can be added, and
this is checked again before pull request 6.

Checked again on 2026-11-30, before pull request 6, by reading two pages of
Anthropic's documentation ("OAuth apps": overview, endpoints and
parameters). "Claude Platform OAuth" exists, in beta. It is how a customer
lets a product bill API usage to their Claude organization. It has no scope
that identifies a person, no identity token and no user-info endpoint, and
the one who approves must be an admin or billing member of an organization
that pays Anthropic directly. It is not a way to sign a person in, and it
is about API billing, which Tramed never uses. Still not built.

## Pull request 6, as built

Pull request 6 is split, because GitHub sign-in and real email each need
something outside the repository (an OAuth application, a mail provider)
that Aurélien has to choose and create.

- **6a, done first:** accounts, sessions and tokens; sign-in with a code
  sent by email, where "sent" is behind a trait and the only implementation
  writes the code to the server's log, for development; the actor comes
  from the credential; approval needs a session.
- **6b:** GitHub sign-in.
- **Later, asked by Aurélien on 2026-12-05:** sign-in with Google, then
  SAML single sign-on, so that a company signs its people in through its
  own identity provider. Not planned in detail yet. Two constraints are
  already known: a member is an email address (pull request 7), so every
  provider must give a verified address and end in the same account as a
  code sent to that address; and single sign-on is set per organisation,
  which decides whether its members may still sign in another way.
- **6c, done before deployment:** real email, over SMTP
  (`TRAMED_SIGN_IN_CODES=email`, `TRAMED_SMTP_URL`, `TRAMED_EMAIL_FROM`).
  Aurélien chose SMTP on 2026-12-02 so that the mail provider can change
  without a change in the code. The connection must be encrypted unless the
  mail server is on the same machine. The code is in the message and in no
  log. Because the server now writes to any address it is given, no more
  than five codes wait for one address; a sixth is refused
  (`too_many_sign_in_codes`, status 429), whether or not the address has an
  account.

How the server decides who acts:

| Credential | Declares a person | Declares an agent or a tool |
| --- | --- | --- |
| Session | Recorded as the account's person, whatever name was declared | Refused |
| Token | Work done by hand: recorded as the account's person, whatever name was declared | Recorded as declared |

Approving an intent and creating a token need a session. A token is
refused whatever it declares.

The server keeps the SHA-256 digest of each secret, never the secret. A
sign-in code lasts 15 minutes and works once; a session lasts 30 days; a
token lasts until it is revoked.

**The link in the sign-in email**, added on 2026-12-05 because copying the
code is tedious. The email holds a button that opens
`TRAMED_APP_URL/login#code=…`, and the code alone, to paste in the terminal
(`tramed login`) or in another browser. It is the same code: one use, 15
minutes.

- The code stands after `#`, which a browser does not send to a server: it
  does not reach the proxy's access log. The app takes it out of the
  address as soon as the page opens.
- The page then asks for one click on "Sign in". Some mail services open
  every link in a message to check it; signing in on opening would let
  them use the code up first.
- `TRAMED_APP_URL` is required with `TRAMED_SIGN_IN_CODES=email`, and must
  be `https://…` unless the app is on this machine. The server never builds
  the link from the request's `Host`, which whoever asks for a code
  chooses.

Left open by 6a:

- A person is recorded in facts by a name, which starts as what stands
  before the `@` of their address. Two accounts can have the same name, and
  the facts do not say which account wrote them. Proposed: tie the actor to
  the account. It changes what a fact stores, so it gets a pull request of
  its own.

## Pull request 7, as built

- A project belongs to one organisation. Its members reach the project;
  to anyone else it answers exactly as a project that does not exist.
- **A member is an email address.** Signing in with an address is what
  proves it is yours, so inviting someone is adding their address. They
  are a member from then on, with or without an account, and nothing has
  to happen when they first sign in. No invitation email is sent yet.
- Two roles. A member does everything in the projects, including creating
  one. An owner also invites and removes. Whoever creates an organisation
  is its first owner; the only owner cannot be removed.
- Creating an organisation, inviting and removing need a session. A token
  is refused: an agent does not decide who gets in.
- Nothing is created for a person when they first sign in. They create an
  organisation, or are invited into one.

Not built: sending the invitation, making a second owner, renaming or
deleting an organisation or a project, moving a project.

## Pull request 8, as built

- **The backend is chosen in one place**, `project::open` in the CLI. A
  repository whose `tramed.toml` has a `[server]` section (address and
  project number) uses that project; any other uses the local database, as
  before. The commands, the MCP server and the hooks did not change.
- **`tramed login`** signs in in the terminal: the person types the code
  they received by email. The binary exchanges it for a session, creates a
  token with it, ends the session and keeps the token. This replaces
  "`tramed login` opens the browser" until the app has a page to confirm
  on (pull request 9 or 10).
- **The token is kept in a file of the person's**, readable by them only:
  `~/.config/tramed/credentials.toml`. **Not in the machine's keychain**, as
  this record first said: that needs a dependency per operating system and
  does not exist on a server without a desktop. To decide; the file is what
  `gh`, `glab` and `cargo` fall back to. `TRAMED_TOKEN` is read first, for
  machines where nobody can sign in by hand.
- **`tramed init --server <address>`** connects the repository: it lists
  the projects the person can reach, connects to one (`--project`) or
  starts one (`--new`). Without `--server`, `tramed init` still sets up the
  local database: there is no hosted address to default to before pull
  request 11.
- **A hook waits three seconds at most** for each answer, never fails, and
  says "this session is not recorded" with the reason, to the person and,
  when a session starts, to the agent. Nothing is queued.

Not built: creating an organisation from the terminal (a token cannot, and
the app does not exist yet, so for now it is done with `curl`); approving
from the terminal opening the approval page; moving what a local database
holds to the server (pull request 12).

## Pull request 12: moving a local project to the server

Answered by Aurélien on 2026-12-03:

1. **A moved project keeps its numbers, its authors and its dates.** The
   age of a proof stays true (decision 0007), and "intent 2" in a commit
   message still means the same intent.
2. **Approvals are not moved.** A local database is a file anyone can
   write to. An intent that was approved locally arrives waiting, and a
   person approves it again in the app.
3. **It is started from the binary.** It only concerns projects begun
   locally, so developers.

As built, in two pull requests:

- **12a, the server's side.** `SqliteStore::archive()` reads a whole local
  database as plain rows (`tramed_core::archive`).
  `POST /v1/organisations/{id}/projects/import` takes them and a name, and
  makes a new project. Any member can, with a session or a token, as for an
  empty project.
- This is the one way in where the server neither dates the facts nor
  takes their author from the caller. So:
  - it only ever makes a new project: nothing is added to an existing one;
  - it is all or nothing. The schema's rules apply to every row, then
    every intent, plan, run and proof is read back through the domain
    types before the project is kept. An archive that breaks a rule is
    refused (400) and leaves no project;
  - the project keeps who moved it and when, and says so wherever it is
    listed (`imported`).
- An author in a moved project is the name it had locally. It is not tied
  to an account, like every author today.
- Dates are kept to the second.
- **12b, the binary's side.**
  `tramed init --server <address> --new <name> --import` reads
  `.tramed/tramed.db`, sends it, and connects the repository to the new
  project. It says what was moved, and which intents were approved here
  and are to be approved again in the app. The local database is left as
  it is and is no longer used. Without a local database it stops before
  asking the server anything. `--import` only goes with `--new`.
- The app's list of projects says under a moved project who moved it and
  how long ago.
- Reading the local database is the one place where the binary uses SQLite
  itself and not the `Store` trait.
- Still to do: moving Tramed's own project, once the server runs somewhere
  real.

## Questions, answered

Answered by Aurélien on 2026-11-30.

1. **Storage.** Postgres, so that the `Store` trait is shown not to depend
   on one SQL database.
2. **Approval only from a browser session.** Yes, for now.
3. **A separate `api` crate** for what crosses the network. Yes.
4. **Sign-in.** GitHub and email link. An Anthropic account if that exists;
   see the section above.
5. **Repositories.** One per project.
6. **Hosting and domain.** Later. Not needed before pull request 11.
   Answered on 2026-12-02: see decision 0008.

Still open, and not Aurélien's to answer now:

- **Dependencies.** An HTTP server framework and an async runtime for the
  server, a Postgres driver, an HTTP client for the binary, `serde` for the
  wire types. Each is named, justified and checked against its current
  documentation in the pull request that adds it; none is chosen here from
  memory.

## What is not in this plan

Autonomy zones enforced by the server, finer roles, live updates pushed to
the app, CI and deploy integrations (deliveries), signals from production,
agents other than Claude Code on the binary's side, billing, a self-hosted
distribution. Each needs its own decision.
