# Implementation plan — BIN-based routing

Companion to `spec-bin-routing.md`. No code here. Verified at `385369c26`.

## Correction to the specification

Spec §5 said the enrichment helper would be called from the three `make_dsl_input*`
builders. **That is not possible.** All three are synchronous:

- `make_dsl_input_for_payouts` — `pub fn`, line 153
- `make_dsl_input` (v2) — `pub fn`, line 228
- `make_dsl_input` (v1) — `pub fn`, line 355

`get_card_info` is `async` (`storage_impl/src/cards_info.rs:20`), so it cannot be awaited
inside them.

**Revised insertion point:** `perform_static_routing_v1` (`pub async fn`, line 1651)
constructs `backend_input` at line 1707-1711 and uses it at ~1735/1748. Enrichment goes
between those two points, in the async caller. All flows — v1 payments, v2 payments and
payouts — route through this one function, so **one insertion point replaces three**.

Consequence: the highest-severity risk in the spec ("miss one of six sites → works in one
flow only") is eliminated by construction. The plan is smaller and safer than specified.

Two other `make_dsl_input` call sites exist — line 2335 (`perform_eligibility_analysis`)
and line 2386 (`perform_fallback_routing`). Those build a separate `BackendInput` for
constraint-graph filtering, not connector selection. **Deliberately not enriched**; noted
in Step 5.

---

## Step 0 — Environment and baseline (no commit)

**Purpose.** Establish that the tree builds *before* any change, so later failures are
attributable.

**Actions.** Install `rustup` + nightly toolchain, `just`, `jq`. Then, timing each:

```
just fmt
just check
just clippy
just clippy_v2
```

**Validation.** All four succeed on an unmodified tree. Record wall-clock time for
`just clippy` — it sets the realistic iteration budget for every step below.

**Do not proceed** if the baseline is red; a pre-existing failure will be misread as
yours.

---

## Step 1 — BIN → network resolution helper

**Purpose.** A single, testable function that resolves a card IIN to a `CardNetwork`
using the existing `cards_info` store, returning `None` on miss or error. Pure plumbing;
not yet called.

**Files affected**

| File | Why |
|---|---|
| `crates/router/src/core/payments/routing.rs` (or a new `routing/bin_resolution.rs`) | Home for the helper; a submodule keeps `routing.rs` from growing further and gives tests a natural home |

**Why it changes.** No BIN → network resolution exists anywhere. Verified: `crates/cards`
has `get_card_isin()` (6-digit) and `get_extended_card_bin()` (8-digit) extractors but no
network detection, so the `cards_info` lookup is the only available route.

**Behaviour contract.** Network already known → return it, no lookup (FR-5). Otherwise
derive the IIN, look it up, return the network on hit, `None` on miss. A store error is
logged at warn and returns `None` — never propagated (NFR-3).

**Validation**
```
cargo check -p router --no-default-features --features v1,redis-rs
cargo test  -p router --no-default-features --features v1,redis-rs bin_resolution
just clippy
```
Unit tests land in this same commit so the helper is exercised immediately: network
present → no lookup; 6-digit hit; 8-digit hit; miss → `None`; store error → `None` + no
propagation; non-card payment method → no lookup.

**Commit message**
```
feat(routing): add BIN to card network resolution helper

Resolve a card IIN to its network using the existing cards_info store,
for use by BIN-based connector routing. Returns None on miss or store
error so a lookup failure can never fail a payment.

Not yet wired into the routing path.
```

---

## Step 2 — Enrich the routing input

**Purpose.** Populate `card_network` on the `BackendInput` when it is absent, so rules
written against the existing `CardNetwork` predicate evaluate correctly.

**Files affected**

| File | Why |
|---|---|
| `crates/router/src/core/payments/routing.rs` (~1707-1711) | `let backend_input` becomes mutable; the awaited enrichment call goes here, before evaluation |

**Why it changes.** This is the only async point on the path that owns `BackendInput`
before it is evaluated. Verified: builders are sync, so this is the sole viable location.

**Behaviour.** No-op unless `card_network` is `None` *and* an IIN is derivable. With no
routing rule configured, the enriched field is simply unread — **this commit is
behaviour-neutral in a default deployment**, which is what makes it safe to land
separately from Step 4.

**Validation**
```
git diff -U0 | grep -E '^\+' | grep -nE '\.unwrap\(\)|\.expect\(|panic!|indexing| as [ui][0-9]'
just fmt
just clippy
just clippy_v2          # mandatory: this file is heavily cfg-gated
cargo test -p router --no-default-features --features v1,redis-rs routing
```
Confirm the payouts arm (line 1710) still compiles and behaves as before — payouts carry
no card, so enrichment must be a no-op there, not an error.

**Commit message**
```
feat(routing): populate card network from BIN before rule evaluation

Enrich the routing DSL input with a BIN-derived card network when the
payment method data does not already carry one, so routing rules written
against card_network evaluate for raw-PAN payments.

Enrichment runs in perform_static_routing_v1 rather than the make_dsl_input
builders, which are synchronous and cannot await the store lookup. Placing
it at this single call site covers the v1, v2 and payout flows.
```

---

## Step 3 — Observability

**Purpose.** Make the decision debuggable in production without leaking card data.

**Files affected**

| File | Why |
|---|---|
| Step 1's helper module | Lookup attempted / hit / miss / error events |
| `crates/router/src/core/payments/routing.rs` | Enrichment-applied event alongside the existing `final_selected_connectors_for_routing` log |

**Why it changes.** A silent enrichment step is undiagnosable when routing "goes to the
wrong connector". Kept separate from Step 2 so the functional change and the logging
change review independently.

**PII position.** Log IIN **length and outcome**, never the digits, by default. Errors
carry `.attach_printable` context, not raw card data.

**Validation**
```
just clippy && just clippy_v2
```
Manually re-read the diff for any log line that could interpolate a PAN, an IIN value, or
a `Secret`'s exposed contents.

**Commit message**
```
chore(routing): add tracing for BIN-based network enrichment

Record lookup outcome and whether enrichment was applied, so a routing
decision can be traced end to end. Logs IIN length and outcome only; BIN
digits are card data and are deliberately not emitted.
```

---

## Step 4 — Rule evaluation tests

**Purpose.** Prove the three stated requirements hold against the rule engine. This is
the primary demonstrable artifact.

**Files affected**

| File | Why |
|---|---|
| `crates/euclid/` tests, or `crates/router/src/core/payments/routing.rs` tests | Assert selection given a constructed `BackendInput` |

**Why it changes.** `euclid` currently has tests in only three source files. Assertions
must name the **selected connector and its order**, never `is_ok()`.

**Cases.** RuPay → Razorpay (FR-1) · Visa → Stripe (FR-2) · Mastercard → Stripe (FR-2) ·
AmericanExpress → no match (FR-8) · `card_network = None` → no match (FR-3) · first
matching rule wins when two could apply · rule set survives a serde round-trip (NFR-7).

**Validation**
```
cargo test -p euclid --no-default-features --features v1
cargo test -p router --no-default-features --features v1,redis-rs
```
Every case must fail if the rule is deliberately broken — a test that passes against a
mutated rule is asserting nothing.

**Commit message**
```
test(routing): cover BIN-based connector selection

Assert that RuPay routes to Razorpay, Visa and Mastercard route to Stripe,
and an unmatched or absent network yields no rule selection so the profile
fallback applies. Tests assert the selected connector and its order rather
than that evaluation succeeded.
```

---

## Step 5 — Configuration and operator documentation

**Purpose.** Record how to actually turn the feature on, and what was deliberately left
out. Without this the change is unusable by anyone but its author.

**Files affected**

| File | Why |
|---|---|
| `.claude/docs/spec-bin-routing.md` or a short `docs/` note | Seeding `cards_info`, creating and linking the `Advanced` rule, the FR-3 fallback path |

**Content.** The rule JSON shape · which IINs to seed for testing · that unknown BINs rely
on the *existing* `perform_eligibility_analysis_with_fallback` append, not new code ·
that the eligibility/fallback `BackendInput` sites (2335, 2386) are intentionally not
enriched · that the Decision Engine comparison path is unaffected because no new
predicate was introduced.

**Validation.** A reader who has not seen the diff can enable the feature from this
document alone.

**Commit message**
```
docs(routing): document BIN routing configuration and scope

Describe seeding cards_info, creating and linking the routing rule, and
the fallback behaviour for unknown BINs. Record what is deliberately out
of scope: BIN range predicates, and enrichment of the eligibility and
fallback DSL inputs.
```

---

## Step 6 — Final gate (no commit)

```
just fmt
just clippy
just clippy_v2
cargo test -p euclid --no-default-features --features v1
cargo test -p router --no-default-features --features v1,redis-rs
git diff main...HEAD          # read every line
```

Then `/pr-ready` and `/assignment-audit`.

Report which gates actually ran. If the toolchain was never installed, say so plainly
rather than implying a green build.

---

## Sequencing rationale

Each commit compiles alone and is independently revertible:

| Step | Compiles alone | Behaviour change | Revert risk |
|---|---|---|---|
| 1 helper | Yes | None — not called | Nil |
| 2 enrichment | Yes | None without a configured rule | Low |
| 3 logging | Yes | None | Nil |
| 4 tests | Yes | None | Nil |
| 5 docs | Yes | None | Nil |

Steps 1 and 2 are the only ones touching the payment path, and neither alters behaviour
until a merchant rule exists — the feature is switched on by *data*, not by deploy. That
is the main safety property of this sequencing.

## Time budget

Steps 1-2 are the substance (~50%), Step 4 the deliverable (~30%), Steps 3 and 5 the
remainder. **Step 0 is not free:** installing the toolchain plus a cold build of 38
crates plausibly consumes 30-60 minutes before any code is written. In a two-hour window
that leaves roughly 60-75 minutes of work, which is why Step 4 should be started before
Step 3 if time runs short — tests demonstrate more than logs.

## If time runs out

Land Steps 1, 2 and 4. Steps 3 and 5 are genuinely optional. **Do not** land Step 2
without Step 4 — untested enrichment on the payment path is worse than no enrichment.
