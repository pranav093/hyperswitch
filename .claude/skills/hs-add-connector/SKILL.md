---
name: hs-add-connector
description: Add a new payment connector integration to Hyperswitch using the scaffolding script and template. Use when integrating a new payment processor or acquirer.
---

# Adding a connector

There are ~150 connectors in `crates/hyperswitch_connectors/src/connectors/`. Do not
write one from scratch — scaffold, then fill in.

## Authoritative reference

`add_connector.md` at the repo root (~65 KB) is the full guide. **Read the relevant
sections of it before starting**; this skill is only the orientation layer.

## Scaffold

```bash
sh scripts/add_connector.sh <connector_name> <base_url>
```

This copies `connector-template/` (`mod.rs`, `transformers.rs`, `test.rs`) into place
and wires up the boilerplate registrations.

## What you fill in

| File | Contents |
|---|---|
| `connectors/<name>.rs` | Flow impls — `ConnectorIntegration` for Authorize, Capture, Void, Refund, PSync, RSync |
| `connectors/<name>/transformers.rs` | Request/response structs + `TryFrom` conversions between Hyperswitch types and the connector's wire format |

The traits you're implementing come from `crates/hyperswitch_interfaces/`.

## Registration points beyond the template

The script handles most, but verify each is present:

- `common_enums::Connector` variant
- `crates/connector_configs/toml/*.toml` — per-environment config
- `config/*.toml` — base URL under `[connectors]`
- `ConnectorData` / connector enum match arms in `router`
- Payment-method eligibility in `kgraph_utils` if the connector supports non-card methods

## Rules specific to connectors

- **Never log card data or credentials.** Use the `pii` / `Secret` wrappers from
  `common_utils`; they exist so `Debug` doesn't leak PAN.
- **Amounts** use `common_utils::types::MinorUnit` and the connector-specific amount
  converters. Do not do ad-hoc float math on money.
- **No `unwrap`/`expect`** — same denied lints as everywhere
  (`.claude/docs/error-handling.md`).
- **Map every error code** the connector documents into `ErrorResponse`; a catch-all
  that swallows distinctions makes failures undebuggable in production.

## Testing

`connector-template/test.rs` becomes `crates/router/tests/connectors/<name>.rs`.
These need real sandbox credentials, so they generally can't run in a take-home. The
Cypress suites (`cypress-tests/`) likewise need a live stack.

Realistic verification without credentials: unit-test the `transformers.rs` conversions
directly — they're pure functions over structs, and test code is exempt from the panic
lints.

## Checklist

- [ ] Scaffolded via the script, not by hand
- [ ] All six core flows implemented or explicitly unsupported
- [ ] Config entries added for every environment
- [ ] No PII in logs or `Debug` output
- [ ] Error codes mapped
- [ ] `just clippy` and `just clippy_v2`
