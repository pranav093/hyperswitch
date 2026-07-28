---
name: hs-verify
description: Run the Hyperswitch compile/lint gate correctly, including the v1 and v2 feature sets. Use after editing any Rust code in this repo, or when a cargo/just command fails with feature or lint errors.
---

# Verifying a change in Hyperswitch

## Before compiling — cheap checks first

A full clippy run costs minutes. Scan your own diff for denied lints first:

```bash
git diff -U0 | grep -E '^\+' | grep -nE '\.unwrap\(\)|\.expect\(|panic!|todo!|unimplemented!|unreachable!|dbg!|println!|eprintln!| as [ui](8|16|32|64|size)'
```

Any hit is a CI failure. Fix with the `error_stack` idioms in
`.claude/docs/error-handling.md` before spending compile time.

## The loop

```bash
just fmt          # cargo +nightly fmt --all — nightly is required
just check        # fast: type errors only, v1 features
just clippy       # the CI gate, v1
just clippy_v2    # required if v2 code is in scope (see below)
```

While iterating on one crate, skip the workspace build:

```bash
cargo check  -p <crate> --no-default-features --features v1
cargo clippy -p <crate> --no-default-features --features v1 --all-targets
```

For `router`, add the Redis backend: `--features v1,redis-rs`.

Do **not** pass `-p` through `just check` — the recipe forwards the workspace-wide
union of features to one package and cargo will likely reject it.

## Is `clippy_v2` required?

Run it if any of these are true:

- You edited a file containing `#[cfg(feature = "v1")]` or `#[cfg(feature = "v2")]`.
- You changed a struct, enum, or trait shared across crates.
- You added or removed a `use` statement in a gated module.
- You touched `api_models`, `diesel_models`, `hyperswitch_domain_models`, `common_*`,
  `euclid`, or `storage_impl`.

When in doubt, run it. `just clippy_v2` uses `-D warnings`, so warnings are hard errors
there even when `just clippy` passed.

## Reading failures

| Symptom | Cause |
|---|---|
| `none of the selected packages contains these features` | Feature set doesn't match the package — use the explicit `cargo -p` form |
| Passes `just clippy`, fails `just clippy_v2` with `unused import` | A `use` needed only by the v1 arm isn't gated |
| `missing field` only in one generation | A struct field was added without gating every construction site |
| `jq: command not found` / empty feature string | `jq` isn't installed; every feature-computing recipe depends on it |
| rustfmt rejects `group_imports` | You ran `cargo fmt` instead of `cargo +nightly fmt` |
| Non-exhaustive match after adding an enum variant | Enums like `DirKeyKind` are matched in several places in the same file |

## Done means

- [ ] `just fmt` applied
- [ ] `just clippy` clean
- [ ] `just clippy_v2` clean (or genuinely out of scope, and you can say why)
- [ ] Relevant `cargo test -p <crate> --no-default-features --features v1` passes

Report the actual command output. If a step could not run — e.g. no toolchain
installed on this machine — say so explicitly rather than implying it passed.
