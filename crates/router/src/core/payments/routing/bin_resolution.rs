//! Resolution of a card network from a card BIN (IIN).
//!
//! Routing rules can discriminate on [`CardNetwork`], but the network is only known when
//! the payment method data carries it. When it does not, the network can be derived from
//! the card's IIN using the existing `cards_info` store.
//!
//! The decision of *whether* to query the store is pure ([`plan_resolution`]) and is kept
//! separate from the query itself ([`resolve_card_network`]) so that the logic is
//! testable without a database, and so that callers can reason about when I/O occurs.
//!
//! A lookup failure is never fatal: an unresolved network yields `None`, the routing
//! rules simply do not match, and connector selection falls back to the profile default.

use common_enums::CardNetwork;
use hyperswitch_domain_models::cards_info::CardsInfoInterface;

use crate::{logger, SessionState};

/// Length of a standard IIN, as accepted by the `cards_info` store.
const IIN_LENGTH: usize = 6;

/// Length of an extended IIN, as accepted by the `cards_info` store.
const EXTENDED_IIN_LENGTH: usize = 8;

/// How the card network should be obtained before routing rules are evaluated.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NetworkResolution {
    /// The payment method already carries a network. Use it; do not query the store.
    Existing(CardNetwork),
    /// No network is known, but this IIN is well formed and can be looked up.
    Lookup(String),
    /// No network is known and no usable IIN is available.
    Unavailable,
}

/// Whether an IIN is well formed for a `cards_info` lookup.
///
/// Mirrors the length rule enforced by the cards info API, which accepts IINs of exactly
/// six or eight digits.
pub fn is_supported_iin(iin: &str) -> bool {
    matches!(iin.len(), IIN_LENGTH | EXTENDED_IIN_LENGTH)
        && iin.chars().all(|character| character.is_ascii_digit())
}

/// Decide how to obtain the card network, without performing any I/O.
///
/// A network supplied with the payment method takes precedence over a BIN lookup: it is
/// authoritative and free, whereas `cards_info` is a store that may be stale or sparse.
pub fn plan_resolution(
    existing_network: Option<CardNetwork>,
    raw_iin: Option<&str>,
) -> NetworkResolution {
    match existing_network {
        Some(network) => NetworkResolution::Existing(network),
        None => raw_iin
            .map(str::trim)
            .filter(|iin| is_supported_iin(iin))
            .map_or(NetworkResolution::Unavailable, |iin| {
                NetworkResolution::Lookup(iin.to_owned())
            }),
    }
}

/// Resolve the card network, querying the `cards_info` store only when necessary.
///
/// Returns `None` when the network cannot be determined. This is not an error condition:
/// callers are expected to proceed with an unpopulated network, which leaves BIN-based
/// routing rules unmatched and defers to the configured fallback connectors.
pub async fn resolve_card_network(
    state: &SessionState,
    existing_network: Option<CardNetwork>,
    raw_iin: Option<&str>,
) -> Option<CardNetwork> {
    match plan_resolution(existing_network, raw_iin) {
        NetworkResolution::Existing(network) => Some(network),
        NetworkResolution::Unavailable => {
            logger::debug!("bin_routing: no card network and no usable IIN; skipping lookup");
            None
        }
        NetworkResolution::Lookup(iin) => lookup_card_network(state, &iin).await,
    }
}

/// Query the `cards_info` store for the network associated with an IIN.
///
/// The IIN itself is card data and is deliberately not logged; only its length and the
/// outcome of the lookup are recorded.
async fn lookup_card_network(state: &SessionState, iin: &str) -> Option<CardNetwork> {
    match CardsInfoInterface::get_card_info(&*state.store, iin).await {
        Ok(Some(card_info)) => {
            let network = card_info.card_network;
            logger::debug!(
                iin_length = iin.len(),
                network_found = network.is_some(),
                "bin_routing: card info found for IIN"
            );
            network
        }
        Ok(None) => {
            logger::debug!(
                iin_length = iin.len(),
                "bin_routing: no card info for IIN; card network remains unresolved"
            );
            None
        }
        Err(error) => {
            logger::warn!(
                ?error,
                iin_length = iin.len(),
                "bin_routing: card info lookup failed; continuing without a card network"
            );
            None
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accepts_six_and_eight_digit_iins() {
        assert!(is_supported_iin("411111"));
        assert!(is_supported_iin("41111111"));
    }

    #[test]
    fn rejects_iins_of_other_lengths() {
        assert!(!is_supported_iin(""));
        assert!(!is_supported_iin("41111"));
        assert!(!is_supported_iin("4111111"));
        assert!(!is_supported_iin("411111111"));
    }

    #[test]
    fn rejects_non_numeric_iins() {
        assert!(!is_supported_iin("4111a1"));
        assert!(!is_supported_iin("4111 11"));
        assert!(!is_supported_iin("４１１１１１"));
    }

    #[test]
    fn existing_network_takes_precedence_over_lookup() {
        let resolution = plan_resolution(Some(CardNetwork::Visa), Some("411111"));

        assert_eq!(resolution, NetworkResolution::Existing(CardNetwork::Visa));
    }

    #[test]
    fn existing_network_is_used_even_without_an_iin() {
        let resolution = plan_resolution(Some(CardNetwork::RuPay), None);

        assert_eq!(resolution, NetworkResolution::Existing(CardNetwork::RuPay));
    }

    #[test]
    fn absent_network_with_valid_iin_requests_a_lookup() {
        let resolution = plan_resolution(None, Some("652855"));

        assert_eq!(resolution, NetworkResolution::Lookup("652855".to_string()));
    }

    #[test]
    fn absent_network_with_extended_iin_requests_a_lookup() {
        let resolution = plan_resolution(None, Some("65285500"));

        assert_eq!(
            resolution,
            NetworkResolution::Lookup("65285500".to_string())
        );
    }

    #[test]
    fn surrounding_whitespace_is_trimmed_before_validation() {
        let resolution = plan_resolution(None, Some("  411111  "));

        assert_eq!(resolution, NetworkResolution::Lookup("411111".to_string()));
    }

    #[test]
    fn absent_network_without_an_iin_is_unavailable() {
        let resolution = plan_resolution(None, None);

        assert_eq!(resolution, NetworkResolution::Unavailable);
    }

    #[test]
    fn absent_network_with_malformed_iin_is_unavailable() {
        assert_eq!(
            plan_resolution(None, Some("4111")),
            NetworkResolution::Unavailable
        );
        assert_eq!(
            plan_resolution(None, Some("abcdef")),
            NetworkResolution::Unavailable
        );
        assert_eq!(
            plan_resolution(None, Some("")),
            NetworkResolution::Unavailable
        );
    }
}
