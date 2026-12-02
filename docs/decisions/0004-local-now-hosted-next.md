# 0004. Local now, hosted next

- Status: **Accepted**
- Date: 2026-11-30 (proposed and accepted by Aurélien)
- Scope: how the local first slice is built so that the next version, a
  hosted web app, can be reached without rewriting it
- Amended by decision 0005: the session reaches Tramed through the local
  binary, not through a remote MCP server

## Context

The first slice runs on one machine: a SQLite file in `.tramed/`, a CLI, an
MCP server and hooks. The version after it is an online web app, with a
server that several people and agents share. Nothing hosted is built now,
but choices made now decide how expensive that step is.

Two things Aurélien fixed on 2026-11-30:

- **The first released version (v1) is always online.** The local SQLite
  store is how this slice is built and tested, not a mode v1 ships.
- **All AI work runs with the user's own Claude subscription, without an API
  key.** People who build with Claude Code already work this way; Tramed must
  fit into that workflow. This is a hard constraint and could block the
  product if the architecture ignored it.

## Proposal

### The seam is the `Store` trait

Everything that reads or writes project state goes through `Store`. Locally
it is implemented by SQLite. In the hosted version it is implemented by the
server, and a client (CLI, MCP server, web app) reaches it over the network.
The domain types and their rules are the same code in both.

### v1 is always online; no merging of offline copies

In v1 a project lives on the server, and its CLI and MCP server talk to the
server. There is no editing of the same project offline on two machines with
a merge later. So identifiers do not need to be globally unique: the server
allocates them. A project started locally during this slice goes online by a
one-time import of its facts.

### Tramed never calls a model

Every use of a model happens inside the user's own Claude Code session,
under their own login. Tramed's server stores state and serves the web app.
It holds no model credentials and asks for none.

What Tramed gives the session, all of which run inside it:

| Surface | Used for |
| --- | --- |
| MCP server (remote, HTTP with sign-in) | The tools an agent calls: create an intent, propose criteria, start a run, attach a proof, file a signal, read project memory. |
| Hooks | Turning each session into a run without manual entry; refusing an edit in a zone that needs a person (decision 0002). |
| Skills and commands | The workflows a person starts: plan this intent, check this proof. |
| Subagents | The second agent that reproduces a result for the Double-checked level. It runs in the user's session, on the user's subscription. |

These are packaged as one Claude Code plugin, so setup is one install.

What was checked in the Claude Code documentation on 2026-11-30:

- MCP servers, hooks, skills, plugins and subagents run inside the user's
  session. None needs a key from the tool's vendor.
- A remote MCP server over HTTP with OAuth works. The user signs in once,
  interactively; a non-interactive session cannot do the sign-in itself.
- Anthropic's Agent SDK documentation states: "Unless previously approved,
  Anthropic does not allow third party developers to offer claude.ai login
  or rate limits for their products, including agents built on the Claude
  Agent SDK."

### What this rules out, unless Anthropic approves it

Because of that last point, Tramed must not start Claude on the user's behalf
with their subscription. That covers a Tramed server running agents, a Tramed
daemon that spawns `claude` for the user, and anything built on the Agent
SDK with a subscription login. A user running `claude` themselves, with
Tramed's plugin installed, is the supported path.

Consequence for the product: **the web app cannot start an agent by
itself.** A button such as "run this step" can prepare the work and show the
command or prompt to run; the user starts it in their own Claude Code. Two
ways to lift this later, neither assumed here: written approval from
Anthropic, or an optional API-key mode for teams that want unattended runs.

The `daemon` crate planned in CLAUDE.md must be read with this in mind: it
may watch and report, it may not launch agents on a subscription.

### What follows for code written now

| Rule | Why | State |
| --- | --- | --- |
| The domain types in `tramed-core` build for the browser, without any native dependency. | A web UI (Dioxus) and the server share them. | Done in this change: SQLite is behind the `sqlite` cargo feature, and CI checks the build for `wasm32-unknown-unknown`. |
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
- Against: `npx tramed init` would need an account and a network. It breaks
  the goal of this slice, which is to use Tramed on Tramed as early as
  possible.
- Verdict: rejected.

### C. Move SQLite to its own crate instead of a cargo feature

- For: `tramed-core` has no optional parts.
- Against: one more crate for one file, and CLAUDE.md places storage in
  `core`.
- Verdict: a feature is enough today. Revisit if `core` gains a second
  backend.

### D. Run agents on Tramed's server

- For: agents can run unattended, started from the web app, in parallel.
- Against: needs model credentials. With an API key it breaks the hard
  constraint. With the user's subscription it is what Anthropic's
  documentation says third parties may not do without approval.
- Verdict: rejected for v1.

## Consequences

- `tramed-core` with default features is what the CLI and MCP server use. A
  browser build turns the `sqlite` feature off.
- CI now also checks `tramed-core` for `wasm32-unknown-unknown`. A native-only
  dependency added to the domain types by mistake fails the build.
- Identifiers stay short numbers, which are pleasant in a terminal
  (`tramed intent show 3`).
- The MCP server, the hooks and the plugin are the product's main surface,
  not an add-on. The first slice already builds the first two.

## Questions, answered

1. **Offline and online copies of one project, merged later?** Answered: no.
   v1 is always online.
2. **Unattended runs.** Answered on 2026-11-30: build what is possible
   without Anthropic's approval. The user starts every run in their own
   Claude Code. Asking Anthropic for approval is left for later and nothing
   may depend on it.
3. **What the local SQLite store becomes in v1.** Answered: it stays as the
   backend for tests and for developing Tramed itself. It is not offered to
   users as a mode.
