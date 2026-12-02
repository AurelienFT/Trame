# 0002. Autonomy zones

- Status: **Accepted**
- Date: 2026-11-30 (proposed and accepted by Aurélien)
- Scope: the model only. Nothing in the first slice enforces zones; this
  record fixes the shape so the slice does not paint us into a corner.

## Context

CLAUDE.md asks for autonomy rules set per zone of the repository, for example
"payments always need a person", and asks to plan the model even where it is
not built yet.

Rules that already hold everywhere, whatever the zone:

- only a person approves an intent;
- an author never raises its own proof level, and the host grants levels;
- work by hand and work by an agent follow the same contract.

Zones can only make things **stricter** than this baseline. A zone never
relaxes a global rule.

## Proposal

### What a zone is

A zone is a named set of path patterns (gitignore-style globs, relative to
the repository root) with a policy. Example:

```toml
# tramed.toml, committed at the repository root
[[zone]]
name = "payments"
paths = ["crates/payments/**", "migrations/*payment*"]
agent_runs = "needs_person"   # an agent may not start work here on its own
min_level = "T3"              # "Done" needs at least Double-checked
person_check = true           # a person must take part in the proof

[[zone]]
name = "docs"
paths = ["docs/**", "*.md"]
min_level = "T0"
```

Everything not matched by a zone falls into the default zone. Its policy is
the baseline unless the project sets one, which it may only make stricter:

```toml
[default]
min_level = "T2"   # every file not in a named zone needs Tested to show Done
```

The default covers only files outside every named zone. A named zone sets its
own policy, so a project can require Tested everywhere and still keep a
lighter `docs` zone. No zone, default included, can go below the baseline.

### Policy knobs

Kept to three, each one maps to a rule the core can check:

| Knob | Values | Default | What it governs |
| --- | --- | --- | --- |
| `agent_runs` | `allowed`, `needs_person` | `allowed` | Whether an agent's run may touch the zone without a person's go-ahead on the plan step it works on. |
| `min_level` | `T0`..`T3` | `T0` | The lowest proof level at which a criterion whose changes touch the zone can show as Done. Below it, the criterion shows To do, with the missing level as what is owed. |
| `person_check` | `true`, `false` | `false` | At least one person must appear on the proof (as author or as the one who raised it) for it to count in this zone. |

`T0`..`T3` are the internal codes in the configuration file, which is written
by developers. The UI shows the plain words. `T4` (Fix confirmed) is not a
valid threshold: only a fix can reach it, so a feature criterion in such a
zone could never be Done. A fix is held to the same threshold as a feature.

### When `agent_runs` is checked

The files a run touches are not known before it starts, so the check cannot
be a gate on starting a run. It happens at two points:

1. **While the run works**, where the host can see each change before it
   happens (for Claude Code, a hook on file edits). An edit inside a
   `needs_person` zone is refused unless the run is tied to a step that has a
   person's go-ahead.
2. **Once the diff exists**, for every run, whatever tool made it. If the diff
   touches a `needs_person` zone and the step has no go-ahead, proofs from
   that run do not count: the criteria show To do, and what is owed is the
   person's go-ahead. Giving it afterwards makes the proofs count.

The second point is the rule; the first only avoids wasted work. A host that
cannot intercept edits still gets the same result.

### Which zone applies

A change usually touches several files, so several zones. The policy that
applies is the **strictest of every zone touched**, knob by knob:
`needs_person` beats `allowed`, the highest `min_level` wins, `true` beats
`false` for `person_check`. There is no precedence order to get wrong and no
way for a broad zone to weaken a narrow one.

The files a run or a criterion touches come from the diff of the commit a
proof is tied to. This reuses the computation that decides which criteria a
commit reopens (planned in the "commit-tied proofs" PR).

### Where the configuration lives and who changes it

- `tramed.toml` at the repository root, committed, reviewed like code. Not in
  `.tramed/`, which is local state and not committed (decision 0001).
- `tramed.toml` itself always belongs to a built-in zone with
  `agent_runs = "needs_person"` and `person_check = true`, so an agent cannot
  loosen the rules it is held to.

### How it fits in `core`

- A `Zone` type and a `Policy` type, and one pure function:
  `policy_for(changed_paths) -> Policy`.
- The checks that use it: when an agent's run edits a file and when its diff
  is known (`agent_runs`, see above), and when deriving whether a criterion
  is Done (`min_level`, `person_check`).
- A plan step will record a person's go-ahead as a fact (who, when), the same
  way an intent records its approval.
- Glob matching will need a dependency (likely `globset`), checked and
  justified in the PR that builds it.

## What zones are not

Zones are a guardrail, not a security boundary. In the first slice an actor's
kind is declared, not verified (see the domain model), so an agent that lies
about being a person gets past `needs_person`. Real enforcement needs
authenticated identities, which come with team sync. The UI must not present
zones as more than they are.

## Alternatives considered

### A. One autonomy level per zone (for example 0 to 3)

- For: one number, easy to explain.
- Against: mixes independent questions (may an agent start? how strong must
  the proof be? must a person look?). A zone that needs strong tests but lets
  agents work freely cannot be expressed.
- Verdict: rejected in favour of three explicit knobs.

### B. Reuse `CODEOWNERS`

- For: already exists in many repositories and on GitHub.
- Against: it says who reviews, not what an agent may do or how strong a proof
  must be, and it ties Tramed to one forge's conventions.
- Verdict: rejected as the source of truth. Reading `CODEOWNERS` to suggest
  zones could come later.

### C. Precedence by order or by most specific match

- For: familiar from gitignore and CODEOWNERS.
- Against: a broad zone listed later, or a more specific pattern, can silently
  weaken a sensitive zone.
- Verdict: rejected; strictest-wins is easier to reason about.

### D. Rules in a general policy language (Rego, CEL)

- For: expressive.
- Against: a dependency and a language to learn, for three knobs.
- Verdict: rejected for now; revisit if real needs outgrow the knobs.

## Consequences

- One more committed file, `tramed.toml`, created by `tramed init` with no zones.
- Deriving Done depends on the zones touched, so changing `tramed.toml` can
  change what shows as Done. That is intended, and visible because the file
  is reviewed.
- Nothing is built in the first slice. The domain model already has what the
  checks need: the actor's kind and the commit each proof is tied to.

## Questions, answered

1. **Default zone.** The baseline by default, configurable in a `[default]`
   section that can only be stricter than the baseline.
2. **`needs_person` granularity.** Per plan step. A person gives the go-ahead
   on a step once; every attempt by an agent on that step may then touch the
   zone without asking again. Another step that touches the same zone needs
   its own go-ahead. An agent's run that is not tied to a step has no
   go-ahead, so it may not touch a `needs_person` zone.
3. **File name.** `tramed.toml` at the repository root.
