//! One table shape for every account tab: columns, then rows of cells, rendered as a virtual list.
//! A row's accessibility label is its cells' text joined with ` | `, which is what tests read.

use gpui_kit::component::ActiveTheme as _;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::{Disableable as _, Sizable as _, h_flex, v_flex};
use gpui_kit::component::{Icon as KitIcon, IconName};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use crate::theme;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tone {
    Default,
    Muted,
    Success,
    Error,
    Warning,
    Brand,
}

impl Tone {
    /// `getValueColorClass`: green from zero up, red below zero and for no value.
    pub fn of(value: Option<f64>) -> Self {
        match value {
            Some(value) if value >= 0.0 => Tone::Success,
            _ => Tone::Error,
        }
    }

    pub fn color(self, cx: &App) -> Hsla {
        let theme = cx.theme();
        let tokens = theme::tokens(cx);
        match self {
            Tone::Default => theme.foreground,
            Tone::Muted => theme.muted_foreground,
            Tone::Success => tokens.text_success.hsla(),
            Tone::Error => tokens.text_error.hsla(),
            Tone::Warning => tokens.text_warning.hsla(),
            Tone::Brand => tokens.text_brand.hsla(),
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Part {
    pub text: SharedString,
    pub tone: Tone,
}

impl Part {
    pub fn new(text: impl Into<SharedString>, tone: Tone) -> Self {
        Self {
            text: text.into(),
            tone,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum CellKind {
    Text,
    /// Buttons, one per part. A part with no [`RowAction`] is shown disabled.
    Action,
    /// The row's selection box, ticked or not. With no [`RowAction`] it is disabled. Rows read
    /// without it.
    Check(bool),
}

/// A write a row offers. It names its row; the handler reads the live position or order.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RowAction {
    /// The close dialog: market close, limit close and reverse.
    Close(String),
    /// The position's TP/SL dialog.
    TpSl(String),
    Cancel {
        coin: String,
        oid: u64,
    },
    CancelAll,
    CancelTwap {
        coin: String,
        twap_id: u64,
    },
    /// Opens a fill's transaction in the explorer, as the web's link on its time does.
    OpenExplorer {
        hash: String,
    },
    /// Shows this coin's market everywhere, like a click on the web's `AssetBadge`.
    SelectMarket(String),
    /// Ticks or unticks one open order.
    ToggleOrder(u64),
    /// The header box: ticks every open order, or unticks them all once all are ticked.
    ToggleAllOrders,
    CancelSelected,
}

impl RowAction {
    /// The button's element id.
    pub fn id(&self) -> SharedString {
        match self {
            RowAction::Close(coin) => format!("close-{coin}").into(),
            RowAction::TpSl(coin) => format!("tpsl-{coin}").into(),
            RowAction::Cancel { oid, .. } => format!("cancel-order-{oid}").into(),
            RowAction::CancelAll => "cancel-all".into(),
            RowAction::CancelTwap { twap_id, .. } => format!("cancel-twap-{twap_id}").into(),
            RowAction::OpenExplorer { hash } => format!("explorer-{hash}").into(),
            RowAction::SelectMarket(coin) => format!("select-market-{coin}").into(),
            RowAction::ToggleOrder(oid) => format!("select-order-{oid}").into(),
            RowAction::ToggleAllOrders => "select-all-orders".into(),
            RowAction::CancelSelected => "cancel-selected".into(),
        }
    }
}

/// A small icon beside a cell's first line.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CellIcon {
    /// `PlusIcon` before the text: the TP/SL cell's `Add`.
    AddBefore,
    /// `PlusIcon` after the prices: one of TP and SL set.
    AddAfter,
    /// `ArrowSquareOutIcon` after the text: a link out of the app.
    OpenAfter,
}

/// Runs a row's action; the panel that owns the rows supplies it.
pub type OnAction = std::rc::Rc<dyn Fn(&RowAction, &mut Window, &mut App)>;

#[derive(Debug, Clone, PartialEq)]
pub struct Cell {
    /// The first line, in parts that may differ in color.
    pub parts: Vec<Part>,
    pub sub: Option<Part>,
    /// The long (`true`) or short dot before an asset.
    pub side: Option<bool>,
    pub strong: bool,
    pub kind: CellKind,
    /// For action cells, each part's action. For a text cell, a click on the whole cell.
    pub actions: Vec<Option<RowAction>>,
    /// Why the actions are off, as a tooltip.
    pub off_reason: Option<&'static str>,
    pub icon: Option<CellIcon>,
    /// What a click on the cell does, as a tooltip.
    pub tooltip: Option<&'static str>,
}

impl Cell {
    pub fn text(text: impl Into<SharedString>, tone: Tone) -> Self {
        Self {
            parts: vec![Part::new(text, tone)],
            sub: None,
            side: None,
            strong: false,
            kind: CellKind::Text,
            actions: Vec::new(),
            off_reason: None,
            icon: None,
            tooltip: None,
        }
    }

    pub fn strong(text: impl Into<SharedString>, tone: Tone) -> Self {
        Self {
            strong: true,
            ..Self::text(text, tone)
        }
    }

    pub fn actions(labels: &[&str]) -> Self {
        Self {
            parts: labels
                .iter()
                .map(|label| Part::new(*label, Tone::Muted))
                .collect(),
            kind: CellKind::Action,
            ..Self::text("", Tone::Default)
        }
    }

    pub fn with_sub(mut self, text: impl Into<SharedString>, tone: Tone) -> Self {
        self.sub = Some(Part::new(text, tone));
        self
    }

    /// Buttons with their actions; `None` is a disabled button.
    pub fn buttons(
        buttons: Vec<(&str, Option<RowAction>)>,
        off_reason: Option<&'static str>,
    ) -> Self {
        let (labels, actions): (Vec<&str>, Vec<Option<RowAction>>) = buttons.into_iter().unzip();
        Self {
            actions,
            off_reason,
            ..Self::actions(&labels)
        }
    }

    /// The whole cell runs `action` on click.
    pub fn on_click(mut self, action: Option<RowAction>) -> Self {
        self.actions = vec![action];
        self
    }

    /// A selection box that runs `action` (or is disabled without one).
    pub fn check(checked: bool, action: Option<RowAction>) -> Self {
        Self {
            kind: CellKind::Check(checked),
            actions: vec![action],
            ..Self::text("", Tone::Default)
        }
    }

    pub fn with_icon(mut self, icon: CellIcon) -> Self {
        self.icon = Some(icon);
        self
    }

    pub fn with_tooltip(mut self, tooltip: &'static str) -> Self {
        self.tooltip = Some(tooltip);
        self
    }

    pub fn with_side(mut self, long: bool) -> Self {
        self.side = Some(long);
        self
    }

    /// The cell's words, as the row label reads them.
    pub fn label(&self) -> String {
        let mut words: Vec<&str> = self
            .parts
            .iter()
            .map(|part| part.text.as_ref())
            .filter(|text| !text.is_empty())
            .collect();
        if let Some(sub) = &self.sub {
            words.push(&sub.text);
        }
        words.join(" ")
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum Row {
    Data(Vec<Cell>),
    /// A heading across every column, like the balances table's Perpetuals and Spot.
    Section(Part),
}

impl Row {
    pub fn label(&self) -> String {
        match self {
            Row::Data(cells) => cells
                .iter()
                .filter(|cell| !matches!(cell.kind, CellKind::Check(_)))
                .map(Cell::label)
                .collect::<Vec<_>>()
                .join(" | "),
            Row::Section(part) => part.text.to_string(),
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub struct Column {
    pub title: &'static str,
    /// Share of the row width, as the web's `w-[n%]`.
    pub width: f32,
    pub right: bool,
}

pub const fn left(title: &'static str, width: f32) -> Column {
    Column {
        title,
        width,
        right: false,
    }
}

pub const fn right(title: &'static str, width: f32) -> Column {
    Column {
        title,
        width,
        right: true,
    }
}

/// The column titles. `first`, when given, takes the first column's place (a select-all box).
pub fn header(columns: &[Column], mut first: Option<AnyElement>, cx: &App) -> Div {
    let theme = cx.theme();
    h_flex()
        .flex_none()
        .w_full()
        .h(px(26.))
        .px_2p5()
        .bg(theme::tokens(cx).fill_weaker.hsla())
        .border_b_1()
        .border_color(theme.border)
        .text_size(px(10.))
        .font_weight(FontWeight::MEDIUM)
        .text_color(theme.muted_foreground)
        .children(columns.iter().enumerate().map(|(i, column)| {
            let cell = div()
                .w(relative(column.width / 100.))
                .px_1()
                .when(column.right, |cell| cell.text_right());
            match first.take().filter(|_| i == 0) {
                Some(first) => cell.child(first),
                None => cell.truncate().child(column.title.to_uppercase()),
            }
        }))
}

pub fn row(
    id: impl Into<ElementId>,
    index: usize,
    row: &Row,
    columns: &[Column],
    height: Pixels,
    on_action: &OnAction,
    cx: &App,
) -> AnyElement {
    let tokens = theme::tokens(cx);
    let label = SharedString::from(row.label());
    let base = div()
        .id(id)
        .aria_label(label)
        .test_support()
        .w_full()
        .h(height)
        .flex_none()
        .px_2p5()
        .border_b_1()
        .border_color(tokens.stroke_weak.hsla());
    match row {
        Row::Section(part) => base
            .flex()
            .items_center()
            .text_xs()
            .font_weight(FontWeight::SEMIBOLD)
            .text_color(part.tone.color(cx))
            .bg(part.tone.color(cx).opacity(0.08))
            .child(part.text.to_uppercase())
            .into_any_element(),
        Row::Data(cells) => base
            .flex()
            .items_center()
            .when(index % 2 == 1, |row| row.bg(tokens.bg_alternate.hsla()))
            .hover(|row| row.bg(tokens.fill_hover.hsla()))
            .text_size(px(11.))
            .children(
                cells
                    .iter()
                    .zip(columns)
                    .enumerate()
                    .map(|(i, (cell, column))| render_cell(i, cell, column, on_action, cx)),
            )
            .into_any_element(),
    }
}

fn render_cell(index: usize, cell: &Cell, column: &Column, on_action: &OnAction, cx: &App) -> Div {
    let tokens = theme::tokens(cx);
    let wrap = v_flex()
        .w(relative(column.width / 100.))
        .min_w_0()
        .px_1()
        .overflow_hidden()
        .when(column.right, |cell| cell.items_end())
        .gap_px();
    if let CellKind::Check(checked) = cell.kind {
        let action = cell.actions.first().cloned().flatten();
        let id: ElementId = match &action {
            Some(action) => action.id().into(),
            None => ("check", index).into(),
        };
        let checkbox = Checkbox::new(id)
            .checked(checked)
            .disabled(action.is_none());
        let checkbox = match action {
            Some(action) => {
                let on_action = on_action.clone();
                checkbox.on_click(move |_, window, cx| on_action(&action, window, cx))
            }
            None => checkbox,
        };
        return wrap.child(checkbox);
    }
    if cell.kind == CellKind::Action {
        return wrap.child(h_flex().gap_1().children(cell.parts.iter().enumerate().map(
            |(i, part)| {
                let action = cell.actions.get(i).cloned().flatten();
                let id: ElementId = match &action {
                    Some(action) => action.id().into(),
                    None => ("action", index * 8 + i).into(),
                };
                let button = Button::new(id)
                    .ghost()
                    .xsmall()
                    .label(part.text.clone())
                    .disabled(action.is_none());
                let button = match cell.off_reason {
                    Some(reason) if action.is_none() => button.tooltip(reason),
                    _ => button,
                };
                match action {
                    Some(action) => {
                        let on_action = on_action.clone();
                        button.on_click(move |_, window, cx| on_action(&action, window, cx))
                    }
                    None => button,
                }
            },
        )));
    }
    let dot = cell.side.map(|long| {
        let color = if long {
            tokens.market_up.hsla()
        } else {
            tokens.market_down.hsla()
        };
        div().flex_none().size(px(6.)).rounded_full().bg(color)
    });
    let icon = |name: IconName| KitIcon::new(name).size(px(10.)).flex_none();
    let (before, after) = match cell.icon {
        Some(CellIcon::AddBefore) => (Some(icon(IconName::Plus)), None),
        Some(CellIcon::AddAfter) => (None, Some(icon(IconName::Plus))),
        Some(CellIcon::OpenAfter) => (None, Some(icon(IconName::ExternalLink))),
        None => (None, None),
    };
    let line = h_flex()
        .gap_1()
        .min_w_0()
        .children(dot)
        .children(before)
        .children(
            cell.parts
                .iter()
                .filter(|part| !part.text.is_empty())
                .map(|part| {
                    div()
                        .truncate()
                        .when(cell.strong, |text| text.font_weight(FontWeight::MEDIUM))
                        .text_color(part.tone.color(cx))
                        .child(part.text.clone())
                }),
        )
        .children(after);
    let line = match cell.actions.first().cloned().flatten() {
        // A click on the whole first line runs the action.
        Some(action) => {
            let on_action = on_action.clone();
            let tooltip = cell.tooltip;
            line.id(action.id())
                .aria_label(SharedString::from(cell.label()))
                .test_support()
                .cursor_pointer()
                .rounded(px(4.))
                .hover(|line| line.bg(tokens.fill_hover.hsla()))
                .on_click(move |_, window, cx| on_action(&action, window, cx))
                .when_some(tooltip, |line, tooltip| {
                    line.tooltip(move |window, cx| {
                        gpui_kit::component::tooltip::Tooltip::new(tooltip).build(window, cx)
                    })
                })
                .into_any_element()
        }
        None => line.into_any_element(),
    };
    wrap.child(line).children(cell.sub.as_ref().map(|sub| {
        div()
            .truncate()
            .text_size(px(10.))
            .text_color(sub.tone.color(cx))
            .child(sub.text.clone())
    }))
}
