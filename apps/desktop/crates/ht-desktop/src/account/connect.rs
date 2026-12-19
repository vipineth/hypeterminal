//! The header's account button and the dialog it opens: paste a link or an API wallet while
//! disconnected; see who is connected, and disconnect, once connected.

use crate::theme;
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::{Disableable as _, Sizable as _, WindowExt as _, h_flex, v_flex};
use gpui_kit::*;
use zeroize::Zeroizing;

use super::{
    Account, AccountGlobal, AccountState, Credentials, date, network_label, short_address,
};

/// `Connect Wallet` while disconnected, the short account address once connected.
pub struct AccountButton {
    account: Entity<Account>,
    _observe: Subscription,
}

impl AccountButton {
    /// `None` when the app installed no account (the shell's own tests).
    pub fn for_header(cx: &mut App) -> Option<Entity<Self>> {
        let account = cx.try_global::<AccountGlobal>()?.0.clone();
        Some(cx.new(|cx| Self {
            _observe: cx.observe(&account, |_, _, cx| cx.notify()),
            account,
        }))
    }

    fn open(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        open_connect_dialog(self.account.clone(), window, cx);
    }
}

/// The trading account dialog: the header button and the order ticket's Connect both open it.
pub fn open_connect_dialog(account: Entity<Account>, window: &mut Window, cx: &mut App) {
    account.update(cx, |account, cx| account.clear_error(cx));
    let dialog = cx.new(|cx| AccountDialog::new(account, window, cx));
    window.open_dialog(cx, move |modal, _, cx| {
        let connected = matches!(
            dialog.read(cx).account.read(cx).state(),
            AccountState::Connected(_)
        );
        modal
            .centered()
            .bg(cx.theme().popover)
            .title(theme::dialog_title(
                if connected {
                    "Trading account"
                } else {
                    "Connect Wallet"
                },
                cx,
            ))
            .on_ok(|_, _, _| false)
            .w(px(408.))
            .child(dialog.clone())
    });
}

impl Render for AccountButton {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let label: SharedString = match self.account.read(cx).state() {
            AccountState::Connected(connected) => short_address(&connected.address).into(),
            AccountState::Checking => "Connecting…".into(),
            AccountState::Disconnected | AccountState::Failed(_) => "Connect Wallet".into(),
        };
        Button::new("account-button")
            .ghost()
            .h(px(32.))
            .px_3()
            .border_1()
            .border_color(cx.theme().border)
            .child(
                h_flex()
                    .gap_1p5()
                    .text_xs()
                    .font_weight(FontWeight::MEDIUM)
                    .child(crate::icons::wallet(14., cx.theme().muted_foreground))
                    .child(label.clone()),
            )
            .accessibility_label(label)
            .on_click(cx.listener(|this, _, window, cx| this.open(window, cx)))
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Mode {
    Link,
    ApiWallet,
}

struct AccountDialog {
    account: Entity<Account>,
    mode: Mode,
    link: Entity<InputState>,
    address: Entity<InputState>,
    key: Entity<InputState>,
    _subscriptions: Vec<Subscription>,
}

impl AccountDialog {
    fn new(account: Entity<Account>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let secret = |placeholder: &'static str, window: &mut Window, cx: &mut Context<Self>| {
            cx.new(|cx| {
                InputState::new(window, cx)
                    .placeholder(placeholder)
                    .masked(true)
            })
        };
        let link = secret("https://…/link#…", window, cx);
        let key = secret("0x… (64 hex digits)", window, cx);
        let address = cx.new(|cx| InputState::new(window, cx).placeholder("0x… (40 hex digits)"));
        let on_enter = |this: &mut Self,
                        _: &Entity<InputState>,
                        event: &InputEvent,
                        window: &mut Window,
                        cx: &mut Context<Self>| {
            if let InputEvent::PressEnter { .. } = event {
                this.submit(window, cx);
            }
        };
        let subscriptions = vec![
            cx.observe(&account, |_, _, cx| cx.notify()),
            cx.subscribe_in(&link, window, on_enter),
            cx.subscribe_in(&address, window, on_enter),
            cx.subscribe_in(&key, window, on_enter),
        ];
        link.update(cx, |input, cx| input.focus(window, cx));
        Self {
            account,
            mode: Mode::Link,
            link,
            address,
            key,
            _subscriptions: subscriptions,
        }
    }

    fn set_mode(&mut self, mode: Mode, window: &mut Window, cx: &mut Context<Self>) {
        if mode != self.mode {
            // Switching methods should never leave a pasted secret in a hidden field.
            let secret = if self.mode == Mode::Link {
                &self.link
            } else {
                &self.key
            };
            secret.update(cx, |input, cx| input.set_value("", window, cx));
        }
        self.mode = mode;
        let focus = match mode {
            Mode::Link => &self.link,
            Mode::ApiWallet => &self.address,
        };
        focus.update(cx, |input, cx| input.focus(window, cx));
        self.account
            .update(cx, |account, cx| account.clear_error(cx));
        cx.notify();
    }

    fn storage_label(&self, cx: &App) -> &'static str {
        if self.account.read(cx).keystore.uses_keychain() {
            "The trading key is stored in your Mac’s Keychain."
        } else {
            "The trading key stays in memory until you quit."
        }
    }

    /// Reads the pasted secret, then empties its field so the input holds no copy.
    fn take(
        input: &Entity<InputState>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Zeroizing<String> {
        let value = Zeroizing::new(input.read(cx).value().to_string());
        input.update(cx, |input, cx| input.set_value("", window, cx));
        value
    }

    fn submit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !matches!(
            self.account.read(cx).state(),
            AccountState::Disconnected | AccountState::Failed(_)
        ) {
            return;
        }
        let credentials = match self.mode {
            Mode::Link => Credentials::Link(Self::take(&self.link, window, cx)),
            Mode::ApiWallet => Credentials::ApiWallet {
                address: self.address.read(cx).value().to_string(),
                key: Self::take(&self.key, window, cx),
            },
        };
        self.account
            .update(cx, |account, cx| account.connect(credentials, cx));
    }

    fn render_connected(&self, cx: &mut Context<Self>) -> Div {
        let disconnect = cx.listener(|this, _, _, cx| {
            this.account
                .update(cx, |account, cx| account.disconnect(cx));
        });
        let AccountState::Connected(connected) = self.account.read(cx).state() else {
            return div();
        };
        let agent = format!(
            "{} ({})",
            connected.agent_name.as_deref().unwrap_or("Unnamed agent"),
            short_address(&connected.agent_address)
        );
        let rows = [
            (
                "account-address",
                "Account",
                short_address(&connected.address),
            ),
            ("account-agent", "Trading key", agent),
            (
                "account-valid-until",
                "Valid until",
                connected.valid_until.map_or("No expiry".into(), date),
            ),
            (
                "account-network",
                "Network",
                network_label(connected.network).into(),
            ),
        ];
        let theme = cx.theme();
        v_flex()
            .pt_2()
            .gap_3()
            .children(rows.map(|(id, label, value)| {
                h_flex()
                    .id(id)
                    .aria_label(SharedString::from(value.clone()))
                    .test_support()
                    .justify_between()
                    .gap_4()
                    .text_xs()
                    .child(div().text_color(theme.muted_foreground).child(label))
                    .child(value)
            }))
            .child(
                div()
                    .text_xs()
                    .text_color(theme.muted_foreground)
                    .child(self.storage_label(cx)),
            )
            .child(
                Button::new("account-disconnect")
                    .danger()
                    .small()
                    .h(px(34.))
                    .w_full()
                    .label("Disconnect")
                    .on_click(disconnect),
            )
    }

    fn render_form(&self, cx: &mut Context<Self>) -> Div {
        let theme = cx.theme();
        let state = self.account.read(cx).state();
        let checking = matches!(state, AccountState::Checking);
        let error: Option<SharedString> = match state {
            AccountState::Failed(error) => Some(error.to_string().into()),
            _ => None,
        };
        let network = network_label(self.account.read(cx).network());
        let tab = |id: &'static str, label: &'static str, mode: Mode| {
            theme::segment(id, label, self.mode == mode, cx)
                .flex_1()
                .h(px(26.))
                .disabled(checking)
                .on_click(cx.listener(move |this, _, window, cx| this.set_mode(mode, window, cx)))
        };
        let hint = |id: &'static str, text: String| {
            div()
                .id(id)
                .aria_label(text.clone())
                .test_support()
                .text_xs()
                .line_height(px(18.))
                .text_color(theme.muted_foreground)
                .child(text)
        };
        let fields = match self.mode {
            Mode::Link => v_flex()
                .gap_2()
                .child(hint("connect-instructions", format!(
                    "On the HypeTerminal website, switch to {network} and choose Link desktop app from the account menu. Copy the link and paste it here."
                )))
                .child(Input::new(&self.link).id("connect-link").small()
                    .text_xs().min_h(px(32.)).disabled(checking)),
            Mode::ApiWallet => v_flex()
                .gap_2()
                .child(hint("connect-instructions", format!(
                    "Use an API wallet approved for {network}. Never enter your main wallet’s private key."
                )))
                .child(div().text_xs().pt_1().child("Account address"))
                .child(Input::new(&self.address).id("connect-address").small()
                    .text_xs().min_h(px(32.)).disabled(checking))
                .child(div().text_xs().pt_1().child("API wallet private key"))
                .child(Input::new(&self.key).id("connect-key").small()
                    .text_xs().min_h(px(32.)).disabled(checking)),
        };
        v_flex()
            .pt_2()
            .gap_3()
            .child(
                theme::segments(cx)
                    .child(tab("connect-mode-link", "Web link", Mode::Link))
                    .child(tab("connect-mode-key", "API wallet", Mode::ApiWallet)),
            )
            .child(fields)
            .children(error.map(|error| {
                div()
                    .id("connect-error")
                    .aria_label(error.clone())
                    .test_support()
                    .text_xs()
                    .line_height(px(18.))
                    .rounded(theme.radius)
                    .p_2()
                    .bg(theme.danger.opacity(0.08))
                    .text_color(theme.danger)
                    .child(error)
            }))
            .child(hint(
                "connect-storage",
                format!(
                    "{} It can place trades but can’t withdraw funds.",
                    self.storage_label(cx)
                ),
            ))
            .child(
                Button::new("connect-submit")
                    .primary()
                    .small()
                    .h(px(36.))
                    .w_full()
                    .label(if checking {
                        "Checking approval…"
                    } else {
                        "Connect"
                    })
                    .loading(checking)
                    .disabled(checking)
                    .on_click(cx.listener(|this, _, window, cx| this.submit(window, cx))),
            )
    }
}

impl Render for AccountDialog {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let body = if matches!(self.account.read(cx).state(), AccountState::Connected(_)) {
            self.render_connected(cx)
        } else {
            self.render_form(cx)
        };
        div().id("account-dialog").test_support().child(body)
    }
}
