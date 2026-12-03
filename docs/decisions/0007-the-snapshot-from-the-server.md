# 0007. A proof is played again, not reopened; the snapshot from the server

- Status: **Accepted**
- Date: 2026-12-01 (proposed by the agent), rewritten 2026-12-02 after
  Aurélien's review and accepted by him the same day. The first version had the binary report what changed
  in the repository; it is kept below as alternative A, rejected.
- Scope: how the state of a criterion is known without seeing the
  repository, what the server answers when the app asks for a project, and
  how the app talks to it. Prepares pull requests 9 and 10 of decision 0006.
  Replaces one rule of `CLAUDE.md` and the part of decisions 0001 and 0002
  that relies on it.
- Tramed intent: 2

## Context

The app reads one `Snapshot` (`tramed_core::snapshot`). Today it is sample
data. Pull request 9 of decision 0006 makes it real. Three things stand in
the way.

**1. The state of a criterion depends on the repository.** The rule so far:
"a new commit reopens only the criteria it touches". A proof names the
files it depends on, and the CLI asks git what changed since the proof's
commit. Two problems:

- The server never reads a repository (decision 0006). Having the binary
  report what changed leaves out every commit made by someone who does not
  run the binary.
- The rule itself does not last. A central file is named by the proofs of
  dozens of criteria, some shipped months ago. One edit turns them all back
  to "To do", and nobody plays them all again by hand. The project is young
  enough that this has not hurt yet.

**2. The snapshot holds facts nothing records yet.** Where an intent came
from, its zone, whether it shipped, what a run is doing right now, its
cost, the assumptions of a proof, the proposals in triage. The sample data
invents them. A real project has none of them.

**3. The app runs in a browser, on another address than the API**, and a
session is today a secret sent as a bearer credential.

## Proposal

### 1. A proof is played again, not reopened

**A proof is a dated fact.** "At commit `C`, on this day, this criterion
held (or failed), and here is what shows it." It stays true. It gets old.

**Playing a proof again records a new proof**, for the same criterion, at a
newer commit. Nothing new to store: proofs are already append-only facts
(decision 0003), tied to a commit, with the time they were recorded.

**The state of a criterion comes from its proofs alone.** The rules that
choose the deciding proof stay as they are (the latest decides; a finding
is not cleared by a later proof of a lower level; a proof does not lower
the level of an earlier one with the same verdict). What goes away is
every question asked to git:

- a change of files no longer reopens a criterion;
- `criterion_status` no longer takes a head commit and a history;
- "reopened" and "cannot be told from this commit" are no longer reasons
  for a state.

**A criterion always shows how old its proof is**: the commit it was played
at and how long ago, even when CI plays it at every commit and it is always
fresh. "Done · Tested, at `a1b2c3d`, 12 days ago." The count of commits
since is shown when something that sees the repository has reported it
(CI, below); otherwise only the time is. This is how "not observed is never
shown as nothing to report" holds now: an old proof looks old.

**A person can ask to be told about proofs not played for a long time.**
The limit is a setting of the project. The files a proof names (`covers`)
are kept: they are no longer a trigger, they are what an alert can point
at ("the files this proof depends on changed since").

**Proofs are light, and CI plays them wherever it can.** This is the norm:

- A "Tested" proof names its test in a form CI can match, not in free
  text as today.
- A step in the project's own CI runs `tramed` with a token and reports,
  for the commit it ran on, which of those tests passed and failed. The
  server records a proof for each criterion they back: "Done · Tested" at
  that commit, or "Broken" with the failing test.
- CI runs for every commit, whoever wrote it and with whatever tool. A
  developer without the binary is covered.
- Tramed does not run the tests. The project's CI does, as it already did.

**A proof CI cannot play is the exception.** "Claimed", "Explained" and
"Double-checked" need a person or an agent. So "Tested" is where a
criterion is meant to end up, and the other levels are steps on the way
or cases with no test possible. For those:

- a person can play the proof again later, by hand or in their own agent
  session, which records a new proof;
- the app shows what is due to be played again. **It never starts an
  agent** (decision 0004): it says what to do, the person does it.

What this gives up, said now:

- A change under an "Explained" or "Double-checked" proof is not noticed
  by itself. The proof gets old and an alert can say its files changed.
  Nothing turns it back to "To do".
- Until the CI report exists, no proof is played again automatically:
  every proof shows the age it had when a session attached it.
- With CI reporting from several branches, "the latest proof decides"
  would let a failing branch mark a criterion "Broken" for everyone. Which
  branch decides is settled with the CI report (pull request 13), not
  here. Sessions attach proofs as they do today.

What it removes: squash merges stop being a problem. CI plays the test
at the commit on the main branch, whatever that commit descends from.

### 2. A real snapshot only holds what is recorded

The first real snapshot contains: intents with criteria and approval, the
latest plan, proofs, runs (who, branch, session, ended or not, intent and
step), decisions, signals, and the derived state of each criterion with
the commit and time of the proof that decides it. `Snapshot::head` goes
away.

Everything else becomes optional in `Snapshot` and absent from a real
project until something records it:

| Fact | In the first real snapshot |
| --- | --- |
| Origin of an intent | Absent |
| Zone and its policy | Absent (decision 0002 is not enforced yet) |
| Delivery | Absent |
| A run's state | "Running" or "Ended", from the run's own facts. Paused, queued, failing tests: absent |
| A run's minutes | From the recorded dates. Cost, current activity: absent |
| Assumptions of a proof | Absent |
| Triage proposals | Absent: grouping signals is out of scope (CLAUDE.md) |
| Agents connected | Runs not ended, counted. Not a live connection count |

A screen shows an absent fact as absent. It never fills in a default. The
sample dataset stays, for working on the screens, behind the same types.

The server computes the snapshot (`GET /v1/projects/{id}/snapshot`), so
every client shows the same state. The app refreshes it by polling
(decision 0006).

### 3. The app and the API share one address; a session is a cookie

- The app's files and the API are served under one address: `/v1/…` goes
  to the server, everything else is the app. Locally, the nginx that
  already serves the app forwards `/v1`. No cross-origin rules to keep.
- In a browser, a session is kept in a cookie the page's code cannot read
  (`HttpOnly`, `SameSite=Strict`, and `Secure` once there is TLS). The
  sign-in route sets it. A script injected in the page cannot take the
  session away with it.
- The bearer form stays for tokens, and for sessions outside a browser
  (the `tramed login` exchange, later the desktop and mobile builds).
- A write from a browser must carry a JSON body or a custom header, so
  that another site cannot make the browser send it.

## Order

| # | Pull request | Shows that |
| --- | --- | --- |
| 9a | `core`: a criterion's state from its proofs alone; a proof carries when it was recorded; the CLI and the MCP server stop asking git what changed, and show the age | The state is the same with or without a repository |
| 9b | The snapshot route and its wire types; `Snapshot` loses its head and its invented facts become optional | A real project has a snapshot, equal to what the CLI shows |
| 9c | The app: sign-in, choosing a project, the real snapshot; one address and the session cookie | The app shows a real project |
| 10, 11, 12 | As in decision 0006 | |
| 13 | CI plays the proofs: a test named so CI can match it, the report from CI, which branch decides | A commit from someone without the binary updates the proofs |
| 14 | Alerts on proofs not played for a long time, and what is due to be played again by hand | Nobody has to remember an old proof |

13 and 14 are integrations, which the second slice left out. This record
brings them in, after the app works on a real project.

## Pull requests 9a and 9b, as built

- **A proof's date** is to the second, set by the store's own clock. It
  crosses the API as seconds since 1970 (`recorded_at`).
- **An age** reads `just now`, `5 min ago`, `3 h ago`, `12 days ago`. A
  date later than the reader's clock reads `just now`.
- **Absent is a type, not an empty value.** In `Snapshot`, the origin of an
  intent, the family of an integration's signal, a run's activity, the
  assumptions and the triage proposals are `None` when nothing records
  them. On the wire they are not sent at all.
- **A run's minutes are absent too**, unlike the table above says: the
  `Store` trait does not give the dates of a run. To add when a screen
  needs it.
- **The wire snapshot states each criterion's state**, with the proof that
  decides, its commit and its date. A client that shares the domain's code
  derives the states again and refuses an answer whose states differ.
- **The server builds the snapshot through the `Store` trait**, one read at
  a time. Each state is derived from the proofs of the same answer, so an
  answer agrees with itself; it costs one query per criterion and per
  proof. To batch when a project is large enough for it to show.

## The session cookie, as built

- A browser asks for it: `"cookie": true` when it confirms its sign-in
  code. The answer then holds who signed in and no secret. Without it the
  answer is unchanged, which is what `tramed login` uses.
- `tramed_session`, `HttpOnly`, `SameSite=Strict`, `Path=/v1`, 30 days like
  the session, and `Secure` unless `TRAMED_COOKIES=plain-http`.
- A bearer credential wins when both are sent.
- A write that rides on the cookie must be JSON or carry `x-tramed-request`.
  Otherwise it is refused before anything is looked up.
- Signing out ends the session on the server and tells the browser to
  forget the cookie.
- One address: the app's nginx passes `/v1/` to the server. The server is a
  service of `compose.yaml`, with `TRAMED_HOST=0.0.0.0` inside its container
  and its port published on the machine only.

## The app on a real project, as built

The addresses below were the first ones. Since decision 0010 a project is
at `/<organisation>/<project>`, by name, and the sample at `/sample`.

- **A project's screens live under its address**: `/projects/7`,
  `/projects/7/intents/3`. A link can be shared and a reload stays where it
  was. `/` is where a person signs in and chooses a project.
- **The sample project is `/projects/sample`**, open without an account,
  and says on every screen that it is sample data.
- **What a person does is done in the app**: creating an organisation and
  a project, inviting and removing people (`/organisations/4`), writing an
  intent with its criteria (`/projects/7/new-intent`), adding a criterion,
  approving an intent, filing a signal. After each, the project is loaded
  again and every screen shows what the server now holds.
- **The other buttons of the mockups do nothing yet and say so** when
  pressed: validating and shipping, steering a run, accepting a proposal.
  Nothing records these yet.
- **A project is loaded when its page opens**, and ages are counted from
  that moment. Since "Live updates" below, it is loaded again each time
  something is written to it.
- **Where nothing is recorded, the screen says so**: triage ("signals are
  not grouped into proposals yet"), a run's time ("not recorded"), a run's
  activity. The origin of an intent falls back to who proposed it, which
  is recorded.

## Live updates

Asked by Aurélien on 2026-12-03: a page must show what changed without
being reloaded, also when someone else changed it. This replaces "the app
refreshes by polling" above and in decision 0006.

- **The server tells the open pages that a project changed.** Every write
  to a project goes through it, whoever makes it: a person in the app, an
  agent's session, a hook, CI. When one succeeds, the pages listening to
  that project get one word, `changed`
  (`GET /v1/projects/{id}/changes`, a stream of server-sent events).
- **The page then reads the project again**, with the rights it has. The
  stream carries no data about the project, so nothing new has to be
  checked for who may see what.
- **Writes in a burst are answered by one read**, then one more for what
  came in meanwhile.
- **A page that lost its connection reads again when it is back.** The
  browser reconnects by itself, also after the server restarts.
- **Only someone who reaches the project listens.** The stream ends when
  the server stops, so that it can.
- This lives in the memory of one server process, which is how Tramed
  runs (decision 0008). With several processes, a write would have to be
  announced across them.

**The lists follow too.** A person's list of projects and an
organisation's people are told when something changes in an organisation:
a project created or moved in, someone invited or removed
(`GET /v1/changes`). A person hears about the organisations they belong
to, about one they were just invited to, and once about one they were
just removed from.

Not live: an organisation someone creates in another window of their own.
And someone removed from an organisation keeps receiving `changed` for a
project on a stream already open, until it closes; they can no longer
read the project.

## Pull request 14: proofs due to be played again

In two pull requests: the rule and the setting on the server (a), then
what the app shows and where a person changes the setting (b).

As built (a):

- **A proof behind a "Done" is due once it is older than the project's
  limit**, counted in days from when it was played. Work that is owed, a
  gap and a failing case are never "due": they already ask for attention.
- **The limit is a setting of the project**: thirty days for a new
  project, changed by a person signed in
  (`POST /v1/projects/{id}/play-again-after`), or removed, and then
  nothing is ever due.
- **The server sends the limit with the snapshot**; whoever reads it works
  out what is due as of their own clock (`Snapshot::due`). Nothing is
  stored about a proof being due: it follows from its date.
- **What is due says how it can be played**: the tests its proof names,
  which CI plays when it reports them (decision 0011), or none, and then a
  person or their agent plays it again.

As built (b), in the app:

- **The overview lists the proofs to play again**, oldest first: the
  criterion, its state with the commit and the age, and how it can be
  played. Each leads to its intent. When none is due the list says so.
  When the project asks for no reminder the list is not drawn at all:
  "none is due" would not be true.
- **A criterion's page says "due to be played again"** next to the commit
  and the age of its proof. Its state stays "Done": nothing reopens it.
- **A project has a settings page** (`/<organisation>/<project>/settings`,
  "Proofs" in the navigation): the number of days, and the branch that
  decides (decision 0011), which had no page.
- The sample project has no reminder: its dates are made up.

To confirm:

1. **Nobody is written to.** "Being told" is, for now, what the app shows
   when it is opened. Sending something (an email, a message) needs the
   server to do work on its own schedule, which it does not do yet.
2. **Thirty days by default**, for every project, including those that
   exist already.
3. **The files a proof names are not looked at.** Decision 0007 keeps them
   for an alert that says "these files changed since"; nothing reports
   changed files to the server yet.
4. With CI reporting on every push to the main branch, a proof it plays is
   never due. What is left is exactly what CI cannot play, and the proofs
   whose tests stopped running.

## Alternatives considered

### A. The binary reports what changed; a criterion is judged where it was last observed

The first version of this record. The binary tells the server, for each
proof's commit, which files changed since; the server derives the state
with the rule "a new commit reopens the criteria it touches".

- For: keeps the existing rule; no need for CI.
- Against: blind to commits by people without the binary; breaks on
  squash merges; two branches that descend from the same proof bring back
  "the last machine to report decides" (raised in review); and it carries
  to the whole team a rule that floods old criteria with "To do".
- Verdict: rejected.

### B. The server reads the repository (a GitHub app)

- For: sees every commit, knows merges.
- Against: one integration per host, access to the user's code, and it
  still answers "which files changed", which is the wrong question.
- Verdict: rejected. What CI reports is narrower and says more: the test
  passed or failed.

### C. Keep the reopening by files, for intents not shipped yet only

- For: catches a change under an "Explained" proof while the work is
  still in progress.
- Against: needs git on the server side all the same, and "shipped" is a
  fact nothing records yet.
- Verdict: not now. An alert that names the changed files covers most of
  it once something reports them.

### D. Keep bearer sessions in the browser's storage

- For: nothing to change on the server.
- Against: any script running in the page can read the session.
- Verdict: rejected for the browser.

## Answered by Aurélien (2026-12-02)

1. A proof CI cannot play is played again by the person, in their own
   session. The app never starts an agent.
2. "Tested" is the norm; the other levels are steps or exceptions.
3. A test proof must name its test so CI can match it.
4. The reopening by changed files is dropped.
5. CI playing the proofs (13) and the alerts (14) come after pull request
   12.
6. Facts the sample data invents become optional and absent from a real
   project (section 2), even where a screen looks emptier than its mockup.
7. One address and a session cookie (section 3).

## Still open

Nothing. Which branch decides when CI reports from several was settled on
2026-12-03: the main branch alone (decision 0011).
