# Technical specification — BIN-based routing

Status: draft for review · Branch `feature/bin-routing` · No implementation code.
All repository references verified at commit `f8cbc3a3d`; line numbers will drift.

---

## 0. Summary and the central design decision

**Requirement:** RuPay BIN → Razorpay · Visa/MasterCard → Stripe · unknown BIN → default
connector.

Two facts, both verified, determine the whole design:

1. **The requirements are stated by card *network*, and a `CardNetwork` routing predicate
   already exists.** `DirKeyKind::CardNetwork` (`euclid/src/frontend/dir.rs:109`,
   `DataType::EnumVariant`, `DirValue::CardNetwork` at `:633`) with `Visa`, `Mastercard`,
   and `RuPay` all present in `common_enums::CardNetwork` (`enums.rs:3279-3299`).
   Razorpay and Stripe both exist as connectors.
2. **A BIN database already exists.** The `cards_info` table
   (`diesel_models/src/cards_info.rs:17`) maps `card_iin` → `card_network`,
   `card_issuer`, `card_type`, `card_issuing_country`, `funding_source` and more, with
   CRUD in `router/src/core/cards_info.rs` and IIN length validated to exactly 6 or 8
   digits (`:24-25`).

So the honest framing is: **the routing engine can already express these three rules
today.** What is *not* reliable is that `card_network` is always populated when routing
runs. That gap — BIN → network enrichment — is the actual engineering work, and it is
what makes this "BIN-based" rather than "network-based" routing.

### Three candidate mechanisms

| # | Mechanism | Assessment |
|---|---|---|
| **A** | Routing rule on the existing `CardNetwork` predicate | Satisfies all three requirements with **zero code**. Depends on `card_network` being populated. |
| **B** | **BIN enrichment**: resolve `card_iin` → `card_network` via `cards_info` when the network is absent, then rule on `CardNetwork` | **Selected.** Closes the real gap; BIN genuinely drives the decision; reuses the rule engine, static analyser and dashboard for free. |
| **C** | Match `card_bin` directly with enumerated BIN lists | **Rejected.** `CardBin` is `DataType::StrValue` (`dir.rs:392`) and ordering comparisons exist only for `DataType::Number` (`NumValueRefinement`, `vir_interpreter/types.rs:42-45`). No range support, so RuPay's hundreds of BIN prefixes would have to be enumerated as equality literals. Unmaintainable. |

**Selected design: A as the routing mechanism, B as the enabling enrichment.**
Requirement 3 (unknown → default) requires no new code at all; see §4.

---

## 1. Functional requirements

| ID | Requirement | Acceptance |
|---|---|---|
| FR-1 | A payment whose card BIN resolves to network **RuPay** routes to **Razorpay** | Rule evaluation returns Razorpay first |
| FR-2 | A payment whose card BIN resolves to **Visa** or **Mastercard** routes to **Stripe** | Rule evaluation returns Stripe first |
| FR-3 | A payment whose BIN is unknown, absent, or resolves to any other network routes to the **profile default connector** | Falls through to existing fallback; no error surfaced |
| FR-4 | BIN → network resolution uses the existing `cards_info` store, keyed on a 6- or 8-digit IIN | Lookup honours the existing 6/8 length rule |
| FR-5 | When the card already carries a network, that value is authoritative and no lookup occurs | Lookup is skipped; no added latency on the common path |
| FR-6 | Rules are merchant/profile-scoped and configured through the existing routing API, not hardcoded | Rule is data in `routing_algorithm`, not Rust |
| FR-7 | Behaviour is identical under v1 and v2 payment flows | Both `make_dsl_input` builders populate the same field |
| FR-8 | A BIN that resolves to a network with no configured rule behaves as FR-3 | No partial match, no panic |

**Explicitly out of scope:** BIN *range* predicates (needs a `Number`-typed key — see §9),
issuer- or country-based routing, per-BIN connector overrides, payout routing (see §6
note on the payouts builder), dashboard UI changes.

---

## 2. Non-functional requirements

| ID | Requirement | Rationale / constraint |
|---|---|---|
| NFR-1 | **No added latency on the common path.** Enrichment runs only when `card_network` is absent | Routing executes on every payment |
| NFR-2 | **No unbounded I/O in the interpreter.** Any BIN lookup happens *before* rule evaluation, never inside it | `euclid` is pure logic and must stay so — it also compiles to WASM |
| NFR-3 | Lookup failure is **non-fatal** — degrade to FR-3, never fail the payment | A BIN store miss must not take payments down |
| NFR-4 | Behaviour is deterministic and unit-testable without DB, Redis, or network | The repo has no `just test`; `euclid` is the only cheaply testable layer |
| NFR-5 | v1 and v2 parity; `just clippy` **and** `just clippy_v2` clean | ~2,700 `cfg` gates; `clippy_v2` runs `-D warnings` |
| NFR-6 | No PAN, and no unnecessary BIN, in logs or `Debug` output | BINs are card data; card values live behind `Secret`/`cards` types |
| NFR-7 | Existing stored routing algorithms continue to deserialize and evaluate unchanged | Rules are persisted JSON in `routing_algorithm` |
| NFR-8 | `euclid_wasm` continues to build | Separate CI gate (`wasm-bulild-check.yml`) |
| NFR-9 | Denied-lint clean: no `unwrap`/`expect`/`panic`/indexing/`as` casts outside tests | Workspace lints |

---

## 3. Architecture

### Where this sits in the existing pipeline

```
core/payments.rs :: route_connector_v*_for_payments
  │
  ├─ (1) perform_static_routing_v1                     ← rule evaluation
  │        ├─ resolve algorithm → CachedAlgorithm
  │        │     Single | Priority | VolumeSplit | Advanced(euclid)
  │        ├─ make_dsl_input*  →  BackendInput         ← ENRICHMENT FEEDS THIS
  │        └─ execute_dsl_and_get_connector_v1
  │
  └─ (2) perform_eligibility_analysis_with_fallback    ← FR-3 lives here
           ├─ perform_eligibility_analysis  (constraint graph filter)
           └─ perform_fallback_routing      (appends profile default)
```

Two properties of the existing pipeline matter:

- **Euclid is only the `Advanced` arm** of four `CachedAlgorithm` variants
  (`core/payments/routing.rs:83`). This feature uses that arm.
- **Fallback is already appended after rule evaluation.**
  `perform_eligibility_analysis_with_fallback` (`routing.rs:2404`) runs
  `final_selection.append(&mut fallback_selection…)`, adding the profile default
  connectors not already chosen. **FR-3 is therefore satisfied by existing behaviour** —
  an unmatched BIN yields an empty rule result and the default is appended.

### The enrichment step

A single logical step, placed **before** `BackendInput` construction:

```
payment_method_data
      │
      ├─ card_network present?  ──yes──►  use it            (FR-5, no I/O)
      │
      └─ no ──► derive IIN via cards::validate helpers
                     get_card_isin()          6 digits
                     get_extended_card_bin()  8 digits
                │
                └─► cards_info lookup (card_iin → card_network)
                        │
                        ├─ hit   ──► populate card_network
                        └─ miss/error ──► leave None  (FR-3, non-fatal)
```

The result populates `PaymentMethodInput.card_network` in `BackendInput`. Rule evaluation
is unchanged — it consumes an already-populated struct, preserving NFR-2 and keeping
`euclid` free of I/O.

### Trust and precedence

Card-supplied network wins over BIN-derived network (FR-5). Rationale: the network on the
instrument is authoritative and free; `cards_info` is a cache that can be stale or
incomplete. This also means enrichment cost is paid only on the minority path.

---

## 4. Routing algorithm

### Rule (configuration, not code)

Expressed as an `Advanced` algorithm — a `Program<ConnectorSelection>` of ordered rules
with a default selection:

```
rule "rupay_to_razorpay"
    when card_network = RuPay
    then [razorpay]

rule "visa_mc_to_stripe"
    when card_network = Visa
      or card_network = Mastercard
    then [stripe]

default:  (empty — defer to profile fallback)
```

Rules evaluate top-down; first match wins. This is stored as JSON in `routing_algorithm`
and linked to the profile through the existing routing API — no Rust encodes RuPay,
Razorpay, Visa, Mastercard, or Stripe.

### Decision sequence

| Step | Action | Outcome on failure |
|---|---|---|
| 1 | Is `card_network` already known? | — |
| 2 | If not: derive IIN (6 or 8 digits) from the card | No card / non-card PM → step 5 |
| 3 | Look up IIN in `cards_info` | Miss or error → step 5 (non-fatal, NFR-3) |
| 4 | Populate `card_network` in `BackendInput` | — |
| 5 | Evaluate the `Advanced` rule set | No match → empty selection |
| 6 | Eligibility filter (constraint graph) | Removes connectors that cannot serve the PM |
| 7 | Append profile fallback (existing behaviour) | **This is FR-3** |
| 8 | First connector in the final list is used | Empty list → `IncorrectPaymentMethodConfiguration` |

Note step 6: eligibility runs *after* rules. A rule may select Razorpay and eligibility
may remove it, in which case the fallback tail is what actually serves the payment. This
must be reflected in tests.

### Approach tagging

`perform_static_routing_v1` tags results with `RoutingApproach`
(`RuleBasedRouting` for the `Advanced` arm). Existing behaviour; useful for verification.

---

## 5. Affected modules

| Layer | Path | Change |
|---|---|---|
| BIN → network enrichment | `crates/router/src/core/payments/routing.rs` | New helper; called from the DSL-input builders |
| DSL input builders | same file — `make_dsl_input` v1 (~357), v2 (~230), `make_dsl_input_for_payouts` (~155) | Populate `card_network` via enrichment. **All three must be addressed**; payouts may legitimately remain `None`, but that must be a stated decision |
| BIN extraction | `crates/cards/src/validate.rs:31,35` | Reuse `get_card_isin()` / `get_extended_card_bin()` — no change |
| BIN store access | `crates/router/src/core/cards_info.rs`, `diesel_models/src/cards_info.rs` | Reuse `get_card_info`; no schema change |
| Rule predicate | `crates/euclid/src/frontend/dir.rs:109` | **No change** — `CardNetwork` exists |
| Rule storage | `diesel_models/src/routing_algorithm.rs` | **No change** — rule is data |
| Routing API | `api_models/src/routing.rs`, `routes/app.rs` | **No change** — existing endpoints |

**No migration. No new DIR key. No OpenAPI change. No `euclid` change** — therefore no
`euclid_wasm` risk. The diff is confined to enrichment plus the three builders.

Also verify (read-only): `card_network` is currently hardcoded `None` at
`routing.rs:213` (payouts), `:2479`, `:2634`, `:3020` (session-flow paths) and populated
at `:286` (v2) and `:406` (v1). Each site needs a decision, not just the two payment
builders.

---

## 6. Configuration

Nothing new is introduced. The feature is configured through existing surfaces:

| Surface | Purpose |
|---|---|
| Routing API (`POST /routing`, then link/activate to the profile) | Create and activate the `Advanced` rule set |
| Profile default connectors (`get_merchant_default_config`) | The FR-3 destination |
| `cards_info` table + `/cards_info` CRUD endpoints | BIN → network data; seed with the RuPay/Visa/Mastercard IINs under test |
| `config/*.toml` `[connectors]` | Razorpay and Stripe base URLs — already present |

**Deliberately not added:** no `[bin_routing]` config block, no hardcoded BIN lists in
TOML, no feature flag. Rules are merchant data; putting them in service config would
make them global and un-auditable, and would bypass the static analyser in `dssa/`.

**Decision Engine note.** `perform_static_routing_v1` also evaluates the rule against a
remote decision engine and diffs the results (`compare_and_log_result`,
`select_routing_result`, `routing/utils.rs:1742`). It ships default-off
(`open_router.static_routing_enabled = false`, `config/development.toml:1556`) and the
comparison is non-fatal. Because this design adds **no new predicate**, the two engines
evaluate the same vocabulary and no divergence is expected — one of the strongest
arguments for design A/B over C.

---

## 7. Logging and observability

Use `router_env` tracing only (`println!` is lint-denied).

| Event | Level | Fields |
|---|---|---|
| Enrichment skipped, network already known | debug | `card_network` |
| BIN lookup attempted | debug | IIN **length** and lookup outcome — not the IIN value by default |
| BIN lookup miss | debug | outcome only; explicitly not an error (NFR-3) |
| BIN lookup error | warn | error chain via `.attach_printable`; must not fail the payment |
| Rule matched | debug | matched rule name, selected connectors, `RoutingApproach` |
| Final selection | debug | Existing line already logs `final_selected_connectors_for_routing` (`routing.rs:~2450`) |

**PII position:** a 6- or 8-digit IIN is card data, though not a PAN. Default to logging
lookup *outcome* and IIN *length*, not the digits. If BIN values are needed for
debugging, that is a deliberate, documented choice — not a default. Never log the PAN,
and never expose a `Secret` into a log field.

Existing correlation (request ID via `router_env::request_id`, root span) must be
preserved across any async boundary the lookup introduces.

Metrics are optional for this scope; if added, use the `counter_metric!` macros in
`router_env::metrics` — a lookup hit/miss counter is the one worth having.

---

## 8. Testing strategy

Tiered by what can actually run. The repo has **no `just test` recipe**, and `euclid` has
tests in only three source files — so tests here are visible added value.

### Tier 1 — pure unit tests (no infrastructure) — **the deliverable**

Rule-evaluation tests against a constructed `BackendInput`:

| Case | Expectation |
|---|---|
| `card_network = RuPay` | Razorpay selected (FR-1) |
| `card_network = Visa` | Stripe selected (FR-2) |
| `card_network = Mastercard` | Stripe selected (FR-2) |
| `card_network = AmericanExpress` | No rule match → empty selection (FR-8) |
| `card_network = None` | No rule match → empty selection (FR-3) |
| Rule ordering | First matching rule wins; a later contradictory rule does not fire |
| Serde round-trip | The rule set serializes and deserializes unchanged (NFR-7) |

Enrichment logic tests with the store abstracted:

| Case | Expectation |
|---|---|
| Network already present | Lookup not attempted (FR-5) |
| 6-digit IIN, store hit | Network populated |
| 8-digit IIN, store hit | Network populated |
| Store miss | Network stays `None`, no error (FR-3, NFR-3) |
| Store error | Network stays `None`, warn logged, no propagation (NFR-3) |
| Non-card payment method | Lookup not attempted |

Tests may use `unwrap`/`expect` freely — `.clippy.toml` exempts test code.

### Tier 2 — integration (requires Postgres + Redis; likely out of scope)

`crates/router/tests/` — seed `cards_info`, create and link a routing algorithm, confirm
`routed_through`. Documented as a manual verification path if it cannot be run.

### Tier 3 — E2E (requires full stack + credentials; out of scope)

`cypress-tests/`. State explicitly that this was not run.

### Verification gate

`just fmt` → `just clippy` → `just clippy_v2` → `cargo test -p router
--no-default-features --features v1,redis-rs`. **⚠ No Rust toolchain is currently
installed on the development machine** (no `cargo`, `rustup`, `just`, `jq`, `docker`);
none of these have been executed. Any claim of a passing gate must follow an actual run.

---

## 9. Future extensions

Ordered by value per unit of effort.

1. **BIN range predicates.** The strongest follow-on. Requires a `Number`-typed key
   (`DataType::Number`) so the existing `NumValueRefinement` ordering comparisons apply —
   `card_bin >= 411111 and card_bin <= 411199`. Templates: `PaymentAmount`,
   `AcquirerFraudRate`. Would need a new `DirKeyKind`, both matches in `dir.rs`
   (~392, ~443), both lowering modules, `dssa/graph.rs`, and a `euclid_wasm` check —
   and would introduce Decision Engine vocabulary divergence.
2. **Issuer and issuing-country predicates.** `cards_info` already carries
   `card_issuer` and `card_issuing_country`; the same enrichment step could populate
   them, unlocking issuer-level routing at near-zero marginal cost.
3. **Funding source routing** (credit vs debit vs prepaid) — `funding_source` is already
   in `cards_info`.
4. **Enrichment caching.** If lookups prove hot, cache BIN → network in Redis with a TTL.
   Deliberately deferred: premature until measured.
5. **Payout BIN routing.** Extend the payouts builder, currently hardcoded `None`.
6. **Decision Engine parity.** If BIN-derived predicates are ever added, the remote engine
   needs the same vocabulary or the diff logger will flag every evaluation.

---

## 10. Trade-offs

| Decision | Chosen | Rejected alternative | Why |
|---|---|---|---|
| Routing predicate | Existing `CardNetwork` | New `CardBin`-based DIR key | Zero DSL change → no `euclid_wasm` risk, no `dssa` work, no Decision Engine divergence, and the dashboard rule builder already exposes it |
| BIN semantics | Resolve BIN → network, rule on network | Match BIN literals directly | `CardBin` is `StrValue`: equality only, no ranges. Enumerating RuPay's BIN prefixes is unmaintainable |
| Enrichment placement | Before `BackendInput` construction | Inside the interpreter | Keeps `euclid` pure and WASM-compatible; avoids I/O in a hot loop |
| Network precedence | Card-supplied wins | Always look up | Avoids latency on the common path; the instrument is authoritative |
| Lookup failure | Non-fatal → fallback | Error the payment | A cache miss must never fail a payment |
| Unknown BIN | Reuse existing fallback append | Explicit default rule | Fallback already runs after rule evaluation; adding a default rule would duplicate it and could mask eligibility filtering |
| Rule storage | Merchant data via routing API | TOML config | Per-merchant, auditable, analysable by `dssa/`, changeable without deploy |
| Scope | No migration, no new predicate | Full BIN-range support | Fits the window; ranges are a clean follow-on (§9.1) |

### Accepted risks

| Risk | Severity | Mitigation |
|---|---|---|
| Reviewer reads "BIN routing" and expects literal BIN matching | Medium | §0 states the rationale explicitly; the enrichment step is what makes BIN the driver |
| `cards_info` sparsely populated → most BINs miss | Medium | Non-fatal by design (FR-3); seed the IINs under test |
| One of the builder sites missed → works in one flow only | **High** | All six `card_network` sites enumerated in §5; treat as one change |
| v1/v2 gate asymmetry | **High** | Both clippy passes mandatory (NFR-5) |
| Eligibility removes the rule-selected connector | Medium | Explicit test; documented in §4 step 6 |
| Nothing verified — no toolchain | **High** | Install `rustup` + nightly, `just`, `jq` before implementation |

---

## Verification status

**Read directly from source:** `CardNetwork` DIR key and `RuPay`/`Visa`/`Mastercard`
enum variants; `cards_info` schema and 6/8-digit IIN validation; `CardBin` as `StrValue`;
`NumValueRefinement` ordering restricted to `Number`; the `CachedAlgorithm` four-arm
dispatch; the static-routing → eligibility-plus-fallback sequence and its `append`;
Razorpay and Stripe connector presence; all six `card_network` assignment sites; the
Decision Engine comparison path and its default-off config.

**Not verified by execution:** nothing in this document has been compiled or run — the
toolchain is absent. The rule-evaluation ordering in §4 is read from source, not observed.
