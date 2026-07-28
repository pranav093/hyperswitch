---
description: Map a routing concern across the Euclid DSL and the router core before any code is written
argument-hint: <routing concern, e.g. "card BIN matching" or "connector selection fallback">
allowed-tools: Read, Grep, Glob, Bash
---

Investigate this routing concern in Hyperswitch: **$ARGUMENTS**

Read-only. Produce a map, not a patch. Do not propose or write code — that is
`/plan-feature`.

## 1. Establish which routing subsystem is in scope

The two `routing` modules are routinely confused. Decide which one the concern lives in,
and say so explicitly:

- **Config CRUD** — `crates/router/src/core/routing.rs` (+ `routing/helpers.rs`,
  `routing/transformers.rs`). Create/retrieve/link/unlink/activate algorithms, decision
  manager, surcharge decision manager.
- **Payment-time evaluation** — `crates/router/src/core/payments/routing.rs`
  (+ `routing/transformers.rs`, `routing/utils.rs`). Builds DSL input, runs the
  interpreter, selects connectors.
- **Dynamic routing** — success-rate / elimination / contract scoring over gRPC, behind
  the `dynamic_routing` feature: `crates/external_services/src/grpc_client/dynamic_routing/`,
  stats in `crates/diesel_models/src/dynamic_routing_stats.rs`.
- **Eligibility filtering** — `hyperswitch_constraint_graph` + `kgraph_utils`. Runs
  alongside Euclid, not inside it. Frequently mistaken for routing.

If the concern spans more than one, map each separately.

## 2. Trace the Euclid pipeline stages the concern touches

```
AST    euclid/src/frontend/ast.rs, ast/parser.rs      rule text as parsed
 │     ast/lowering.rs
DIR    euclid/src/frontend/dir.rs, dir/enums.rs       typed, validated keys
 │     dir/lowering.rs
VIR    euclid/src/frontend/vir.rs                     valued IR
 │
Exec   euclid/src/backend/interpreter.rs, vir_interpreter.rs
       euclid/src/backend/inputs.rs                   runtime input structs
```

Static analysis: `euclid/src/dssa/` — `analyzer.rs`, `graph.rs`, `state_machine.rs`,
`truth.rs`. Report whether the concern is subject to contradiction/reachability analysis.

For a DSL key, report its `DirKeyKind` variant (`frontend/dir.rs:74` onward), its
`DataType` mapping (~line 392), its `strum` serialization (`euclid/src/types.rs`), and
the field it maps to in `backend/inputs.rs`.

## 3. Trace runtime population

`crates/router/src/core/payments/routing.rs` has **three** `BackendInput` builders. Check
all three and report each one's handling — omitting one is the most common analysis error:

| Function | Gate | Approx. line |
|---|---|---|
| `make_dsl_input_for_payouts` | `#[cfg(feature = "payouts")]` | 155 |
| `make_dsl_input` | `#[cfg(feature = "v2")]` | 230 |
| `make_dsl_input` | `#[cfg(feature = "v1")]` | 357 |

The v1 builder carries fallback logic (`.or_else(...)`, ~line 576) that v2 lacks. Report
any such asymmetry — it is usually either a bug or an undocumented intentional
difference, and it matters either way.

## 4. Trace the data layers

- Wire: `crates/api_models/src/routing.rs`
- Domain: `crates/hyperswitch_domain_models/src/routing.rs`
- Storage: `crates/diesel_models/src/routing_algorithm.rs`
- Routes: `crates/router/src/routes/app.rs` — v1 `web::scope("/routing")` (~1133),
  v2 `web::scope("/v2/routing-algorithms")` (~1116)

## 5. Report

```
CONCERN: <restated>
SUBSYSTEM: <config CRUD | evaluation | dynamic | eligibility>

Euclid stages touched:
  - <file>:<line> — <what happens here>

Runtime population:
  - v1  <file>:<line> — <handling>
  - v2  <file>:<line> — <handling>
  - payouts <file>:<line> — <handling>
  ASYMMETRIES: <or "none">

Layer chain: api_models:<line> → domain:<line> → diesel:<line> → routes:<line>

Feature gates: <which arms are v1-only / v2-only / ungated>
Already exists: <what is implemented today — be specific, this prevents re-adding it>
Gaps: <what genuinely is not there>
Blast radius: <every match arm / construction site a change would force>
Also affected: euclid_wasm? dssa/graph? kgraph? migrations? OpenAPI?
```

Keep code excerpts under ~5 lines each; cite `file:line` instead of pasting. Where you
are inferring rather than reading, say so.
