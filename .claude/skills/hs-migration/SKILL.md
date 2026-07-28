---
name: hs-migration
description: Add or modify a Diesel database migration in Hyperswitch, choosing correctly between the v1, v2, and v2-compatible migration directories. Use when a change requires a schema or column change.
---

# Database migrations

## Three directories — pick the right one

| Directory | Config | Use for |
|---|---|---|
| `migrations/` | `diesel.toml` | v1 schema. The default. |
| `v2_migrations/` | `diesel_v2.toml` | v2-only schema changes |
| `v2_compatible_migrations/` | — | Changes that must apply to both generations |

Diesel regenerates `crates/diesel_models/src/schema.rs` (v1) and `schema_v2.rs` (v2)
from these. Do not hand-edit the schema files.

## Commands

```bash
just migrate                     # run v1 migrations
just migrate_v2
just migrate_v2_compatible
just migrate revert              # roll back one
just resurrect                   # drop, recreate, re-migrate (destructive)
```

Connection defaults from env — `DB_USER=db_user`, `DB_PASSWORD=db_pass`,
`DB_HOST=localhost`, `DB_PORT=5432`, `DB_NAME=hyperswitch_db` — or set `DATABASE_URL`.

## Rules

1. **Every migration needs a working `down.sql`.** `.github/workflows/migration-check.yaml`
   verifies reversibility. A `down.sql` that doesn't cleanly undo `up.sql` fails CI.
2. **Directory naming** is `YYYY-MM-DD-HHMMSS_description` — match the existing pattern.
3. **Never edit a merged migration.** Add a new one.
4. **New columns should be nullable or have a default.** This is a live payments system;
   a `NOT NULL` column without a default breaks deploys against existing rows.
5. After migrating, regenerate the schema and update `crates/diesel_models/src/<table>.rs`
   — the queryable/insertable structs must match the new schema, and both v1 and v2
   struct definitions may need the field.

## Checklist

- [ ] Correct directory chosen (v1 / v2 / v2-compatible)
- [ ] `up.sql` and `down.sql`, with `down.sql` actually reversing `up.sql`
- [ ] Nullable or defaulted
- [ ] `schema.rs` / `schema_v2.rs` regenerated, not hand-edited
- [ ] Diesel structs in `crates/diesel_models/src/` updated, gated per generation
- [ ] Domain + api model layers updated (see `.claude/docs/architecture-map.md`)
- [ ] `just clippy` and `just clippy_v2`
