# 0001. Storage for the first slice

- Status: **Accepted**
- Date: 2026-11-29 (proposed), 2026-11-30 (accepted by Aurélien)
- Scope: the `core` crate and everything that reads or writes project state
  locally (CLI, MCP server, Claude Code hooks)

## Context

The first slice stores signals, intents with their criteria, plans, runs,
proofs and decisions for one repository, on one machine. Several processes
write to that state, sometimes at the same moment:

- the MCP server, which runs while an agent session is open,
- Claude Code hooks, which fire at the start and end of each session to
  record a run,
- the CLI, used by hand.

What the storage has to do:

1. **Safe concurrent writes** from short-lived processes, with no daemon in
   the first slice.
2. **Graph queries**, for example "criteria of this intent with their latest
   proof", or "proofs tied to commit X".
3. **Integrity**: a proof must point to an existing criterion and commit.
   Proof levels must not be changed by whoever authored the proof (the code
   enforces this; the schema should help).
4. **History we can derive state from**: nothing is moved by hand, so we need
   the facts (events) rather than only the current status.
5. **Readable by people**: decisions in particular should be reviewable in a
   pull request, without Tramed installed.
6. **No lock-in for later**: team sync (`server`) and the UI come later. The
   choice must not block them.
7. **`core` stays free of UI and network dependencies.**

## Proposal

**SQLite database in a local `.tramed/` directory at the repository root, plus
a readable Markdown export of decisions committed to the repository.**

- `.tramed/tramed.db` is the source of truth for local state. It is not
  committed (`.tramed/` goes in `.gitignore`).
- The database runs in WAL mode with a busy timeout, so the MCP server, the
  hooks and the CLI can write at the same time without a daemon.
- The schema uses foreign keys and constraints for integrity, and versioned
  migrations that ship inside the binary.
- Facts are append-only where state is derived (runs, proofs, verdict
  changes). Current state is computed by queries and never set by hand.
- Decisions are also written as Markdown files under `docs/decisions/` (one
  file per decision, same format as this record), so they are reviewed in pull
  requests and survive without Tramed. The export goes one way, from the
  database to Markdown, in the first slice. Re-importing (for a fresh clone) is
  an open question below.
- Storage sits behind a `Store` trait in `core`. The domain logic does not see
  SQL, which keeps the backend swappable and lets tests use an in-memory
  database.

Rust binding: the default choice is `rusqlite` with the `bundled` feature, so
nobody has to install SQLite. It is synchronous, which suits short-lived
processes, and does not pull an async runtime into `core`. The exact crate and
version will be checked against current docs and justified in the PR that adds
storage, not in this one.

## Alternatives considered

### A. Plain files committed to the repository (JSON, TOML or Markdown)

Each object is one file under `.tramed/`, versioned with the code.

- For: readable, reviewable in PRs, state follows branches for free, sharing
  is just `git push`.
- Against: concurrent writes from hooks and the MCP server need our own
  locking. Every graph query means reading and parsing many files. Merge
  conflicts on state files land in the developer's way. Runs and proofs are
  frequent and noisy; committing them pollutes history and diffs. Integrity
  rules have to be rewritten by hand.
- Verdict: good for decisions, which are rare and meant to be read. That is
  why the proposal keeps a Markdown export for decisions only.

### B. Git-native storage (dedicated refs or `git notes`, like git-bug)

State lives in git objects under a custom ref, outside the working tree.

- For: travels with the repository, shareable through git remotes, no file
  clutter, history built in.
- Against: hard to query, a lot of plumbing to write, concurrency handled
  through ref updates, and the git tooling around it is unfamiliar to most
  contributors. Hosted forges show these refs badly or not at all.
- Verdict: interesting for sync later, too costly for the first slice.

### C. Embedded key-value store (redb, sled, fjall)

- For: pure Rust, fast, no C dependency.
- Against: no relations or constraints, so integrity and graph queries live
  in our code. Opening the store from several processes at once is limited or
  not supported in most of them, which clashes with hooks + MCP server + CLI.
  The data cannot be inspected with standard tools.
- Verdict: rejected, multi-process access is a hard requirement.

### D. Client-server database (PostgreSQL) from day one

- For: same engine as a future team server, strong concurrency.
- Against: `npx tramed init` would need a running database. Heavy for one
  person on one repository. Brings network concerns too early.
- Verdict: rejected for local use. It remains a candidate for `server` (v1),
  which is another reason to keep the `Store` trait.

### E. Event log file (append-only JSON Lines) with derived state

- For: simple, matches "state is derived from facts", easy to diff and
  replay.
- Against: queries mean replaying or keeping our own index, and concurrent
  appends still need locking. In practice we would end up rebuilding part of
  SQLite.
- Verdict: the event-sourcing idea is kept *inside* SQLite (append-only fact
  tables), not as the storage format.

## Consequences

- One binary-format file per repository that people do not read directly.
  The CLI (`tramed show`, `tramed validate`) and the Markdown export of
  decisions are how people read it.
- Local state does not follow git branches. A proof is tied to a commit SHA,
  which is what matters. Which criteria a commit reopens is computed from
  commits, not from where the database lives.
- Losing `.tramed/` loses local runs and proofs, except decisions, which are
  in the repository. Acceptable for the first slice, because the goal is to
  use Tramed on Tramed. Team sync (v1) is the durable answer.
- A C dependency (SQLite, compiled through `bundled`) enters the build.

## Follow-up questions

Accepted with the proposed answers below. Each one can be revisited when the
work it concerns comes up.

1. **Intents and criteria in the repository?** Should intents and their
   criteria also be exported to Markdown and committed, like decisions? It
   would make them reviewable and keep them on a fresh clone, at the price of
   export noise. Proposed answer: not in the first slice, revisit with sync.
2. **Re-import on clone.** Should `tramed init` on a fresh clone rebuild
   decisions in the database from `docs/decisions/`? Proposed answer: yes,
   read-only import, in a later PR.
3. **Location of the export.** Should Tramed's decisions about *the user's*
   project go in `docs/decisions/` (shared with hand-written records like this
   one) or in a separate directory such as `.tramed/decisions/` committed
   explicitly? Proposed answer: a configurable path that defaults to
   `docs/decisions/`.
