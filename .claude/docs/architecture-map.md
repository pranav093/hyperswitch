# Architecture map

## Crate layers

```
api_models              wire types (request/response). Public HTTP contract.
      │
hyperswitch_domain_models   internal domain types; conversions to/from api + diesel
      │
diesel_models           DB rows, schema.rs, Diesel queryables
      │
storage_impl            storage traits + KV/Redis-backed impls
```

Cross-cutting:

| Crate | Role |
|---|---|
| `router` | The service: `core/` business logic, `routes/` HTTP, `db/`, `workflows/` |
| `hyperswitch_connectors` | 150 connector integrations |
| `hyperswitch_interfaces` | Traits connectors implement; the connector↔core boundary |
| `euclid` | Routing DSL — parser, IR lowering, interpreter |
| `euclid_wasm` | WASM build of the DSL for the dashboard rule builder |
| `hyperswitch_constraint_graph`, `kgraph_utils` | Payment-method eligibility graph |
| `common_utils` | `CustomResult`, IDs, crypto, `pii` types |
| `common_enums`, `common_types` | Shared enums/types across all layers |
| `router_env` | Logging, tracing, metrics |
| `scheduler`, `drainer` | Async process tracker; Redis→DB drain |
| `analytics` | OLAP queries (behind `olap`) |
| `openapi` | Generated spec |
| `payment_methods`, `cards`, `pm_auth` | PM storage, card utils, PM auth |
| `external_services` | AWS, email, gRPC (incl. `dynamic_routing`) |

## Inside `crates/router/src`

```
routes/     actix handlers + app.rs (route table & scopes)
core/       business logic — payments/, routing/, payment_methods/, refunds/, ...
db/         storage trait impls used by core
types/      router-local types, api ↔ domain ↔ storage conversions
services/   auth, api client, encryption
workflows/  scheduler task handlers
compatibility/  Stripe-compatible shim layer
connector/  connector glue retained in router
```

Note the module style: `foo.rs` alongside a `foo/` directory — **not** `foo/mod.rs`.
The `mod_module_files` lint enforces this.

## Recipe: add a field to an existing API resource

Touch in this order; each step compiles on its own:

1. `crates/api_models/src/<resource>.rs` — add to request/response struct.
2. `crates/diesel_models/src/<resource>.rs` + `schema.rs` (+ `schema_v2.rs` if present)
   — add the column. Write the migration (see `.claude/skills/hs-migration/`).
3. `crates/hyperswitch_domain_models/src/<resource>.rs` — domain struct + the
   `From`/`TryFrom` impls bridging api ↔ domain ↔ diesel.
4. `crates/router/src/core/<resource>.rs` — use it.
5. `crates/router/src/types/...` — any remaining conversion impls.
6. Regenerate OpenAPI if the wire type changed.
7. Gate every one of the above for `v1`/`v2` as needed, then run **both** clippy passes.

## Recipe: add an endpoint

1. Request/response types in `api_models`.
2. Core function in `crates/router/src/core/<domain>.rs` returning `RouterResponse<T>`.
3. Handler in `crates/router/src/routes/<domain>.rs` (wrap with `api::server_wrap`,
   pick the right auth type from `services::authentication`).
4. Mount it in `crates/router/src/routes/app.rs` under the correct scope — v1 at
   `/<resource>`, v2 at `/v2/<resource>`.
5. Add the `Flow` variant if the handler needs one.
6. Annotate for `utoipa` and regenerate the OpenAPI spec.

## Finding things fast

```bash
rg "pub async fn <name>" crates/router/src/core
rg "web::scope\(\"/<resource>" crates/router/src/routes/app.rs
rg "pub struct <Name>" crates/api_models/src
rg -l "<Name>" crates --include=*.rs        # which layers know this type
```

`crates/router/src/routes/app.rs` is the fastest way to map a URL to its handler, and
from there to the core function.
