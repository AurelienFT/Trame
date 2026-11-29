# 0004. Local now, hosted next

- Status: **Proposed**, waiting for Aurélien's approval
- Date: 2026-11-30
- Scope: how the local first slice is built so that the next version, a
  hosted web app, can be reached without rewriting it

## Context

The first slice runs on one machine: a SQLite file in `.trame/`, a CLI, an
MCP server and hooks. The version after it is an online web app, with a
server that several people and agents share. Nothing hosted is built now,
but choices made now decide how expensive that step is.

## Proposal

### The seam is the `Store` trait

Everything that reads or writes project state goes through `Store`. Locally
it is implemented by SQLite. In the hosted version it is implemented by the
server, and a client (CLI, MCP server, web app) reaches it over the network.
The domain types and their rules are the same code in both.

### A project is either local or hosted, not both at once

A local project lives in `.trame/`. A hosted project lives on the server,
and its CLI and MCP server talk to the server instead of a local file.
Moving a project online is a one-time import of its facts.

This rules out, for now, editing the same project offline on two machines
and merging later. That feature (offline-first sync) needs globally unique
identifiers and merge rules for every kind of fact; it is far more work and
nobody has asked for it. See the open question below: this is the one choice
here that is expensive to reverse.

### What follows for code written now

| Rule | Why | State |
| --- | --- | --- |
| The domain types in `trame-core` build for the browser, without any native dependency. | A web UI (Dioxus) and the server share them. | Done in this change: SQLite is behind the `sqlite` cargo feature, and CI checks the build for `wasm32-unknown-unknown`. |
| Nothing outside a store depends on SQL or on a file path. | So a network-backed store can replace SQLite. | Holds today; `Store` is the only way in. |
| Identifiers are local to one store. Never print them as if they were global, never put them in a URL scheme meant to outlive the store. | On import the server assigns its own. | Holds today. |
| The store records when each fact was written. | A hosted history needs it; adding it later would leave old facts without a date. | Holds today (`recorded_at`), not yet exposed. |
| Facts are append-only (decision 0003). | Import is a replay; audit and history come for free. | Holds today. |
| The caller says who acts, as an explicit `Actor` parameter. | The server will fill it from the signed-in session instead of trusting the client. Code must not read the actor from ambient state such as an environment variable deep inside `core`. | Holds today. |
| One store holds one project. | The server adds organisations and projects around it, not inside the domain types. | Holds today. |
| CLI and MCP tools are written against `Store`, not `SqliteStore`. | They work unchanged against a hosted store. | To respect in the coming PRs. |

### What is deliberately left for the hosted version

- Verified identities and permissions. Today an actor's kind is declared.
- The network protocol between clients and the server.
- The server's own storage. The `Store` trait is synchronous, which suits
  short-lived local processes; the server may wrap or mirror it with an
  asynchronous one over the same domain types.
- Organisations, projects, membership.

## Alternatives considered

### A. Offline-first sync from the start

Every machine keeps a full local copy and exchanges facts with the server.

- For: works offline, fast reads, no single point of failure.
- Against: needs globally unique identifiers now (for example UUIDv7), a
  merge rule per kind of fact, conflict handling for approvals, and a way to
  show "not yet synced". Large, and unproven as a need.
- Verdict: not now. Kept reachable: append-only facts are the right base
  for it.

### B. Build the server first and skip local storage

- For: one storage to write.
- Against: `npx trame init` would need an account and a network. It breaks
  the goal of this slice, which is to use Trame on Trame as early as
  possible.
- Verdict: rejected.

### C. Move SQLite to its own crate instead of a cargo feature

- For: `trame-core` has no optional parts.
- Against: one more crate for one file, and CLAUDE.md places storage in
  `core`.
- Verdict: a feature is enough today. Revisit if `core` gains a second
  backend.

## Consequences

- `trame-core` with default features is what the CLI and MCP server use. A
  browser build turns the `sqlite` feature off.
- CI now also checks `trame-core` for `wasm32-unknown-unknown`. A native-only
  dependency added to the domain types by mistake fails the build.
- Local identifiers stay short numbers, which are pleasant in a terminal
  (`trame intent show 3`).

## Open question for Aurélien

**Should one project ever be edited both offline and online, with the two
copies merged later?** Proposed answer: no; a project is local or hosted. If
the answer is yes, identifiers must become globally unique now, before more
tables and commands depend on them. This is cheap today and a migration
later.
