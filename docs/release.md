# Releasing the binary on npm

`npx tramed init` runs the `tramed` package from npm, which runs the binary
built for the machine. Why it is made this way is in
[decision 0012](decisions/0012-the-npm-package.md).

## Once

1. On npmjs.com, as a member of the `tramed` organisation, create a
   granular access token with the permission "Read and write (stage
   only)" on the `@tramed` scope and on the `tramed` package. Such a token
   cannot publish: it can only put a version aside for a person to approve.
2. Keep it as a secret of this repository named `NPM_TOKEN`:

   ```sh
   gh secret set NPM_TOKEN
   ```

## Each release

1. In a pull request, set the new version in `Cargo.toml`
   (`[workspace.package]`) and run `cargo update --workspace` so that
   `Cargo.lock` follows.
2. Once it is merged, tag that commit of `main` and push the tag:

   ```sh
   git tag v0.1.0
   git push origin v0.1.0
   ```

The `Release` workflow builds the binary for the four platforms, puts the
packages together, installs them and runs `tramed init` as a new user
would, then stages the four platform packages and `tramed` on npm. A tag
that does not match the version in `Cargo.toml` stops before building.

3. Nothing is public yet. On npmjs.com, under Staged Packages, approve the
   four `@tramed/cli-…` packages first, then `tramed`, with your second
   factor. `tramed` goes last so that nobody installs it before the
   binaries it depends on exist. From a terminal:

   ```sh
   npm stage list
   npm stage approve <stage-id>
   ```

   The first time a package is staged, npm publishes a placeholder for it
   at version `0.0.0-stage`. That is expected.

If the workflow stops half way, start it again by hand with "stage" ticked
(Actions, Release, "Run workflow", on `main`), or run the failed job again:
what is already on npm or already staged is left alone. A version published
on npm cannot be published again; to fix a release, release the next
version. A staged version that is wrong can be rejected
(`npm stage reject <stage-id>`) and staged again.

Staging needs npm 11.15 or later; the workflow installs npm 12.

## Trying without publishing

Start the `Release` workflow by hand (Actions, "Run workflow") and leave
"stage" unticked: it does all of the above and only lists what it would
stage.

On your own machine, for your platform only:

```sh
cargo build --release -p tramed-cli
mkdir -p /tmp/built/aarch64-apple-darwin          # your Rust target
cp target/release/tramed /tmp/built/aarch64-apple-darwin/
node npm/assemble.mjs --version 0.1.0 --binaries /tmp/built --out /tmp/packages --only-built
```

`/tmp/packages` then holds the packages as they would be published. To run
the npm command against a binary you built, without packages:

```sh
TRAMED_BINARY=target/debug/tramed node npm/tramed/bin/tramed.js --version
```

## What is where

| Path | What |
| --- | --- |
| `npm/tramed/` | The `tramed` package: the script that finds and runs the binary |
| `npm/tramed/lib/platforms.json` | The platforms, their packages and Rust targets |
| `npm/assemble.mjs` | Puts the packages of one release together |
| `npm/test/` | Their tests: `node --test npm/test/*.test.mjs` |
| `.github/workflows/release.yml` | Builds and publishes |
