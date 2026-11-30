# Using Trame on this repository

Trame is used to build Trame. This repository carries the configuration for
it: `trame.toml`, the `trame` MCP server in `.mcp.json`, and two session
hooks in `.claude/settings.json`.

## One-time setup on your machine

```sh
cargo install --path crates/cli   # puts `trame` on your PATH
trame init                        # creates the local database in .trame/
```

Run `cargo install --path crates/cli` again after the CLI changes. The
configuration calls `trame` by name, so without it on your PATH every Claude
Code session here reports that the hooks failed.

The first time you start Claude Code here, it asks you to approve the
`trame` server. Approve it.

## What happens then

- Each Claude Code session is recorded as a run. The session is told its run
  number when it starts.
- The agent can read the project's memory, propose intents and criteria,
  file signals, record decisions, start a run and attach proofs.
- Only you approve an intent, in a terminal:

```sh
trame intent list
trame intent show 1
trame intent approve 1
trame intent validate 1     # exits with 1 until every criterion is done
```

## What to know

- The database in `.trame/` is local and not committed. Intents, runs and
  proofs recorded on one machine exist on that machine only. Shared state
  comes with the hosted version (decision 0004).
- To stop recording sessions, remove the two `trame hook` entries from
  `.claude/settings.json` and the `trame` entry from `.mcp.json`.
