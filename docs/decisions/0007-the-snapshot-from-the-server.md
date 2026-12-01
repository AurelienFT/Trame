# 0007. The snapshot from the server

- Status: **Proposed**
- Date: 2026-12-01 (proposed by the agent)
- Scope: what the server answers when the app asks for a project, how it
  knows the state of a criterion without seeing the repository, and how the
  app talks to it. Prepares pull requests 9 and 10 of decision 0006.
- Trame intent: 2

## Context

The app reads one `Snapshot` (`trame_core::snapshot`). Today it is sample
data. Pull request 9 of decision 0006 makes it real. Three things stand in
the way, and each is a choice.

**1. A snapshot has one `head`, "the commit the criteria are judged at".**
The state of a criterion is derived from its proofs and from what changed
in the repository since (`criterion_status`). The CLI answers "what changed
since" with git. The server never reads a repository (decision 0006), and a
project may have none: a non-developer can create a project and write
intents before any code exists.

**2. The snapshot holds facts nothing records yet.** Where an intent came
from, its zone, whether it shipped, what a run is doing right now, its
cost, the assumptions of a proof, the proposals in triage. The sample data
invents them. A real project has none of them.

**3. The app runs in a browser, on another address than the API**, and a
session is today a secret sent as a bearer credential.

## Proposal

### 1. The binary reports what it observes; a criterion is judged where it was last observed

The binary is the only part that sees the repository. It tells the server
what it sees, as facts:

> At commit `H`, on branch `b`: since commit `P`, these files changed.
> Or: it cannot be told (`P` is not an ancestor of `H`).

`P` ranges over the commits the project's proofs are tied to; the binary
asks the server for that list first. It reports when a session starts and
ends, after a proof is attached, and when a person runs a command.
Observations are append-only facts like the rest (decision 0003).

The server then derives each criterion with the same function as the CLI,
`criterion_status`, with this rule for where to stand:

- **A criterion is judged at the latest observed commit that descends from
  its latest proof's commit.** Not at one commit for the whole project.
- No such observation yet: the criterion is judged at its proof's own
  commit, and the snapshot says it was not looked at since.
- No proof: "To do · No proof yet", as today. No repository is needed.

So `Snapshot::head` goes away, and each criterion carries the commit it was
judged at. The app shows it ("as of `a1b2c3d`").

Why per criterion and not one head for the project: several people work on
several branches. With one head, the last machine to report would decide
the state of everyone's criteria, and a proof made on another branch would
flip to "not observed" each time. Standing on a descendant of the proof's
own commit asks the only question that matters: did something the proof
depends on change after it.

What this does not solve, said now:

- **Squash merges.** The commit on the main branch does not descend from
  the proof's commit, so nothing observed there counts for that proof. The
  criterion stays as it was last seen on its branch, with that commit
  shown. Carrying a proof across a squash needs its own design (compare
  trees, or re-attach at merge).
- **Nobody runs the binary.** Then nothing is observed and the snapshot
  says so. The server does not guess.
- A report is the word of a token's holder, like a proof is.

### 2. A real snapshot only holds what is recorded

The first real snapshot contains: intents with criteria and approval, the
latest plan, proofs, runs (who, branch, session, ended or not, intent and
step), decisions, signals, and the derived state of each criterion.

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

A screen shows an absent fact as absent. It never fills in a default: "not
observed is never shown as nothing to report". The sample dataset stays,
for working on the screens, behind the same types.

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
  (the `trame login` exchange, later the desktop and mobile builds).
- A write from a browser must carry a JSON body or a custom header, so
  that another site cannot make the browser send it.

## Order

| # | Pull request | Shows that |
| --- | --- | --- |
| 9a | Observations: the store keeps them, the binary reports them | The server can tell what changed since a proof |
| 9b | The snapshot route and its wire types; `Snapshot` loses its single head and its invented facts become optional | A real project has a snapshot, equal to what the CLI derives in the same repository |
| 9c | The app: sign-in, choosing a project, the real snapshot; one address and the session cookie | The app shows a real project |

Then pull request 10 (the write actions) as planned.

## Alternatives considered

### A. Judge every criterion at its proof's own commit, and stop there

- For: nothing to build; no observation, no report.
- Against: a criterion never reopens on the server. "A new commit reopens
  only the criteria it touches" would hold in the terminal and not in the
  app, which is where people look.
- Verdict: it is the fallback when nothing was observed, not the design.

### B. One head per project (the main branch)

- For: matches the current `Snapshot`; simple to explain.
- Against: work in progress lives on other branches, where its proofs
  would all be "not observed" until merged; and a squash merge breaks it
  the same way as in the proposal.
- Verdict: rejected.

### C. The server reads the repository (a GitHub app)

- For: no reliance on the binary; knows merges.
- Against: one integration per host, access to the user's code, and
  decision 0006 says the server never reads a repository in v1.
- Verdict: later, as a source of observations among others.

### D. Keep bearer sessions in the browser's storage

- For: nothing to change on the server.
- Against: any script running in the page can read the session.
- Verdict: rejected for the browser.

## To decide

1. **Per-criterion judging from the binary's observations** (section 1), or
   alternative A for now and observations later.
2. **Squash merges** are left unsolved by this record. If Trame's own users
   mostly squash, this has to come before the app is shown to them.
3. **Invented facts become optional and absent** (section 2). Some screens
   will look emptier on a real project than in the mockups: triage has
   nothing to show, a run has no live activity.
4. **One address and a session cookie** (section 3).
