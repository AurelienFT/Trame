# Using Tramed on this repository

Tramed is used to build Tramed. This repository carries the configuration for
it: `tramed.toml`, the `tramed` MCP server in `.mcp.json`, and two session
hooks in `.claude/settings.json`.

## One-time setup on your machine

```sh
cargo install --path crates/cli   # puts `tramed` on your PATH
tramed init                        # creates the local database in .tramed/
```

Run `cargo install --path crates/cli` again after the CLI changes. The
configuration calls `tramed` by name, so without it on your PATH every Claude
Code session here reports that the hooks failed.

The first time you start Claude Code here, it asks you to approve the
`tramed` server. Approve it.

## What happens then

- Each Claude Code session is recorded as a run. The session is told its run
  number when it starts.
- The agent can read the project's memory, propose intents and criteria,
  file signals, record decisions, start a run and attach proofs.
- Only you approve an intent, in a terminal:

```sh
tramed intent list
tramed intent show 1
tramed intent approve 1
tramed intent validate 1     # exits with 1 until every criterion is done
```

## What to know

- The database in `.tramed/` is local and not committed. Intents, runs and
  proofs recorded on one machine exist on that machine only. Shared state
  comes with the hosted version (decision 0004).
- To stop recording sessions, remove the two `tramed hook` entries from
  `.claude/settings.json` and the `tramed` entry from `.mcp.json`.
