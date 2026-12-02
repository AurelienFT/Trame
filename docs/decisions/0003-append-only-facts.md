# 0003. Stored facts are append-only

- Status: **Accepted**
- Date: 2026-11-30 (accepted by Aurélien in the review of the SQLite store)
- Scope: every table of the local database

## Context

State in Tramed is derived from what exists; nobody moves a status by hand
(CLAUDE.md). Decision 0001 chose SQLite and said facts would be append-only
where state is derived. The store had to settle two concrete points.

## Decision

1. **A stored fact is never changed or removed.** The schema refuses every
   `UPDATE` and `DELETE` on fact tables. Correcting something, for example a
   typo in an intent's title, will be done by adding a new kind of fact (an
   amendment) that the current state takes into account, not by editing the
   row. Amendments are not built yet.
2. **An approval records what it covered.** An approval row stores the last
   criterion that existed when the person approved. A criterion added later
   is not covered, so the intent is pending again until a person approves
   once more. Nothing is updated to express this: the state follows from
   comparing the approval with the criteria.

## Why

- History stays complete: who proposed, who approved, and what they had in
  front of them when they did.
- "Nobody moves a status by hand" holds even for someone writing to the
  database file directly.
- Identifiers are never reused, because rows are never deleted.

## Consequences

- Until amendments exist, a mistake in a stored text cannot be fixed. The
  workaround is to propose a new intent or criterion.
- The database only grows. That is acceptable for one repository on one
  machine; revisit with team sync.
- Removing data for a legitimate reason (a secret pasted into a signal, for
  example) needs a deliberate maintenance operation outside the normal API.
  It does not exist yet.
