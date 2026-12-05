# Tramed

Tagline: **Ship what you meant.** The domain is `tramed.app`. The project was
called Trame until 2026-12-03 (`docs/decisions/0009-the-name-is-tramed.md`);
the GitHub repository still is.

Tramed is an agent-first project tool that is just as good by hand. It follows
every feature from the first sentence to production and shows the evidence
before anything ships, whether an agent wrote the code or a person did.
It is not an issue tracker and not an agent runner: it connects intent to proof.

Owner and sole reviewer: Aurélien.

## How you contribute: pull requests only

Every contribution goes through a pull request on this repository's GitHub
remote. Aurélien reviews all of them.

- Never commit to `main` and never push to it. Start each piece of work on a
  new branch from an up-to-date `main`: `feat/…`, `fix/…`, `chore/…`, `docs/…`.
- One PR per coherent change. Keep PRs small enough to review in one sitting;
  split anything larger and say in which order to read the PRs.
- Open the PR with `gh pr create`. Never merge, never enable auto-merge, never
  approve your own PR. Stop after opening it and report the PR link.
- This covers everything: code, tests, docs, config, CI, and this file.
- Review feedback is answered with new commits on the same branch. Do not
  force-push or rewrite history once a review has started, unless asked.
- If no GitHub remote is configured, `gh` is not authenticated, or `main` is
  not protected the way you expect, stop and ask. Do not work around it.

PR description, in this order:

1. **What** changed, in one or two sentences.
2. **Why**: the intent it serves.
3. **Criteria**: the checkable statements this PR is meant to satisfy.
4. **Proof**: for each criterion, what backs it (test name, command output).
   Say plainly what is not covered.
5. **How to check**: exact commands to run.
6. **Open questions** or decisions you made that Aurélien should confirm.

Before opening a PR, `cargo fmt --check`, `cargo clippy --all-targets -- -D warnings`
and `cargo test --workspace` must pass. Paste the result in the Proof section.

## Stack

- Rust, one Cargo workspace. The UI will be Dioxus (one codebase for web,
  desktop and mobile). Dioxus is still 0.x: check its current docs, do not
  rely on memory for APIs or versions. The same goes for every crate you add.
- The binary is distributed through npm so that `npx tramed init` works:
  see `docs/decisions/0012-the-npm-package.md` and `docs/release.md`. During
  development, `cargo run` is enough.

| Crate | Role | In the first slice |
| --- | --- | --- |
| `core` | Work graph, memory, proofs. No UI or network dependency | Yes |
| `cli` | The `tramed` binary | Yes |
| `mcp` | MCP server that agents talk to | Yes |
| `daemon` | Long-running local process | Later |
| `server` | The hosted API and its Postgres store; backs the binary and the web app | Second slice |
| `api` | What crosses the network: wire types and their conversions | Second slice |
| `client` | `Store` over HTTP, used by the binary | Second slice |
| `ui` | Dioxus app | Second slice |

`core` must stay independent of every other crate. That is what keeps the UI
choice reversible.

## Domain model

| Object | What it is | Created by |
| --- | --- | --- |
| Signal | Anything that could become work: prod error, idea, bug noticed during a run | People, agents, integrations |
| Intent | A feature or fix, with its reason and checkable criteria | Proposed by anyone, approved by a person |
| Plan | Steps with dependencies | A person or a planning agent |
| Run | One attempt at a step: session, branch, diff, cost | Any agent, or a person |
| Proof | What shows a criterion holds, tied to one commit | Tests, checking agents, external tools |
| Decision | A recorded choice and its reason | People and agents |
| Delivery | Where and when the code is live | Derived from CI and deploys |

The loop: signal → intent → plan → run → proof → delivery → signal.
An intent is the root of a small graph; its criteria are the children.

## Vocabulary: internal names versus what the UI shows

The UI uses plain words only. Internal codes never appear in user-facing text.

| Internal verdict | Shown | Meaning |
| --- | --- | --- |
| established | Done | The reasoning held up when challenged |
| owed | To do | Work remains; show what is missing |
| invalid | Gap found | The reasoning misses a case, no failing case confirmed |
| broken | Broken | A failing case is confirmed |

| Internal level | Shown | What is established |
| --- | --- | --- |
| T0 | Claimed | The author says it is done |
| T1 | Explained | Justified by code cited at a pinned commit |
| T2 | Tested | A retained test or execution demonstrates it |
| T3 | Double-checked | A second agent reproduces it end to end |
| T4 | Fix confirmed | For a bug: the fix is proven under the failing conditions |

## Rules the code must enforce

- State is derived from what exists (branch, tests, deploy). Nobody moves a
  status by hand.
- An author never raises its own proof level. Agents propose; the host decides
  what a proof means.
- A proof is tied to a commit and stays a fact. Playing it again records a
  new proof at a newer commit. A change of files does not reopen a criterion.
  See `docs/decisions/0007-the-snapshot-from-the-server.md`.
- A criterion always shows the commit its proof was played at and how long
  ago, even when the proof is played at every commit.
- Proofs are light and played by the project's CI wherever possible. A proof
  CI cannot play is the exception; a person can play it again later.
- "Not observed" is never shown as "nothing to report".
- "Done" means the reasoning held, not a formal proof. Do not overstate it.
- Only an intent needs a person's approval. Everything else can be created by
  an agent.
- Work done by hand follows the same contract and gets the same proof as work
  done by an agent. Never assume the author is an agent.
- Autonomy rules are set per zone of the repo (for example, payments always
  need a person). Plan the model for it even where it is not built yet.

## Product constraints

- **Tramed never calls a model.** All AI work runs in the user's own Claude
  Code session, with their own Claude subscription. Never require an API key
  and never design a feature where a Tramed process (server, daemon, CLI)
  starts an agent or calls a model on the user's behalf. Tramed reaches the
  session through an MCP server, hooks, skills and subagents, shipped as one
  plugin. See `docs/decisions/0004-local-now-hosted-next.md`.
- **v1 is always online.** The local SQLite store is for building and testing
  this slice. Write CLI and MCP code against the `Store` trait, never against
  SQLite directly. There is no offline mode.
- **The binary sets up; hooks and the web app do the work.** The `tramed`
  binary is a setup tool, like `gh` or `glab`. After setup the agent's hooks
  record the work and the web app is where a person reads and approves.
  The CLI may offer the same actions but is never the required path. See
  `docs/decisions/0005-binary-sets-up-hooks-and-web-do-the-work.md`.
- **Several agents, not only Claude Code.** Claude Code is the first agent
  integrated. Never write `core`, the server or the domain model so that
  they assume which agent is on the other side.
- **Everything a person does can be done in the web app.** People who are not
  developers use Tramed too. No action a person takes may need a terminal or
  a repository. An action exists in the server's API first; the app and the
  CLI are two ways to call it.

## Scope of the first slice

In: the workspace; the `core` model with storage; an MCP server (create an
intent, propose criteria, start a run, attach a proof, file a signal, read
project memory); a CLI (`init`, then list, show and validate an intent);
Claude Code hooks so each session becomes a run without manual entry.

Out, do not build yet: any UI, triage and deduplication of signals, multi-agent
runners and races, team sync, the web and mobile apps, production integrations,
external proof providers, npm packaging.

The goal of this slice is that Tramed can be used to build Tramed.

## Scope of the second slice

The hosted server, the binary connected to it, and the app showing and
changing a real project. The plan, the order of the pull requests and the
answers already given are in `docs/decisions/0006-the-server.md`. Follow that
order, as amended by `docs/decisions/0007-the-snapshot-from-the-server.md`.
The "Out" list above still applies, except for the UI, the web app and team
sync, for the CI report and the alerts that decision 0007 brings in, and for
npm packaging (decision 0012).

## Open decisions: propose in a PR, do not decide alone

- **Storage.** Proposed default: SQLite in a local `.tramed/` directory, plus a
  readable Markdown export of decisions committed to the repo. Write this up as
  a short decision record in the first PR and wait for approval before building
  on it.
- **Sparte and Continuous Audit.** The proof model borrows ideas from these two
  private tools. Do not copy code, text or structure from them. Ideas only,
  until Aurélien says otherwise.

## Conventions

- Code, comments, commit messages, PRs and UI text are in English.
- Conventional commits (`feat:`, `fix:`, `chore:`, `docs:`, `test:`).
- No `unwrap` or `expect` in library code; typed errors in `core`.
- Every behaviour in `core` has a test. Keep dependencies few and justify each
  new one in the PR.
- Record any design choice worth remembering as a decision record under
  `docs/decisions/`.

## References, for people

- Concept: https://claude.ai/artifact/MrvBGuXKm48epWPcveGR6V
- App mockups and landing page: https://claude.ai/artifact/71XsezftAkBWXyVvquFnBu

These links are private and you cannot open them. Everything you need from
them is summarised above; ask when something is missing.