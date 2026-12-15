//! One account's websocket streams, behind a trait so tests can drive them by hand.

use std::sync::Arc;

use gpui_kit::App;
use ht_hl::ws::user::UserData;
use ht_hl::ws::{UserStream, WsClient};
use tokio::runtime::Handle;

use crate::feeds::{Stream, forward};
use crate::hl::Hyperliquid;

pub trait UserFeeds {
    fn stream(&self, user: &str, stream: UserStream) -> Stream<UserData>;
}

/// The real feeds: the app's shared websocket.
pub struct HlUserFeeds {
    runtime: Handle,
    ws: Arc<WsClient>,
}

impl HlUserFeeds {
    /// `None` without a network, as in headless shell tests.
    pub fn from_app(cx: &App) -> Option<Self> {
        let hl = cx.try_global::<Hyperliquid>()?;
        Some(Self {
            runtime: hl.runtime.clone(),
            ws: hl.ws.clone(),
        })
    }
}

impl UserFeeds for HlUserFeeds {
    fn stream(&self, user: &str, stream: UserStream) -> Stream<UserData> {
        forward(&self.runtime, self.ws.user_stream(user, stream), |data| {
            data
        })
    }
}

/// Test feeds: records every subscription and hands the test its sending ends.
#[cfg(test)]
pub mod fake {
    use std::cell::RefCell;

    use tokio::sync::mpsc::unbounded_channel;
    use tokio::sync::watch;

    use super::*;
    use crate::feeds::fake::Sub;

    #[derive(Default)]
    pub struct FakeUserFeeds {
        pub subs: RefCell<Vec<(String, UserStream, Sub<UserData>)>>,
    }

    impl FakeUserFeeds {
        /// The live subscription for `stream`, or `None`.
        pub fn live(&self, stream: UserStream) -> Option<String> {
            self.subs
                .borrow()
                .iter()
                .rev()
                .find(|(_, kind, sub)| *kind == stream && !sub.is_closed())
                .map(|(user, ..)| user.clone())
        }

        pub fn send(&self, data: UserData) {
            let stream = match &data {
                UserData::WebData3(_) => UserStream::WebData3,
                UserData::AllDexsClearinghouseState(_) => UserStream::AllDexsClearinghouseState,
                UserData::SpotState(_) => UserStream::SpotState,
                UserData::OpenOrders(_) => UserStream::OpenOrders,
                UserData::UserFills(_) => UserStream::UserFills,
                UserData::UserFundings(_) => UserStream::UserFundings,
            };
            let subs = self.subs.borrow();
            let (_, _, sub) = subs
                .iter()
                .rev()
                .find(|(_, kind, sub)| *kind == stream && !sub.is_closed())
                .unwrap_or_else(|| panic!("no live {stream:?} subscription"));
            sub.data.send(data).unwrap();
        }
    }

    impl UserFeeds for FakeUserFeeds {
        fn stream(&self, user: &str, stream: UserStream) -> Stream<UserData> {
            let (data_tx, data) = unbounded_channel();
            let (stale_tx, stale) = watch::channel(false);
            self.subs.borrow_mut().push((
                user.to_owned(),
                stream,
                Sub {
                    data: data_tx,
                    stale: stale_tx,
                },
            ));
            Stream { data, stale }
        }
    }
}
