---
description: Write runnable tests for routing/Euclid code, targeting decisions rather than absence of panics
argument-hint: <what to test, e.g. "BIN matching in the v1 DSL input builder">
allowed-tools: Read, Edit, Write, Grep, Glob, Bash
---

Write tests for: **$ARGUMENTS**

## First: decide what is actually testable here

Be honest about the tiers before writing anything.

| Target | Runnable without infra? | Where |
|---|---|---|
| Euclid rule evaluation, lowering, DSL parsing | **Yes** — pure logic | `crates/euclid/src/**` inline `#[cfg(test)]`, `crates/euclid/tests/` |
| DIR key → `DataType` mapping, serde round-trips | **Yes** | `crates/euclid/src/frontend/dir.rs` |
| Transformer / `TryFrom` conversions | **Yes** | next to the impl |
| `make_dsl_input*` builders | **Partly** — needs constructed domain input, no DB | `core/payments/routing.rs` |
| Routing CRUD (`core/routing.rs`) | **No** — needs DB + merchant context | — |
| End-to-end connector selection | **No** — needs running stack | `cypress-tests/` |

Prioritise the top rows. A test that needs Postgres, Redis, and connector credentials
will not run for a reviewer, so it proves nothing. If the thing you were asked to test
genuinely is not unit-testable, say so and test the largest pure-logic slice of it
instead — then state what remains uncovered.

## Test the routing decision, not the absence of a panic

Weak: `assert!(result.is_ok())`.
Strong: given this input and this rule set, **this specific connector list comes back in
this order**.

For Euclid work, the shape that carries real signal:

```rust
#[cfg(test)]
mod tests {
    use super::*;

    fn payment_input_with_bin(bin: &str) -> dsl_inputs::PaymentInput {
        // build a minimal PaymentInput; unwrap is fine here
    }

    #[test]
    fn card_bin_rule_selects_expected_connector() {
        // 1. build a rule that matches on card_bin
        // 2. build BackendInput with a matching BIN
        // 3. evaluate
        // 4. assert the exact connector selected
    }

    #[test]
    fn non_matching_bin_falls_through_to_default() {
        // the fallback path is the one that takes payments down when it breaks
    }
}
```

`unwrap`/`expect`/`panic` are **allowed in tests** — `.clippy.toml` sets
`allow-unwrap-in-tests`, `allow-expect-in-tests`, `allow-panic-in-tests`,
`allow-dbg-in-tests`, `allow-print-in-tests`. Do not contort test setup to avoid them.

## Cases that must be covered for routing changes

- **Match** — the rule fires and selects what it should.
- **No match** — falls through to the default/fallback connector. Never let this be
  untested; it is the outage case.
- **Boundary** — for BIN work: exactly 6 digits vs exactly 8, and the 6-vs-8 distinction
  between `card_bin` and `extended_card_bin`. Compare against the blocklist validators
  (`core/blocklist/utils.rs:132,144`) which enforce those exact lengths.
- **Absent input** — `PaymentInput.card_bin` is `Option<String>`; test `None`.
  Remember `make_dsl_input_for_payouts` always passes `None`.
- **Both generations** — if the code is gated, the test must be gated to match, and you
  should state whether a v2 equivalent is needed.
- **Serde round-trip** — a new DIR key must serialize and deserialize under its `strum`
  name (`card_bin`, `extended_card_bin` style, snake_case).
- **Stored-rule compatibility** — if the DSL changed, assert an existing serialized rule
  still deserializes.

## Placement and gating

- Inline `#[cfg(test)] mod tests` next to the code, matching the surrounding file's
  convention.
- Gate tests with the same `cfg(feature = ...)` as the code under test, or they break the
  other generation's build.
- `crates/euclid/benches/backends.rs` exists — if the change is on the payment hot path,
  consider whether a bench case is warranted, but do not add one speculatively.

## Run them

```bash
cargo test -p euclid  --no-default-features --features v1
cargo test -p router  --no-default-features --features v1,redis-rs <test_name>
```

There is **no `just test` recipe** — do not invent one.

## Report

List each test: name, what it pins down, and its real pass/fail output. Then state
explicitly what is still uncovered and why (needs DB, needs credentials, needs a live
connector). Do not describe a test as passing unless you observed it pass.
