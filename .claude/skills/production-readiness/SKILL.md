---
name: production-readiness
description: What has to be true before a Hyperswitch change is safe to deploy — backward compatibility, migration safety, PCI/PII handling, idempotency and money correctness, KV consistency, observability, and rollout risk. Use before finalizing any change that touches payments, persistence, or the public API.
---

# Production readiness

Hyperswitch moves real money for merchants who cannot re-run a payment. A change that
compiles, passes clippy, and has tests can still be unsafe. This is the checklist that
separates "done" from "deployable".

## 1. Backward compatibility

Deploys are rolling: old and new code run simultaneously against one database.

- **API contract** — adding an optional field is safe; making a field required, renaming
  it, changing its type, or tightening validation breaks live integrations. v1 is a
  public, in-production contract; treat it as frozen unless the task says otherwise.
- **Serialized data** — routing algorithms in `routing_algorithm`, connector metadata,
  and `SecretSerdeValue` blobs are persisted JSON. A struct change that cannot
  deserialize existing rows is a data migration, not a code change. Test with a real
  stored payload.
- **Enum variants** — adding one is usually fine; removing or renaming one breaks
  deserialization of stored rows and of in-flight requests from the other deploy version.
- **Behaviour** — reordering a connector list, changing a default, or altering when a
  retry fires changes outcomes for existing merchants with no error and no failing test.
  Call these out explicitly; they are the changes that need a feature flag.

## 2. Migration safety

- Correct directory: `migrations/` (v1), `v2_migrations/`, `v2_compatible_migrations/`.
- Every `up.sql` needs a genuinely reversing `down.sql` —
  `.github/workflows/migration-check.yaml` enforces reversibility.
- **New columns nullable or defaulted.** A `NOT NULL` column with no default fails
  against existing rows and takes the deploy down.
- **No blocking DDL on hot tables.** `payment_intent`, `payment_attempt`, and
  `refund` are large and continuously written; an unqualified `ALTER` that rewrites the
  table locks the payment path.
- Expand-then-contract for anything destructive: add the new column, backfill, switch
  reads, and only drop the old column in a later change.
- Never edit a merged migration. Add a new one.
- Regenerate `schema.rs` / `schema_v2.rs`; never hand-edit them.

## 3. Money correctness

- All amounts `common_utils::types::MinorUnit(i64)`. No floats, ever.
- Amount and currency travel together.
- Connector amount conversion goes through the provided converters — processors disagree
  on minor vs major units, and a silent 100× error is the worst possible bug here.
- Rounding, splitting, and surcharge arithmetic must be exact and covered by a test with
  named expected values.

## 4. Idempotency and state

- A retried or duplicated request must not create a second charge. If your change adds a
  write to the payment path, ask what happens when it runs twice.
- **KV consistency**: with `kv_store` enabled, writes land in Redis and are drained to
  Postgres by `drainer`. Postgres is not immediately authoritative. Read-after-write must
  go through `storage_impl`, not a direct query.
- **`accounts_cache`**: merchant and connector account changes may need cache
  invalidation to take effect. A config change that "doesn't work" is often this.
- Payment status transitions are a state machine — do not introduce a transition that
  skips intermediate states, and make sure a failure mid-flow leaves a recoverable
  record rather than a dangling attempt.

## 5. PCI and PII

- No PAN, CVV, full card data, or connector credentials in logs, traces, metrics labels,
  error messages, or `Debug` output.
- Sensitive values stay in `Secret<T>` / `common_utils::pii` types. `.expose()` only at
  the boundary that needs the raw value.
- **BINs are card data.** Six or eight digits are not a full PAN, but do not scatter them
  through logs without deciding that is acceptable.
- Error messages returned to merchants must not echo raw connector payloads that may
  contain cardholder data.
- New persisted sensitive fields need encryption via the keymanager path, not plaintext
  columns.

## 6. Blast radius and hot path

- Anything inside payment authorization runs on every transaction. No added I/O, DB
  round-trip, unbounded loop, or heavy allocation without a stated reason.
- `large_futures` is a lint for a reason — the payment future is already big.
- A change in `common_utils`, `common_enums`, or `hyperswitch_domain_models` fans out to
  nearly every crate; `scripts/ci-checks.sh` will rebuild almost the whole workspace.
- Connector-specific changes must not alter shared code paths used by the other ~149.

## 7. Observability

- Can an on-call engineer diagnose a failure from the logs this change produces? Attach
  context with `.attach_printable` at each layer boundary rather than propagating a bare
  `?`.
- Use `router_env` tracing; requests carry a request ID (`router_env::request_id`) —
  preserve correlation across any new async boundary.
- Prefer a specific `ApiErrorResponse` variant over `InternalServerError`; the variant is
  what makes a 4xx debuggable and keeps 5xx alert rates meaningful.
- If the change adds a decision point that could go wrong silently (routing, retries,
  eligibility), consider whether it needs a metric or a structured log field.

## 8. Rollout

- Can this be turned off without a redeploy? Behaviour changes affecting existing
  merchants should sit behind a config or feature flag — precedent:
  `enable_extended_card_bin` (`router/src/consts.rs:402`).
- Is it reversible? If a rollback would leave data written by the new code unreadable by
  the old, the change needs to be split.
- Does it need coordinated dashboard/WASM changes? A new DSL key surfaces in the rule
  builder via `euclid_wasm`.

## 9. Gates that must actually pass

| Gate | Command / workflow |
|---|---|
| Format | `just fmt` (nightly) |
| v1 lints | `just clippy` |
| v2 lints | `just clippy_v2` (`-D warnings`) |
| Affected crates | `scripts/ci-checks.sh` via `CI-pr.yml` |
| WASM | `wasm-bulild-check.yml` if `euclid` changed |
| Migrations | `migration-check.yaml` |
| OpenAPI | `validate-openapi-spec.yml` if a wire type moved |
| PR title | Conventional Commits (`cog.toml`) + `.typos.toml` spell check |

## Final honesty check

State plainly which of the above you verified by running something, which you verified by
reading, and which you could not check. An unverified claim of readiness is worse than a
documented gap — the gap gets reviewed, the false claim gets deployed.
