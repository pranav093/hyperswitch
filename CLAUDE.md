# Hyperswitch — working notes for Claude

Rust payment orchestrator. Cargo workspace, 38 crates under `crates/`.
`router` (~758 files) and `hyperswitch_connectors` (~337 files, 150 connectors) dominate.

## The three rules that matter most

1. **`--all-features` does not work.** `v1` and `v2` are mutually exclusive Cargo
   features. Always build through `just`, which computes the correct feature set.
   → `.claude/docs/feature-flags.md`
2. **`.unwrap()`, `.expect()`, `panic!`, `todo!`, `a[i]` indexing, and `as` casts are
   lint-denied workspace-wide** (`Cargo.toml` `[workspace.lints]`). Use `error_stack`.
   → `.claude/docs/error-handling.md`
3. **Formatting needs nightly**: `just fmt` → `cargo +nightly fmt`. Plain `cargo fmt`
   silently skips the import grouping in `.rustfmt.toml` and CI will fail.

## Verify loop

```
just fmt              # nightly rustfmt, --all
just check            # cargo check, v1 feature set
just clippy           # v1 lints  — this is what CI gates on
just clippy_v2        # v2 lints  — required if you touched v2-gated code
just precommit        # == fmt + clippy
```

Full-workspace clippy takes minutes. Scope while iterating; run the full gate before
declaring done. → `.claude/docs/build-cookbook.md`

## Reference docs (read on demand, not upfront)

| File | Read it when |
|---|---|
| `.claude/docs/build-cookbook.md` | Building, testing, or a `just` recipe misbehaves |
| `.claude/docs/feature-flags.md` | Adding/editing anything behind `#[cfg(feature = ...)]` |
| `.claude/docs/error-handling.md` | Writing any fallible code (i.e. almost always) |
| `.claude/docs/architecture-map.md` | "Where does X live?" / adding a field or endpoint |
| `.claude/docs/routing-euclid.md` | Touching routing, the Euclid DSL, or BIN rules |

## Conventions

- Commits follow Conventional Commits (`cog.toml`); PR titles are spell-checked in CI.
  Types: `feat fix perf refactor test docs chore build ci`. Scope in parens, e.g.
  `feat(routing): support BIN-based rules`.
- `unsafe_code = "forbid"` workspace-wide.
- Rust edition 2021, MSRV 1.85.0.

## Do not

- Edit `Cargo.lock`, `CHANGELOG.md`, or `crates/openapi/openapi_spec*.json` by hand —
  all three are generated.
- Add a dependency without checking it isn't already in `[workspace.dependencies]`.
- Assume a test suite exists for what you changed. There is no `just test`; see the
  build cookbook for what actually runs.
