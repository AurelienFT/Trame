# 0009. The name is Tramed

- Status: **Accepted** (decided by Aurélien on 2026-12-03)
- Date: 2026-12-03
- Scope: the name of the product and of everything named after it.

## Context

"Trame" was a working name. When the time came to take a domain for the
hosted app, no domain with that name was free.

## Decision

The product is **Tramed** and its domain is **`tramed.app`**. Everything
named after the product is renamed in one pull request, so that no part
keeps the old name by accident.

| What | Before | Now |
| --- | --- | --- |
| The product, in text and in the app | Trame | Tramed |
| The binary | `trame` | `tramed` |
| The server's binary | `trame-server` | `tramed-server` |
| The crates | `trame-core`, `trame-api`, … | `tramed-core`, `tramed-api`, … |
| The repository's file | `trame.toml` | `tramed.toml` |
| The local state | `.trame/trame.db` | `.tramed/tramed.db` |
| A person's credentials | `~/.config/trame/` | `~/.config/tramed/` |
| Settings | `TRAME_…` | `TRAMED_…` |
| The session cookie | `trame_session` | `tramed_session` |
| The header of a deliberate write | `x-trame-request` | `x-tramed-request` |
| Secrets | `trame_code_…`, `trame_session_…`, `trame_token_…` | `tramed_code_…`, `tramed_session_…`, `tramed_token_…` |
| The MCP server an agent sees | `trame` | `tramed` |
| Docker Compose projects | `trame`, `trame-production` | `tramed`, `tramed-production` |
| The database and its user | `trame` | `tramed` |

The decision records keep their numbers and their content; only the name
in them changes.

## Not renamed

- **The GitHub repository** is still `AurelienFT/Trame`. Renaming it is
  done on GitHub, by its owner. The links in the docs point at the name it
  has.
- **The Cloudflare project of the landing page** is still `trame-landing`
  (`wrangler.jsonc`): the name must be the one in the Cloudflare dashboard.

## What it costs

Nothing reads the old names any more. So:

- A machine set up before the rename has to be set up again: install the
  new binary, move `.trame/` to `.tramed/`, sign in again, install the
  agent's hooks again. The pull request says how.
- A sign-in, a session or a token issued before the rename no longer
  works. No server was in use yet.
- A database created with the old Compose files has the old user and
  name. None held anything to keep.

## Alternatives considered

### Rename the product only, keep `trame` in the code

- For: a small change, nothing to set up again.
- Against: two names for ever, and a person reads `tramed.app` then types
  `trame`.
- Verdict: rejected. Now is the cheapest moment: nobody else uses it yet.

### Read the old names as well as the new ones

- For: a machine set up before keeps working.
- Against: code to keep for one machine.
- Verdict: rejected.
