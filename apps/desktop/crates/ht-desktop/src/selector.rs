//! The market selector: search, scope tabs and a virtual table sorted by volume.
//! Port of `apps/terminal/src/components/trade/chart/use-token-selector.ts` and its columns.

use std::cmp::Ordering;
use std::ops::Range;

use gpui_kit::component::ActiveTheme as _;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::{Input, InputEvent, InputState, MoveDown, MoveUp};
use gpui_kit::component::{Selectable as _, Sizable as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use ht_core::market::{Market, MarketKind};

use crate::format;
use crate::markets::{AssetCtx, Load, Markets, pair_name};
use crate::store::SelectedMarket;
use crate::theme;

actions!(market_selector, [Dismiss]);

pub const CONTEXT: &str = "MarketSelector";
const ROW_HEIGHT: Pixels = px(32.);

pub fn bind_keys(cx: &mut App) {
    cx.bind_keys([KeyBinding::new("escape", Dismiss, Some(CONTEXT))]);
}

/// The web's `MarketScope` tabs. Outcomes are not in the web selector.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Scope {
    All,
    Perp,
    Spot,
    BuildersPerp,
}

impl Scope {
    pub const ALL: [Scope; 4] = [Scope::All, Scope::Perp, Scope::Spot, Scope::BuildersPerp];

    /// Element id and label. The id matches the web route segment.
    pub fn id_and_label(self) -> (&'static str, &'static str) {
        match self {
            Scope::All => ("scope-all", "All"),
            Scope::Perp => ("scope-perp", "Perp"),
            Scope::Spot => ("scope-spot", "Spot"),
            Scope::BuildersPerp => ("scope-builders-perp", "HIP-3"),
        }
    }

    pub fn includes(self, kind: MarketKind) -> bool {
        match self {
            Scope::All => kind != MarketKind::Outcome,
            Scope::Perp => kind == MarketKind::Perp,
            Scope::Spot => kind == MarketKind::Spot,
            Scope::BuildersPerp => kind == MarketKind::BuilderPerp,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Column {
    Price,
    Change,
    OpenInterest,
    Volume,
    Funding,
}

impl Column {
    pub const ALL: [Column; 5] = [
        Column::Price,
        Column::Change,
        Column::OpenInterest,
        Column::Volume,
        Column::Funding,
    ];

    fn id_label_width(self) -> (&'static str, &'static str, Pixels) {
        match self {
            Column::Price => ("sort-price", "Price", px(104.)),
            Column::Change => ("sort-24h-change", "24h Change", px(96.)),
            Column::OpenInterest => ("sort-oi", "Open Interest", px(112.)),
            Column::Volume => ("sort-volume", "Volume", px(104.)),
            Column::Funding => ("sort-funding", "Funding", px(96.)),
        }
    }

    fn key(self, ctx: &AssetCtx) -> Option<f64> {
        let number = |value: Option<&str>| value?.parse::<f64>().ok();
        match self {
            Column::Price => number(ctx.mark_px.as_deref()),
            Column::Change => ctx.change_24h(),
            Column::OpenInterest => ctx.oi_usd(),
            Column::Volume => number(ctx.day_ntl_vlm.as_deref()),
            Column::Funding => number(ctx.funding.as_deref()),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Sort {
    pub column: Column,
    pub desc: bool,
}

impl Default for Sort {
    fn default() -> Self {
        Self {
            column: Column::Volume,
            desc: true,
        }
    }
}

impl Sort {
    /// The web's `handleSort`: the same column flips, a new column starts descending.
    pub fn toggled(self, column: Column) -> Self {
        Self {
            column,
            desc: self.column != column || !self.desc,
        }
    }
}

/// Fields `marketSearchConfig` (apps/terminal/src/config/search.ts) searches, per market kind.
fn search_fields(market: &Market) -> Vec<&str> {
    match market {
        Market::Perp(m) => vec![&m.short_name, &m.pair_name, &m.name],
        Market::BuilderPerp(m) => vec![
            &m.short_name,
            &m.pair_name,
            &m.name,
            &m.quote.name,
            &m.dex.name,
        ],
        Market::Spot(m) => {
            let mut fields = vec![
                m.short_name.as_str(),
                &m.pair_name,
                &m.base.name,
                &m.base.display_name,
                &m.quote.name,
            ];
            fields.extend(m.base.full_name.as_deref());
            fields.extend(m.quote.full_name.as_deref());
            fields
        }
        Market::Outcome(m) => vec![&m.name],
    }
}

fn short_name(market: &Market) -> &str {
    match market {
        Market::Perp(m) | Market::BuilderPerp(m) => &m.short_name,
        Market::Spot(m) => &m.short_name,
        Market::Outcome(m) => &m.name,
    }
}

/// Whether the web's searcher scores the market above zero. The web re-sorts results by the
/// table's column, so only membership matters: exact, prefix, suffix, word-prefix and contains
/// all reduce to "contains"; fuzzy is a Levenshtein distance of 1 on the short name.
pub fn matches(market: &Market, query: &str) -> bool {
    let query = query.trim().to_lowercase();
    if query.is_empty() {
        return true;
    }
    if search_fields(market)
        .iter()
        .any(|field| field.to_lowercase().contains(&query))
    {
        return true;
    }
    let short = short_name(market).trim().to_lowercase();
    let length = query.chars().count();
    length >= 3 && short.chars().count() <= length + 4 && levenshtein(&short, &query) <= 1
}

fn levenshtein(a: &str, b: &str) -> usize {
    let b: Vec<char> = b.chars().collect();
    let mut row: Vec<usize> = (0..=b.len()).collect();
    for (i, ca) in a.chars().enumerate() {
        let mut diagonal = row[0];
        row[0] = i + 1;
        for (j, cb) in b.iter().enumerate() {
            let above = row[j + 1];
            row[j + 1] = (above + 1)
                .min(row[j] + 1)
                .min(diagonal + usize::from(ca != *cb));
            diagonal = above;
        }
    }
    row[b.len()]
}

/// Market names in display order. Missing values sort last in both directions, like the web's
/// `sortUndefined: "last"`.
pub fn visible_rows<'a>(
    markets: impl Iterator<Item = &'a Market>,
    ctx: impl Fn(&str) -> Option<&'a AssetCtx>,
    scope: Scope,
    query: &str,
    sort: Sort,
) -> Vec<SharedString> {
    let mut rows: Vec<(SharedString, Option<f64>)> = markets
        .filter(|market| scope.includes(market.kind()) && matches(market, query))
        .map(|market| {
            let key = ctx(market.name()).and_then(|ctx| sort.column.key(ctx));
            (SharedString::from(market.name().to_owned()), key)
        })
        .collect();
    rows.sort_by(|(_, a), (_, b)| match (a, b) {
        (Some(a), Some(b)) if sort.desc => b.total_cmp(a),
        (Some(a), Some(b)) => a.total_cmp(b),
        (Some(_), None) => Ordering::Less,
        (None, Some(_)) => Ordering::Greater,
        (None, None) => Ordering::Equal,
    });
    rows.into_iter().map(|(name, _)| name).collect()
}

pub enum SelectorEvent {
    Dismissed,
}

pub struct MarketSelector {
    markets: Entity<Markets>,
    selected: Entity<SelectedMarket>,
    search: Entity<InputState>,
    scope: Scope,
    sort: Sort,
    rows: Vec<SharedString>,
    highlighted: usize,
    scroll: UniformListScrollHandle,
    _subscriptions: Vec<Subscription>,
}

impl EventEmitter<SelectorEvent> for MarketSelector {}

impl MarketSelector {
    pub fn new(
        markets: Entity<Markets>,
        selected: Entity<SelectedMarket>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let search = cx.new(|cx| InputState::new(window, cx).placeholder("Search markets..."));
        let subscriptions = vec![
            cx.subscribe_in(&search, window, |this, _, event, window, cx| match event {
                InputEvent::Change => this.refresh(true, cx),
                InputEvent::PressEnter { .. } => this.confirm(this.highlighted, window, cx),
                InputEvent::Focus | InputEvent::Blur => {}
            }),
            cx.observe(&markets, |this, _, cx| this.refresh(false, cx)),
        ];
        search.update(cx, |search, cx| search.focus(window, cx));
        let mut this = Self {
            markets,
            selected,
            search,
            scope: Scope::All,
            sort: Sort::default(),
            rows: Vec::new(),
            highlighted: 0,
            scroll: UniformListScrollHandle::new(),
            _subscriptions: subscriptions,
        };
        this.refresh(false, cx);
        let current = this.selected.read(cx).name().clone();
        if let Some(index) = this.rows.iter().position(|name| *name == current) {
            this.highlighted = index;
            this.scroll.scroll_to_item(index, ScrollStrategy::Center);
        }
        this
    }

    /// Recomputes the rows. A new query or scope moves the highlight to the top; a live update
    /// keeps it on the same market, so Enter picks what the user is looking at.
    fn refresh(&mut self, reset_highlight: bool, cx: &mut Context<Self>) {
        let highlighted = self.rows.get(self.highlighted).cloned();
        let query = self.search.read(cx).value();
        let markets = self.markets.read(cx);
        self.rows = visible_rows(
            markets.tradable(),
            |name| markets.ctx(name),
            self.scope,
            &query,
            self.sort,
        );
        if reset_highlight {
            self.highlighted = 0;
            self.scroll.scroll_to_item(0, ScrollStrategy::Top);
        } else if let Some(index) =
            highlighted.and_then(|name| self.rows.iter().position(|row| *row == name))
        {
            self.highlighted = index;
        }
        self.highlighted = self.highlighted.min(self.rows.len().saturating_sub(1));
        cx.notify();
    }

    fn set_scope(&mut self, scope: Scope, window: &mut Window, cx: &mut Context<Self>) {
        self.scope = scope;
        self.refresh(true, cx);
        self.search
            .update(cx, |search, cx| search.focus(window, cx));
    }

    fn set_sort(&mut self, column: Column, cx: &mut Context<Self>) {
        self.sort = self.sort.toggled(column);
        self.refresh(false, cx);
    }

    fn move_highlight(&mut self, delta: isize, cx: &mut Context<Self>) {
        if self.rows.is_empty() {
            return;
        }
        let last = self.rows.len() - 1;
        self.highlighted = self.highlighted.saturating_add_signed(delta).min(last);
        self.scroll
            .scroll_to_item(self.highlighted, ScrollStrategy::Nearest);
        cx.notify();
    }

    fn confirm(&mut self, index: usize, _: &mut Window, cx: &mut Context<Self>) {
        let Some(name) = self.rows.get(index).cloned() else {
            return;
        };
        self.selected
            .update(cx, |selected, cx| selected.select(&name, cx));
        cx.emit(SelectorEvent::Dismissed);
    }

    fn render_rows(&mut self, range: Range<usize>, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let theme = cx.theme();
        let tokens = theme::tokens(cx);
        let markets = self.markets.read(cx);
        let empty = AssetCtx::default();
        range
            .filter_map(|index| {
                let name = self.rows.get(index)?;
                let market = markets.market(name)?;
                let ctx = markets.ctx(name).unwrap_or(&empty);
                let label: SharedString = pair_name(market).to_owned().into();
                let change = ctx.change_24h();
                let change_color = match change {
                    Some(points) if points < 0.0 => tokens.market_down.hsla(),
                    Some(_) => tokens.market_up.hsla(),
                    None => theme.muted_foreground,
                };
                let kind = match market {
                    Market::Spot(_) => Some(SharedString::from("Spot")),
                    Market::BuilderPerp(m) => Some(m.dex.name.clone().into()),
                    _ => None,
                };
                let cell = |text: String, width: Pixels| {
                    div().w(width).flex_none().text_right().child(text)
                };
                let (_, _, price_w) = Column::Price.id_label_width();
                let (_, _, change_w) = Column::Change.id_label_width();
                let (_, _, oi_w) = Column::OpenInterest.id_label_width();
                let (_, _, volume_w) = Column::Volume.id_label_width();
                let (_, _, funding_w) = Column::Funding.id_label_width();
                let volume = ctx.day_ntl_vlm.as_deref().and_then(|v| v.parse().ok());
                Some(
                    h_flex()
                        .id(("market-row", index))
                        .w_full()
                        .h(ROW_HEIGHT)
                        .px_3()
                        .gap_2()
                        .text_sm()
                        .cursor_pointer()
                        .when(index == self.highlighted, |row| row.bg(theme.accent))
                        .hover(|row| row.bg(theme.accent))
                        .on_click(
                            cx.listener(move |this, _, window, cx| this.confirm(index, window, cx)),
                        )
                        .child(
                            h_flex()
                                .flex_1()
                                .min_w_0()
                                .gap_1p5()
                                .child(label.clone())
                                .children(kind.map(|kind| {
                                    div()
                                        .text_xs()
                                        .text_color(theme.muted_foreground)
                                        .child(kind)
                                })),
                        )
                        .child(cell(
                            format::price(ctx.mark_px.as_deref(), market.price_decimals()),
                            price_w,
                        ))
                        .child(cell(format::change(change), change_w).text_color(change_color))
                        .child(cell(format::usd_compact(ctx.oi_usd()), oi_w))
                        .child(cell(format::usd_compact(volume), volume_w))
                        .child(cell(format::funding(ctx.funding.as_deref()), funding_w))
                        .aria_label(label)
                        .test_support()
                        .into_any_element(),
                )
            })
            .collect()
    }

    fn header_row(&self, cx: &mut Context<Self>) -> Div {
        let theme = cx.theme();
        h_flex()
            .h(px(28.))
            .px_3()
            .gap_2()
            .text_xs()
            .text_color(theme.muted_foreground)
            .border_b_1()
            .border_color(theme.border)
            .child(div().flex_1().child("Market"))
            .children(Column::ALL.map(|column| {
                let (id, label, width) = column.id_label_width();
                let arrow = match self.sort {
                    Sort { column: c, desc } if c == column => {
                        if desc {
                            " ↓"
                        } else {
                            " ↑"
                        }
                    }
                    _ => "",
                };
                div()
                    .id(id)
                    .w(width)
                    .flex_none()
                    .text_right()
                    .cursor_pointer()
                    .hover(|cell| cell.text_color(theme.foreground))
                    .on_click(cx.listener(move |this, _, _, cx| this.set_sort(column, cx)))
                    .child(format!("{label}{arrow}"))
                    .aria_label(format!("Sort by {label}"))
                    .test_support()
            }))
    }
}

impl Render for MarketSelector {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let header = self.header_row(cx);
        let theme = cx.theme();
        let loading = *self.markets.read(cx).load() == Load::Loading;
        let status: Option<SharedString> = match self.markets.read(cx).load() {
            Load::Loading => Some("Loading markets...".into()),
            Load::Failed(error) => Some(format!("Markets failed to load: {error}").into()),
            Load::Ready if self.rows.is_empty() => Some("No markets found.".into()),
            Load::Ready => None,
        };
        let (_, sort_label, _) = self.sort.column.id_label_width();
        let footer = format!("{} markets · Sorted by {sort_label}", self.rows.len());
        let count = self.rows.len();

        v_flex()
            .id("market-selector")
            .key_context(CONTEXT)
            .w(px(760.))
            .h(px(520.))
            .bg(theme.popover)
            .text_color(theme.popover_foreground)
            .border_1()
            .border_color(theme.border)
            .rounded(theme.radius_lg)
            .shadow_lg()
            .overflow_hidden()
            .capture_action(cx.listener(|this, _: &MoveUp, _, cx| {
                this.move_highlight(-1, cx);
                cx.stop_propagation();
            }))
            .capture_action(cx.listener(|this, _: &MoveDown, _, cx| {
                this.move_highlight(1, cx);
                cx.stop_propagation();
            }))
            .on_action(cx.listener(|_, _: &Dismiss, _, cx| cx.emit(SelectorEvent::Dismissed)))
            .child(
                div()
                    .p_2()
                    .child(Input::new(&self.search).id("market-search").small()),
            )
            .child(
                h_flex()
                    .px_2()
                    .pb_2()
                    .gap_1()
                    .children(Scope::ALL.map(|scope| {
                        let (id, label) = scope.id_and_label();
                        Button::new(id)
                            .ghost()
                            .xsmall()
                            .label(label)
                            .selected(self.scope == scope)
                            .aria_selected(self.scope == scope)
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.set_scope(scope, window, cx)
                            }))
                    })),
            )
            .child(header)
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .when_some(status, |list, status| {
                        list.child(
                            div()
                                .id("market-list-status")
                                .py_8()
                                .text_center()
                                .text_sm()
                                .text_color(theme.muted_foreground)
                                .child(status.clone())
                                .aria_label(status)
                                .test_support(),
                        )
                    })
                    .when(!loading && count > 0, |list| {
                        list.child(
                            uniform_list(
                                "market-rows",
                                count,
                                cx.processor(|this, range, _, cx| this.render_rows(range, cx)),
                            )
                            .size_full()
                            .track_scroll(&self.scroll),
                        )
                    }),
            )
            .child(
                div()
                    .px_3()
                    .py_1p5()
                    .border_t_1()
                    .border_color(theme.border)
                    .text_xs()
                    .text_color(theme.muted_foreground)
                    .child(footer),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::{Column, Scope, Sort, visible_rows};
    use crate::markets::tests::{ctx, fake_model};
    use ht_core::market::Market;
    use std::collections::HashMap;

    fn rows(scope: Scope, query: &str, sort: Sort) -> Vec<String> {
        let model = fake_model();
        let ctxs = HashMap::from([
            ("BTC".to_string(), ctx("100000", "95000", "900")),
            ("ETH".to_string(), ctx("3000", "3100", "500")),
            ("SOL".to_string(), ctx("150", "150", "700")),
            ("xyz:ETHX".to_string(), ctx("10", "8", "50")),
            ("@1".to_string(), ctx("2999", "3000", "20")),
        ]);
        let markets: Vec<&Market> = model.listed().collect();
        let rows = visible_rows(
            markets.into_iter(),
            |name| ctxs.get(name),
            scope,
            query,
            sort,
        );
        rows.into_iter().map(String::from).collect()
    }

    #[test]
    fn sorts_by_volume_descending_with_missing_values_last() {
        assert_eq!(
            rows(Scope::All, "", Sort::default()),
            ["BTC", "SOL", "ETH", "xyz:ETHX", "@1", "PURR/USDC"]
        );
        let ascending = Sort::default().toggled(Column::Volume);
        assert!(!ascending.desc);
        assert_eq!(
            rows(Scope::All, "", ascending),
            ["@1", "xyz:ETHX", "ETH", "SOL", "BTC", "PURR/USDC"]
        );
    }

    #[test]
    fn a_new_sort_column_starts_descending() {
        let by_change = Sort::default().toggled(Column::Change);
        assert_eq!(
            by_change,
            Sort {
                column: Column::Change,
                desc: true
            }
        );
        assert_eq!(rows(Scope::Perp, "", by_change), ["BTC", "SOL", "ETH"]);
    }

    #[test]
    fn scopes_filter_by_kind() {
        assert_eq!(
            rows(Scope::Perp, "", Sort::default()),
            ["BTC", "SOL", "ETH"]
        );
        assert_eq!(rows(Scope::Spot, "", Sort::default()), ["@1", "PURR/USDC"]);
        assert_eq!(rows(Scope::BuildersPerp, "", Sort::default()), ["xyz:ETHX"]);
    }

    #[test]
    fn search_matches_names_tokens_and_dexes() {
        assert_eq!(
            rows(Scope::All, "eth", Sort::default()),
            ["ETH", "xyz:ETHX", "@1"]
        );
        assert_eq!(rows(Scope::All, " PURR ", Sort::default()), ["PURR/USDC"]);
        assert_eq!(rows(Scope::All, "xyz", Sort::default()), ["xyz:ETHX"]);
        assert_eq!(rows(Scope::Spot, "eth", Sort::default()), ["@1"]);
        assert!(rows(Scope::All, "doge", Sort::default()).is_empty());
    }

    #[test]
    fn search_forgives_one_typo_in_the_short_name() {
        assert_eq!(rows(Scope::All, "btx", Sort::default()), ["BTC"]);
        assert!(
            rows(Scope::All, "bt", Sort::default()).len() == 1,
            "contains still matches"
        );
        assert!(rows(Scope::All, "bxx", Sort::default()).is_empty());
    }
}
