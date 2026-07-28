# Feature flags: v1 vs v2

The single largest source of wasted time in this repo.

## Why `--all-features` fails

`v1` and `v2` are **mutually exclusive** Cargo features representing two generations of
the API and data model. Enabling both compiles two conflicting definitions of the same
types. Every `just` recipe therefore computes a feature set with `cargo metadata | jq`,
filtering one generation out:

- `just check` / `just clippy` — all workspace features **minus** anything matching
  `(([a-z_]+)_)?v2`, minus `default`, `fred`, `redis-rs`; then re-adds one Redis backend.
- `just check_v2` / `just clippy_v2` — all features **minus** `default`, `v1`, `deja`
  (v1-only), and both Redis backends.

This is why `just clippy` and `just clippy_v2` are separate commands and why you may
need both.

## Scale

`crates/router/src` alone holds roughly **1,575** `#[cfg(feature = "v1")]` and **1,160**
`#[cfg(feature = "v2")]` gates. Assume any file you open is gated somewhere.

## Rules for writing gated code

**Gate at the smallest scope that compiles.** Prefer gating a function, an `impl` block,
or a struct field over gating a whole module.

```rust
#[cfg(feature = "v1")]
pub async fn retrieve_config(...) -> RouterResponse<Config> { ... }

#[cfg(feature = "v2")]
pub async fn retrieve_config(...) -> RouterResponse<ConfigV2> { ... }
```

**Both arms must compile independently.** The most common failure: adding a `use` that
only the v1 arm needs, un-gated. It builds under `just check` and breaks under
`just check_v2` with `unused import` (denied via `-D warnings` in `v2_lints`).

**Watch struct fields.** A field added to a shared struct usually needs a gate, and
every construction site of that struct needs a matching gate. Missing one produces
`missing field` errors only in the other generation's build.

**`v2_lints` is stricter.** `just clippy_v2` runs with
`-D warnings -Aunused -Aclippy::todo -Aclippy::diverging_sub_expression`. Warnings are
**errors** there, even though `-Aunused` softens the most common churn.

## Where each generation lives

- Routes: `crates/router/src/routes/app.rs` mounts v2 under `/v2/...` scopes
  (e.g. `web::scope("/v2/routing-algorithms")`) alongside v1 scopes.
- Migrations: `migrations/` (v1), `v2_migrations/` (v2), `v2_compatible_migrations/`.
- Most crates mirror the split with their own `v1`/`v2` features that `router` forwards
  to — see the `v1 = [...]` / `v2 = [...]` lists in `crates/router/Cargo.toml`.

## Other features worth knowing

| Feature | Meaning |
|---|---|
| `olap` / `oltp` | Analytics/control-plane vs transaction-path builds |
| `dynamic_routing` | gRPC-backed success-rate/elimination routing |
| `revenue_recovery` | v2-only; pulled in by `v2` |
| `payouts`, `frm`, `kv_store` | Optional subsystems, all in `common_default` |
| `deja` | v1-only; explicitly excluded from v2 recipes |
| `fred` vs `redis-rs` | Mutually exclusive Redis backends; recipes add exactly one |

## Checklist before saying "done"

- [ ] `just clippy` clean
- [ ] `just clippy_v2` clean — **not optional** if you touched shared types, shared
      modules, or anything with an existing `cfg` gate nearby
