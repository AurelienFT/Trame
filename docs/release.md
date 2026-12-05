# Releasing the binary on npm

`npx tramed init` runs the `tramed` package from npm, which runs the binary
built for the machine. Why it is made this way is in
[decision 0012](decisions/0012-the-npm-package.md).

## Once

1. On npmjs.com, as a member of the `tramed` organisation, create an access
   token that can publish: read and write on the `@tramed` scope and on the
   `tramed` package. For the very first release, when `tramed` does not
   exist yet, the token must be allowed to create packages.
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
would, then publishes the four platform packages and `tramed` last. A tag
that does not match the version in `Cargo.toml` stops before building.

If it stops half way, run it again: what is already on npm is left alone.
A version published on npm cannot be published again; to fix a release,
release the next version.

## Trying without publishing

Start the `Release` workflow by hand (Actions, "Run workflow"): it does all
of the above and only lists what it would publish.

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
