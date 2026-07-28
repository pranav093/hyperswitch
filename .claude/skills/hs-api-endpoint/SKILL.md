---
name: hs-api-endpoint
description: Add or modify an HTTP endpoint or an API field in Hyperswitch, threading the change through api_models, domain models, diesel models, core, and routes in the right order. Use when adding an endpoint or extending a request/response type.
---

# Adding an endpoint or API field

The layers, in dependency order:

```
api_models  →  hyperswitch_domain_models  →  diesel_models  →  storage_impl
                          ↑
              router/core  →  router/routes  →  routes/app.rs
```

## Adding a field to an existing resource

1. **`crates/api_models/src/<resource>.rs`** — add to the request and/or response
   struct. Add `#[schema(...)]` for utoipa if it's public API.
2. **`crates/diesel_models/src/<resource>.rs`** — add the column to the queryable and
   insertable structs. Write the migration first (`.claude/skills/hs-migration/`).
3. **`crates/hyperswitch_domain_models/src/<resource>.rs`** — domain struct plus the
   `From` / `TryFrom` impls bridging api ↔ domain ↔ diesel.
4. **`crates/router/src/core/<resource>.rs`** — use the field.
5. **`crates/router/src/types/`** — any conversion impls that live there.
6. Regenerate the OpenAPI spec if the wire contract changed
   (`.github/workflows/validate-openapi-spec.yml` gates this).

Gate each step for `v1`/`v2` as the surrounding code does, then run both clippy passes.

## Adding a new endpoint

1. **Types** in `crates/api_models/src/<domain>.rs`.
2. **Core function** in `crates/router/src/core/<domain>.rs`:

   ```rust
   pub async fn do_the_thing(
       state: SessionState,
       merchant_context: domain::MerchantContext,
       req: api_models::<domain>::TheRequest,
   ) -> RouterResponse<api_models::<domain>::TheResponse> {
       // ... error_stack idioms, see .claude/docs/error-handling.md
       Ok(services::ApplicationResponse::Json(response))
   }
   ```

3. **Handler** in `crates/router/src/routes/<domain>.rs` — wrap with
   `api::server_wrap`, supply a `Flow` variant and the right auth type from
   `services::authentication`. Copy the shape of a neighbouring handler in the same
   file rather than inventing one.
4. **Mount** in `crates/router/src/routes/app.rs` — v1 under `web::scope("/<resource>")`,
   v2 under `web::scope("/v2/<resource>")`. Note the two generations register separate
   scopes; add to whichever you're targeting.
5. **`Flow` enum** — add the variant if new.
6. **utoipa annotations** + regenerate the spec.

## Finding the pattern to copy

```bash
rg "web::scope\(\"/<similar-resource>" crates/router/src/routes/app.rs
rg "pub async fn " crates/router/src/routes/<similar>.rs | head
```

`routes/app.rs` maps URL → handler → core function; it's the fastest orientation point.

## Checklist

- [ ] All layers updated in order; each compiles
- [ ] `v1`/`v2` gates consistent across every layer
- [ ] Auth type is correct — don't default to a permissive one
- [ ] No `unwrap`/`expect`/`panic` (`.claude/docs/error-handling.md`)
- [ ] OpenAPI regenerated if the wire contract moved
- [ ] `just clippy` and `just clippy_v2`
