---
description: Final pre-submission audit of the take-home — completeness, CI-readiness, and honest gaps
argument-hint: [base ref, defaults to main]
allowed-tools: Read, Grep, Glob, Bash
---

Audit this branch as the reviewer of a take-home assignment, not as its author. Assume
the reviewer will read the diff carefully and try to run it.

Current state:

- Branch: !`git branch --show-current`
- Commits: !`git log --oneline ${1:-main}..HEAD`
- Stat: !`git diff --stat ${1:-main}...HEAD`
- Working tree: !`git status --short`

## 1. Does it do what was asked?

Restate the assignment requirement in one sentence, then map each part of it to the code
that satisfies it (`file:line`). Anything you cannot map is either missing or was never
required — say which. Flag scope creep as firmly as scope gaps: unrequested changes cost
credibility.

## 2. Would CI pass?

Walk the gates this repo actually runs and give each a verdict with evidence:

| Gate | Check |
|---|---|
| `CI-pr.yml` → `scripts/ci-checks.sh` | Clippy over every workspace member transitively affected by the diff |
| v1 lints | `just clippy` clean |
| v2 lints | `just clippy_v2` clean (`-D warnings`) |
| `wasm-bulild-check.yml` | `euclid_wasm` builds — mandatory if `euclid` changed |
| `migration-check.yaml` | Every `up.sql` reversed by its `down.sql` |
| `validate-openapi-spec.yml` | Spec regenerated if a wire type moved |
| `pr-title-spell-check.yml` | Title spell-clean against `.typos.toml` |
| `pr-convention-checks.yml` | Conventional Commit type from `cog.toml`: `feat fix perf refactor test docs chore build ci`, with a scope |

Scan added lines for denied lints directly:

!`git diff ${1:-main}...HEAD -U0 | grep -E '^\+' | grep -nE '\.unwrap\(\)|\.expect\(|panic!|todo!|unimplemented!|unreachable!|dbg!|println!|eprintln!| as [ui](8|16|32|64|size)' || echo "no denied-lint hits in added lines"`

Any hit inside `#[cfg(test)]` is fine; anywhere else is a CI failure.

## 3. Feature-gate audit

The most likely way this branch fails a reviewer's build: it compiles under v1 and not
v2. For every changed file, confirm gates are symmetric — imports, struct fields,
construction sites, and function pairs. List any file where you are not confident.

If the diff touched `crates/router/src/core/payments/routing.rs`, state what happened to
all three builders (v1 ~357, v2 ~230, payouts ~155) and whether the v1-only `.or_else`
fallback (~576) was handled.

## 4. Craft signals a reviewer will look for

- **Reused vs reinvented** — did the change extend existing abstractions (`DirKeyKind`,
  `MinorUnit`, existing error variants, existing validators) or bolt on a parallel
  mechanism? Cite the existing thing that should have been used, if any.
- **Diff hygiene** — unrelated edits, leftover debug output, commented-out code, TODOs,
  reformatting of untouched lines.
- **Generated files** — `Cargo.lock`, `CHANGELOG.md`, `schema.rs`, `schema_v2.rs`,
  OpenAPI spec must not be hand-edited.
- **Error handling** — specific `ApiErrorResponse` / `RoutingError` variants with
  `.attach_printable` context, not a blanket `InternalServerError`.
- **Tests** — do they assert an actual routing decision, and can a reviewer run them
  without Postgres, Redis, or connector credentials?
- **Commit history** — readable, conventional, not one 40-file `wip` commit.

## 5. Reproducibility for the reviewer

- Is there a note saying exactly how to build and test the change?
- Does that path require infrastructure the reviewer will not have?
- **This machine has no Rust toolchain** (no `cargo`, `rustup`, `just`, `jq`, `docker`).
  If the gates were never executed here, the submission must say so rather than implying
  a green build. State clearly which checks were run and which were only reasoned about.

## Output

```
REQUIREMENT COVERAGE
  <part> → <file:line>   | MISSING: <part>

CI VERDICT
  <gate> — pass / fail / NOT RUN (why)

BLOCKERS   (ranked; each with the concrete failure)
NICE-TO-HAVE
HONEST GAPS  (what is untested, unverified, or knowingly incomplete)

VERDICT: submit / fix blockers first
```

Be blunt. A reviewer finding a problem you did not flag is worse than you flagging it
yourself. Never mark a gate green that you did not actually observe pass.
