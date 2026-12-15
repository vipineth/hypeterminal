//! The account summary under order entry. Port of `tradebox/account-panel.tsx`,
//! `perps-source-label.tsx` and `account-notice-line.tsx`; the numbers come from
//! `ht_core::account::get_account_summary` for the selected market.

use gpui_kit::component::ActiveTheme as _;
use gpui_kit::component::button::Button;
use gpui_kit::component::dock::{BasePanel, Panel, PanelEvent};
use gpui_kit::component::{Disableable as _, Sizable as _, h_flex, v_flex};
use gpui_kit::*;
use ht_core::account::{AccountNotice, AccountSummary as Summary, OverviewPlace, PerpsOverview};
use ht_core::display::{
    FALLBACK, Locale, NumInput, NumberOpts, SignDisplay, TokenOpts, format_number, format_percent,
    format_token, format_usd,
};
use ht_core::market::QuoteToken;

use super::table::Tone;
use crate::markets::Markets;
use crate::store::SelectedMarket;
use crate::user::{AccountData, Viewing};

const LOCALE: Locale = Locale::EnUs;

/// One labeled value. The id and label are what tests and the driver read.
pub struct Line {
    pub id: &'static str,
    pub label: &'static str,
    pub value: String,
    pub tone: Tone,
}

/// What the panel shows, in order.
pub struct SummaryView {
    pub equity: Vec<Line>,
    /// `Perps · USDC` and the ledger's notice, then its rows; `None` until the account loads.
    pub overview: Option<(String, Option<String>, Vec<Line>)>,
}

fn usd(value: &str, except_zero: bool) -> String {
    format_usd(
        LOCALE,
        NumInput::Str(value),
        NumberOpts {
            sign_display: except_zero.then_some(SignDisplay::ExceptZero),
            ..NumberOpts::default()
        },
    )
}

fn line(id: &'static str, label: &'static str, value: String) -> Line {
    Line {
        id,
        label,
        value,
        tone: Tone::Default,
    }
}

fn place_name(place: &OverviewPlace) -> &str {
    match place {
        OverviewPlace::Perps => "Perps",
        OverviewPlace::Dex { name } => name,
        OverviewPlace::Spot => "Spot",
        OverviewPlace::Unified => "Unified",
        OverviewPlace::Portfolio => "Portfolio",
        OverviewPlace::Unknown => "Account",
    }
}

fn notice_text(notice: AccountNotice, token: &QuoteToken) -> String {
    match notice {
        AccountNotice::Legacy => "Your account uses DEX abstraction, which Hyperliquid has discontinued. Balances on builder dexes may differ from before.".into(),
        AccountNotice::Shared => format!(
            "One {} balance backs perps, builder dexes and spot.",
            token.display_name
        ),
        AccountNotice::Unknown => "Unrecognised account mode. Using exchange limits only.".into(),
    }
}

pub fn summary_view(summary: &Summary) -> SummaryView {
    let Summary::Ready {
        spot_equity,
        perps_equity,
        perps,
    } = summary
    else {
        // The web shows both equity rows, empty, until the account loads.
        return SummaryView {
            equity: vec![
                line("summary-spot", "Spot", FALLBACK.into()),
                line("summary-perps", "Perps", FALLBACK.into()),
            ],
            overview: None,
        };
    };
    let mut equity = vec![line("summary-spot", "Spot", usd(spot_equity, false))];
    if let Some(perps_equity) = perps_equity {
        equity.push(line("summary-perps", "Perps", usd(perps_equity, false)));
    }
    let (place, token, notice, rows) = match perps {
        PerpsOverview::Ledger {
            place,
            token,
            notice,
            metrics,
        } => {
            let pnl = ht_core::account::to_number(&metrics.unrealized_pnl);
            let rows = vec![
                line("summary-balance", "Balance", usd(&metrics.balance, false)),
                Line {
                    tone: Tone::of(pnl),
                    ..line(
                        "summary-upnl",
                        "Unrealized PNL",
                        usd(&metrics.unrealized_pnl, true),
                    )
                },
                line(
                    "summary-margin-ratio",
                    "Cross Margin Ratio",
                    format_percent(
                        LOCALE,
                        NumInput::Str(&metrics.margin_ratio),
                        NumberOpts {
                            max_fraction_digits: Some(2),
                            ..NumberOpts::default()
                        },
                    ),
                ),
                line(
                    "summary-maintenance",
                    "Maintenance Margin",
                    usd(&metrics.maintenance_margin, false),
                ),
                line(
                    "summary-leverage",
                    "Cross Account Leverage",
                    format!(
                        "{}x",
                        format_number(
                            LOCALE,
                            NumInput::Str(&metrics.cross_leverage),
                            NumberOpts::decimals(2)
                        )
                    ),
                ),
            ];
            (place, token, notice, rows)
        }
        PerpsOverview::Spot {
            place,
            token,
            notice,
            total,
            available,
        } => {
            let amount = |value: NumInput| {
                format_token(
                    LOCALE,
                    value,
                    TokenOpts {
                        number: NumberOpts::decimals(2),
                        symbol: Some(&token.display_name),
                    },
                )
            };
            let rows = vec![
                line("summary-total", "Total", amount(NumInput::Str(total))),
                line(
                    "summary-available",
                    "Available",
                    amount(available.as_deref().into()),
                ),
            ];
            (place, token, notice, rows)
        }
    };
    SummaryView {
        equity,
        overview: Some((
            format!("{} · {}", place_name(place), token.display_name),
            notice.map(|notice| notice_text(notice, token)),
            rows,
        )),
    }
}

pub struct AccountSummary {
    data: Entity<AccountData>,
    markets: Entity<Markets>,
    selected: Entity<SelectedMarket>,
    focus: FocusHandle,
    _observers: Vec<Subscription>,
}

impl AccountSummary {
    pub fn new(
        data: Entity<AccountData>,
        markets: Entity<Markets>,
        selected: Entity<SelectedMarket>,
        cx: &mut Context<Self>,
    ) -> Self {
        let observers = vec![
            cx.observe(&data, |_, _, cx| cx.notify()),
            cx.observe(&markets, |_, _, cx| cx.notify()),
            cx.observe(&selected, |_, _, cx| cx.notify()),
        ];
        Self {
            data,
            markets,
            selected,
            focus: cx.focus_handle(),
            _observers: observers,
        }
    }
}

fn render_line(line: &Line, cx: &App) -> impl IntoElement {
    let theme = cx.theme();
    let label: SharedString = format!("{} {}", line.label, line.value).into();
    h_flex()
        .id(line.id)
        .aria_label(label)
        .test_support()
        .justify_between()
        .py_0p5()
        .text_xs()
        .child(div().text_color(theme.muted_foreground).child(line.label))
        .child(
            div()
                .text_color(line.tone.color(cx))
                .child(line.value.clone()),
        )
}

impl Render for AccountSummary {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme().clone();
        let data = self.data.read(cx);
        let nobody = data.viewing() == Viewing::Nobody;
        let markets = self.markets.read(cx);
        let market = markets.market(self.selected.read(cx).name());
        let summary = ht_core::account::get_account_summary(&data.account_state(), market);
        let view = summary_view(&summary);
        let heading =
            |text: &'static str| div().text_xs().font_weight(FontWeight::MEDIUM).child(text);
        let body = if nobody {
            v_flex().child(
                div()
                    .id("summary-message")
                    .test_support()
                    .py_4()
                    .text_xs()
                    .text_color(theme.muted_foreground)
                    .text_center()
                    .child("Connect wallet to view account"),
            )
        } else {
            let mut body = v_flex()
                .p_2()
                .child(heading("Account Equity"))
                .children(view.equity.iter().map(|line| render_line(line, cx)));
            if let Some((source, notice, rows)) = &view.overview {
                body = body
                    .child(
                        h_flex()
                            .mt_3()
                            .justify_between()
                            .child(heading("Perps Overview"))
                            .child(
                                div()
                                    .id("summary-source")
                                    .test_support()
                                    .text_xs()
                                    .text_color(theme.muted_foreground)
                                    .child(source.clone()),
                            ),
                    )
                    .children(notice.clone().map(|notice| {
                        div()
                            .text_xs()
                            .text_color(theme.muted_foreground)
                            .child(notice)
                    }))
                    .children(rows.iter().map(|line| render_line(line, cx)));
            }
            body.child(
                h_flex().mt_4().gap_1().children(
                    [
                        ("summary-withdraw", "Withdraw"),
                        ("summary-deposit", "Deposit"),
                        ("summary-bridge", "Bridge"),
                    ]
                    .map(|(id, label)| {
                        Button::new(id)
                            .outline()
                            .small()
                            .flex_1()
                            .label(label)
                            .disabled(true)
                    }),
                ),
            )
        };
        v_flex()
            .id("account-summary")
            .test_support()
            .track_focus(&self.focus)
            .size_full()
            .bg(theme.background)
            .child(body)
    }
}

impl BasePanel for AccountSummary {
    fn panel_name(&self) -> &'static str {
        "account-summary"
    }

    fn closable(&self, _: &App) -> bool {
        false
    }
}

impl Panel for AccountSummary {
    fn title(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .id("tab-account-summary")
            .test_support()
            .child("Account")
    }
}

impl EventEmitter<PanelEvent> for AccountSummary {}

impl Focusable for AccountSummary {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}
