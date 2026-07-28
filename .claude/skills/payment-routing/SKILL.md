---
name: payment-routing
description: How connector selection actually works in Hyperswitch — the Euclid rule DSL, the three routing algorithm kinds, BIN and eligibility matching, fallback and retry interaction, and the failure modes that reroute live traffic. Use when changing routing behaviour, adding a DSL key, or debugging why a payment went to the wrong connector.
---

# Payment routing

Routing answers one question at payment time: **which connector handles this payment,
and in what order do we fall back?** Getting it wrong does not throw an error — it
silently sends money down a different path. Treat every change here as production-risk.

## Four subsystems people conflate

| Subsystem | Where | Answers |
|---|---|---|
| **Config CRUD** | `router/src/core/routing.rs` (+ `routing/helpers.rs`, `transformers.rs`) | Store, link, activate merchant rules |
| **Evaluation** | `router/src/core/payments/routing.rs` (+ `routing/utils.rs`) | Which connector, right now |
| **Dynamic routing** | `external_services/src/grpc_client/dynamic_routing/`, stats in `diesel_models/src/dynamic_routing_stats.rs` | Success-rate / elimination / contract scoring, behind the `dynamic_routing` feature |
| **Eligibility** | `hyperswitch_constraint_graph`, `kgraph_utils` | *Can* this connector do this payment method at all |

Eligibility filters the candidate set; routing orders it. A connector missing from the
result is often an eligibility problem misdiagnosed as a routing bug.

## The Euclid DSL pipeline

Merchant rules compile through four stages in `crates/euclid/`:

```
AST    frontend/ast.rs, ast/parser.rs      parsed rule text
 │     ast/lowering.rs
DIR    frontend/dir.rs, dir/enums.rs       typed, validated keys  ← most changes land here
 │     dir/lowering.rs
VIR    frontend/vir.rs                     valued IR
 │
Exec   backend/interpreter.rs, backend/vir_interpreter.rs
       backend/inputs.rs                   runtime input structs
```

`dssa/` (`analyzer.rs`, `graph.rs`, `state_machine.rs`, `truth.rs`) performs static
analysis — contradictory and unreachable rules are rejected *before* being saved. A new
key that skips `dssa/graph.rs` means merchants can save rules that can never fire.

`euclid_wasm` compiles the same DSL for the dashboard rule builder, and **CI builds it**
(`.github/workflows/wasm-bulild-check.yml`).

## Runtime input: `BackendInput`

`euclid/src/backend/inputs.rs` defines the structs fed to the interpreter — `PaymentInput`
(~27), `PaymentMethodInput` (~19), `MandateData` (~12), `AcquirerDataInput` (~43),
`CustomerDeviceDataInput` (~49), `IssuerDataInput` (~56), all wrapped in `BackendInput`
(~62).

`crates/router/src/core/payments/routing.rs` builds it in **three** places. All three
must stay consistent; this is the most common routing defect in the repo:

| Builder | Gate | ~Line | Behaviour |
|---|---|---|---|
| `make_dsl_input_for_payouts` | `payouts` | 155 | `card_bin: None`, `extended_card_bin: None` — hardcoded |
| `make_dsl_input` | `v2` | 230 | Populates from `payment_method_data` (~302, ~309) |
| `make_dsl_input` | `v1` | 357 | Populates, **plus** an `.or_else(...)` fallback (~576) that v2 has no counterpart for |

That v1/v2 asymmetry is real. Before changing either, decide and state whether you are
preserving it or fixing it.

## Card BIN routing — already implemented

Do not re-add this. It exists:

- `DirKeyKind::CardBin` — `euclid/src/frontend/dir.rs:82-88`, serialized `card_bin`,
  documented as "First 4 to 6 digits", `props(Category = "Payment Methods")`.
- `DirKeyKind::ExtendedCardBin` — same file, `:89-95`, `extended_card_bin`, "First 8
  digits".
- Both map to `DataType::StrValue` (~392) and appear again in a second match (~443).
- `strum` serializations: `euclid/src/types.rs:39-41`.
- Fields: `PaymentInput.card_bin`, `.extended_card_bin` (`backend/inputs.rs`).
- Extraction: `get_card_isin()` (6 digits) and `get_extended_card_bin()` (8 digits) in
  `crates/cards/src/validate.rs:31,35`.
- Runtime flag: `enable_extended_card_bin` (`router/src/consts.rs:402`).

Length semantics are enforced elsewhere too — the blocklist validates exactly 6 and
exactly 8 digits (`core/blocklist/utils.rs:132,144`). Mirror those semantics; do not
couple to that system.

## Adding a DIR key — complete checklist

1. `euclid/src/frontend/dir.rs` — the `DirKeyKind` variant with `strum` serialize,
   `detailed_message`, `props(Category = ...)`.
2. **Both** matches in that file — `DataType` (~392) and the second (~443). Missing
   either is a compile error; getting the `DataType` wrong is a silent semantic bug.
3. `dir/lowering.rs` and `ast/lowering.rs`.
4. `euclid/src/types.rs` if a serialization name is needed.
5. `backend/inputs.rs` — the field on the right `*Input` struct.
6. **All three** `make_dsl_input*` builders. Explicit `None` is acceptable; silence is
   not.
7. `dssa/graph.rs` if the key should participate in contradiction analysis.
8. Verify `euclid_wasm` builds.
9. `just clippy` **and** `just clippy_v2`.

## Failure modes to reason about before shipping

- **Fallback erosion.** If no rule matches, the default connector path must still be
  reached. A change that turns "no match" into an error is an outage.
- **Order changes.** Reordering the returned connector list silently reroutes existing
  merchants' live traffic. This is a behaviour change even when no test fails.
- **Stored rules.** Algorithms already persisted in `routing_algorithm` must remain
  deserializable and evaluable. A DSL change that breaks them is a data migration.
- **Retry interaction.** Routing produces an ordered list; `core/payments/retry.rs` walks
  it under GSM control. A routing change that shortens the list changes retry behaviour
  too.
- **Hot path cost.** Evaluation runs on every payment. No I/O, no DB round-trips, no
  unbounded loops inside the interpreter path.
- **CRUD vs evaluation drift.** A new rule shape accepted by `core/routing.rs` but not
  handled in `core/payments/routing.rs` produces rules that save and never fire.

## Storage and API surface

- Wire: `crates/api_models/src/routing.rs`
- Domain: `crates/hyperswitch_domain_models/src/routing.rs`
- Rows: `crates/diesel_models/src/routing_algorithm.rs`
- Routes (`routes/app.rs`): v1 `web::scope("/routing")` (~1133) with
  `routing_create_config`, `routing_retrieve_config`, `routing_retrieve_linked_config`,
  `list_routing_configs`, `routing_unlink_config`, `upsert_decision_manager_config`,
  `upsert_surcharge_decision_manager_config`, `migrate_routing_rules_for_profile`;
  v2 `web::scope("/v2/routing-algorithms")` (~1116). Handlers take a `TransactionType`
  (`Payment`, and payout variants) — check you are wiring the right one.

## Testing

`crates/euclid` is pure logic and is where meaningful routing tests belong; the router
evaluation path needs a merchant context and DB. Assert the **selected connector and its
order**, not `is_ok()`. Always cover the no-match fallback case. Benches live at
`crates/euclid/benches/backends.rs`.

```bash
cargo test -p euclid --no-default-features --features v1
```
