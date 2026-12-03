# Letting CI play the proofs

A "Tested" proof names the tests that back it. When your CI tells Tramed
which tests passed and failed at a commit, Tramed records a new proof for
each criterion those tests back: "Done · Tested" at that commit, or
"Broken". Nobody has to play the proof again by hand. The rule is in
[decision 0011](decisions/0011-ci-plays-the-proofs.md).

Tramed runs no test. Your CI does, as before, and hands over what its test
tool wrote.

## What you need

- The repository connected to a server: `tramed init --server <address>`,
  with `tramed.toml` committed.
- A token, kept as a secret of your CI under the name `TRAMED_TOKEN`.
  Create one with `tramed login` on any machine and copy it from
  `~/.config/tramed/credentials.toml`, or ask the server for one:
  `POST /v1/tokens` with your session.
- The `tramed` binary in the job.

## The step

After the tests, whether they passed or not:

```sh
tramed ci report --junit results.xml
```

- `--junit <file>` reads JUnit XML, which pytest, Jest, Go, nextest and
  most other tools can write. Give it several times for several files.
- `--cargo-test <file>` reads what `cargo test` printed:
  `cargo test 2>&1 | tee test-run.txt`, then `--cargo-test test-run.txt`.
- The commit is the one checked out; `--commit <sha>` says otherwise.
- The branch is read from GitHub Actions (`GITHUB_HEAD_REF`, then
  `GITHUB_REF_NAME`), then from git; `--branch <name>` says otherwise.
  Elsewhere than GitHub Actions, give it.

The command says what it did:

```
Reported 412 tests at 56bd9fd on main.
Proofs played again:
  intent 2, criterion 1  Done · Tested
  intent 2, criterion 3  Broken: web::checkout_works failed
  intent 2, criterion 5  Not played: store::tests::kept did not run
2 criteria have a proof that names no test: a test run cannot play them.
```

It exits with 1 when it could not report (no token, no server, no test in
the files), and with 0 otherwise, whatever the tests did: a failing test
already fails your job. If a report that cannot be made must not fail the
job either, mark the step as allowed to fail.

## Which branch counts

Only a run on the project's main branch records proofs. On another branch
the command prints what the run would change and nothing is kept, so a
pull request that breaks a test does not show "Broken" to everyone.

The main branch is `main` unless a person changes it:
`POST /v1/projects/{id}/main-branch` with `{"branch": "trunk"}`, signed
in. The app has no page for it yet.

## Naming tests in a proof

CI can only play a proof that says which tests back it: their names, as
the test tool prints them, separated by commas.

```
store::tests::kept, store::tests::read_back
```

A name can be given from the end: `kept` and `tests::kept` both find
`core::store::tests::kept`. A name that fits several tests means all of
them. A sentence or a command (`cargo test -p core`) is not a name: such a
proof stays as it is, with its age.

A proof is played when every test it names ran. If one did not run and
none failed, nothing is recorded.

## This repository

`.github/workflows/ci.yml` reports after the tests. The step does nothing
until `tramed.toml` names a server and the `TRAMED_TOKEN` secret exists.
