//! Rule-evaluation tests for BIN-based connector routing.
//!
//! These assert the routing *decision* — which connector is selected, and in what order —
//! for the card networks that BIN resolution populates. They exercise the real rule
//! program format that is persisted in `routing_algorithm`, deserialised from JSON, so a
//! change to the DSL representation fails here rather than in production.
//!
//! Requirements covered:
//!   FR-1  RuPay routes to Razorpay
//!   FR-2  Visa and Mastercard route to Stripe
//!   FR-3  an absent network yields no rule selection, so the profile fallback applies
//!   FR-8  a network with no matching rule behaves as FR-3
//!   NFR-7 an existing serialised rule program still deserialises and evaluates

use api_models::routing::ConnectorSelection;
use common_enums::{CardNetwork, Currency};
use common_utils::types::MinorUnit;
use euclid::{
    backend::{inputs as dsl_inputs, EuclidBackend, VirInterpreterBackend},
    frontend::ast,
};

/// The BIN routing rule set, in the form it is stored in `routing_algorithm`.
///
/// An empty default selection is deliberate: when no rule matches, evaluation yields no
/// connectors and the caller's fallback logic appends the profile defaults.
const BIN_ROUTING_PROGRAM: &str = r#"{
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
                            "value": {
                                "type": "enum_variant_array",
                                "value": ["Visa", "Mastercard"]
                            },
                            "metadata": {}
                        }
                    ],
                    "nested": null
                }
            ]
        }
    ],
    "metadata": {}
}"#;

/// Two rules that both match Visa, used to pin down evaluation order.
const OVERLAPPING_PROGRAM: &str = r#"{
    "defaultSelection": { "type": "priority", "data": [] },
    "rules": [
        {
            "name": "first_match",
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
                            "value": { "type": "enum_variant", "value": "Visa" },
                            "metadata": {}
                        }
                    ],
                    "nested": null
                }
            ]
        },
        {
            "name": "second_match",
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
                            "value": { "type": "enum_variant", "value": "Visa" },
                            "metadata": {}
                        }
                    ],
                    "nested": null
                }
            ]
        }
    ],
    "metadata": {}
}"#;

fn parse_program(raw: &str) -> ast::Program<ConnectorSelection> {
    serde_json::from_str(raw).expect("rule program should deserialise")
}

/// A minimal routing input carrying only the card network under test.
///
/// Every other field is left unset so that a failing assertion can only be caused by the
/// network, not by an unrelated predicate.
fn backend_input(card_network: Option<CardNetwork>) -> dsl_inputs::BackendInput {
    dsl_inputs::BackendInput {
        metadata: None,
        payment: dsl_inputs::PaymentInput {
            amount: MinorUnit::new(1000),
            currency: Currency::USD,
            authentication_type: None,
            card_bin: None,
            extended_card_bin: None,
            capture_method: None,
            business_country: None,
            billing_country: None,
            business_label: None,
            setup_future_usage: None,
            transaction_initiator: None,
            surcharge_amount: None,
        },
        payment_method: dsl_inputs::PaymentMethodInput {
            payment_method: None,
            payment_method_type: None,
            card_network,
            card_discovery: None,
        },
        acquirer_data: None,
        customer_device_data: None,
        issuer_data: None,
        mandate: dsl_inputs::MandateData {
            mandate_acceptance_type: None,
            mandate_type: None,
            payment_type: None,
        },
    }
}

/// Evaluate a program and return the selected connectors, in order, by name.
///
/// Names are compared rather than enum variants so the assertions read as the routing
/// outcome an operator would observe.
fn selected_connectors(raw_program: &str, card_network: Option<CardNetwork>) -> Vec<String> {
    let backend = VirInterpreterBackend::<ConnectorSelection>::with_program(parse_program(
        raw_program,
    ))
    .expect("rule program should lower to the interpreter backend");

    let output = backend
        .execute(backend_input(card_network))
        .expect("rule evaluation should succeed");

    match output.connector_selection {
        ConnectorSelection::Priority(choices) => choices
            .into_iter()
            .map(|choice| choice.connector.to_string())
            .collect(),
        ConnectorSelection::VolumeSplit(splits) => splits
            .into_iter()
            .map(|split| split.connector.connector.to_string())
            .collect(),
    }
}

#[test]
fn rupay_routes_to_razorpay() {
    let connectors = selected_connectors(BIN_ROUTING_PROGRAM, Some(CardNetwork::RuPay));

    assert_eq!(connectors, vec!["razorpay".to_string()]);
}

#[test]
fn visa_routes_to_stripe() {
    let connectors = selected_connectors(BIN_ROUTING_PROGRAM, Some(CardNetwork::Visa));

    assert_eq!(connectors, vec!["stripe".to_string()]);
}

#[test]
fn mastercard_routes_to_stripe() {
    let connectors = selected_connectors(BIN_ROUTING_PROGRAM, Some(CardNetwork::Mastercard));

    assert_eq!(connectors, vec!["stripe".to_string()]);
}

#[test]
fn unmatched_network_yields_no_selection() {
    let connectors =
        selected_connectors(BIN_ROUTING_PROGRAM, Some(CardNetwork::AmericanExpress));

    assert!(
        connectors.is_empty(),
        "an unmatched network must not select a connector, so that the profile fallback applies"
    );
}

#[test]
fn absent_network_yields_no_selection() {
    let connectors = selected_connectors(BIN_ROUTING_PROGRAM, None);

    assert!(
        connectors.is_empty(),
        "an unresolved card network must not select a connector, so that the profile fallback applies"
    );
}

#[test]
fn first_matching_rule_wins() {
    let connectors = selected_connectors(OVERLAPPING_PROGRAM, Some(CardNetwork::Visa));

    assert_eq!(
        connectors,
        vec!["stripe".to_string()],
        "rules are evaluated top down; a later matching rule must not override an earlier one"
    );
}

#[test]
fn matched_rule_is_reported_by_name() {
    let backend =
        VirInterpreterBackend::<ConnectorSelection>::with_program(parse_program(
            BIN_ROUTING_PROGRAM,
        ))
        .expect("rule program should lower to the interpreter backend");

    let output = backend
        .execute(backend_input(Some(CardNetwork::RuPay)))
        .expect("rule evaluation should succeed");

    assert_eq!(output.rule_name.as_deref(), Some("rupay_to_razorpay"));
}

#[test]
fn program_survives_a_serde_round_trip() {
    let program = parse_program(BIN_ROUTING_PROGRAM);

    let reserialised = serde_json::to_string(&program).expect("program should serialise");
    let reparsed: ast::Program<ConnectorSelection> =
        serde_json::from_str(&reserialised).expect("re-serialised program should deserialise");

    let backend = VirInterpreterBackend::<ConnectorSelection>::with_program(reparsed)
        .expect("round-tripped program should still lower");

    let output = backend
        .execute(backend_input(Some(CardNetwork::RuPay)))
        .expect("round-tripped program should still evaluate");

    match output.connector_selection {
        ConnectorSelection::Priority(choices) => {
            let connectors: Vec<String> = choices
                .into_iter()
                .map(|choice| choice.connector.to_string())
                .collect();
            assert_eq!(connectors, vec!["razorpay".to_string()]);
        }
        ConnectorSelection::VolumeSplit(_) => {
            panic!("expected a priority selection after round trip")
        }
    }
}
