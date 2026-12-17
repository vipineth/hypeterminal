//! The market selector: search, scope tabs, subcategory chips and a virtual table sorted by
//! volume with favourites pinned first.
//! Port of `apps/terminal/src/components/trade/chart/use-token-selector.ts` and its columns.

use std::cmp::Ordering;
use std::collections::HashMap;
use std::ops::Range;
use std::sync::LazyLock;

use gpui_kit::assets::IconName;
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::{Input, InputEvent, InputState, MoveDown, MoveUp};
use gpui_kit::component::{Icon, Selectable as _, Sizable as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use ht_core::market::{Market, MarketKind};
use serde::Deserialize;

use crate::favorites::Favorites;
use crate::format;
use crate::markets::{AssetCtx, Load, Markets, pair_name};
use crate::store::SelectedMarket;
use crate::{icons, theme};

actions!(market_selector, [Dismiss]);

pub const CONTEXT: &str = "MarketSelector";
const ROW_HEIGHT: Pixels = px(48.);

pub fn bind_keys(cx: &mut App) {
    cx.bind_keys([KeyBinding::new("escape", Dismiss, Some(CONTEXT))]);
}

/// The web's static selector tables (`PERP_CATEGORIES`, `categoryMapping`,
/// `DEFAULT_FAVORITE_MARKETS`), generated from the TS by `scripts/gen-vectors.sh`.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Catalog {
    category_mapping: HashMap<String, Vec<String>>,
    pub default_favorites: Vec<String>,
    perp_categories: Vec<Chip>,
}

impl Catalog {
    /// The web's `isTokenInCategory`.
    fn in_category(&self, short_name: &str, category: &str) -> bool {
        category == ALL
            || self
                .category_mapping
                .get(short_name)
                .is_some_and(|categories| categories.iter().any(|c| c == category))
    }
}

pub fn catalog() -> &'static Catalog {
    static CATALOG: LazyLock<Catalog> = LazyLock::new(|| {
        serde_json::from_str(include_str!("../../../fixtures/vectors/selector.json"))
            .expect("fixtures/vectors/selector.json")
    });
    &CATALOG
}

/// A subcategory chip: the value it filters on and its label.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct Chip {
    pub value: String,
    pub label: String,
}

/// The chip every scope with chips starts on.
const ALL: &str = "all";

fn all_chip() -> Chip {
    Chip {
        value: ALL.into(),
        label: "All".into(),
    }
}

/// The web's `computeSubcategories`: perp categories, spot quote tokens or HIP-3 dexes, in the
/// order the market list first mentions them.
pub fn subcategories<'a>(scope: Scope, markets: impl Iterator<Item = &'a Market>) -> Vec<Chip> {
    let mut chips = vec![all_chip()];
    let mut push = |value: &str, label: &str| {
        if !chips.iter().any(|chip| chip.value == value) {
            chips.push(Chip {
                value: value.into(),
                label: label.into(),
            });
        }
    };
    match scope {
        Scope::All => return Vec::new(),
        Scope::Perp => return catalog().perp_categories.clone(),
        Scope::Spot => markets
            .filter_map(|market| match market {
                Market::Spot(m) => Some(&m.quote),
                _ => None,
            })
            .for_each(|quote| push(&quote.name, &quote.display_name)),
        Scope::BuildersPerp => markets
            .filter_map(|market| match market {
                Market::BuilderPerp(m) => Some(&m.dex.name),
                _ => None,
            })
            .for_each(|dex| push(dex, dex)),
    }
    chips
}

/// The web's subcategory match: a perp's category, a spot pair's quote, a builder perp's dex.
fn in_subcategory(market: &Market, scope: Scope, subcategory: &str) -> bool {
    if subcategory == ALL {
        return true;
    }
    match (scope, market) {
        (Scope::Perp, Market::Perp(m)) => catalog().in_category(&m.short_name, subcategory),
        (Scope::Spot, Market::Spot(m)) => m.quote.name == subcategory,
        (Scope::BuildersPerp, Market::BuilderPerp(m)) => m.dex.name == subcategory,
        _ => true,
    }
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
            Column::Price => ("sort-price", "Price", px(84.)),
            Column::Change => ("sort-24h-change", "24h Change", px(112.)),
            Column::OpenInterest => ("sort-oi", "Open Interest", px(124.)),
            Column::Volume => ("sort-volume", "Volume", px(96.)),
            Column::Funding => ("sort-funding", "Funding", px(96.)),
        }
    }

    fn visible(self, scope: Scope) -> bool {
        scope != Scope::Spot || !matches!(self, Self::Funding | Self::OpenInterest)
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

/// Enter selects the top result. A busy SOXL market must never outrank a search for SOL.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum MatchRank {
    Exact,
    Base,
    Contains,
    Typo,
}

fn match_rank(market: &Market, query: &str) -> Option<MatchRank> {
    if query.is_empty()
        || market.name().eq_ignore_ascii_case(query)
        || pair_name(market).eq_ignore_ascii_case(query)
    {
        return Some(MatchRank::Exact);
    }
    if short_name(market).eq_ignore_ascii_case(query) {
        return Some(MatchRank::Base);
    }
    if search_fields(market)
        .iter()
        .any(|field| field.to_lowercase().contains(query))
    {
        return Some(MatchRank::Contains);
    }
    let short = short_name(market).trim().to_lowercase();
    let length = query.chars().count();
    (length >= 3 && short.chars().count().abs_diff(length) <= 1 && levenshtein(&short, query) <= 1)
        .then_some(MatchRank::Typo)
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

/// What the user narrowed the list to.
#[derive(Debug, Clone, Copy)]
pub struct Filter<'a> {
    pub scope: Scope,
    pub subcategory: &'a str,
    pub query: &'a str,
}

/// Within each match rank, pin favourites and sort each group by the selected column.
/// Missing values sort last in both directions.
pub fn visible_rows<'a>(
    markets: impl Iterator<Item = &'a Market>,
    ctx: impl Fn(&str) -> Option<&'a AssetCtx>,
    is_favorite: impl Fn(&str) -> bool,
    filter: Filter,
    sort: Sort,
) -> Vec<SharedString> {
    let Filter {
        scope,
        subcategory,
        query,
    } = filter;
    let query = query.trim().to_lowercase();
    let mut rows: Vec<_> = markets
        .filter(|market| {
            scope.includes(market.kind()) && in_subcategory(market, scope, subcategory)
        })
        .filter_map(|market| {
            let rank = match_rank(market, &query)?;
            let group = (rank, !is_favorite(market.name()));
            let key = ctx(market.name()).and_then(|ctx| sort.column.key(ctx));
            Some((market.name(), group, key))
        })
        .collect();
    rows.sort_by(|(_, _, a), (_, _, b)| match (a, b) {
        (Some(a), Some(b)) if sort.desc => b.total_cmp(a),
        (Some(a), Some(b)) => a.total_cmp(b),
        (Some(_), None) => Ordering::Less,
        (None, Some(_)) => Ordering::Greater,
        (None, None) => Ordering::Equal,
    });
    rows.sort_by_key(|(_, group, _)| *group);
    rows.into_iter()
        .map(|(name, _, _)| name.to_owned().into())
        .collect()
}

pub enum SelectorEvent {
    Dismissed,
}

/// The pair button browses its section. The keyboard shortcut searches all markets.
#[derive(Clone, Copy)]
pub enum SelectorMode {
    Table(Scope),
    Quick,
}

pub struct MarketSelector {
    quick: bool,
    markets: Entity<Markets>,
    selected: Entity<SelectedMarket>,
    favorites: Entity<Favorites>,
    search: Entity<InputState>,
    scope: Scope,
    scoped: bool,
    subcategory: String,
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
        favorites: Entity<Favorites>,
        mode: SelectorMode,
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
            cx.observe(&favorites, |this, _, cx| this.refresh(false, cx)),
            // The web closes the selector on `window` blur.
            cx.observe_window_activation(window, |_, window, cx| {
                if !window.is_window_active() {
                    cx.emit(SelectorEvent::Dismissed);
                }
            }),
        ];
        search.update(cx, |search, cx| search.focus(window, cx));
        let scope = match mode {
            SelectorMode::Table(scope) => scope,
            SelectorMode::Quick => Scope::All,
        };
        let mut this = Self {
            quick: matches!(mode, SelectorMode::Quick),
            markets,
            selected,
            favorites,
            search,
            scope,
            scoped: scope != Scope::All,
            subcategory: ALL.into(),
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

    pub fn is_quick(&self) -> bool {
        self.quick
    }

    /// Recomputes the rows. A new query or scope moves the highlight to the top; a live update
    /// keeps it on the same market, so Enter picks what the user is looking at.
    fn refresh(&mut self, reset_highlight: bool, cx: &mut Context<Self>) {
        let highlighted = self.rows.get(self.highlighted).cloned();
        let query = self.search.read(cx).value();
        let markets = self.markets.read(cx);
        let favorites = self.favorites.read(cx);
        self.rows = visible_rows(
            markets.tradable(),
            |name| markets.ctx(name),
            |name| favorites.contains(name),
            Filter {
                scope: self.scope,
                subcategory: &self.subcategory,
                query: &query,
            },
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
        if !self.sort.column.visible(scope) {
            self.sort = Sort::default();
        }
        self.subcategory = ALL.into();
        self.refresh(true, cx);
        self.search
            .update(cx, |search, cx| search.focus(window, cx));
    }

    fn set_subcategory(&mut self, value: String, window: &mut Window, cx: &mut Context<Self>) {
        self.subcategory = value;
        self.refresh(true, cx);
        self.search
            .update(cx, |search, cx| search.focus(window, cx));
    }

    fn set_sort(&mut self, column: Column, cx: &mut Context<Self>) {
        self.sort = self.sort.toggled(column);
        self.refresh(true, cx);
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
        self.pick(&name, cx);
    }

    fn pick(&mut self, name: &str, cx: &mut Context<Self>) {
        self.selected
            .update(cx, |selected, cx| selected.select(name, cx));
        cx.emit(SelectorEvent::Dismissed);
    }

    fn render_rows(&mut self, range: Range<usize>, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let theme = cx.theme();
        let tokens = theme::tokens(cx);
        let markets = self.markets.read(cx);
        let favorites = self.favorites.read(cx);
        let empty = AssetCtx::default();
        range
            .filter_map(|index| {
                let name = self.rows.get(index)?;
                let market = markets.market(name)?;
                let ctx = markets.ctx(name).unwrap_or(&empty);
                let label: SharedString = pair_name(market).to_owned().into();
                let row_name = name.clone();
                let row = h_flex()
                    .id(("market-row", index))
                    .w_full()
                    .px_2()
                    .cursor_pointer()
                    .when(index == self.highlighted, |row| row.bg(theme.accent))
                    .hover(|row| row.bg(theme.accent))
                    .aria_selected(index == self.highlighted)
                    .aria_label(label.clone())
                    .on_click(cx.listener(move |this, _, _, cx| this.pick(&row_name, cx)));
                if self.quick {
                    let (kind, color) = match market {
                        Market::Spot(_) => ("Spot", tokens.scope_spot.hsla()),
                        Market::BuilderPerp(m) => {
                            (m.dex.name.as_str(), tokens.scope_builders.hsla())
                        }
                        _ => ("Perp", theme.primary),
                    };
                    let symbol = match market {
                        Market::Spot(_) => label.clone(),
                        _ => short_name(market).to_owned().into(),
                    };
                    return Some(
                        row.h(px(44.))
                            .gap_1()
                            .text_sm()
                            .child(icons::coin(Some(market), 20.))
                            .child(div().flex_1().truncate().child(symbol))
                            .child(div().text_xs().text_color(theme.muted_foreground).child(
                                format::price(ctx.mark_px.as_deref(), market.price_decimals()),
                            ))
                            .child(
                                div()
                                    .ml_1()
                                    .px_1p5()
                                    .py_0p5()
                                    .rounded(px(4.))
                                    .bg(color.opacity(0.1))
                                    .text_xs()
                                    .text_color(color)
                                    .child(kind.to_owned()),
                            )
                            .test_support()
                            .into_any_element(),
                    );
                }
                let change = ctx.change_24h();
                let change_color = theme::direction(change, cx);
                let star_name = name.clone();
                let favorite = favorites.contains(name);
                let star_label = if favorite {
                    format!("Remove {label} from favorites")
                } else {
                    format!("Add {label} to favorites")
                };
                let star = div()
                    .id(("favorite-toggle", index))
                    .flex_none()
                    .flex()
                    .items_center()
                    .justify_center()
                    .size(px(18.))
                    .cursor_pointer()
                    .child(
                        Icon::new(if favorite {
                            IconName::StarFill
                        } else {
                            IconName::Star
                        })
                        .xsmall()
                        .text_color(if favorite {
                            tokens.fill_yellow.hsla()
                        } else {
                            theme.muted_foreground
                        }),
                    )
                    // Keeps the row from arming its own click, which would pick the market.
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .on_click(cx.listener(move |this, _, _, cx| {
                        cx.stop_propagation();
                        this.favorites
                            .update(cx, |favorites, cx| favorites.toggle(&star_name, cx))
                    }))
                    .aria_label(star_label)
                    .aria_selected(favorite)
                    .test_support();
                let new = match market {
                    Market::Perp(m) | Market::BuilderPerp(m) => {
                        catalog().in_category(&m.short_name, "new")
                    }
                    _ => false,
                };
                let kind = match market {
                    Market::Spot(_) => Some(SharedString::from("Spot")),
                    Market::BuilderPerp(m) => Some(m.dex.name.clone().into()),
                    _ => None,
                };
                let leverage = market.perp().map(|m| format!("{}x", m.max_leverage));
                let cells = Column::ALL
                    .into_iter()
                    .filter(|c| c.visible(self.scope))
                    .map(|column| {
                        let (_, _, width) = column.id_label_width();
                        let value = match column {
                            Column::Price => {
                                format::price(ctx.mark_px.as_deref(), market.price_decimals())
                            }
                            Column::Change => format::change(change),
                            Column::OpenInterest => format::usd_compact(ctx.oi_usd()),
                            Column::Volume => format::usd_compact(column.key(ctx)),
                            Column::Funding => format::funding(ctx.funding.as_deref()),
                        };
                        let color = match column {
                            Column::Change => change_color,
                            Column::Funding => theme::direction(column.key(ctx), cx),
                            _ => theme.foreground,
                        };
                        h_flex()
                            .w(width)
                            .flex_none()
                            .gap_1()
                            .justify_end()
                            .text_color(color)
                            .when(column == Column::Funding && ctx.funding.is_some(), |cell| {
                                cell.child(icons::fire(11., color))
                            })
                            .child(div().truncate().child(value))
                    });
                Some(
                    row.h(ROW_HEIGHT)
                        .text_xs()
                        .border_b_1()
                        .border_color(theme.border)
                        .child(
                            h_flex()
                                .flex_1()
                                .min_w_0()
                                .gap_2()
                                .child(icons::coin(Some(market), 20.))
                                .child(
                                    v_flex()
                                        .flex_1()
                                        .min_w_0()
                                        .gap_0p5()
                                        .text_size(px(11.))
                                        .child(
                                            h_flex()
                                                .min_w_0()
                                                .font_weight(FontWeight::MEDIUM)
                                                .child(div().truncate().child(label.clone()))
                                                .child(star),
                                        )
                                        .child(
                                            h_flex()
                                                .gap_1p5()
                                                .text_color(theme.muted_foreground)
                                                .children(leverage)
                                                .children(kind.map(|label| {
                                                    div()
                                                        .text_color(
                                                            if market.kind() == MarketKind::Spot {
                                                                tokens.scope_spot.hsla()
                                                            } else {
                                                                theme.warning
                                                            },
                                                        )
                                                        .child(label)
                                                }))
                                                .when(new, |name| {
                                                    name.child(
                                                        div()
                                                            .text_size(px(10.))
                                                            .px_1()
                                                            .rounded(theme.radius)
                                                            .text_color(theme.success)
                                                            .bg(tokens.fill_success_weak.hsla())
                                                            .child("NEW"),
                                                    )
                                                }),
                                        ),
                                ),
                        )
                        .children(cells)
                        .test_support()
                        .into_any_element(),
                )
            })
            .collect()
    }

    fn header_row(&self, cx: &Context<Self>) -> Div {
        let theme = cx.theme();
        h_flex()
            .h(px(37.))
            .flex_none()
            .px_2()
            .text_size(px(10.))
            .font_weight(FontWeight::MEDIUM)
            .bg(theme.background)
            .text_color(theme.muted_foreground)
            .border_y_1()
            .border_color(theme.border)
            .child(div().flex_1().child("MARKET"))
            .children(
                Column::ALL
                    .into_iter()
                    .filter(|c| c.visible(self.scope))
                    .map(|column| {
                        let (id, label, width) = column.id_label_width();
                        let active = self.sort.column == column;
                        h_flex()
                            .id(id)
                            .w(width)
                            .flex_none()
                            .h_full()
                            .justify_end()
                            .gap_1()
                            .cursor_pointer()
                            .hover(|cell| cell.text_color(theme.foreground))
                            .on_click(cx.listener(move |this, _, _, cx| this.set_sort(column, cx)))
                            .child(label)
                            .map(|cell| {
                                if active {
                                    cell.child(div().text_xs().child(if self.sort.desc {
                                        "↓"
                                    } else {
                                        "↑"
                                    }))
                                } else {
                                    cell.child(icons::arrows_down_up(
                                        11.,
                                        theme.muted_foreground.opacity(0.6),
                                    ))
                                }
                            })
                            .aria_label(format!("Sort by {label}"))
                            .aria_selected(active)
                            .test_support()
                    }),
            )
    }
}

impl Render for MarketSelector {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        let loading = *self.markets.read(cx).load() == Load::Loading;
        let status: Option<SharedString> = match self.markets.read(cx).load() {
            Load::Loading => Some("Loading markets...".into()),
            Load::Failed(error) => Some(format!("Markets failed to load: {error}").into()),
            Load::Ready if self.rows.is_empty() => Some("No markets found.".into()),
            Load::Ready => None,
        };
        let height = if self.quick {
            px(408.)
        } else {
            (window.viewport_size().height - px(124.)).clamp(px(280.), px(578.))
        };
        let count = self.rows.len();
        let panel = v_flex()
            .id("market-selector")
            .key_context(CONTEXT)
            .w(px(if self.quick { 480. } else { 704. }))
            .h(height)
            .occlude()
            .bg(theme::surface(cx))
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
            .on_action(cx.listener(|_, _: &Dismiss, _, cx| cx.emit(SelectorEvent::Dismissed)));
        let list = div()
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
            });
        let input = Input::new(&self.search)
            .id("market-search")
            .aria_label("Search markets")
            .prefix(icons::magnifying_glass(15., theme.muted_foreground))
            .cleanable(true)
            .focus_bordered(false);
        if self.quick {
            return panel
                .child(
                    h_flex()
                        .id("quick-search")
                        .test_support()
                        .flex_none()
                        .h(px(47.))
                        .border_b_1()
                        .border_color(theme.border)
                        .child(input.appearance(false).text_sm()),
                )
                .child(list);
        }
        let header = self.header_row(cx);
        let (_, sort_label, _) = self.sort.column.id_label_width();
        let chips = subcategories(self.scope, self.markets.read(cx).tradable());
        panel
            .child(
                v_flex()
                    .p_2()
                    .pt_3()
                    .gap_2()
                    .flex_none()
                    .border_b_1()
                    .border_color(theme.border)
                    .child(
                        div()
                            .text_sm()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child("Select market"),
                    )
                    .child(
                        input
                            .small()
                            .text_xs()
                            .min_h(px(30.))
                            .bg(theme.background)
                            .border_color(theme.primary),
                    ),
            )
            .when(!self.scoped, |this| {
                this.child(
                    h_flex()
                        .flex_none()
                        .p_2()
                        .gap_0p5()
                        .bg(theme.background)
                        .children(Scope::ALL.map(|scope| {
                            let (id, label) = scope.id_and_label();
                            Button::new(id)
                                .ghost()
                                .xsmall()
                                .h(px(24.))
                                .px_2()
                                .accessibility_label(label)
                                .child(
                                    div()
                                        .text_xs()
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(if self.scope == scope {
                                            theme.primary
                                        } else {
                                            theme.foreground
                                        })
                                        .child(label.to_uppercase()),
                                )
                                .selected(self.scope == scope)
                                .aria_selected(self.scope == scope)
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    this.set_scope(scope, window, cx)
                                }))
                        })),
                )
            })
            .when(!chips.is_empty(), |selector| {
                selector.child(
                    h_flex()
                        .bg(theme.background)
                        .flex_none()
                        .px_2()
                        .pb_2()
                        .when(self.scoped, |row| row.pt_2())
                        .gap_1()
                        .flex_wrap()
                        .children(chips.into_iter().map(|chip| {
                            let chosen = self.subcategory == chip.value;
                            let Chip { value, label } = chip;
                            Button::new(SharedString::from(format!("subcategory-{value}")))
                                .ghost()
                                .xsmall()
                                .h(px(23.))
                                .px_2()
                                .label(label.clone())
                                .selected(chosen)
                                .aria_selected(chosen)
                                .accessibility_label(format!("Filter by {label}"))
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    this.set_subcategory(value.clone(), window, cx)
                                }))
                        })),
                )
            })
            .child(header)
            .child(list)
            .child(
                h_flex()
                    .flex_none()
                    .h(px(28.))
                    .px_2()
                    .justify_between()
                    .border_t_1()
                    .border_color(theme.border)
                    .bg(theme.popover)
                    .text_xs()
                    .text_color(theme.muted_foreground)
                    .child(if count == 1 {
                        "1 market".to_owned()
                    } else {
                        format!("{count} markets")
                    })
                    .child(format!("Sorted by {sort_label}")),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::{Column, Filter, Scope, Sort, catalog, subcategories, visible_rows};
    use crate::markets::tests::{ctx, fake_model};
    use ht_core::market::Market;
    use std::collections::HashMap;

    fn rows(scope: Scope, query: &str, sort: Sort) -> Vec<String> {
        filtered(scope, "all", query, sort, &[])
    }

    fn filtered(
        scope: Scope,
        subcategory: &str,
        query: &str,
        sort: Sort,
        favorites: &[&str],
    ) -> Vec<String> {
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
            |name| favorites.contains(&name),
            Filter {
                scope,
                subcategory,
                query,
            },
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
    fn exact_symbol_beats_a_favourite_or_a_higher_ranked_partial_match() {
        let by_lowest_volume = Sort::default().toggled(Column::Volume);
        for favorites in [&[][..], &["xyz:ETHX", "@1"][..]] {
            let results = filtered(Scope::All, "all", " eTh ", by_lowest_volume, favorites);
            assert_eq!(results[0], "ETH");
        }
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

    #[test]
    fn favourites_pin_first_and_keep_the_column_order() {
        assert_eq!(
            filtered(Scope::All, "all", "", Sort::default(), &["ETH", "@1"]),
            ["ETH", "@1", "BTC", "SOL", "xyz:ETHX", "PURR/USDC"]
        );
        assert_eq!(
            filtered(Scope::Perp, "all", "", Sort::default(), &["ETH", "@1"]),
            ["ETH", "BTC", "SOL"],
            "a favourite outside the scope stays out"
        );
    }

    #[test]
    fn chips_come_from_the_web_tables_and_the_market_list() {
        let model = fake_model();
        let labels = |scope| -> Vec<String> {
            subcategories(scope, model.listed())
                .into_iter()
                .map(|chip| format!("{}={}", chip.value, chip.label))
                .collect()
        };
        assert!(labels(Scope::All).is_empty());
        assert_eq!(
            labels(Scope::Perp),
            [
                "all=All",
                "trending=Trending",
                "new=New",
                "defi=DeFi",
                "layer1=L1",
                "layer2=L2",
                "meme=Meme"
            ]
        );
        assert_eq!(labels(Scope::Spot), ["all=All", "USDC=USDC"]);
        assert_eq!(labels(Scope::BuildersPerp), ["all=All", "xyz=xyz"]);
        assert_eq!(catalog().default_favorites, ["BTC", "ETH", "HYPE"]);
    }

    #[test]
    fn chips_filter_by_category_quote_and_dex() {
        let by = |scope, sub| filtered(scope, sub, "", Sort::default(), &[]);
        assert_eq!(by(Scope::Perp, "defi"), ["ETH"]);
        assert_eq!(by(Scope::Perp, "layer1"), ["BTC", "SOL", "ETH"]);
        assert!(by(Scope::Perp, "meme").is_empty());
        assert_eq!(by(Scope::Spot, "USDC"), ["@1", "PURR/USDC"]);
        assert!(by(Scope::Spot, "USDH").is_empty());
        assert_eq!(by(Scope::BuildersPerp, "xyz"), ["xyz:ETHX"]);
        assert!(by(Scope::BuildersPerp, "abc").is_empty());
    }
}
