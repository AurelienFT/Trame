# 0005. The binary sets up; hooks and the web app do the work

- Status: **Accepted**
- Date: 2026-11-30 (decided by Aurélien)
- Scope: how a user meets Tramed, and what each surface is for. Amends
  decision 0004 on one point: how the Claude Code session reaches Tramed.

## Context

We looked at whether an offline mode could live next to the online one, with
the same interface to a Claude Code session in both.

Three things hide behind "offline":

1. A local project: no account, one person, one machine.
2. A network cut on an online project.
3. Two copies edited offline and merged later.

Tramed's users work with coding agents such as Claude Code, and these need
the network. So when a session runs, the network is there. Cases 2 and 3 barely exist. Case 1 was
never about the network; it was about trying Tramed without signing up. These
users have already signed in to their agent in a browser, so one more
sign-in does not stop them, while a second mode would cost two journeys to document and
test, a migration to the server, an approval nobody can verify, and no app to
look at the evidence.

## Decision

1. **There is no offline mode.** Not as a local project offered to users, not
   as a queue of writes during a network cut, not as a merge. This confirms
   answers 1 and 3 of decision 0004. The local SQLite store stays what it is:
   the backend for tests and for building Tramed with Tramed.
2. **The `tramed` binary is a setup tool**, in the way `gh`, `glab` or the
   Linear CLI are: the user installs it, signs in, and connects a repository.
   It is not where the product is used.
3. **After setup, the agent's hooks do the work.** A session becomes a run,
   and the facts reach Tramed, without the user typing a Tramed command.
   Claude Code is the first agent integrated, not the only one intended:
   **Tramed must work with several agents.** Each one is connected through
   what it offers (hooks, an MCP server), and nothing in `core` or in the
   server may assume which agent is on the other side.
4. **The web app is the entry point** for a person: reading the state,
   looking at the evidence, approving an intent.
5. **The CLI can still do these things, but it is never the required path.**
   No feature may exist only in the CLI, apart from setup. Documentation and
   messages point to the web app first.

## What this changes in decision 0004

Decision 0004 lists a "MCP server (remote, HTTP with sign-in)" as the way an
agent calls Tramed's tools. With this decision the session talks to the local
binary instead: `tramed mcp` on standard input and output, and `tramed hook …`
for the hooks, as in the first slice. The binary reaches the server.

Why the binary and not a remote MCP server:

- The binary is needed anyway. State is derived from the branch, the commits
  and the tests, and only a local process can observe them.
- Sign-in happens once, in a terminal, outside any session. Decision 0004
  noted that a non-interactive session cannot do the sign-in of a remote MCP
  server by itself.
- One plugin, one configuration: `.mcp.json` and the hooks do not depend on
  where the project is stored.

Everything else in decision 0004 stands, in particular that Tramed never calls
a model and that code is written against the `Store` trait.

## Consequences

- The landing page promised a free local mode without an account and hosted
  runners (signal 2). The same change rewrites it: Tramed is online and the
  free plan is for one person. The page keeps naming several agents, since
  that is the goal; only Claude Code is integrated today, which
  `landing/BEFORE_PUBLISHING.md` lists as a check before publishing.
- Decision 0004 and CLAUDE.md are written around Claude Code because it is
  the first integration and because the rule about subscriptions was checked
  against Anthropic's terms. The same rule, that Tramed never calls a model
  and never starts an agent for the user, applies to every agent. The terms
  of each other vendor have not been checked.
- Setup has to be short, because it is the only time the binary is in the
  user's hands: install, sign in, connect the repository.
- The CLI commands of the first slice (`intent list`, `show`, `approve`)
  stay. They are how Tramed is used on Tramed until the web app is connected
  to a server.
- Until the server exists, an intent is approved in a terminal. That is a
  state of the slice, not the intended journey.

## To confirm

These came up in the discussion and were proposed by the agent. Aurélien has
not ruled on them.

1. **A hook never blocks a session.** Tramed's server can be unreachable while
   Claude works (an outage on our side, a company firewall). The hook then
   fails cleanly and says the session was not recorded. Nothing is queued.
   This follows "not observed is never shown as nothing to report".
2. **Where the link to the online project lives.** Proposed: one line in
   `tramed.toml`, which is committed, so that a teammate who clones the
   repository is connected to the same project. The sign-in token stays in
   the machine's keychain, never in the repository.
3. **A remote MCP server later**, as an addition for sessions where the
   binary cannot be installed. Not needed for v1; whether Claude Code's cloud
   sessions are such a case has not been checked.
4. **"My data stays with me"** is answered later by a self-hosted server with
   the same architecture, not by a local mode.
