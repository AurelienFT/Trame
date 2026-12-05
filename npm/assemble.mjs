// Puts together the npm packages of one release: one package per platform,
// holding the binary built for it, and `tramed`, which depends on them all.
//
//   node npm/assemble.mjs --version 0.1.0 --binaries built --out packages
//
// `built/<target>/tramed` is the binary for each Rust target named in
// `tramed/lib/platforms.json`. A missing one is an error: a release without
// one of its platforms would leave `npx tramed` broken there. `--only-built`
// leaves the missing platforms out instead, to try the packages on one
// machine.
//
// Prints the directories to publish, in order: `tramed` comes last, so that
// it is never published before what it depends on.

import { chmodSync, copyFileSync, cpSync, existsSync, mkdirSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { parseArgs } from "node:util";

const here = dirname(fileURLToPath(import.meta.url));
const main = join(here, "tramed");

function readJson(path) {
  return JSON.parse(readFileSync(path, "utf8"));
}

function writeJson(path, value) {
  writeFileSync(path, `${JSON.stringify(value, null, 2)}\n`);
}

/**
 * Writes the packages under `out` and returns their directories in the order
 * to publish them.
 */
export function assemble({ version, binaries, out, onlyBuilt = false }) {
  if (!/^\d+\.\d+\.\d+(-[0-9A-Za-z.-]+)?$/.test(version ?? "")) {
    throw new Error(`"${version}" is not a version like 1.2.3`);
  }
  const platforms = readJson(join(main, "lib", "platforms.json"));
  const manifest = readJson(join(main, "package.json"));

  rmSync(out, { recursive: true, force: true });
  const directories = [];
  const dependencies = {};
  for (const [key, { package: name, target }] of Object.entries(platforms)) {
    const binary = join(binaries, target, "tramed");
    if (!existsSync(binary)) {
      if (onlyBuilt) {
        continue;
      }
      throw new Error(`no binary for ${key}: ${binary} is missing`);
    }
    const [os, cpu] = key.split("-");
    const directory = join(out, `cli-${key}`);
    mkdirSync(join(directory, "bin"), { recursive: true });
    copyFileSync(binary, join(directory, "bin", "tramed"));
    chmodSync(join(directory, "bin", "tramed"), 0o755);
    writeJson(join(directory, "package.json"), {
      name,
      version,
      description: `The tramed binary for ${key}. Install \`tramed\` instead.`,
      homepage: manifest.homepage,
      repository: { ...manifest.repository, directory: "npm" },
      license: manifest.license,
      os: [os],
      cpu: [cpu],
      files: ["bin"],
    });
    writeFileSync(
      join(directory, "README.md"),
      `# ${name}\n\nThe \`tramed\` binary for ${key}. It is installed by the ` +
        "[`tramed`](https://www.npmjs.com/package/tramed) package: install that one.\n",
    );
    dependencies[name] = version;
    directories.push(directory);
  }
  if (directories.length === 0) {
    throw new Error(`no binary found under ${binaries}`);
  }

  const directory = join(out, "tramed");
  cpSync(main, directory, { recursive: true });
  // Each platform package is pinned to this very version: the binary a
  // version of `tramed` runs is the one released with it.
  writeJson(join(directory, "package.json"), {
    ...manifest,
    version,
    optionalDependencies: dependencies,
  });
  directories.push(directory);
  return directories;
}

if (process.argv[1] && resolve(process.argv[1]) === fileURLToPath(import.meta.url)) {
  const { values } = parseArgs({
    options: {
      version: { type: "string" },
      binaries: { type: "string" },
      out: { type: "string" },
      "only-built": { type: "boolean", default: false },
    },
  });
  try {
    if (!values.binaries || !values.out) {
      throw new Error("usage: assemble.mjs --version <x.y.z> --binaries <dir> --out <dir> [--only-built]");
    }
    const directories = assemble({
      version: values.version,
      binaries: values.binaries,
      out: values.out,
      onlyBuilt: values["only-built"],
    });
    console.log(directories.join("\n"));
  } catch (error) {
    console.error(`error: ${error.message}`);
    process.exit(1);
  }
}
