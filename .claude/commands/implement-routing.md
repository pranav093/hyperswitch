---
description: Execute an approved routing plan one compiling stage at a time, with gate discipline
argument-hint: <stage number or description, e.g. "stage 2" or "populate BIN in all three builders">
allowed-tools: Read, Edit, Write, Grep, Glob, Bash
---

Implement: **$ARGUMENTS**

This assumes an approved plan from `/plan-feature`. If there is none, stop and ask for
one — do not improvise a routing change across 38 crates.

## Execute one stage only

Do the named stage, verify it, report, and stop. Do not roll into the next stage without
being asked. If the stage turns out to be larger than planned, say so and propose a split
rather than silently expanding scope.

Before the first edit, restate in two or three sentences: what you are changing, in which
files, and why. If you cannot state that clearly, you are not ready to edit.

## Order within a stage

1. `euclid` DSL (`frontend/dir.rs`, `dir/enums.rs`, lowering, `backend/inputs.rs`)
2. `api_models` → `hyperswitch_domain_models` → `diesel_models`
3. `crates/router/src/core/...`
4. `crates/router/src/routes/...` and `routes/app.rs`

Migration before any Diesel struct that depends on it.

## Non-negotiables while editing

**Exhaustive matches.** Adding a `DirKeyKind` variant requires arms in *both* matches in
`euclid/src/frontend/dir.rs` (`DataType` ~392 and the second ~443), plus
`dir/lowering.rs` and `ast/lowering.rs`. Search for every match on the enum before
declaring the edit done:

```bash
rg -n "DirKeyKind::" crates/euclid/src crates/euclid_wasm/src
```

**All three DSL input builders.** `crates/router/src/core/payments/routing.rs`:
`make_dsl_input` v1 (~357), `make_dsl_input` v2 (~230), `make_dsl_input_for_payouts`
(~155). Payouts may legitimately pass `None` — but that must be a decision you state,
not an omission. The v1 builder's `.or_else(...)` fallback (~576) has no v2 counterpart;
if you touch one, say what you did about the other.

**Feature gates.** Gate at the smallest scope that compiles — a function or `impl`, not a
module. Every `use` needed by only one arm must carry the same `cfg` as its consumer;
an ungated import is the classic "passes `just clippy`, fails `just clippy_v2` with
unused import" failure.

**Error handling.** No `unwrap`, `expect`, `panic!`, `todo!`, `unreachable!`, direct
indexing, or `as` casts — all lint-denied workspace-wide. Use
`.change_context(errors::ApiErrorResponse::<Variant>)?` and `.attach_printable(...)`.
Pick the error variant that matches what nearby code in the same function uses. Routing
has its own `RoutingError` in the evaluation path — check which is expected before
reaching for `ApiErrorResponse`. See `.claude/docs/error-handling.md`.

**Money.** `common_utils::types::MinorUnit`. Never floats, never ad-hoc arithmetic.

**Reuse.** Search before you add. A new helper that duplicates an existing one is a
review failure even if it compiles.

## Verify the stage

```bash
git diff -U0 | grep -E '^\+' | grep -nE '\.unwrap\(\)|\.expect\(|panic!|todo!|unreachable!|dbg!|println!| as [ui][0-9]'
just fmt
cargo check -p euclid --no-default-features --features v1     # or the stage's crate
just clippy
just clippy_v2                                                 # if v2 or shared code moved
```

If `euclid` changed, confirm `euclid_wasm` still builds — CI gates it.

## Report

```
STAGE: <name> — <complete | blocked>
Files changed: <path:line> — <what and why>
Gates applied: <per file>
All match sites updated: <list them>
All three builders addressed: <v1 / v2 / payouts — what each does now>
Verification: <exact commands run, and their real output>
Not done / deferred: <anything, with reason>
Next stage: <name>
```

Report actual command output. If the toolchain is unavailable on this machine, say the
verification could not run — never imply a gate passed that did not execute.
