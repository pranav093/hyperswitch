# Error handling and the denied-lint list

`Cargo.toml` `[workspace.lints]` turns most panic-shaped Rust into a warning, and CI
runs clippy with warnings denied. Code that looks idiomatic elsewhere fails here.

## Banned → use instead

| Denied lint | Don't write | Write |
|---|---|---|
| `unwrap_used` | `x.unwrap()` | `x.ok_or(err)?` / `.change_context(...)?` |
| `expect_used` | `x.expect("msg")` | same as above, with a typed error |
| `panic` | `panic!(...)` | return an `ApiErrorResponse` variant |
| `todo` / `unimplemented` | `todo!()` | implement it, or return `NotImplemented` |
| `unreachable` | `unreachable!()` | make the match exhaustive, or return an error |
| `indexing_slicing` | `v[0]`, `s[1..3]` | `v.first()`, `v.get(0)`, `s.get(1..3)` |
| `out_of_bounds_indexing` | `v[99]` | as above |
| `as_conversions` | `x as u64` | `u64::from(x)`, or `try_into()` + error |
| `print_stdout` / `print_stderr` | `println!` | `router_env` tracing macros |
| `dbg_macro` | `dbg!(x)` | tracing, then delete |
| `unwrap_in_result` / `panic_in_result_fn` | any panic inside `-> Result` | propagate |

Also active: `unsafe_code = "forbid"`, `use_self`, `cloned_instead_of_copied`,
`trivially_copy_pass_by_ref`, `missing_panics_doc`, `large_futures`,
`fn_params_excessive_bools`, `mod_module_files` (use `foo.rs` + `foo/`, **not**
`foo/mod.rs` — matches the existing layout).

**Tests are exempt.** `.clippy.toml` allows `unwrap`/`expect`/`panic`/`dbg`/`print` in
test code, so `#[cfg(test)]` blocks can be direct.

## The error types

```rust
// crates/common_utils/src/errors.rs
pub type CustomResult<T, E> = error_stack::Result<T, E>;

// crates/router/src/core/errors.rs
pub type RouterResult<T>   = CustomResult<T, ApiErrorResponse>;
pub type RouterResponse<T> = CustomResult<services::ApplicationResponse<T>, ApiErrorResponse>;
```

Core functions return `RouterResult<T>`; handlers that produce an HTTP response return
`RouterResponse<T>`.

## The idiom

`error_stack` attaches context as the error propagates. The dominant pattern in the
codebase is `.change_context(...)` plus `.attach_printable(...)`:

```rust
use error_stack::ResultExt;

let profile = db
    .find_business_profile_by_profile_id(profile_id)
    .await
    .change_context(errors::ApiErrorResponse::ProfileNotFound {
        id: profile_id.get_string_repr().to_owned(),
    })?;

let name = req
    .name
    .ok_or(errors::ApiErrorResponse::MissingRequiredField { field_name: "name" })
    .attach_printable("routing config name is required")?;
```

Real examples: `crates/router/src/core/routing.rs:156, 254, 302, 362`.

- `.change_context(E)` — convert the error type, preserving the chain. Most common.
- `.attach_printable("...")` — add a human-readable frame without changing the type.
- `.ok_or(E)` / `.ok_or_else(|| E)` — `Option` → `Result`.
- Reach for `ApiErrorResponse::InternalServerError` only for genuine invariant
  violations; prefer a specific variant so the API returns a useful status.

## Quick self-check

Before running clippy, grep your own diff:

```bash
git diff -U0 | grep -nE '^\+' | grep -nE '\.unwrap\(\)|\.expect\(|panic!|todo!|unreachable!| as [ui][0-9]'
```

Catches most of the denied-lint hits in seconds instead of a multi-minute clippy run.
