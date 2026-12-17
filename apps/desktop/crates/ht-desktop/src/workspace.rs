//! Keep GPUI's splitter, focus, zoom and tab drag behavior, with the terminal's compact tabs.

use std::rc::Rc;
use std::sync::Arc;

use gpui_kit::base::ResizeHandleContext;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::dock::{
    BasePanelView, DockArea, DockAreaRenderer, DockPlacement, DockSkin, DragPanel, DropIndicator,
    PaneNode, PaneRef, PanelHandle, TabGroupContext, TabGroupRenderer,
};
use gpui_kit::component::tab::{Tab, TabBar};
use gpui_kit::component::{ActiveTheme as _, Sizable as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use crate::{icons, theme};

/// The dock scales both children proportionally on resize. Keep the user's
/// preferred split separate from any temporary constraint in a narrow window.
#[derive(Clone, Copy)]
struct Split {
    share: f32,
    default_limit: Option<Pixels>,
    sizes: [Pixels; 2],
}

impl Split {
    fn new(share: f32, limit: f32) -> Self {
        Self {
            share,
            default_limit: Some(px(limit)),
            sizes: [px(0.); 2],
        }
    }

    fn fit(&mut self, total: Pixels, minimum: f32, maximum: f32) {
        let second = (total * self.share)
            .round()
            .max(px(minimum))
            .min(self.default_limit.unwrap_or(total))
            .min(px(maximum))
            .min(total);
        self.sizes = [total - second, second];
    }

    fn read_drag(&mut self, node: &PaneNode) {
        if let PaneRef::Split {
            sizes: [Some(first), Some(second)],
            ..
        } = node.kind()
            && [*first, *second] != self.sizes
            && *first + *second > px(0.)
        {
            self.share = *second / (*first + *second);
            self.default_limit = None;
        }
    }
}

pub struct TradingSizes {
    ticket: Split,
    account: Split,
    depth: Split,
    viewport: Size<Pixels>,
    testnet: bool,
}

impl TradingSizes {
    pub fn new(viewport: Size<Pixels>, testnet: bool) -> Self {
        let mut sizes = Self {
            ticket: Split::new(0.23, 420.),
            account: Split::new(0.275, 300.),
            depth: Split::new(0.24, 380.),
            viewport,
            testnet,
        };
        sizes.fit(viewport);
        sizes
    }

    fn fit(&mut self, viewport: Size<Pixels>) {
        self.viewport = viewport;
        let height = (viewport.height - px(if self.testnet { 178. } else { 150. })).max(px(0.));
        self.ticket.fit(
            viewport.width,
            300.,
            (viewport.width.as_f32() - 660.).max(300.),
        );
        self.account
            .fit(height, 150., (height.as_f32() - 270.).max(150.));
        let analysis = self.ticket.sizes[0];
        self.depth
            .fit(analysis, 248., (analysis.as_f32() - 412.).max(248.));
    }

    pub fn splits(&self) -> [[Pixels; 2]; 3] {
        [self.ticket.sizes, self.account.sizes, self.depth.sizes]
    }

    pub fn resize(&mut self, dock: &Entity<DockArea>, window: &mut Window, cx: &mut App) {
        let viewport = window.viewport_size();
        if self.viewport == viewport {
            return;
        }
        let Some(tree) = dock.read(cx).layout(DockPlacement::Center) else {
            return;
        };
        let root = tree.root();
        // A rearranged workspace belongs to the user. Only constrain the
        // original horizontal / vertical / horizontal trading split.
        let PaneRef::Split {
            axis: Axis::Horizontal,
            children: [left, _],
            ..
        } = root.kind()
        else {
            return;
        };
        let PaneRef::Split {
            axis: Axis::Vertical,
            children: [upper, _],
            ..
        } = left.kind()
        else {
            return;
        };
        let PaneRef::Split {
            axis: Axis::Horizontal,
            children: [_, _],
            ..
        } = upper.kind()
        else {
            return;
        };
        self.ticket.read_drag(root);
        self.account.read_drag(left);
        self.depth.read_drag(upper);
        let ids = [root.id(), left.id(), upper.id()];
        self.fit(viewport);
        dock.update(cx, |area, cx| {
            for (node, sizes) in ids.into_iter().zip(self.splits()) {
                area.set_split_sizes(node, sizes.to_vec(), window, cx);
            }
        });
    }
}

pub fn dock(window: &mut Window, cx: &mut App) -> Entity<DockArea> {
    cx.new(|cx| {
        let skin = DockSkin::new(cx);
        DockArea::new("trading", None, window, cx).with_renderer(Rc::new(Workspace(skin)))
    })
}

struct Workspace(Rc<DockSkin>);

impl DockAreaRenderer for Workspace {
    fn tab_group_renderer(&self) -> Rc<dyn TabGroupRenderer> {
        Rc::new(TerminalTabs(self.0.tab_group_renderer()))
    }

    fn render_split_handle(
        &self,
        handle: &ResizeHandleContext,
        window: &mut Window,
        cx: &mut App,
    ) -> Option<AnyElement> {
        self.0.render_split_handle(handle, window, cx)
    }
}

struct TerminalTabs(Rc<dyn TabGroupRenderer>);

fn title(panel: &Arc<dyn BasePanelView>, window: &mut Window, cx: &mut App) -> AnyElement {
    match PanelHandle::of(panel) {
        Some(handle) => handle.title(window, cx),
        None => panel.panel_name(cx).into_any_element(),
    }
}

struct Preview(Arc<dyn BasePanelView>);

impl Render for Preview {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .text_xs()
            .px_3()
            .py_2()
            .rounded(cx.theme().radius)
            .bg(cx.theme().popover)
            .shadow_md()
            .child(title(&self.0, window, cx))
    }
}

fn zoom_button(group: &TabGroupContext, name: &str, cx: &App) -> Button {
    let zoomed = group.is_zoomed();
    let zoom = group.clone();
    let label = if zoomed {
        "Restore panel"
    } else {
        "Expand panel"
    };
    let color = cx.theme().muted_foreground.opacity(0.8);
    Button::new(SharedString::from(format!("zoom-{name}")))
        .ghost()
        .xsmall()
        .size(px(28.))
        .accessibility_label(label)
        .tooltip(label)
        .on_click(move |_, window, cx| zoom.toggle_zoom(window, cx))
        .child(if zoomed {
            icons::arrows_in_simple(14., color)
        } else {
            icons::arrows_out_simple(14., color)
        })
}

impl TabGroupRenderer for TerminalTabs {
    fn frame(&self, group: &TabGroupContext, window: &mut Window, cx: &mut App) -> Stateful<Div> {
        self.0.frame(group, window, cx).bg(theme::surface(cx))
    }

    fn render_tab_bar(
        &self,
        group: &TabGroupContext,
        window: &mut Window,
        cx: &mut App,
    ) -> AnyElement {
        let Some(active) = group.active_panel() else {
            return Empty.into_any_element();
        };
        let name = active.panel_name(cx);
        if group.panels().len() == 1 && matches!(name, "chart" | "order-entry") {
            return Empty.into_any_element();
        }
        let book = matches!(name, "order-book" | "trades");
        let compact = window.viewport_size().width < px(1080.);
        let tabs = group
            .panels()
            .iter()
            .enumerate()
            .map(|(ix, panel)| {
                let drag = group
                    .is_draggable()
                    .then(|| group.drag_panel(ix, cx))
                    .flatten();
                let name = panel.panel_name(cx);
                let color = if group.active_ix() == ix {
                    cx.theme().foreground
                } else {
                    cx.theme().muted_foreground
                };
                let mut label = h_flex()
                    .gap_1p5()
                    .px(px(if compact { 0. } else { 8. }))
                    .text_color(color)
                    .text_size(px(if compact { 11. } else { 12. }))
                    .font_weight(FontWeight::NORMAL);
                label = match name {
                    "order-book" => label.child(icons::book_bookmark(14., color)),
                    "trades" => label.child(icons::list_bullets(14., color)),
                    _ => label,
                };
                Tab::new()
                    .child(label.child(title(panel, window, cx)))
                    .when_some(drag, |tab, drag| {
                        let panel = panel.clone();
                        tab.on_drag(drag, move |drag, offset, _, cx| {
                            cx.stop_propagation();
                            drag.set_drag_offset(offset);
                            cx.new(|_| Preview(panel.clone()))
                        })
                    })
                    .when(group.is_droppable(), |tab| {
                        let group = group.clone();
                        tab.drag_over::<DragPanel>(|style, _, _, cx| {
                            style.border_l_2().border_color(cx.theme().primary)
                        })
                        .on_drop(move |drag: &DragPanel, window, cx| {
                            group.drop_panel(drag.clone(), Some(ix), true, window, cx);
                        })
                    })
            })
            .collect::<Vec<_>>();
        let select = group.clone();
        let expand = zoom_button(group, name, cx);
        h_flex()
            .flex_none()
            .items_end()
            .h(px(if book { 33. } else { 39. }))
            .when(!book, |bar| bar.px_2())
            .child(
                TabBar::new("terminal-tabs")
                    .underline()
                    .small()
                    .menu(false)
                    .w_full()
                    .selected_index(group.active_ix())
                    .children(tabs)
                    .suffix(expand)
                    .on_click(move |ix, window, cx| select.select_tab(*ix, window, cx)),
            )
            .into_any_element()
    }

    fn render_active_panel(
        &self,
        panel: AnyView,
        group: &TabGroupContext,
        window: &mut Window,
        cx: &mut App,
    ) -> AnyElement {
        let content = self.0.render_active_panel(panel, group, window, cx);
        if group.panels().len() != 1
            || group.panels()[0].panel_name(cx) != "chart"
            || group.is_collapsed()
        {
            return content;
        }
        // Use the chart's existing toolbar instead of adding a second title bar.
        let drag = group
            .is_draggable()
            .then(|| group.drag_panel(0, cx))
            .flatten();
        let chart = group.panels()[0].clone();
        v_flex()
            .flex_1()
            .min_h_0()
            .relative()
            .child(content)
            .when_some(drag, |surface, drag| {
                surface.child(
                    div()
                        .id("chart-grip")
                        .absolute()
                        .top_0()
                        .h(px(32.))
                        .left(px(285.))
                        .right(px(34.))
                        .cursor(CursorStyle::OpenHand)
                        .on_drag(drag, move |drag, offset, _, cx| {
                            cx.stop_propagation();
                            drag.set_drag_offset(offset);
                            cx.new(|_| Preview(chart.clone()))
                        }),
                )
            })
            .child(
                div()
                    .absolute()
                    .top(px(2.))
                    .right(px(3.))
                    .child(zoom_button(group, "chart", cx)),
            )
            .into_any_element()
    }

    fn render_drop_indicator(
        &self,
        indicator: DropIndicator,
        window: &mut Window,
        cx: &mut App,
    ) -> Option<AnyElement> {
        self.0.render_drop_indicator(indicator, window, cx)
    }
}
