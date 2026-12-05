# 0012. The npm package

- Status: **Proposed**. Aurélien asked for `npx tramed init` to work and
  created the `tramed` organisation on npm (2026-12-05). The choices the
  agent made to build on that are listed under "To confirm".
- Date: 2026-12-05
- Scope: how the `tramed` binary reaches a person's machine.

## Context

The landing page says `npx tramed init`. Until now the binary existed only
for someone with this repository and a Rust toolchain
(`cargo install --path crates/cli`). The first slice left npm packaging out;
a new user cannot start without it.

The binary is a setup tool (decision 0005): what matters is that the first
command works with nothing installed but Node, which the people Tramed is
for already have.

## Decision

**`tramed` on npm runs a binary built for the machine.** The package holds
a small script and no code of Tramed. The binary for each platform is in a
package of its own, under the `tramed` organisation:

| Platform | Package | Rust target |
| --- | --- | --- |
| macOS, Apple silicon | `@tramed/cli-darwin-arm64` | `aarch64-apple-darwin` |
| macOS, Intel | `@tramed/cli-darwin-x64` | `x86_64-apple-darwin` |
| Linux, arm64 | `@tramed/cli-linux-arm64` | `aarch64-unknown-linux-musl` |
| Linux, x64 | `@tramed/cli-linux-x64` | `x86_64-unknown-linux-musl` |

`tramed` lists them as optional dependencies, each restricted to its
platform (`os`, `cpu`), so npm installs the one that matches and skips the
others. The script finds it and runs it with the same arguments, input and
output, and ends as it ends. This is how esbuild, Biome and others ship a
native binary.

- **One version everywhere.** The npm version is the workspace version in
  `Cargo.toml`, which is what `tramed --version` says. `tramed` pins its
  platform packages to that exact version.
- **Linux binaries are static** (musl): one binary per processor runs on
  every distribution, Alpine included.
- **A release is a tag, then a person's approval.** Pushing `v1.2.3`
  builds the four binaries and stages the five packages on npm
  (`.github/workflows/release.yml`). A tag that does not match `Cargo.toml`
  builds nothing. The token the workflow holds can only stage (said by
  Aurélien, 2026-12-05): a version becomes public when a person approves
  it on npmjs.com with their second factor. A stolen token or a tampered
  workflow cannot put a binary on people's machines. `docs/release.md`
  says how.
- **npm records where each package was built** (provenance): the commit
  and the workflow run are shown on the package's page.

## Considered and not kept

- **Download the binary when the package is installed** (a `postinstall`
  script fetching a GitHub release). One package instead of five, but it
  fails where install scripts are turned off or GitHub is not reachable,
  and it runs a script on install, which people rightly distrust.
- **Compile to WebAssembly and run it in Node.** The binary keeps a SQLite
  database and runs git; neither comes for free there.
- **A package under another name** (`@tramed/cli`). `npx tramed init` is
  what the landing page says, and the name `tramed` was free.

## What this does not settle

- **What the agent's configuration calls.** `.mcp.json` and the hooks run
  `tramed` by name. After `npx tramed init` there is no `tramed` on the
  PATH, so someone who never ran `npm install --global tramed` has hooks
  that fail. Whether the configuration should say `npx tramed`, or `init`
  should say to install it, needs its own pull request.
- **Windows.** No build yet: the binary has never been built or tested
  there. The script says so instead of failing oddly.
- **A licence.** The packages say `UNLICENSED`, as the crates do.

## To confirm

1. **The first version is 0.1.0.** The workspace was at 0.0.0.
2. **The workflow holds a stage-only token** kept as the `NPM_TOKEN`
   secret of the repository. npm can instead trust the workflow itself,
   without a token: worth looking at after the first release.
3. **Nothing but npm.** No archive on a GitHub release, no Homebrew, no
   `cargo install` from crates.io.
