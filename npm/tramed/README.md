# Tramed

**Ship what you meant.**

Tramed follows every feature from the first sentence to production and shows
the evidence before anything ships, whether an agent wrote the code or a
person did.

```sh
npx tramed init
```

Run it in a git repository. `npx tramed --help` lists the other commands.

To have `tramed` as a command of its own:

```sh
npm install --global tramed
```

This package holds no code of Tramed itself: it runs the `tramed` binary
built for your machine, which npm installs with it. Binaries exist for macOS
and Linux, on arm64 and x64.

More at [tramed.app](https://tramed.app).
