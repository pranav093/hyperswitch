---
name: hyperswitch-architecture
description: How the Hyperswitch payment orchestrator fits together — crate layering, the payment request lifecycle, the operations/flows pattern, storage and KV, and the invariants that hold across all of it. Use when deciding where a change belongs, tracing a request end to end, or reasoning about blast radius across the 38-crate workspace.
---

# Hyperswitch architecture

Hyperswitch is a payment **orchestrator**: it accepts one API contract and fans out to
~150 downstream processors, deciding which to use, retrying intelligently, and keeping a
consistent record. Most design decisions in the codebase follow from that sentence.

## The layer rule

```
api_models                   wire contract  (never leak internals here)
    ↕ TryFrom / From
hyperswitch_domain_models    domain truth   (business logic works on these)
    ↕ TryFrom / From
diesel_models                DB rows        (schema-shaped, not domain-shaped)
    ↕
storage_impl                 persistence + KV
```

**The invariant: each layer knows only its neighbours.** `core` should not manipulate
Diesel rows directly, and `api_models` should not appear in storage signatures. When you
find yourself importing `diesel_models` into a core function, you are usually missing a
domain type.

Conversions live in the layer being converted *to*, or in `router/src/types/`. Adding a
field means touching all three layers plus their conversion impls — see
`.claude/skills/hs-api-endpoint/SKILL.md`.

## Crate roles

| Crate | Role |
|---|---|
| `router` | The service. `core/` logic, `routes/` HTTP, `db/`, `workflows/`, `services/` |
| `hyperswitch_connectors` | ~150 processor integrations |
| `hyperswitch_interfaces` | Traits connectors implement — the core↔connector boundary |
| `hyperswitch_domain_models` | Domain types, `router_data`, flow types, request/response types |
| `euclid` / `euclid_wasm` | Routing DSL and its WASM build |
| `hyperswitch_constraint_graph` / `kgraph_utils` | Payment-method eligibility graph |
| `common_utils` | `CustomResult`, ID types, crypto, PII, `MinorUnit` |
| `common_enums` / `common_types` | Shared vocabulary across every layer |
| `router_env` | Logging, tracing, metrics, request IDs |
| `scheduler` / `drainer` | Async process tracker; Redis→Postgres drain |
| `storage_impl` | Storage traits, KV-backed and DB-backed impls |
| `analytics` | OLAP queries, behind `olap` |
| `payment_methods`, `cards`, `pm_auth` | PM storage, card utilities, PM auth |
| `external_services` | AWS, email, gRPC (incl. `dynamic_routing`) |

## Payment request lifecycle

```
routes/payments.rs          actix handler, api::server_wrap, auth
  → core/payments.rs        the orchestration entry point
    → operations/           Operation trait: get_tracker → domain → update → post
    → routing               connector selection (see payment-routing skill)
    → flows/                per-flow connector dispatch
      → hyperswitch_connectors    build request, call, parse response
    → retry.rs              GSM-driven retry decision
    → storage_impl          persist attempt + intent
```

Two patterns dominate and are worth learning before editing `core/payments`:

**Operations** (`core/payments/operations/`) — each API action implements an `Operation`
trait with a fixed sequence: fetch trackers, build the domain object, call the connector,
update trackers. New payment behaviour usually means a new operation or an extension to
an existing one, not ad-hoc code in a handler.

**Flows** (`core/payments/flows/`) — generic over flow marker types (Authorize, Capture,
PSync, Void, Refund…) defined in `hyperswitch_domain_models/src/router_flow_types/`. The
same connector trait is instantiated per flow. This is why connector code is so
generic-heavy: one `ConnectorIntegration<Flow, Req, Resp>` impl per flow per connector.

**`RouterData`** (`hyperswitch_domain_models/src/router_data.rs`) is the envelope carried
across that boundary — merchant context, connector auth, request, and the eventual
response. Most connector work is `TryFrom<RouterData> for ConnectorRequest` and back.

## Retries and the Gateway Status Map

`core/payments/retry.rs` implements auto-retry. The decision is data-driven, not
hardcoded: `get_gsm_record` looks up the connector's error code in the **Gateway Status
Map** (`core/gsm.rs`, `hyperswitch_domain_models::gsm::GatewayStatusMap`), and
`get_gsm_decision` (~line 335) turns that into retry / step-up / do-nothing.
`do_gsm_actions` (~38) drives the loop, bounded by
`get_merchant_max_auto_retries_enabled` (~269).

Implication: to change how a connector failure is handled, you usually add a GSM row, not
Rust code.

## Storage and the KV path

`kv_store` (on by default) routes hot writes through Redis first; `drainer` later drains
them to Postgres. Consequences that bite:

- A write is not immediately readable from Postgres.
- Read-after-write in the payment path must go through the same storage abstraction, not
  a direct DB query.
- `accounts_cache` caches merchant/connector accounts — a config change may need cache
  invalidation to take effect.

Never bypass `storage_impl` with a raw Diesel query in `core`.

## v1 and v2

Two generations of the API and data model coexist as **mutually exclusive** Cargo
features — roughly 1,575 `cfg(feature = "v1")` and 1,160 `cfg(feature = "v2")` gates in
`router/src` alone. v2 routes mount under `/v2/...` in `routes/app.rs`. This is the
single biggest source of build failures; see `.claude/docs/feature-flags.md` and always
run both clippy passes.

## Deciding where a change belongs

| The change is about… | It belongs in… |
|---|---|
| What the API accepts or returns | `api_models` + OpenAPI |
| A business rule | `router/src/core/<domain>.rs` |
| How a processor is spoken to | `hyperswitch_connectors/src/connectors/<name>/` |
| Which processor is chosen | `euclid` + `core/payments/routing.rs` |
| Whether a payment method is offered | `kgraph_utils` / constraint graph |
| How a failure is retried | GSM data, or `core/payments/retry.rs` |
| Persistence shape | migration + `diesel_models` + `storage_impl` |
| Background/async work | `scheduler` + `router/src/workflows/` |

## Orientation commands

```bash
rg -n "web::scope\(\"/<resource>" crates/router/src/routes/app.rs   # URL → handler
rg -n "pub async fn <name>" crates/router/src/core
rg -l "<TypeName>" crates --include=*.rs                            # which layers know it
```

`routes/app.rs` is the fastest entry point into any request path. Module style is
`foo.rs` + `foo/`, never `foo/mod.rs`.
