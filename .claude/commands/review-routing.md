---
description: Adversarial review of a routing diff — correctness, gate symmetry, and payment-path risk
argument-hint: [base ref, defaults to main]
allowed-tools: Read, Grep, Glob, Bash
---

Review the routing changes on this branch as a Hyperswitch maintainer who will be paged
if connector selection breaks in production.

Diff under review (base `${1:-main}`):

- Stat: !`git diff --stat ${1:-main}...HEAD`
- Files: !`git diff --name-only ${1:-main}...HEAD`

Read the full diff, then audit against the checks below. Report findings as
`file:line — severity — issue — concrete failure scenario`. Rank by whether it breaks
CI, then by production risk. Do not pad with nitpicks.

## 1. Gate symmetry — the highest-yield check

- Every `use` gated to match its consumer? An ungated v1-only import fails
  `just clippy_v2` (`-D warnings`).
- Struct field added → is every construction site gated to match? A missed site is a
  `missing field` error in the *other* generation only.
- New `#[cfg(feature = "v1")]` function — does v2 need a counterpart, or is its absence
  deliberate and stated?

## 2. The three DSL input builders

`crates/router/src/core/payments/routing.rs` — v1 (~357), v2 (~230), payouts (~155).

- Did the diff touch one and not the others? If so, is that justified in the PR, or is
  it an omission that makes the feature work in exactly one code path?
- The v1 `.or_else(...)` fallback (~576) has no v2 equivalent. If the diff touched
  either, did it preserve or deliberately change that asymmetry?
- Payouts hardcodes `card_bin: None` / `extended_card_bin: None`. Still correct after
  this change?

## 3. Exhaustive matches in the DSL

If `DirKeyKind` or any Euclid enum gained a variant:
- Both matches in `euclid/src/frontend/dir.rs` (`DataType` ~392, and ~443)?
- `dir/lowering.rs` and `ast/lowering.rs`?
- `euclid_wasm` — CI builds it (`wasm-bulild-check.yml`); does it still compile?
- `dssa/graph.rs` — should the new key participate in contradiction/reachability
  analysis? Silently skipping it means invalid rules become saveable.

## 4. Routing correctness

- **Rule precedence and fallback**: if no rule matches, is the default connector path
  still reached? A change that turns "no match" into an error takes payments down.
- **Ordering**: does the change alter the order connectors are returned? That silently
  reroutes live traffic for existing merchants.
- **Saved rules**: are already-persisted algorithms in `routing_algorithm` still
  deserializable and evaluable? A DSL change that breaks stored rules is a data
  migration, not a code change.
- **BIN semantics**: 6-digit ISIN vs 8-digit extended BIN kept distinct? Is
  `enable_extended_card_bin` (`consts.rs:402`) still honoured?
- **Config CRUD vs evaluation**: did a change to `core/routing.rs` (CRUD) need a matching
  change in `core/payments/routing.rs` (evaluation), or vice versa?

## 5. Hot path and safety

- Anything added to the payment-time path that does I/O, a DB round-trip, or an
  unbounded loop? This runs on every payment.
- `large_futures` — did an `async fn` in the routing path grow substantially?
- Card data: is any PAN, BIN, or credential reachable via logs or a `Debug` impl?
  BINs are less sensitive than PANs but still card data — check what gets traced.
- Denied lints in added lines: `unwrap`, `expect`, `panic!`, `todo!`, `unreachable!`,
  `dbg!`, `println!`, direct indexing, `as` casts.
- Money handled as `MinorUnit`, never floats.

## 6. Scope and conventions

- Any change unrelated to the stated feature — drive-by refactors, renames, formatting
  sweeps, dependency bumps? Flag each.
- Generated files edited by hand: `Cargo.lock`, `CHANGELOG.md`, `schema.rs`,
  `schema_v2.rs`, OpenAPI spec.
- New dependency that duplicates something already in `[workspace.dependencies]`.
- Module layout `foo.rs` + `foo/`, not `foo/mod.rs`.
- Migration has a genuinely reversing `down.sql`; new columns nullable or defaulted.

## 7. Tests

- Are the new code paths covered by anything that can actually run without a live stack?
  `crates/euclid` is pure logic and testable; the router path largely is not.
- Does a test assert the *routing decision*, or only that the code did not panic?

## Verdict

End with: **ship**, or a numbered list of blocking items. For each blocker give the
concrete failure — inputs, state, and the wrong outcome — not just a rule citation.
State plainly anything you could not verify because the toolchain is unavailable.
