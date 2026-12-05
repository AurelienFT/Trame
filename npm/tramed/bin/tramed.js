#!/usr/bin/env node
"use strict";

// Runs the `tramed` binary for this machine with the arguments given, and
// ends as it ends. Standard input and output are the binary's own: an agent
// talks to `tramed mcp` through them.

const { spawn } = require("node:child_process");
const { BinaryNotFound, binaryPath } = require("../lib/platform.js");

let binary;
try {
  binary = binaryPath();
} catch (error) {
  if (!(error instanceof BinaryNotFound)) {
    throw error;
  }
  console.error(`error: ${error.message}`);
  process.exit(1);
}

const child = spawn(binary, process.argv.slice(2), { stdio: "inherit" });

// What stops this process must stop the binary. From a terminal the binary
// already receives the signal itself; receiving it twice does no harm.
const signals = ["SIGINT", "SIGTERM", "SIGHUP"];
for (const signal of signals) {
  process.on(signal, () => child.kill(signal));
}

child.on("error", (error) => {
  console.error(`error: could not run ${binary}: ${error.message}`);
  process.exit(1);
});

child.on("exit", (code, signal) => {
  if (signal) {
    // End the way the binary ended, so the caller sees the same thing.
    for (const handled of signals) {
      process.removeAllListeners(handled);
    }
    process.kill(process.pid, signal);
    return;
  }
  process.exit(code ?? 1);
});
