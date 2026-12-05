"use strict";

// Finds the `tramed` binary for the machine this runs on.
//
// The binary is not in this package. Each platform has a package of its own
// (`@tramed/cli-darwin-arm64`, …), listed here as an optional dependency, and
// npm installs the one that matches the machine.

const platforms = require("./platforms.json");

/** The package that holds the binary for `platform` and `arch`, if any. */
function packageFor(platform, arch) {
  const entry = platforms[`${platform}-${arch}`];
  return entry ? entry.package : null;
}

/** The platforms a binary is published for, as `os-cpu`. */
function supported() {
  return Object.keys(platforms).sort();
}

class BinaryNotFound extends Error {}

/**
 * The path of the binary to run. `TRAMED_BINARY` names one to run instead of
 * the installed one, to try a build that is not published.
 *
 * `resolve` is `require.resolve`, given so that tests can stand in for it.
 */
function binaryPath({
  platform = process.platform,
  arch = process.arch,
  env = process.env,
  resolve = require.resolve,
} = {}) {
  if (env.TRAMED_BINARY) {
    return env.TRAMED_BINARY;
  }
  const name = packageFor(platform, arch);
  if (!name) {
    throw new BinaryNotFound(
      `Tramed has no build for ${platform}-${arch} yet. ` +
        `It is built for: ${supported().join(", ")}.`,
    );
  }
  try {
    return resolve(`${name}/bin/tramed`);
  } catch {
    throw new BinaryNotFound(
      `The package ${name}, which holds Tramed for this machine, is not installed. ` +
        "It is an optional dependency: install again without `--omit=optional` " +
        "(or `--no-optional`).",
    );
  }
}

module.exports = { BinaryNotFound, binaryPath, packageFor, supported };
