---
name: rust-best-practices
description: Rust idioms enforced in the Hyperswitch workspace — error_stack error handling, the denied-lint set, Secret/PII wrappers, MinorUnit money handling, typed IDs, feature-gate hygiene, and async/trait patterns. Use when writing or reviewing any Rust in this repo.
---

# Rust in Hyperswitch

This workspace is stricter than typical Rust. Code that would pass review elsewhere fails
CI here. The rules below are enforced by `[workspace.lints]` in the root `Cargo.toml`,
not by convention.

## Denied lints and their replacements

| Lint | Instead of | Write |
|---|---|---|
| `unwrap_used` | `opt.unwrap()` | `.ok_or(errors::ApiErrorResponse::X)?` |
| `unwrap_used` | `res.unwrap()` | `.change_context(errors::ApiErrorResponse::X)?` |
| `expect_used` | `.expect("msg")` | as above + `.attach_printable("msg")` |
| `panic` | `panic!(...)` | return a typed error |
| `todo` / `unimplemented` | `todo!()` | implement, or return `NotImplemented` |
| `unreachable` | `unreachable!()` | exhaustive match, or an error arm |
| `indexing_slicing` | `v[0]`, `s[1..3]` | `v.first()`, `v.get(i)`, `s.get(1..3)` |
| `as_conversions` | `x as u64` | `u64::from(x)`, else `u64::try_from(x).change_context(...)?` |
| `print_stdout` / `print_stderr` | `println!` | `router_env` tracing macros |
| `dbg_macro` | `dbg!(x)` | delete |
| `unwrap_in_result` / `panic_in_result_fn` | any panic in `-> Result` | propagate |

Also on: `unsafe_code = "forbid"`, `use_self`, `cloned_instead_of_copied`,
`trivially_copy_pass_by_ref`, `missing_panics_doc`, `large_futures`,
`fn_params_excessive_bools`, `mod_module_files` (use `foo.rs` + `foo/`, never
`foo/mod.rs`), `wildcard_dependencies`, `unused_qualifications`.

**Tests are exempt.** `.clippy.toml` sets `allow-unwrap-in-tests`,
`allow-expect-in-tests`, `allow-panic-in-tests`, `allow-dbg-in-tests`,
`allow-print-in-tests`. Do not contort test code to avoid them.

## Error handling with `error_stack`

```rust
// crates/common_utils/src/errors.rs
pub type CustomResult<T, E> = error_stack::Result<T, E>;
// crates/router/src/core/errors.rs:37-38
pub type RouterResult<T>   = CustomResult<T, ApiErrorResponse>;
pub type RouterResponse<T> = CustomResult<services::ApplicationResponse<T>, ApiErrorResponse>;
```

```rust
use error_stack::ResultExt;

let profile = db
    .find_business_profile_by_profile_id(profile_id)
    .await
    .change_context(errors::ApiErrorResponse::ProfileNotFound {
        id: profile_id.get_string_repr().to_owned(),
    })
    .attach_printable("failed while fetching profile for routing config")?;
```

- `.change_context(E)` — convert the error type, preserve the chain. Most common.
- `.attach_printable("…")` — add a diagnostic frame without changing the type.
- `.ok_or(E)` / `.ok_or_else(|| E)` — `Option` → `Result`.

**Choose the specific variant.** Blanket `InternalServerError` turns a 4xx into a 5xx and
loses the merchant-facing reason. Match what neighbouring code in the same function does.
The routing evaluation path has its own `RoutingError` — check which the caller expects
before defaulting to `ApiErrorResponse`.

**Attach context at each boundary.** The value of `error_stack` is the chain; a `?` that
crosses a layer without `.attach_printable` throws away the only clue a production
on-call will have.

## PII and secrets

Card data, emails, phone numbers, and credentials are wrapped so `Debug` cannot leak
them. `hyperswitch_masking` provides `Secret<T>`, `PeekInterface`, `ExposeInterface`;
`common_utils::pii` provides `Email` (`pii.rs:243`), `PhoneNumber` (`pii.rs:38`), and
`SecretSerdeValue` (`pii.rs:29`).

- Store sensitive values as `Secret<String>` or a `pii` newtype, never bare `String`.
- `.peek()` for internal use, `.expose()` only at the boundary that genuinely needs the
  raw value — and never into a log line.
- Deriving `Debug` on a struct holding a bare `String` PAN is a data-leak bug even if it
  compiles.
- Card numbers live behind `crates/cards` types with helpers like `get_card_isin()` and
  `get_extended_card_bin()`; use them rather than slicing a string.

## Money

`common_utils::types::MinorUnit(i64)` (`types.rs:388`). Always minor units, always
integer.

- Never `f64` for amounts, never ad-hoc arithmetic on the inner value.
- Connector-specific conversion goes through the amount converters (e.g.
  `MinorUnitForConnector`), because processors disagree about minor vs major units.
- Currency is carried alongside the amount; an amount without its currency is a bug
  waiting to happen.

## Typed IDs

`common_utils::id_type` defines distinct types per entity — `merchant.rs`, `payment.rs`,
`profile.rs`, `customer.rs`, `refunds.rs`, `routing.rs`, `merchant_connector_account.rs`,
and more, plus `global_id/` for v2.

Do not pass `String` where an ID type exists. The whole point is that a
`MerchantId` cannot be handed to a function expecting a `ProfileId`. Use
`.get_string_repr()` when you genuinely need the text form.

## Feature-gate hygiene

- Gate at the **smallest scope that compiles** — a function or `impl`, not a module.
- Every `use` needed by only one generation must carry the same `cfg` as its consumer.
  An ungated v1-only import passes `just clippy` and fails `just clippy_v2`
  (`-D warnings`) with `unused import`. This is the single most common CI failure.
- A struct field added under a gate requires the matching gate at **every** construction
  site, or the other generation fails with `missing field`.
- Duplicated functions per generation are normal here (`make_dsl_input` exists as v1, v2,
  and payouts variants). If you edit one, find the others.

## Async and traits

- Connector integrations are generic over flow marker types
  (`hyperswitch_domain_models/src/router_flow_types/`); one
  `ConnectorIntegration<Flow, Req, Resp>` impl per flow. Copy a neighbouring connector's
  shape rather than inventing generics.
- `#[async_trait]` where trait objects are needed; plain `async fn` otherwise.
- `large_futures` is warned — a very large `async fn` on the payment path should box or
  be split.
- Nothing in the payment hot path should do unbounded work, blocking I/O, or an
  unnecessary DB round-trip.
- Go through `storage_impl`; never issue a raw Diesel query from `core`. The KV path
  means Postgres is not immediately authoritative.

## Observability

`router_env` re-exports `tracing` and provides `logger`, `metrics`, `request_id`, and
`root_span`. Use its macros, never `println!`. Never log a `Secret`'s exposed value, a
PAN, or connector credentials — BINs are card data too; think before tracing them.

## Self-check before compiling

```bash
git diff -U0 | grep -E '^\+' | grep -nE '\.unwrap\(\)|\.expect\(|panic!|todo!|unreachable!|dbg!|println!| as [ui][0-9]'
```

Seconds, versus minutes for a full clippy run. Then `just fmt` (nightly — plain
`cargo fmt` silently skips the import grouping), `just clippy`, `just clippy_v2`.
