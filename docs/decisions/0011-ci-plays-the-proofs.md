# 0011. CI plays the proofs

- Status: **Accepted** for what Aurélien said on 2026-12-03; the rest is
  under "To confirm".
- Date: 2026-12-03
- Scope: how a test run in the project's CI becomes proofs, and which
  branch decides. Pull request 13 of decision 0007, which left that
  question open.
- Tramed intent: 2

## Context

Decision 0007: a proof is a dated fact; playing it again records a new
one; CI plays proofs wherever it can, so that "Tested" stays fresh without
anyone doing anything. Two things were left to settle here: how CI's
results reach a criterion, and what happens when CI runs on several
branches.

## Answered by Aurélien (2026-12-03)

1. **The main branch alone decides.** A test that fails on a pull request
   does not turn a criterion "Broken" for everyone.
2. **Results come as JUnit XML or as the output of `cargo test`.** JUnit
   XML is what nearly every test tool writes; the second lets Tramed's own
   CI report without installing anything.

## Decision

**A "Tested" proof names its tests**: their names, separated by commas or
line breaks, each without a space. `store::tests::kept,
store::tests::read_back` names two. Text with spaces is a sentence, not a
name, and is ignored: a proof whose evidence is only a sentence cannot be
played by CI.

**A name is matched from the end**: `kept` and `tests::kept` both name the
test a runner calls `core::store::tests::kept`. Part of a word does not
match. A name that fits several tests means all of them.

**CI reports a run**: the commit, its branch, and each test that ran with
whether it passed (`POST /v1/projects/{id}/test-runs`). For every
criterion, the server takes the proof that decides its state today and
plays it:

| The tests it names | What is recorded |
| --- | --- |
| All ran and passed | A new proof at the run's commit: "Done · Tested" |
| One failed | A new proof at the run's commit: "Broken" |
| One did not run, none failed | Nothing. The proof keeps its commit and its age |
| It names none | Nothing. A test run cannot play it |

The new proof names the same tests, so the next run plays it in turn. Its
author is the integration that reports (`ci`). The earlier proofs stay.

**Only the project's main branch records.** Each project says which branch
that is: `main` unless a person changes it. A run on another branch gets
the same answer, to show what it would change, and nothing is kept.

**The server believes the run**, as it believes a proof a session
attaches. It runs no test and reads no repository (decision 0006).
Anything that reaches the project with a token can report.

**The same run reported twice is recorded once.**

## In two pull requests

| # | What | Shows that |
| --- | --- | --- |
| a | This record; the rule in `core`; the route and the main-branch setting on the server | A reported run on main moves the criteria; one on a branch moves nothing |
| b | `tramed ci report`, reading JUnit XML and `cargo test` output; the step in Tramed's own CI; what an agent is told about naming tests | A push to main updates Tramed's own proofs |

Pull request b, as built:

- `tramed ci report --junit <file> --cargo-test <file>` reads the results,
  sends them, and prints what was played. `docs/ci.md` says how to use it.
- The two formats are read by the binary itself, with no library. From
  JUnit XML it reads the `<testcase>` elements and nothing else: a test is
  `<classname>.<name>`, failed if it holds a `<failure>` or an `<error>`,
  not run if it holds a `<skipped>`.
- It exits with 1 when it could not report, and with 0 otherwise,
  whatever the tests did.
- An agent attaching a test proof is told how to name tests, and is told
  when its proof names none that CI can find.
- Tramed's own CI reports after its tests, once the repository is
  connected to a server and holds a token.

## To confirm

1. **A proof whose tests did not all run is not played**, even when the
   ones that ran passed. "Not observed" is not "passed". The answer to CI
   names what was missing.
2. **A "Broken" from CI is cleared by the next green run**: both are
   "Tested", and the later one decides. A "Broken" does not need a person
   to look.
3. **A stronger proof is not replaced by CI's.** A "Double-checked" or
   "Fix confirmed" proof stays the one that decides while CI passes, with
   its own commit and age: a proof does not lower the level of an earlier
   one with the same verdict. CI's "Broken" does replace it.
4. **A token of any member can report as `ci`.** There is no credential
   that can only report test runs.
5. **Choosing the main branch needs a person signed in**, not a token: it
   changes what counts as proof. The app has no page for it yet.
6. **The proofs Tramed's own project holds today name their tests in
   sentences.** CI will not play them until a session attaches proofs that
   name tests.
7. **One proof per criterion per run on main.** A busy project records
   many. Nothing prunes them: proofs are facts.

## Alternatives considered

### Every branch records, the latest decides

- For: nothing to configure.
- Against: a failing pull request shows "Broken" to everyone.
- Verdict: rejected by Aurélien.

### Keep the results of other branches apart, to show them on the pull request

- For: "this change would break criterion 3" before merging.
- Against: a second kind of proof, and somewhere to show it.
- Verdict: later. The answer to a run on another branch already says it;
  nothing keeps it.

### Tests carry the criterion's number, in their name or in a comment

- For: no name to keep in a proof.
- Against: the link would live in the code of each language, and a proof
  could not say which tests back it.
- Verdict: rejected.
