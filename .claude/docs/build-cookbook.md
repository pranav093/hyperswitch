# Build, check, and test cookbook

## Prerequisites

`just` recipes shell out to `cargo`, `jq`, and (for `fmt`) a **nightly** toolchain.
If `jq` is missing, every feature-computing recipe fails with an opaque error.

```bash
rustup toolchain install nightly   # required by `just fmt`
just list                          # all recipes
```

## Daily commands

| Command | What it does |
|---|---|
| `just fmt` | `cargo +nightly fmt --all` — nightly is required |
| `just check` | `cargo check --all-targets`, v1 feature set |
| `just check_v2` | same, v2 feature set |
| `just clippy` (`just cl`) | v1 lints — the CI gate |
| `just clippy_v2` | v2 lints, with `-D warnings` |
| `just build` (`just b`) | debug build |
| `just run` (`just r`) | run the router |
| `just run_v2` | run with the v2 feature set |
| `just precommit` | `fmt` then `clippy` |
| `just doc` | docs, `--all-features --exclude-features "v2"` |

Every check/build recipe takes an optional first arg for the Redis backend
(`redis-rs` default, or `fred`) and forwards trailing flags:

```bash
just clippy redis-rs --fix        # backend first, then extra cargo flags
```

## Iterating without paying for the full workspace

Full-workspace clippy compiles ~38 crates and takes minutes. While iterating, check one
crate with its **own** features:

```bash
cargo check -p euclid  --no-default-features --features v1
cargo check -p router  --no-default-features --features v1,redis-rs
cargo clippy -p router --no-default-features --features v1,redis-rs --all-targets
```

> Caveat: passing `-p <crate>` through `just check` (e.g. `just check redis-rs -p router`)
> forwards the **workspace-wide union** of features to a single package. Cargo rejects
> features that don't exist in that package's graph, so this may error. Prefer the
> explicit `cargo -p` form above. *(Not verified on this machine — no toolchain
> installed; see the note at the end.)*

**Always run the full `just clippy` + `just clippy_v2` before declaring work done.**

## Tests

There is **no `just test` recipe.** What exists:

- **Rust unit/integration tests** — `cargo test` with an explicit feature set, e.g.
  `cargo test -p euclid --no-default-features --features v1`. Tests are exempt from the
  panic lints (`.clippy.toml`), so `unwrap` in tests is fine.
- **Cypress E2E** — `cypress-tests/` (v1) and `cypress-tests-v2/`. Driven by
  `scripts/execute_cypress.sh`; needs a running router, DB, and connector creds.
  CI: `.github/workflows/cypress-tests-runner.yml`.
- **Postman** — `postman/`, run by `.github/workflows/postman-collection-runner.yml`.
- **Code coverage** — `generate_code_coverage.sh`.

For a take-home, Rust unit tests next to the code you change are the realistic target;
Cypress requires infrastructure you likely won't stand up.

## What CI actually gates

- `.github/workflows/CI-pr.yml` → `scripts/ci-checks.sh`, which uses `cargo metadata` +
  `cargo tree` to check **only workspace members transitively affected by the PR diff**.
  A change deep in `common_utils` fans out to nearly everything.
- `pr-convention-checks.yml` + `pr-title-spell-check.yml` — Conventional Commit title,
  spell-checked against `.typos.toml`.
- `migration-check.yaml` — migrations must be reversible.
- `validate-openapi-spec.yml` — regenerated OpenAPI must match what's committed.
- `wasm-bulild-check.yml` — `euclid_wasm` must still build (**relevant to routing work**).

## Database

```bash
just migrate                 # v1, against DATABASE_URL
just migrate_v2
just migrate_v2_compatible
just resurrect               # drop + recreate + re-migrate
just migrate revert
```

Defaults come from env: `DB_USER=db_user`, `DB_PASSWORD=db_pass`, `DB_HOST=localhost`,
`DB_PORT=5432`, `DB_NAME=hyperswitch_db`, or set `DATABASE_URL` directly.

## Local stack

```bash
docker compose up -d                      # full stack
docker compose -f docker-compose-development.yml up -d   # deps only, run router on host
```

## ⚠ This machine

At the time these notes were written, **no Rust toolchain was installed** — `cargo`,
`rustup`, `just`, `jq`, and `docker` are all absent from PATH. None of the commands
above will run until at least `rustup` (+ nightly), `just`, and `jq` are installed.
Verify with:

```bash
cargo --version && rustc --version && just --version && jq --version
```
