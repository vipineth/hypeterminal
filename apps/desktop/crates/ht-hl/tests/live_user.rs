//! Read-only mainnet account streams. Run with `cargo test -- --ignored live_`.

use std::time::Duration;

use ht_hl::Network;
use ht_hl::ws::user::UserData;
use ht_hl::ws::{UserStream, WsClient};
use tokio::runtime::Handle;
use tokio::time::timeout;

/// HLP Strategy A, a public Hyperliquid vault with positions and resting orders, checksummed
/// on purpose: the client must lowercase it for frames to match.
const HLP_STRATEGY_A: &str = "0x010461C14e146AC35fE42271BDc1134ee31C703A";

#[tokio::test(flavor = "multi_thread")]
#[ignore]
async fn live_ws_user_streams_deliver_for_a_public_vault() {
    let client = WsClient::new(&Handle::current(), Network::Mainnet);
    for stream in UserStream::ALL {
        let mut feed = client.user_stream(HLP_STRATEGY_A, stream);
        let data = timeout(Duration::from_secs(15), feed.recv())
            .await
            .unwrap_or_else(|_| panic!("{stream:?} within 15 s"))
            .unwrap();
        assert_eq!(data.user(), HLP_STRATEGY_A.to_lowercase(), "{stream:?}");
        match data {
            UserData::AllDexsClearinghouseState(state) => {
                assert!(!state.clearinghouse_states[0].1.asset_positions.is_empty());
            }
            UserData::OpenOrders(orders) => assert!(!orders.orders.is_empty()),
            UserData::UserFills(fills) => assert_eq!(fills.is_snapshot, Some(true)),
            _ => {}
        }
    }
}
