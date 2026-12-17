//! The connect flow in the real shell, headless, with a fake approval check and an in-memory
//! keystore. No network, no Keychain.

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use gpui_kit::base::Root;
use gpui_kit::test::{TestAppContextExt as _, TestWindowExt as _};
use gpui_kit::{AnyWindowHandle, AppContext as _, Entity, TestAppContext, Window, px, size};
use ht_core::signing::{Address, PrivateKey};
use ht_hl::Network;
use ht_hl::agents::AgentGrant;
use ht_hl::ws::ConnectionState;
use tokio::sync::{mpsc, oneshot, watch};

use super::keystore::{MemoryStore, SecretStore};
use super::{Account, AccountState, AgentCheck, Approval, CheckResult, now_ms, short_address};
use crate::hl::Connection;
use crate::markets::Markets;
use crate::shell::{Shell, bind_keys};
use crate::store::{SelectedMarket, Store};
use crate::theme;

const WAIT: Duration = Duration::from_secs(2);
// Hardhat's dev accounts #0 and #1: keys the whole internet knows. Test use only.
const AGENT_KEY: &str = "0xac0974bec39a17e36ba4a6b4d238ff944bacb478cbed5efcae784d7bf4f2ff80";
const OWNER_KEY: &str = "0x59c6995e998f97a5a0044966f0945389dc9e86dae88c7a8412f4603b6b78690d";
const ACCOUNT: &str = "0x00000000000000000000000000000000000000aa";
const DAY_MS: u64 = 86_400_000;

/// Answers every check with the same result, at once.
struct FakeCheck(CheckResult);

impl AgentCheck for FakeCheck {
    fn check(&self, _: Address, _: Address) -> oneshot::Receiver<CheckResult> {
        let (tx, rx) = oneshot::channel();
        tx.send(self.0.clone()).ok();
        rx
    }
}

fn approves() -> CheckResult {
    Ok(Some(Approval {
        grant: AgentGrant {
            name: Some("HT Mobile".into()),
            valid_until: Some(now_ms() + 30 * DAY_MS),
        },
        max_builder_fee: Some(10),
    }))
}

fn base64url(bytes: &[u8]) -> String {
    const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";
    let mut out = String::new();
    for chunk in bytes.chunks(3) {
        let n = chunk.iter().fold(0u32, |n, b| (n << 8) | u32::from(*b)) << (8 * (3 - chunk.len()));
        for i in 0..=chunk.len() {
            out.push(char::from(ALPHABET[(n >> (18 - 6 * i) & 63) as usize]));
        }
    }
    out
}

/// What the web's `createPhoneLinkUrl` makes.
fn link(network: &str, valid_until: u64) -> String {
    let payload = format!(
        r#"{{"v":1,"address":"{ACCOUNT}","key":"{AGENT_KEY}","network":"{network}","validUntil":{valid_until}}}"#
    );
    format!(
        "https://app.example.com/link#{}",
        base64url(payload.as_bytes())
    )
}

struct Harness {
    window: AnyWindowHandle,
    account: Entity<Account>,
    dir: PathBuf,
    store: Store,
    keys: Arc<MemoryStore>,
}

fn temp_dir(name: &str) -> PathBuf {
    let dir =
        std::env::temp_dir().join(format!("ht-desktop-account-{name}-{}", std::process::id()));
    std::fs::remove_dir_all(&dir).ok();
    dir
}

/// The real shell on mainnet, with no markets and a fake check.
fn open(cx: &mut TestAppContext, name: &str, check: CheckResult) -> Harness {
    open_with(cx, temp_dir(name), Arc::default(), check)
}

fn open_with(
    cx: &mut TestAppContext,
    dir: PathBuf,
    keys: Arc<MemoryStore>,
    check: CheckResult,
) -> Harness {
    let store = Store::in_dir(&dir);
    cx.update(|cx| {
        gpui_kit::init(cx);
        theme::init(cx);
        bind_keys(cx);
    });
    let account = cx.new(|cx| {
        Account::new(
            Network::Mainnet,
            store.clone(),
            keys.clone(),
            Arc::new(FakeCheck(check)),
            Arc::new(crate::trade::fake::FakeExchange::default()),
            cx,
        )
    });
    cx.update(|cx| Account::install(account.clone(), cx));
    let (_tx, rx) = mpsc::unbounded_channel();
    let markets = cx.new(|cx| Markets::new(rx, cx));
    let selected = cx.new(|_| SelectedMarket::new(store.clone()));
    let (_, state) = watch::channel(ConnectionState::Open);
    let connection = cx.new(|cx| Connection::new(state, cx));
    cx.run_until_parked();
    let window = cx.open_window(size(px(1280.), px(800.)), |window, cx| {
        let shell = cx.new(|cx| Shell::new(markets, selected, connection, window, cx));
        Root::new(shell, window, cx)
    });
    Harness {
        window: window.into(),
        account,
        dir,
        store,
        keys,
    }
}

fn button(window: &Window) -> String {
    window.find("account-button").label().unwrap().to_owned()
}

fn error(window: &Window) -> Option<String> {
    window
        .try_find("connect-error")
        .map(|error| error.label().unwrap().to_owned())
}

fn agent_entry() -> String {
    format!("mainnet:{ACCOUNT}")
}

async fn open_dialog(cx: &mut TestAppContext, h: &Harness) {
    cx.update_window(h.window, |_, window, cx| window.click("account-button", cx))
        .unwrap();
    cx.wait_for(h.window, WAIT, |window, _| {
        window.try_find("account-dialog").is_some()
    })
    .await;
}

#[gpui_kit::test]
async fn connection_instructions_follow_the_selected_method(cx: &mut TestAppContext) {
    let h = open(cx, "connect-help", approves());
    open_dialog(cx, &h).await;
    cx.update_window(h.window, |_, window, cx| {
        assert!(
            window
                .find("connect-instructions")
                .label()
                .unwrap()
                .contains("Link desktop app")
        );
        assert!(
            window
                .find("connect-storage")
                .label()
                .unwrap()
                .contains("can’t withdraw funds")
        );
        window.click("connect-mode-key", cx);
        window.render_frame(cx);
        assert!(
            window
                .find("connect-instructions")
                .label()
                .unwrap()
                .contains("Never enter your main wallet")
        );
    })
    .unwrap();
}

/// Pastes into the link field and submits.
async fn paste_link(cx: &mut TestAppContext, h: &Harness, text: &str) {
    open_dialog(cx, h).await;
    cx.update_window(h.window, |_, window, cx| {
        window.click("connect-link", cx);
        window.input(text, cx);
        let field = window.find("connect-link");
        assert!(
            !field
                .label()
                .unwrap_or_default()
                .contains(&text[text.len() - 12..]),
            "the masked field must not expose the link"
        );
        window.click("connect-submit", cx);
    })
    .unwrap();
}

#[gpui_kit::test]
async fn a_valid_link_connects_and_the_header_shows_the_account(cx: &mut TestAppContext) {
    let h = open(cx, "link-ok", approves());
    cx.update_window(h.window, |_, window, cx| {
        window.render_frame(cx);
        assert_eq!(button(window), "Connect Wallet");
    })
    .unwrap();

    paste_link(cx, &h, &link("Mainnet", now_ms() + DAY_MS)).await;
    let account = Address::parse(ACCOUNT).unwrap();
    cx.wait_for(h.window, WAIT, |window, _| {
        button(window) == short_address(&account)
    })
    .await;
    cx.update_window(h.window, |_, window, cx| {
        window.render_frame(cx);
        assert_eq!(window.find("account-address").label(), Some("0x0000…00aa"));
        assert_eq!(
            window.find("account-agent").label(),
            Some("HT Mobile (0xf39f…2266)")
        );
        assert_eq!(window.find("account-network").label(), Some("Mainnet"));
        assert!(window.try_find("connect-link").is_none());
    })
    .unwrap();

    let saved = h.store.load().account.unwrap();
    assert_eq!(
        (saved.address.as_str(), saved.network.as_str()),
        (ACCOUNT, "mainnet")
    );
    let key = h
        .keys
        .load(&agent_entry())
        .unwrap()
        .expect("the key is in the keystore");
    assert_eq!(key.as_str(), AGENT_KEY);
    let settings = std::fs::read_to_string(h.dir.join("settings.json")).unwrap();
    assert!(
        !settings.contains(&AGENT_KEY[2..]),
        "the key never reaches settings.json"
    );
}

#[gpui_kit::test]
async fn an_expired_link_says_so(cx: &mut TestAppContext) {
    let h = open(cx, "link-expired", approves());
    let expired = now_ms() - DAY_MS;
    paste_link(cx, &h, &link("Mainnet", expired)).await;
    cx.wait_for(h.window, WAIT, |window, _| {
        error(window).is_some_and(|error| error.starts_with("This link expired on"))
    })
    .await;
    cx.update_window(h.window, |_, window, _| {
        assert_eq!(button(window), "Connect Wallet")
    })
    .unwrap();
    assert_eq!(h.keys.load(&agent_entry()).unwrap(), None);
    assert_eq!(h.store.load().account, None);
}

#[gpui_kit::test]
async fn a_testnet_link_on_mainnet_says_so(cx: &mut TestAppContext) {
    let h = open(cx, "link-network", approves());
    paste_link(cx, &h, &link("Testnet", now_ms() + DAY_MS)).await;
    cx.wait_for(h.window, WAIT, |window, _| {
        error(window).as_deref() == Some("This link is for Testnet, but the app is on Mainnet.")
    })
    .await;
    assert_eq!(h.keys.load(&agent_entry()).unwrap(), None);
}

#[gpui_kit::test]
async fn junk_is_an_invalid_link(cx: &mut TestAppContext) {
    let h = open(cx, "link-junk", approves());
    paste_link(cx, &h, "https://app.example.com/link#not-a-link").await;
    cx.wait_for(h.window, WAIT, |window, _| {
        error(window).is_some_and(|error| error.starts_with("That is not a HypeTerminal link"))
    })
    .await;
    cx.update_window(h.window, |_, window, _| {
        assert_eq!(
            window.find("connect-link").label(),
            Some("https://…/link#…"),
            "the field is emptied after a submit, back to its placeholder"
        );
    })
    .unwrap();
}

#[gpui_kit::test]
async fn an_unapproved_agent_is_refused_and_not_saved(cx: &mut TestAppContext) {
    let h = open(cx, "link-unapproved", Ok(None));
    paste_link(cx, &h, &link("Mainnet", now_ms() + DAY_MS)).await;
    cx.wait_for(h.window, WAIT, |window, _| {
        error(window).is_some_and(|error| error.starts_with("Hyperliquid has no approval"))
    })
    .await;
    assert_eq!(h.keys.load(&agent_entry()).unwrap(), None);
    assert_eq!(h.store.load().account, None);
}

#[gpui_kit::test]
async fn disconnect_clears_the_account_and_the_key(cx: &mut TestAppContext) {
    let h = open(cx, "disconnect", approves());
    paste_link(cx, &h, &link("Mainnet", now_ms() + DAY_MS)).await;
    cx.wait_for(h.window, WAIT, |window, _| {
        window.try_find("account-disconnect").is_some()
    })
    .await;
    cx.update_window(h.window, |_, window, cx| {
        window.click("account-disconnect", cx)
    })
    .unwrap();
    cx.wait_for(h.window, WAIT, |window, _| {
        button(window) == "Connect Wallet" && window.try_find("connect-link").is_some()
    })
    .await;
    assert_eq!(h.keys.load(&agent_entry()).unwrap(), None);
    assert_eq!(h.store.load().account, None);
}

#[gpui_kit::test]
async fn an_api_wallet_connects_but_the_main_wallet_key_is_refused(cx: &mut TestAppContext) {
    let h = open(cx, "api-wallet", approves());
    let owner = PrivateKey::from_hex(OWNER_KEY)
        .unwrap()
        .address()
        .to_string();
    open_dialog(cx, &h).await;
    cx.update_window(h.window, |_, window, cx| {
        window.click("connect-mode-key", cx);
        window.render_frame(cx);
        window.click("connect-address", cx);
        window.input(&owner, cx);
        window.click("connect-key", cx);
        window.input(OWNER_KEY, cx);
        window.click("connect-submit", cx);
    })
    .unwrap();
    cx.wait_for(h.window, WAIT, |window, _| {
        error(window).is_some_and(|error| error.starts_with("That is the account's own key"))
    })
    .await;
    cx.update_window(h.window, |_, window, cx| {
        window.click("connect-key", cx);
        window.input(AGENT_KEY, cx);
        window.click("connect-submit", cx);
    })
    .unwrap();
    let owner = Address::parse(&owner).unwrap();
    cx.wait_for(h.window, WAIT, |window, _| {
        button(window) == short_address(&owner)
    })
    .await;
    let key = h.keys.load(&format!("mainnet:{owner}")).unwrap().unwrap();
    assert_eq!(key.as_str(), AGENT_KEY);
}

#[gpui_kit::test]
async fn a_saved_account_reconnects_on_launch(cx: &mut TestAppContext) {
    let dir = temp_dir("relaunch");
    let keys = Arc::new(MemoryStore::default());
    let first = open_with(cx, dir.clone(), keys.clone(), approves());
    paste_link(cx, &first, &link("Mainnet", now_ms() + DAY_MS)).await;
    cx.run_until_parked();
    first.account.read_with(cx, |account, _| {
        assert!(matches!(account.state(), AccountState::Connected(_)));
    });

    let relaunch = open_with(cx, dir, keys, approves());
    cx.run_until_parked();
    relaunch.account.read_with(cx, |account, _| {
        let AccountState::Connected(connected) = account.state() else {
            panic!("not reconnected: {:?}", account.state());
        };
        assert_eq!(connected.address, Address::parse(ACCOUNT).unwrap());
    });
}

#[gpui_kit::test]
async fn a_revoked_saved_account_is_forgotten_on_launch(cx: &mut TestAppContext) {
    let dir = temp_dir("revoked");
    let keys = Arc::new(MemoryStore::default());
    let first = open_with(cx, dir.clone(), keys.clone(), approves());
    paste_link(cx, &first, &link("Mainnet", now_ms() + DAY_MS)).await;
    cx.run_until_parked();

    let relaunch = open_with(cx, dir, keys.clone(), Ok(None));
    cx.run_until_parked();
    relaunch.account.read_with(cx, |account, _| {
        assert!(matches!(account.state(), AccountState::Failed(_)));
    });
    assert_eq!(keys.load(&agent_entry()).unwrap(), None);
    assert_eq!(relaunch.store.load().account, None);
}

#[test]
fn dates_read_like_the_web() {
    assert_eq!(super::date(0), "Jan 1, 1970");
    assert_eq!(super::date(1_802_329_178_256), "Feb 11, 2027");
    assert_eq!(super::date(951_782_400_000), "Feb 29, 2000");
}
