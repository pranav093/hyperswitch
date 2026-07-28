# Routing and the Euclid DSL

Read this before touching routing. The branch `feature/bin-routing` lives here.

## The two `routing` modules — don't confuse them

| Path | Responsibility |
|---|---|
| `crates/router/src/core/routing.rs` (+ `routing/helpers.rs`, `routing/transformers.rs`) | **CRUD** on routing configs: create/retrieve/link/unlink/activate algorithms, decision manager, surcharge |
| `crates/router/src/core/payments/routing.rs` (+ `routing/transformers.rs`, `routing/utils.rs`) | **Evaluation** at payment time: builds the DSL input, runs the interpreter, picks connectors |

Config storage: `crates/diesel_models/src/routing_algorithm.rs`.
Domain types: `crates/hyperswitch_domain_models/src/routing.rs`.
Wire types: `crates/api_models/src/routing.rs`.
Routes: `crates/router/src/routes/app.rs` — v1 `web::scope("/routing")`, v2
`web::scope("/v2/routing-algorithms")`.

## The Euclid pipeline

`crates/euclid/` compiles merchant rules through four stages:

```
AST   frontend/ast.rs, ast/parser.rs        parsed rule text
 │    ast/lowering.rs
DIR   frontend/dir.rs, dir/enums.rs         Domain Intermediate Representation
 │    dir/lowering.rs                       (typed, validated keys)
VIR   frontend/vir.rs                       Valued IR, ready to execute
 │
Backend  backend/interpreter.rs, backend/vir_interpreter.rs
         backend/inputs.rs                  the input struct fed at runtime
```

Static analysis lives in `dssa/` — `analyzer.rs`, `graph.rs`, `state_machine.rs`,
`truth.rs`. It catches contradictory or unreachable rules before they're saved.

`crates/euclid_wasm/` compiles the same DSL to WASM for the dashboard rule builder.
**CI builds it** (`.github/workflows/wasm-bulild-check.yml`), so a new DIR key that
doesn't compile under WASM breaks the build.

## BIN routing: what already exists

Card BIN is **already a first-class DSL key**. Don't re-add it.

- `crates/euclid/src/frontend/dir.rs:82-95` — `DirKeyKind::CardBin` (serialized
  `card_bin`, "First 4 to 6 digits") and `DirKeyKind::ExtendedCardBin`
  (`extended_card_bin`, "First 8 digits"). Both `props(Category = "Payment Methods")`.
- Same file, ~line 392 — both map to `types::DataType::StrValue`.
- `crates/euclid/src/types.rs:39-41` — strum serializations.
- `crates/euclid/src/backend/inputs.rs:27-41` — `PaymentInput { card_bin: Option<String>,
  extended_card_bin: Option<String>, ... }`, carried inside `BackendInput`.

### Where the values get populated

`crates/router/src/core/payments/routing.rs` has **three** `BackendInput` builders — all
must stay consistent:

| Function | Gate | Line | BIN handling |
|---|---|---|---|
| `make_dsl_input_for_payouts` | `#[cfg(feature = "payouts")]` | ~155 | `card_bin: None`, `extended_card_bin: None` — hardcoded |
| `make_dsl_input` | `#[cfg(feature = "v2")]` | ~230 | populated from `payment_method_data` (~302, ~309) |
| `make_dsl_input` | `#[cfg(feature = "v1")]` | ~357 | populated, with a fallback branch (~540-600) |

The v1 builder has extra fallback logic (`card_bin.or_else(...)`) that the v2 builder
lacks — worth reading both before changing either.

Extraction helpers: `crates/cards/src/validate.rs` — `get_card_isin()` (6 digits) and
`get_extended_card_bin()` (8 digits) on the card number type.

Extended BIN is feature-flagged at runtime via the config key
`enable_extended_card_bin` (`crates/router/src/consts.rs:402`).

### Adding a new DIR key — the full checklist

1. `euclid/src/frontend/dir.rs` — add the `DirKeyKind` variant with `strum` serialize,
   `detailed_message`, and `props(Category = ...)`.
2. Same file — add arms to the `DataType` match **and** the second match (~line 443);
   a non-exhaustive match is a compile error.
3. `euclid/src/frontend/dir/lowering.rs` and `ast/lowering.rs` — lowering arms.
4. `euclid/src/backend/inputs.rs` — add the field to the relevant `*Input` struct.
5. **All three** `make_dsl_input*` functions in
   `crates/router/src/core/payments/routing.rs` — populate or explicitly `None`.
6. `euclid/src/dssa/graph.rs` — if the key participates in constraint analysis.
7. Check `euclid_wasm` still builds.
8. `just clippy` **and** `just clippy_v2`.

## Related but distinct

- **Dynamic routing** (success-rate / elimination / contract): gRPC, behind the
  `dynamic_routing` feature. `crates/external_services/src/grpc_client/dynamic_routing/`,
  stats in `crates/diesel_models/src/dynamic_routing_stats.rs`.
- **Blocklist** also matches on BINs (`core/blocklist/`) with its own
  `BlocklistDataKind::{CardBin, ExtendedCardBin}` and 6/8-digit validation. Separate
  system from routing — useful as a reference for BIN validation, not something to
  couple to.
- **Constraint graph** (`hyperswitch_constraint_graph`, `kgraph_utils`) filters eligible
  payment methods; runs alongside, not inside, the Euclid interpreter.

## Testing routing changes

`crates/euclid/` has unit tests and `benches/backends.rs`. The realistic loop:

```bash
cargo test -p euclid --no-default-features --features v1
```

Tests may use `unwrap` freely — `.clippy.toml` exempts test code.
