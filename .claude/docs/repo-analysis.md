# Hyperswitch — repository analysis

Read-only analysis performed on branch `feature/bin-routing` at commit `94992f69`.
No application code was modified. Line numbers are from that commit and will drift.

---

## 1. Architecture summary

Hyperswitch is a payment **orchestrator**: it exposes one API and fans out to ~150
downstream processors, deciding which to use, retrying under policy, and keeping a
consistent record. Nearly every structural decision follows from that.

A Cargo workspace of **38 crates** under `crates/`. Two crates dominate: `router`
(~758 `.rs` files) and `hyperswitch_connectors` (~337 files, 150 connectors).

### Layering

```
api_models                   public wire contract
    ↕ From / TryFrom
hyperswitch_domain_models    domain truth — business logic operates here
    ↕ From / TryFrom
diesel_models                DB row shapes
    ↕
storage_impl                 persistence: Postgres + Redis KV
```

**Invariant:** each layer knows only its neighbours. `core` importing `diesel_models`
directly usually signals a missing domain type. Conversions live in the target layer or
`router/src/types/`.

### Crate roles

| Crate | Role |
|---|---|
| `router` | The service — `core/`, `routes/`, `db/`, `services/`, `workflows/` |
| `hyperswitch_connectors` | 150 processor integrations |
| `hyperswitch_interfaces` | Traits connectors implement (the core↔connector seam) |
| `hyperswitch_domain_models` | Domain types, `RouterData`, flow markers, request/response types |
| `euclid` / `euclid_wasm` | Routing rule DSL and its WASM build for the dashboard |
| `hyperswitch_constraint_graph` / `kgraph_utils` | Payment-method eligibility graph |
| `storage_impl` | Storage traits, KV-backed and DB-backed impls |
| `common_utils` | `CustomResult`, typed IDs, crypto, PII, `MinorUnit` |
| `common_enums` / `common_types` | Shared vocabulary |
| `router_env` | Logging, metrics, request IDs, tracing spans |
| `scheduler` / `drainer` | Process tracker; Redis→Postgres drain |
| `analytics` | OLAP queries (feature `olap`) |
| `payment_methods`, `cards`, `pm_auth` | PM storage, card utilities, PM auth |
| `external_services` | AWS, email, gRPC (incl. `dynamic_routing`) |
| `openapi`, `smithy*` | Generated API specs |

### The v1/v2 split

Two generations coexist as **mutually exclusive** Cargo features — roughly **1,575**
`cfg(feature = "v1")` and **1,160** `cfg(feature = "v2")` gates in `router/src` alone.
`--all-features` cannot work; `just` computes feature sets via `cargo metadata | jq`.
This is the dominant source of build friction.

---

## 2. Payment request lifecycle

```
routes/payments.rs
  └─ api::server_wrap          auth, request ID, tracing span, error mapping
     └─ core/payments.rs :: payments_core                    (~2818 v1, ~4142 v2)
        └─ payments_operation_core                           (~184, ~648)
           ├─ Operation::to_validate_request                 validate payload
           ├─ Operation::to_get_tracker                      load/create intent + attempt
           ├─ Operation::to_domain                           build domain object, customer, PM
           ├─ routing                                        select connector(s)
           ├─ call_connector_service                         (~5587, ~6218)
           │    └─ flows/*_flow.rs  →  ConnectorIntegration
           ├─ Operation::to_update_tracker                   persist attempt state
           └─ retry.rs :: do_gsm_actions                     retry / step-up decision
                └─ do_retry → next connector in the list
```

### The Operation pattern

`core/payments/operations.rs:137` defines `trait Operation<F, T>` with a fixed sequence:

| Method | Line | Purpose |
|---|---|---|
| `to_validate_request` | 139 | Payload validation |
| `to_get_tracker` | 146 | Fetch or create `payment_intent` / `payment_attempt` |
| `to_domain` | 151 | Build the domain object; resolve customer, payment method |
| `to_update_tracker` | 156 | Persist state after the connector call |
| `to_post_update_tracker` | 163 | Post-response bookkeeping |

~30 operations exist in `core/payments/operations/`, including `payment_create`,
`payment_confirm`, `payment_capture`, `payment_cancel`, `payment_status`,
`payment_session`, `payment_response`, plus `*_v2` / `*_intent` variants for v2.

New payment behaviour is normally a new `Operation` or an extension of one — not
ad-hoc logic in a route handler.

### The Flow pattern

`core/payments/flows/` holds 19 flow modules — `authorize_flow`, `capture_flow`,
`psync_flow`, `cancel_flow`, `session_flow`, `setup_mandate_flow`,
`incremental_authorization_flow`, and others. Flows are generic over marker types in
`hyperswitch_domain_models/src/router_flow_types/`, so one connector trait is
instantiated per flow. This is why connector code is generic-heavy.

`RouterData` (`hyperswitch_domain_models/src/router_data.rs`) is the envelope crossing
the seam: merchant context, connector auth, request, and eventual response.

### Retries — data-driven, not hardcoded

`core/payments/retry.rs`:

| Function | Line |
|---|---|
| `do_gsm_actions` | 38 |
| `get_merchant_max_auto_retries_enabled` | 269 |
| `get_retries` | 294 |
| `get_gsm` | 309 |
| `get_gsm_decision` | 335 |
| `do_retry` | 362 |

The connector's error code is looked up in the **Gateway Status Map** (`core/gsm.rs`,
`hyperswitch_domain_models::gsm::GatewayStatusMap`); the decision is retry, step-up, or
stop. **Changing how a failure is handled usually means adding a GSM row, not Rust.**

### Webhooks

`core/webhooks/` — `incoming.rs`, `outgoing.rs` (each with a `_v2`),
`recovery_incoming.rs`, `network_tokenization_incoming.rs`. Incoming webhooks re-enter
the same operation machinery to advance payment state asynchronously.

---

## 3. Routing flow

Four subsystems are routinely conflated:

| Subsystem | Location | Answers |
|---|---|---|
| **Config CRUD** | `router/src/core/routing.rs` (+ `helpers.rs`, `transformers.rs`) | Store / link / activate merchant rules |
| **Evaluation** | `router/src/core/payments/routing.rs` (+ `utils.rs`) | Which connector, now |
| **Dynamic** | `external_services/src/grpc_client/dynamic_routing/`; stats in `diesel_models/src/dynamic_routing_stats.rs` | Success-rate / elimination / contract scoring (feature `dynamic_routing`) |
| **Eligibility** | `hyperswitch_constraint_graph`, `kgraph_utils` | *Can* this connector do this payment method |

Eligibility filters the candidate set; routing orders it. A missing connector is often an
eligibility issue misdiagnosed as routing.

### The Euclid DSL pipeline

```
AST    euclid/src/frontend/ast.rs, ast/parser.rs        parsed rule text
 │     ast/lowering.rs
DIR    euclid/src/frontend/dir.rs, dir/enums.rs         typed, validated keys
 │     dir/lowering.rs
VIR    euclid/src/frontend/vir.rs                       valued IR
 │
Exec   euclid/src/backend/interpreter.rs, vir_interpreter.rs
       euclid/src/backend/inputs.rs                     runtime input structs
```

`dssa/` (`analyzer.rs`, `graph.rs`, `state_machine.rs`, `truth.rs`) statically rejects
contradictory and unreachable rules **before** they are saved.

`euclid_wasm` compiles the same DSL for the dashboard rule builder and **is gated by CI**
(`.github/workflows/wasm-bulild-check.yml`).

### Runtime input — three builders, and they disagree

`euclid/src/backend/inputs.rs` defines `PaymentInput` (~27), `PaymentMethodInput` (~19),
`MandateData` (~12), `AcquirerDataInput` (~43), `CustomerDeviceDataInput` (~49),
`IssuerDataInput` (~56), wrapped in `BackendInput` (~62).

`router/src/core/payments/routing.rs` builds it in **three** places:

| Builder | Gate | ~Line | BIN handling |
|---|---|---|---|
| `make_dsl_input_for_payouts` | `payouts` | 155 | `card_bin: None`, `extended_card_bin: None` — hardcoded |
| `make_dsl_input` | `v2` | 230 | Populated from `payment_method_data` (~302, ~309) |
| `make_dsl_input` | `v1` | 357 | Populated, **plus** an `.or_else(...)` fallback (~576) with no v2 counterpart |

That asymmetry is real and undocumented. It is the highest-value finding in this analysis.

### BIN routing already exists

- `DirKeyKind::CardBin` — `euclid/src/frontend/dir.rs:82-88`, serialized `card_bin`,
  "First 4 to 6 digits"
- `DirKeyKind::ExtendedCardBin` — `:89-95`, `extended_card_bin`, "First 8 digits"
- Both → `DataType::StrValue` (~392), and appear again in a second match (~443)
- `strum` names: `euclid/src/types.rs:39-41`
- Extraction: `get_card_isin()` / `get_extended_card_bin()` — `crates/cards/src/validate.rs:31,35`
- Runtime flag: `enable_extended_card_bin` — `router/src/consts.rs:402`
- Length semantics mirrored in blocklist validators — `core/blocklist/utils.rs:132,144`

### API surface

Wire `api_models/src/routing.rs` · domain `hyperswitch_domain_models/src/routing.rs` ·
rows `diesel_models/src/routing_algorithm.rs`. Routes in `routes/app.rs`: v1
`web::scope("/routing")` (~1133), v2 `web::scope("/v2/routing-algorithms")` (~1116).
Handlers take a `TransactionType`.

---

## 4. Connector architecture

`hyperswitch_interfaces/src/api.rs:189` defines `ConnectorIntegration<T, Req, Resp>`
(with an object-safe `ConnectorIntegrationAny` at `:174`):

| Method | Line | Responsibility |
|---|---|---|
| `get_headers` | 193 | Auth and content headers |
| `get_url` | 217 | Endpoint for this flow |
| `get_request_body` | 226 | Domain → connector request |
| `build_request` | 243 | Assemble the HTTP request |
| `handle_response` | 256 | Connector response → domain |
| `get_error_response` | 272 | Error payload → `ErrorResponse` |

Each connector is a `<name>.rs` + `<name>/transformers.rs` pair under
`hyperswitch_connectors/src/connectors/`. The `.rs` holds flow impls; `transformers.rs`
holds `TryFrom` conversions both directions.

**`default_implementations.rs` / `default_implementations_v2.rs`** provide blanket
no-op impls for unsupported flows — a connector only implements what it actually
supports. This is the mechanism that keeps 150 integrations tractable.

Scaffolding: `scripts/add_connector.sh` + `connector-template/`
(`mod.rs`, `transformers.rs`, `test.rs`); full guide in the ~65 KB root `add_connector.md`.

---

## 5. Configuration

Priority, lowest to highest (`router/src/configs/settings.rs:1311-1356`):

1. `Default` trait impls
2. Config file selected by `RUN_ENV` — `development` (default), `sandbox`, `production`
3. Environment variables prefixed `ROUTER`, nested with `__`
   (e.g. `ROUTER__REDIS__HOST`), lists comma-separated

Files: `config/development.toml`, `config/docker_compose.toml`,
`config/deployments/{production,sandbox,integration_test,env_specific,drainer}.toml`,
plus `config.example.toml`. Deserialization uses `serde_path_to_error`, so a bad key
reports its full path.

Major sections: `[master_database]`, `[replica_database]`, `[accounts_database]`,
`[global_database]`, `[redis]`, `[server]`, `[secrets]`, `[locker]`, `[jwekey]`,
`[connectors]` (per-connector base URLs) and `[connectors.supported]`, `[scheduler]`,
`[webhooks]`, `[api_keys]`, `[email]`, `[log.*]`, `[cors]`, `[user]`, `[bank_config.*]`.

Secrets pass through `configs/secrets_transformers.rs`; validation in
`configs/validations.rs`; per-connector defaults in `configs/defaults/`.

---

## 6. Logging, tracing, metrics

`router_env` is the single entry point.

- **Logging** — `logger/` with `config.rs`, `defaults.rs`, `formatter.rs`, `setup.rs`,
  `storage.rs`, `types.rs`. Re-exports `tracing::{debug, error, info, warn, event as log}`
  and `#[instrument]`. Domain vocabulary: `Category`, `Flow`, `Level`, `Tag`.
- **Metrics** — `metrics.rs` exposes macros: `global_meter!`, `counter_metric!`,
  `histogram_metric_f64!`, `histogram_metric_u64!`, `gauge_metric!`,
  `metric_attributes!`. OpenTelemetry is re-exported directly.
- **Correlation** — `request_id.rs` (`RequestId`, `IdReuse`, `RequestIdentifier`) and
  `root_span.rs` (`CustomRootSpanBuilder`) via `tracing_actix_web`. A request ID flows
  through the whole request; preserve it across new async boundaries.
- **Sinks** — `[log.file]`, `[log.console]`, `[log.telemetry]`. Stack configs live in
  `config/`: `otel-collector.yaml`, `tempo.yaml`, `loki.yaml`, `promtail.yaml`,
  `prometheus.yaml`, `vector.yaml`, `grafana.ini`. Dashboards under `monitoring/`.

`print_stdout` / `print_stderr` are lint-denied — `println!` is never correct here.

---

## 7. Testing

| Tier | Location | Runs without infrastructure? |
|---|---|---|
| Unit (`#[cfg(test)]`) | ~67 files workspace-wide | **Yes** |
| Euclid logic | `crates/euclid/src` — only **3** files with tests | **Yes** |
| Router integration | `crates/router/tests/` — `payments.rs`, `payments2.rs`, `refunds.rs`, `customers.rs`, `webhooks.rs`, `payouts.rs`, `cache.rs`, `health_check.rs`, `connectors/` | No — DB, Redis, credentials |
| Connector | `router/tests/connectors/` | No — sandbox credentials |
| Cypress E2E | `cypress-tests/`, `cypress-tests-v2/`, `scripts/execute_cypress.sh` | No — full stack |
| Postman | `postman/` | No |
| Benches | `crates/euclid/benches/backends.rs` | Yes |

**There is no `just test` recipe.** Tests run as `cargo test -p <crate>
--no-default-features --features v1`.

`.clippy.toml` exempts test code from the panic lints (`allow-unwrap-in-tests`,
`allow-expect-in-tests`, `allow-panic-in-tests`, `allow-dbg-in-tests`,
`allow-print-in-tests`).

**Assessment:** unit coverage is thin relative to the codebase, and `euclid` — the purest,
most testable logic in the repo — has tests in only 3 source files. That is an
opportunity, not just a gap: routing changes are cheap to test well and reviewers notice.

### CI gates

`CI-pr.yml` → `scripts/ci-checks.sh` clippy-checks only workspace members transitively
affected by the diff (computed with `cargo metadata` + `cargo tree`). Also:
`wasm-bulild-check.yml`, `migration-check.yaml`, `validate-openapi-spec.yml`,
`cypress-tests-runner.yml`, `postman-collection-runner.yml`,
`pr-convention-checks.yml`, `pr-title-spell-check.yml`.

---

## 8. Sequence diagram

```mermaid
sequenceDiagram
    autonumber
    participant M as Merchant
    participant R as routes/payments.rs
    participant C as core/payments.rs
    participant O as Operation
    participant RT as Routing (euclid)
    participant KG as Constraint graph
    participant F as flows/*_flow.rs
    participant CN as Connector
    participant GSM as GSM / retry.rs
    participant S as storage_impl
    participant DB as Postgres + Redis

    M->>R: POST /payments/:id/confirm
    R->>R: server_wrap — auth, request_id, root span
    R->>C: payments_core(...)
    C->>O: to_validate_request
    C->>O: to_get_tracker
    O->>S: fetch intent + attempt
    S->>DB: KV read, DB fallback
    DB-->>O: state
    C->>O: to_domain (customer, payment method)

    C->>KG: eligible connectors for this PM?
    KG-->>C: candidate set
    C->>RT: make_dsl_input → BackendInput
    Note over RT: AST → DIR → VIR → interpreter<br/>card_bin / extended_card_bin evaluated here
    RT-->>C: ordered connector list

    loop until success or retries exhausted
        C->>F: call_connector_service(connector[i])
        F->>CN: get_headers / get_url / get_request_body
        CN->>CN: build_request
        CN-->>F: HTTP response
        F->>CN: handle_response | get_error_response
        CN-->>C: RouterData with response

        alt failure
            C->>GSM: do_gsm_actions(error_code)
            GSM->>S: get_gsm_record
            S-->>GSM: GatewayStatusMap row
            GSM-->>C: retry | step-up | stop
        end
    end

    C->>O: to_update_tracker
    O->>S: persist attempt + intent
    S->>DB: KV write
    Note over DB: drainer moves Redis → Postgres asynchronously
    C->>O: to_post_update_tracker
    C-->>R: ApplicationResponse
    R-->>M: 200 + payment response
```

---

## 9. Important folders

| Path | Why it matters |
|---|---|
| `crates/router/src/routes/app.rs` | URL → handler map; fastest orientation point |
| `crates/router/src/core/payments/` | Orchestration: `operations/`, `flows/`, `routing.rs`, `retry.rs` |
| `crates/router/src/core/routing.rs` + `routing/` | Routing config CRUD |
| `crates/euclid/src/frontend/` | DSL keys and lowering — where routing rules are defined |
| `crates/euclid/src/backend/` | Interpreter and runtime inputs |
| `crates/euclid/src/dssa/` | Static rule analysis |
| `crates/hyperswitch_connectors/src/connectors/` | 150 integrations |
| `crates/hyperswitch_interfaces/src/api.rs` | The connector contract |
| `crates/hyperswitch_domain_models/src/` | `router_data.rs`, flow types, routing domain |
| `crates/common_utils/src/` | `id_type/`, `pii.rs`, `types.rs` (`MinorUnit`), `errors.rs` |
| `crates/router_env/src/` | Logging, metrics, request IDs |
| `config/`, `config/deployments/` | Runtime configuration |
| `migrations/`, `v2_migrations/`, `v2_compatible_migrations/` | Schema history |
| `.github/workflows/`, `scripts/ci-checks.sh` | What actually gates a PR |

## 10. Important Rust modules

| Module | Significance |
|---|---|
| `core/payments.rs` | `payments_core`, `payments_operation_core`, `call_connector_service` |
| `core/payments/operations.rs:137` | The `Operation` trait — the payment state machine |
| `core/payments/routing.rs` | The three `BackendInput` builders |
| `core/payments/retry.rs` | GSM-driven retry |
| `core/errors.rs:37-38` | `RouterResult`, `RouterResponse` |
| `common_utils/src/errors.rs:12` | `CustomResult = error_stack::Result` |
| `euclid/src/frontend/dir.rs:74` | `DirKeyKind` — every routing predicate |
| `euclid/src/backend/inputs.rs` | Runtime routing input structs |
| `hyperswitch_interfaces/src/api.rs:189` | `ConnectorIntegration` |
| `hyperswitch_connectors/src/default_implementations.rs` | Blanket unsupported-flow impls |
| `common_utils/src/types.rs:388` | `MinorUnit(i64)` |
| `common_utils/src/pii.rs` | `Email` (243), `PhoneNumber` (38), `SecretSerdeValue` (29) |
| `common_utils/src/id_type/` | ~19 typed entity IDs |
| `router/src/configs/settings.rs:1311` | Config precedence |

---

## 11. Recommended implementation points

Ordered by likely task fit on this branch.

**A. Extend BIN routing — `euclid` + the three builders.**
The DSL keys exist; the leverage is in evaluation and consistency. Concretely: reconcile
the v1-only `.or_else` fallback (`core/payments/routing.rs:~576`) with v2 (~302-309), and
decide deliberately whether payouts should populate BINs instead of hardcoding `None`
(~172-174). Small diff, high reviewer signal, unit-testable in `euclid`.

**B. Add a DIR key.** If the task needs a new routing predicate (BIN *range*, issuer
country, acquirer): `dir.rs` variant → both matches (~392, ~443) → `dir/lowering.rs` and
`ast/lowering.rs` → `backend/inputs.rs` field → all three builders → `dssa/graph.rs` if it
participates in analysis → confirm `euclid_wasm` builds.

**C. Routing config CRUD.** New algorithm kind or validation: `api_models/src/routing.rs`
→ domain → `diesel_models/src/routing_algorithm.rs` → `core/routing.rs` → `routes/app.rs`
scope. Remember CRUD and evaluation must move together or rules save and never fire.

**D. Tests as a deliverable.** `euclid` has tests in only 3 files. Meaningful rule-
evaluation tests — match, no-match fallback, 6-vs-8-digit boundary, absent input — are
cheap, runnable without infrastructure, and directly visible to a reviewer.

**E. Avoid unless asked:** new connectors (needs credentials), anything in
`call_connector_service` (hot path, high blast radius), schema changes (migration +
reversibility + both generations).

---

## 12. Risks

Ranked by likelihood × cost.

| # | Risk | Why it bites | Mitigation |
|---|---|---|---|
| 1 | **v1/v2 gate asymmetry** | ~2,700 gates; `just clippy` passes while `just clippy_v2` (`-D warnings`) fails on an ungated import or a missed construction site | Run both, always. Gate imports with the same `cfg` as their consumer |
| 2 | **Only one of three DSL builders updated** | Feature works in exactly one code path; no compile error, no failing test | Treat all three as one change; state what payouts does |
| 3 | **Silent traffic rerouting** | Changing connector order or fallback behaviour alters live outcomes with no error | Assert order in tests; always cover the no-match path |
| 4 | **Non-exhaustive match after a DSL key** | `dir.rs` matches the enum in two places (~392, ~443), plus two lowering modules | `rg -n "DirKeyKind::"` before declaring done |
| 5 | **Stored rules break** | Persisted algorithms in `routing_algorithm` must still deserialize; a DSL change can be a data migration | Round-trip an existing serialized rule in a test |
| 6 | **`euclid_wasm` build failure** | Separate CI gate; easy to forget after an `euclid` change | Build it whenever `euclid` changes |
| 7 | **No toolchain on this machine** | `cargo`, `rustup`, `just`, `jq`, `docker` all absent — **nothing can currently be verified** | Install rustup + nightly, `just`, `jq` before starting |
| 8 | **Slow feedback loop** | Full-workspace clippy is minutes; `ci-checks.sh` fans out across transitive dependents | Iterate with `cargo check -p <crate>`; full gate before done |
| 9 | **KV read-after-write** | Writes land in Redis and drain to Postgres asynchronously; direct DB reads see stale data | Always go through `storage_impl` |
| 10 | **PII in logs** | BINs are card data; denied lints block `println!` but not a careless `tracing` field | Keep values in `Secret`/`pii` types; think before tracing |
| 11 | **Thin test baseline** | Few unit tests means little safety net and no template to copy | Write the tests the change deserves; do not assume coverage exists |
| 12 | **Hot-path cost** | Routing evaluation runs on every payment | No I/O, no DB round-trip, no unbounded loops in the interpreter path |

---

## What was verified vs inferred

**Read directly:** all file paths, line numbers, trait method names, config precedence
comment, feature lists, workflow filenames, `just` recipes, lint configuration, crate
inventory, `cfg` gate counts, test file inventory.

**Inferred from structure, not executed:** the end-to-end sequence in §2 and §8 is
assembled from module and function signatures — the toolchain is absent, so no code was
compiled or run, and no request was traced live. Treat the ordering as a strong reading
of the code, not observed behaviour.
