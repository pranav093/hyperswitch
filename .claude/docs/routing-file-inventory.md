# Payment routing — complete file inventory

Every file involved in payment routing, with a change verdict against the BIN-routing
plan (`plan-bin-routing.md`). Enumerated by search, not recall, at `385369c26`.

Verdict key: **CHANGE** · **UNTOUCHED** (must not change) · **READ-ONLY** (read to
understand, do not edit) · **VERIFY** (no edit expected, but confirm unaffected).

---

## A. Payment-time routing — the decision path

| File | Responsibility | Current behaviour | Verdict |
|---|---|---|---|
| `router/src/core/payments/routing.rs` | Evaluation engine. Builds `BackendInput`, dispatches `CachedAlgorithm`, runs eligibility + fallback | `perform_static_routing_v1` (1651) builds input at 1707, dispatches Single/Priority/VolumeSplit/Advanced at ~1748; `perform_eligibility_analysis_with_fallback` (2404) filters then appends fallback | **CHANGE** — the single insertion point. `let backend_input` (1707) becomes mutable; awaited enrichment inserted before evaluation |
| `router/src/core/payments/routing/bin_resolution.rs` | — | Does not exist | **CHANGE (new)** — home for the IIN→network helper and its unit tests |
| `router/src/core/payments/routing/utils.rs` | Decision Engine client, result selection | `DecisionEngineApiHandler` (46), `select_routing_result` (1742), `compare_and_log_result` | **UNTOUCHED** — adding no new predicate is precisely why this needs no change |
| `router/src/core/payments/routing/transformers.rs` | Conversions between routing types | Type mapping only | **UNTOUCHED** |
| `router/src/core/payments.rs` | Orchestration. `route_connector_v*_for_payments` (~12490) calls static routing then eligibility | Passes `TransactionData`, reads first connector into `routing_data.routed_through` | **UNTOUCHED** — enrichment sits one level down, inside `perform_static_routing_v1`, so every caller benefits without edit |
| `router/src/core/payments/retry.rs` | Consumes the ordered connector list under GSM control | `do_gsm_actions` (38), `get_gsm_decision` (335) | **UNTOUCHED** — hot path; out of scope |

**Why the three builders are absent from the CHANGE list:** `make_dsl_input_for_payouts`
(153), `make_dsl_input` v2 (228), `make_dsl_input` v1 (355) are all `pub fn`, not `async`.
`get_card_info` is `async`, so enrichment cannot live inside them. Enriching at the async
caller instead covers v1, v2 and payouts through one edit. **VERIFY** they still compile
unchanged.

## B. Routing configuration CRUD

| File | Responsibility | Current behaviour | Verdict |
|---|---|---|---|
| `router/src/core/routing.rs` | Create/retrieve/link/unlink/activate algorithms; decision manager; surcharge | Full CRUD over `routing_algorithm` | **UNTOUCHED** — the rule is data created through the existing API |
| `router/src/core/routing/helpers.rs` | Fallback config, profile defaults | `get_merchant_default_config` — the FR-3 destination | **READ-ONLY** — understand it; unknown-BIN fallback depends on it |
| `router/src/core/routing/transformers.rs` | API ↔ domain conversions | Type mapping | **UNTOUCHED** |
| `router/src/routes/routing.rs` | HTTP handlers | ~20 handlers taking `TransactionType` | **UNTOUCHED** |
| `router/src/routes/app.rs` | Route mounting | v1 `/routing` (~1133), v2 `/v2/routing-algorithms` (~1116) | **UNTOUCHED** — no new endpoint |
| `router/src/types/api/routing.rs` | Router-local routing API types | Re-exports and aliases | **UNTOUCHED** |

## C. The Euclid DSL

| File | Responsibility | Current behaviour | Verdict |
|---|---|---|---|
| `euclid/src/frontend/dir.rs` | `DirKeyKind` — every routing predicate | `CardNetwork` at 109 (`EnumVariant`); `CardBin` 82-88, `ExtendedCardBin` 89-95 (both `StrValue`); `DataType` match ~392 and a second ~443 | **UNTOUCHED** — the decisive design point. `CardNetwork` already exists, so no variant is added and both matches stay closed |
| `euclid/src/frontend/dir/enums.rs` | Enum vocabulary for DIR values | Wallet/bank/PM enums | **UNTOUCHED** |
| `euclid/src/frontend/dir/lowering.rs` | DIR → VIR lowering | Per-variant arms | **UNTOUCHED** — no new variant to lower |
| `euclid/src/frontend/ast.rs` | Rule AST, `ComparisonType`, `ConnectorSelection` | `Equal`/`NotEqual`/`LessThan`/… at 75-82; `ConnectorSelection` at 186 | **READ-ONLY** — confirms equality suffices for network matching |
| `euclid/src/frontend/ast/parser.rs`, `ast/lowering.rs` | Parse and lower rule text | — | **UNTOUCHED** |
| `euclid/src/frontend/vir.rs` | Valued IR | — | **UNTOUCHED** |
| `euclid/src/backend/inputs.rs` | Runtime input structs | `PaymentMethodInput.card_network` already exists; `PaymentInput.card_bin`/`extended_card_bin` at 27-41 | **UNTOUCHED** — the field to populate is already there |
| `euclid/src/backend/interpreter.rs`, `backend/vir_interpreter.rs` | Rule execution | Ordering comparisons restricted to `Number` via `NumValueRefinement` (types.rs 42-45) | **UNTOUCHED** — and the reason BIN *ranges* are out of scope |
| `euclid/src/types.rs` | `DataType`, `NumValueRefinement`, strum names | 4 data types (149); `card_bin` names at 39-41 | **UNTOUCHED** |
| `euclid/src/dssa/graph.rs`, `analyzer.rs`, `state_machine.rs`, `truth.rs` | Static rejection of contradictory/unreachable rules | Analyses existing keys | **UNTOUCHED** — a new key would require `graph.rs`; reusing `CardNetwork` does not |
| `euclid/benches/backends.rs` | Interpreter benchmarks | — | **UNTOUCHED** |
| `euclid_wasm/src/lib.rs` | WASM build for the dashboard rule builder | Exposes DIR keys to the UI | **VERIFY** — CI gates it (`wasm-bulild-check.yml`). No change expected since `euclid` is untouched |
| `euclid_macros/` | Proc macros for the DSL | — | **UNTOUCHED** |

## D. Data model and persistence

| File | Responsibility | Current behaviour | Verdict |
|---|---|---|---|
| `api_models/src/routing.rs` | Wire contract | `RoutingAlgorithmKind` (576): Single/Priority/VolumeSplit/Advanced/Dynamic/ThreeDsDecisionRule; `StaticRoutingAlgorithm` (612) | **UNTOUCHED** — no new algorithm kind |
| `hyperswitch_domain_models/src/routing.rs` | Domain routing types | Domain representation of algorithms | **UNTOUCHED** |
| `diesel_models/src/routing_algorithm.rs` | Row for stored algorithms | Persisted JSON rule | **UNTOUCHED** — no migration |
| `diesel_models/src/query/routing_algorithm.rs` | Diesel queries | — | **UNTOUCHED** |
| `router/src/db/routing_algorithm.rs`, `types/storage/routing_algorithm.rs` | Storage trait + alias | — | **UNTOUCHED** |
| `common_utils/src/id_type/routing.rs` | `RoutingId` | — | **UNTOUCHED** |
| `diesel_models/src/business_profile.rs`, `hyperswitch_domain_models/src/business_profile.rs`, `storage_impl/src/business_profile.rs` | Profile holds `routing_algorithm_id` and default connectors | Linkage + FR-3 fallback source | **READ-ONLY** |

## E. BIN enrichment dependencies (new to the routing path)

| File | Responsibility | Current behaviour | Verdict |
|---|---|---|---|
| `diesel_models/src/cards_info.rs` | The BIN table | `CardInfo` (17): `card_iin` → `card_network`, `card_issuer`, `card_type`, `card_issuing_country`, `funding_source` | **UNTOUCHED** — schema already sufficient; no migration |
| `storage_impl/src/cards_info.rs` | Store impl | `async fn get_card_info(card_iin)` at 20/50/80 | **UNTOUCHED** — consumed as-is. Its asynchrony is what forces the insertion point in §A |
| `router/src/core/cards_info.rs` | BIN CRUD core | `verify_iin_length` requires exactly 6 or 8 (24-25); `retrieve_card_info` (32) | **READ-ONLY** — mirror its 6/8 length rule; do not duplicate it |
| `hyperswitch_domain_models/src/cards_info.rs`, `api_models/src/cards_info.rs`, `router/src/types/storage/cards_info.rs`, `diesel_models/src/query/cards_info.rs`, `router/src/routes/cards_info.rs` | Domain/wire/query/route layers for BIN data | Existing CRUD surface used to seed test IINs | **UNTOUCHED** |
| `cards/src/validate.rs` | Card number utilities | `get_card_isin()` (31) 6-digit, `get_extended_card_bin()` (35) 8-digit | **UNTOUCHED** — reuse the extractors; do not write new slicing logic |
| `common_enums/src/enums.rs` | `CardNetwork` | `Visa`, `Mastercard`, `RuPay` present at 3279-3299 | **UNTOUCHED** — all three required networks already exist |

## F. Eligibility filtering (runs after rules)

| File | Responsibility | Current behaviour | Verdict |
|---|---|---|---|
| `hyperswitch_constraint_graph/src/{graph,builder,types,dense_map,error}.rs` | Generic constraint graph | Determines whether a connector *can* serve a payment method | **UNTOUCHED** — capability, not preference |
| `kgraph_utils/src/{mca,transformers,types,error}.rs` | Builds the payment-method graph | Feeds `perform_cgraph_filtering` (2177) | **UNTOUCHED** |
| `kgraph_utils/benches/evaluation.rs` | Benchmarks | — | **UNTOUCHED** |

Important consequence to test, not to edit: eligibility runs **after** rule evaluation and
can remove a rule-selected connector, after which fallback is appended.

## G. Dynamic routing (separate subsystem)

| File | Responsibility | Current behaviour | Verdict |
|---|---|---|---|
| `external_services/src/grpc_client/dynamic_routing.rs` + `success_rate_client.rs`, `elimination_based_client.rs`, `contract_routing_client.rs` | gRPC scoring clients | Behind the `dynamic_routing` feature | **UNTOUCHED** — external service; not implementable here |
| `diesel_models/src/dynamic_routing_stats.rs`, `query/dynamic_routing_stats.rs`, `router/src/db/dynamic_routing_stats.rs`, `types/storage/dynamic_routing_stats.rs` | Scoring statistics | — | **UNTOUCHED** |
| `api_models/src/open_router.rs` | Decision Engine wire types | Remote engine contract | **UNTOUCHED** |

## H. Adjacent decision systems — frequently confused, all out of scope

| File | Responsibility | Verdict |
|---|---|---|
| `router/src/core/payments/conditional_configs.rs`, `core/conditional_config.rs` | Decision manager — 3DS/auth-type decisions, not connector selection | **UNTOUCHED** |
| `router/src/core/surcharge_decision_config.rs`, `payment_methods/surcharge_decision_configs.rs` | Surcharge rules (own DSL program) | **UNTOUCHED** |
| `router/src/core/three_ds_decision_rule.rs` + `utils.rs` | `ThreeDsDecisionRule` algorithm kind | **UNTOUCHED** |
| `router/src/core/debit_routing.rs` | Debit network least-cost routing | **UNTOUCHED** — closest neighbour to this work; deliberately not extended |
| `router/src/core/blocklist/utils.rs` | BIN blocking; `validate_card_bin` (132), `validate_extended_card_bin` (144) | **READ-ONLY** — mirror its 6/8 semantics; do not couple |
| `router/src/core/configs/dimension_config.rs`, `dimension_state.rs` | Dimensions passed to routing | **UNTOUCHED** |
| `router/src/core/gsm.rs` | Gateway Status Map | **UNTOUCHED** |

## I. Observability and analytics

| File | Responsibility | Verdict |
|---|---|---|
| `router/src/events/routing_api_logs.rs`, `hyperswitch_interfaces/src/events/routing_api_logs.rs` | Routing event logging | **UNTOUCHED** — emit through existing `router_env` tracing |
| `analytics/src/routing_events.rs` + `core.rs`, `events.rs` | Routing analytics | **UNTOUCHED** |
| `api_models/src/analytics/routing_events.rs`, `api_models/src/events/routing.rs` | Analytics wire types | **UNTOUCHED** |
| `analytics/src/payments/metrics/debit_routing.rs` (+ sessionized) | Debit routing metrics | **UNTOUCHED** |

## J. API documentation

| File | Responsibility | Verdict |
|---|---|---|
| `openapi/src/routes/routing.rs`, `openapi/src/openapi.rs`, `openapi_v2.rs` | Generated spec | **UNTOUCHED** — no wire change, so no regeneration. `validate-openapi-spec.yml` must stay green |

## K. Configuration and migrations

| File | Responsibility | Verdict |
|---|---|---|
| `config/development.toml` | `[connectors]` (Razorpay, Stripe present); `[open_router]` at 1556 with `static_routing_enabled = false` | **UNTOUCHED** |
| `config/deployments/*.toml` | Environment overlays | **UNTOUCHED** |
| `migrations/`, `v2_migrations/`, `v2_compatible_migrations/` | Schema history | **UNTOUCHED** — no schema change in this design |

---

## Summary

**Files that change: two.**

1. `crates/router/src/core/payments/routing.rs` — mutable `backend_input` at ~1707 plus an
   awaited enrichment call before evaluation.
2. `crates/router/src/core/payments/routing/bin_resolution.rs` *(new)* — the IIN→network
   helper and its unit tests.

Everything else is read, reused, or deliberately left alone.

**Why the blast radius is this small:** the design reuses an existing predicate
(`CardNetwork`), an existing store (`cards_info`), existing extractors (`get_card_isin`),
and existing fallback behaviour. That avoids a DIR variant — which would have pulled in
both `dir.rs` matches, two lowering modules, `dssa/graph.rs`, `euclid_wasm`, and Decision
Engine vocabulary divergence — and avoids a migration, an API change, and an OpenAPI
regeneration.

**Three files to read before editing anything:** `core/routing/helpers.rs` (fallback
source for FR-3), `core/cards_info.rs` (the 6/8-digit IIN rule), and
`core/blocklist/utils.rs` (existing BIN length validation to mirror, not couple to).

**Verified by search, not execution.** No toolchain is installed; nothing here was
compiled.
