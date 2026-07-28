---
description: Produce a staged, gate-aware implementation plan for a Hyperswitch routing feature
argument-hint: <feature, e.g. "route by card BIN range with issuer fallback">
allowed-tools: Read, Grep, Glob, Bash
---

Plan the implementation of: **$ARGUMENTS**

Plan only — write no code. If `/analyse-routing` has not been run for this area, do that
investigation first; a plan built on assumed file locations is worthless here.

## Before planning, confirm three things by reading

1. **Does it already exist?** Card BIN is already a first-class DSL key —
   `DirKeyKind::CardBin` and `ExtendedCardBin` (`euclid/src/frontend/dir.rs:82-95`),
   `PaymentInput.card_bin` / `.extended_card_bin` (`euclid/src/backend/inputs.rs:27-41`),
   extraction via `get_card_isin()` / `get_extended_card_bin()`
   (`crates/cards/src/validate.rs:31,35`), runtime flag `enable_extended_card_bin`
   (`crates/router/src/consts.rs:402`). Extending existing machinery is almost always
   correct; adding a parallel mechanism almost always is not.
2. **Which generation?** v1, v2, or both. This decides the shape of every step and
   whether `just clippy_v2` gates the work.
3. **Is there an existing abstraction to reuse?** A `DirKeyKind` variant, a `DataType`,
   an `ApiErrorResponse` variant, a `MinorUnit` conversion, a blocklist BIN validator
   (`core/blocklist/utils.rs:132,144`) worth mirroring rather than duplicating.

## Plan format

State the approach in 3-5 sentences first — what changes, where, and why this shape
rather than the obvious alternative. Then:

```
STAGE n: <name>
  Files:    <path:line> — <edit>
  Gates:    <cfg(feature = "...") required, per file>
  Rationale:<why this stage exists and why it comes here>
  Compiles: <the exact cargo/just command that proves this stage>
  Reversible: <yes | no — and if no, why the risk is acceptable>
```

Rules for staging:

- **Every stage must compile on its own.** A stage that only compiles once a later stage
  lands is mis-staged — split or reorder it.
- **Bottom-up through the layers**: `euclid` DSL changes before `router` population;
  `api_models` → `hyperswitch_domain_models` → `diesel_models` before `core` before
  `routes`. Migration before the Diesel struct that depends on it.
- **Exhaustive-match stages are their own stage.** Adding a `DirKeyKind` variant breaks
  the `DataType` match (~line 392) *and* the second match (~line 443) in the same file,
  plus lowering in `dir/lowering.rs` and `ast/lowering.rs`.
- **All three `make_dsl_input*` builders** in `core/payments/routing.rs` (v1 ~357,
  v2 ~230, payouts ~155) are one stage. Populating one and not the others produces a
  feature that silently works in exactly one code path.

## Required sections after the stages

**Feature-gate matrix** — for each file, whether the edit is v1-only, v2-only, or shared,
and therefore whether `just clippy_v2` must pass.

**Downstream impact** — check and state yes/no with reasoning for each:
- `euclid_wasm` build (CI gates it: `.github/workflows/wasm-bulild-check.yml`)
- `dssa/graph.rs` constraint analysis participation
- `kgraph_utils` payment-method eligibility
- Database migration (`migrations/` vs `v2_migrations/` vs `v2_compatible_migrations/`)
- OpenAPI regeneration (`validate-openapi-spec.yml`)
- Dashboard rule builder, via the WASM DSL surface

**Test plan** — per stage, what is unit-testable without live infrastructure. Be honest:
Cypress and connector tests need a running stack and credentials. `euclid` is pure logic
and is the realistic place for meaningful tests.

**Risks** — ranked. Call out anything touching the payment-time hot path, anything that
changes connector selection for existing merchants' saved rules, and any migration that
is not cleanly reversible.

**Explicitly out of scope** — what you are deliberately not doing, so review does not
flag it as an omission.

End with the smallest first stage that produces something verifiable, and stop for
approval before implementing.
