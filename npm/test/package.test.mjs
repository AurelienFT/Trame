// Run with `node --test npm/test/`.

import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { chmodSync, existsSync, mkdirSync, mkdtempSync, readFileSync, statSync, writeFileSync } from "node:fs";
import { createRequire } from "node:module";
import { tmpdir } from "node:os";
import { dirname, join } from "node:path";
import { test } from "node:test";
import { fileURLToPath } from "node:url";

import { assemble } from "../assemble.mjs";

const require = createRequire(import.meta.url);
const { BinaryNotFound, binaryPath, packageFor, supported } = require("../tramed/lib/platform.js");
const platforms = require("../tramed/lib/platforms.json");

const here = dirname(fileURLToPath(import.meta.url));
const shim = join(here, "..", "tramed", "bin", "tramed.js");

function temporary() {
  return mkdtempSync(join(tmpdir(), "tramed-npm-"));
}

/** A stand-in for the binary: a shell script. */
function script(directory, body) {
  const path = join(directory, "tramed");
  mkdirSync(directory, { recursive: true });
  writeFileSync(path, `#!/bin/sh\n${body}\n`);
  chmodSync(path, 0o755);
  return path;
}

/** A directory holding a stand-in binary for each of `targets`. */
function built(targets) {
  const directory = temporary();
  for (const target of targets) {
    script(join(directory, target), `echo ${target}`);
  }
  return directory;
}

const everyTarget = Object.values(platforms).map((platform) => platform.target);

test("each supported platform has a package of its own", () => {
  assert.equal(packageFor("darwin", "arm64"), "@tramed/cli-darwin-arm64");
  assert.equal(packageFor("darwin", "x64"), "@tramed/cli-darwin-x64");
  assert.equal(packageFor("linux", "arm64"), "@tramed/cli-linux-arm64");
  assert.equal(packageFor("linux", "x64"), "@tramed/cli-linux-x64");
  assert.equal(packageFor("win32", "x64"), null);
  assert.deepEqual(supported(), ["darwin-arm64", "darwin-x64", "linux-arm64", "linux-x64"]);
});

test("the binary is looked for in the package of the machine", () => {
  const asked = [];
  const path = binaryPath({
    platform: "linux",
    arch: "x64",
    env: {},
    resolve: (request) => {
      asked.push(request);
      return "/somewhere/tramed";
    },
  });
  assert.equal(path, "/somewhere/tramed");
  assert.deepEqual(asked, ["@tramed/cli-linux-x64/bin/tramed"]);
});

test("a platform without a build is said, with the ones that have one", () => {
  assert.throws(
    () => binaryPath({ platform: "win32", arch: "x64", env: {} }),
    (error) =>
      error instanceof BinaryNotFound &&
      error.message.includes("no build for win32-x64") &&
      error.message.includes("darwin-arm64, darwin-x64, linux-arm64, linux-x64"),
  );
});

test("a platform package that was not installed is said, with what to do", () => {
  const missing = () => {
    throw new Error("Cannot find module");
  };
  assert.throws(
    () => binaryPath({ platform: "darwin", arch: "arm64", env: {}, resolve: missing }),
    (error) =>
      error instanceof BinaryNotFound &&
      error.message.includes("@tramed/cli-darwin-arm64") &&
      error.message.includes("--omit=optional"),
  );
});

test("TRAMED_BINARY names the binary to run instead", () => {
  const never = () => assert.fail("nothing should be looked for");
  assert.equal(binaryPath({ env: { TRAMED_BINARY: "/my/tramed" }, resolve: never }), "/my/tramed");
});

test("the command passes its arguments, input, output and exit code through", () => {
  const binary = script(temporary(), 'echo "args: $*"; cat; echo "to stderr" >&2; exit 3');
  const ran = spawnSync(process.execPath, [shim, "intent", "show", "7"], {
    env: { ...process.env, TRAMED_BINARY: binary },
    input: "from stdin\n",
    encoding: "utf8",
  });
  assert.equal(ran.stdout, "args: intent show 7\nfrom stdin\n");
  assert.equal(ran.stderr, "to stderr\n");
  assert.equal(ran.status, 3);
});

test("the command ends by the signal that ended the binary", () => {
  const binary = script(temporary(), "kill -TERM $$");
  const ran = spawnSync(process.execPath, [shim], {
    env: { ...process.env, TRAMED_BINARY: binary },
  });
  assert.equal(ran.signal, "SIGTERM");
});

test("a binary that cannot be run is an error, not a crash", () => {
  const ran = spawnSync(process.execPath, [shim], {
    env: { ...process.env, TRAMED_BINARY: join(temporary(), "absent") },
    encoding: "utf8",
  });
  assert.equal(ran.status, 1);
  assert.match(ran.stderr, /^error: could not run .*absent/);
});

test("a release is one package per platform, then tramed pinned to them", () => {
  const out = join(temporary(), "packages");
  const directories = assemble({ version: "1.2.3", binaries: built(everyTarget), out });

  assert.deepEqual(directories, [
    join(out, "cli-darwin-arm64"),
    join(out, "cli-darwin-x64"),
    join(out, "cli-linux-arm64"),
    join(out, "cli-linux-x64"),
    join(out, "tramed"),
  ]);

  const linux = JSON.parse(readFileSync(join(out, "cli-linux-x64", "package.json"), "utf8"));
  assert.equal(linux.name, "@tramed/cli-linux-x64");
  assert.equal(linux.version, "1.2.3");
  assert.deepEqual(linux.os, ["linux"]);
  assert.deepEqual(linux.cpu, ["x64"]);
  const binary = join(out, "cli-linux-x64", "bin", "tramed");
  assert.match(readFileSync(binary, "utf8"), /x86_64-unknown-linux-musl/);
  assert.equal(statSync(binary).mode & 0o111, 0o111, "the binary can be run");

  const main = JSON.parse(readFileSync(join(out, "tramed", "package.json"), "utf8"));
  assert.equal(main.name, "tramed");
  assert.equal(main.version, "1.2.3");
  assert.deepEqual(main.optionalDependencies, {
    "@tramed/cli-darwin-arm64": "1.2.3",
    "@tramed/cli-darwin-x64": "1.2.3",
    "@tramed/cli-linux-arm64": "1.2.3",
    "@tramed/cli-linux-x64": "1.2.3",
  });
  assert.ok(existsSync(join(out, "tramed", "bin", "tramed.js")));
  assert.ok(existsSync(join(out, "tramed", "lib", "platforms.json")));
});

test("a release with a platform missing is refused", () => {
  const out = join(temporary(), "packages");
  const binaries = built(everyTarget.filter((target) => target !== "aarch64-unknown-linux-musl"));
  assert.throws(() => assemble({ version: "1.2.3", binaries, out }), /no binary for linux-arm64/);
  assert.ok(!existsSync(join(out, "tramed")), "nothing to publish is left behind");
});

test("to try it on one machine, the platforms not built are left out", () => {
  const out = join(temporary(), "packages");
  const binaries = built(["aarch64-apple-darwin"]);
  const directories = assemble({ version: "1.2.3", binaries, out, onlyBuilt: true });
  assert.deepEqual(directories, [join(out, "cli-darwin-arm64"), join(out, "tramed")]);
  const main = JSON.parse(readFileSync(join(out, "tramed", "package.json"), "utf8"));
  assert.deepEqual(main.optionalDependencies, { "@tramed/cli-darwin-arm64": "1.2.3" });
});

test("a version that is not one is refused, and no binary at all too", () => {
  const out = join(temporary(), "packages");
  assert.throws(() => assemble({ version: "v1.2.3", binaries: built(everyTarget), out }), /not a version/);
  assert.throws(
    () => assemble({ version: "1.2.3", binaries: temporary(), out, onlyBuilt: true }),
    /no binary found/,
  );
});
