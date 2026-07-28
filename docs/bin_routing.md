# BIN-based connector routing

Route payments to different connectors based on the card's issuing network, where that
network is derived from the card BIN (IIN).

The worked example throughout is the one this feature was built against:

| Card network | Connector |
|---|---|
| RuPay | Razorpay |
| Visa, Mastercard | Stripe |
| anything else, or unknown | profile default connectors |

## How it works

Routing rules already support a `card_network` predicate. What they could not previously
rely on is the network being *present*: it is taken from the payment method data, and a
payment that arrives with only a card number carries no network, so a `card_network` rule
never matches.

This feature closes that gap with an enrichment step. Before the rule program is
evaluated, if the routing input has no card network, the card's IIN is looked up in the
`cards_info` table and the resulting network is written onto the input. The rule engine
itself is unchanged.

```
payment method data
      │
      ├─ card network present? ──yes──►  use it (no lookup, no I/O)
      │
      └─ no ──► take the 6-digit BIN (or the 8-digit extended BIN)
                     │
                     └─► cards_info lookup
                             ├─ hit  ──► card network populated
                             └─ miss / store error ──► left unset
      │
      ▼
  rule evaluation  ──► eligibility filter ──► profile fallback appended
```

A lookup miss or a store error is never fatal. The network is simply left unset, no rule
matches, and connector selection falls through to the profile defaults — which is exactly
the behaviour required for an unknown BIN.

## Enabling it

The feature is off by default and is switched on by configuration and data, in three
steps.

### 0. Turn on the feature flag

The BIN lookup is gated by `enable_bin_routing`, which **defaults to `false`**. It is a
Superposition-backed configuration with a database fallback, resolved per profile, so it
can be enabled for one profile at a time and turned off again without a redeploy.

The database fallback key is `<profile_id>_enable_bin_routing`.

While the flag is off, no lookup is performed, the card network is left unresolved, and
routing behaves exactly as it did before this feature existed.

### 1. Seed the BIN data

The lookup reads the `cards_info` table, keyed on `card_iin`. Entries must be **exactly 6
or 8 digits**. Use the existing cards info endpoints, or insert directly for local
testing.

Each row needs at minimum a `card_iin` and a `card_network`. Useful test BINs:

| `card_iin` | `card_network` | Notes |
|---|---|---|
| `652855` | `RuPay` | routes to Razorpay |
| `411111` | `Visa` | routes to Stripe |
| `551234` | `Mastercard` | routes to Stripe |

An IIN absent from the table exercises the unknown-BIN path.

### 2. Create and link the routing rule

Create an `advanced` routing algorithm through the routing API, then link and activate it
for the profile. The rule program:

```json
{
  "defaultSelection": { "type": "priority", "data": [] },
  "rules": [
    {
      "name": "rupay_to_razorpay",
      "connectorSelection": {
        "type": "priority",
        "data": [{ "connector": "razorpay", "merchant_connector_id": null }]
      },
      "statements": [
        {
          "condition": [
            {
              "lhs": "card_network",
              "comparison": "equal",
              "value": { "type": "enum_variant", "value": "RuPay" },
              "metadata": {}
            }
          ],
          "nested": null
        }
      ]
    },
    {
      "name": "visa_mastercard_to_stripe",
      "connectorSelection": {
        "type": "priority",
        "data": [{ "connector": "stripe", "merchant_connector_id": null }]
      },
      "statements": [
        {
          "condition": [
            {
              "lhs": "card_network",
              "comparison": "equal",
              "value": { "type": "enum_variant_array", "value": ["Visa", "Mastercard"] },
              "metadata": {}
            }
          ],
          "nested": null
        }
      ]
    }
  ],
  "metadata": {}
}
```

Two details that matter:

- **Network names are case-sensitive** and must match the `CardNetwork` enum variants
  exactly: `RuPay`, `Visa`, `Mastercard` — not `rupay`, and not `MasterCard`.
- **`defaultSelection` is deliberately empty.** Leaving it empty is what makes an
  unmatched card fall through to the profile default connectors. Putting connectors here
  instead would bypass the fallback path and the eligibility filter that runs before it.

Razorpay and Stripe must also be configured as merchant connector accounts on the
profile, and the profile must have default connectors set for the fallback to have
somewhere to go.

## Verifying

Rule evaluation is covered by unit tests that need no database or network:

```bash
cargo test -p router --no-default-features --features v1,redis-rs bin_routing
cargo test -p router --no-default-features --features v1,redis-rs bin_resolution
```

They assert the selected connector and its order for RuPay, Visa and Mastercard, plus the
no-match and absent-network cases, rule ordering, and a serde round trip of the stored
program.

End to end, the routing decision is traceable in the logs: the enrichment step records
whether a network was resolved, and the existing routing log records the final connector
list for the same request. The BIN itself is **not** logged — only its length and the
lookup outcome — because it is card data.

Three counters are emitted:

| Metric | Meaning |
|---|---|
| `bin_routing_lookup_hit` | a lookup resolved a card network |
| `bin_routing_lookup_miss` | no matching `cards_info` entry, or the entry carried no network |
| `bin_routing_lookup_error` | the store query failed |

**Alert on `bin_routing_lookup_error`.** Lookup failures are deliberately non-fatal, so a
degraded `cards_info` read path does not fail payments — it silently sends every affected
payment to the fallback connectors instead. A sustained non-zero error rate is the only
signal that BIN routing has stopped working.

### The decision log line

Every static routing decision emits one structured line at `info`:

```
euclid_routing: static routing decision
    payment_id                 = pay_...
    routing_approach           = Some(RuleBasedRouting)
    decision_reason            = rule_matched
    matched_rule               = Some("rupay_to_razorpay")
    selected_connector         = Some(Razorpay)
    available_connector_count  = 3
    selected_connector_count   = 1
    execution_time_ms          = 4
```

`decision_reason` is a fixed set of values, not merchant-defined text, so it is safe to
group by: `rule_matched`, `no_rule_matched_default_selection`, `volume_split`,
`straight_through`, `priority_list`, `other`.

Alongside it, `static_routing_decision_time` records the wall-clock time to reach the
decision, including any BIN lookup and the decision engine comparison. Watch it after
enabling BIN routing on a profile — that flag adds a database read to the path this
histogram measures.

**No sensitive data is logged.** The line carries identifiers, connector names, counts
and timings only. No card number, BIN, customer, or payment method data appears in it,
and the BIN is likewise excluded from the enrichment logs described above.

## Routing decision tracing

Every static routing decision emits a `RoutingEvent` with `routing_engine =
hyperswitch`, capturing:

| Field | Source |
|---|---|
| `payment_id` | the payment or payout identifier |
| `routable_connectors` | the connectors available to route to (the profile fallback list) |
| `rule_name` | the routing rule that matched, or null when the default selection was used |
| `payment_connector` | the connector the payment is attempted on (first of the selected list) |
| `routing_approach` | `rule_based_routing`, `volume_based_routing`, `straight_through_routing` |
| `created_at` | timestamp, in unix nanoseconds |

Also carried: `merchant_id`, `profile_id`, `tenant_id` and `request_id`, so a decision
can be correlated with the rest of the request.

### Persistence and its limitation

This reuses the existing `RoutingEvent` pipeline rather than adding storage. Events are
dispatched through the application event handler:

- **With the events sink configured**, they are published to Kafka under the
  `routing_api_logs` event type and are queryable through the analytics pipeline.
- **Without it**, the handler falls back to structured logging. Decisions are then
  visible in logs but are **not queryable or retained** beyond the log retention policy,
  and there is no in-process buffer — nothing is held in memory and nothing is replayable.

No new table or in-memory store was introduced, because the event infrastructure already
existed and a second one would need its own retention, backpressure and eviction policy.
The cost of that choice is that a deployment without the events sink gets logs, not a
queryable decision history.

Tracing is best effort and never affects the routing outcome.

## Scope and limitations

Known gaps, recorded so they are not mistaken for bugs:

- **Enrichment happens at two call sites.** `perform_static_routing_v1` serves the v2
  payment path and payouts; the v1 payment path is enriched separately in
  `choose_connector`, because it builds its own routing input and reaches routing through
  `static_dynamic_routing_v1_for_payments`. The two blocks are near-identical and must be
  kept in step.
- **BIN ranges are not supported.** Rules match a resolved *network*, not a BIN range
  such as `411111-411199`. The `card_bin` DSL key is a string value, and the interpreter
  only supports ordering comparisons on numeric keys, so ranges would require a new
  numeric DSL key.
- **The eligibility and fallback stages are not enriched.** Those stages build their own
  routing input for constraint-graph filtering. They decide which connectors *can* serve
  a payment method, not which is preferred, so the card network is not needed there.
- **One lookup per payment, at most.** The 6-digit BIN is tried first and the 8-digit
  extended BIN only if the 6-digit one is absent. A merchant whose `cards_info` rows are
  keyed on 8 digits while the payment carries a 6-digit BIN will miss.
- **Payouts are unaffected in practice.** They pass through the same code but carry no
  card, so enrichment is a no-op.
- **The Decision Engine comparison path is unaffected.** This feature introduces no new
  DSL predicate — it reuses `card_network`, which both the local rule engine and the
  remote decision engine already understand — so the shadow-mode result comparison sees
  no new vocabulary.

## Related

- Routing configuration API — `crates/router/src/core/routing.rs`
- Rule evaluation — `crates/router/src/core/payments/routing.rs`
- BIN resolution — `crates/router/src/core/payments/routing/bin_resolution.rs`
- The rule DSL — `crates/euclid/`
- BIN data — `crates/router/src/core/cards_info.rs`
