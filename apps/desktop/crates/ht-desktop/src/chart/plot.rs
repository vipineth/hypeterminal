//! Where everything sits in the chart's canvas, and the painting. The canvas holds the candle
//! pane, the volume pane under it, the price axis on the right and the time axis at the bottom.

use std::ops::Range;

use gpui_kit::*;

use super::axis::{self, grouped, legend_price, price_ticks, step_decimals, time_ticks};
use super::series::Bar;
use super::viewport::Viewport;

pub const PRICE_AXIS_WIDTH: f32 = 72.;
pub const TIME_AXIS_HEIGHT: f32 = 24.;
/// The volume pane's share of the height above the time axis.
const VOLUME_SHARE: f32 = 0.2;
/// Empty space above the highest and below the lowest price on screen.
const PRICE_PADDING: f64 = 0.08;
/// A candle body's share of its slot.
const BODY_SHARE: f32 = 0.7;
const FONT_SIZE: f32 = 11.;
/// The last-price tag's height; the crosshair's price tag is as tall.
pub const PRICE_TAG_HEIGHT: f32 = FONT_SIZE + 8.;

/// The canvas split into panes, and the price range of the candles on screen.
#[derive(Debug, Clone, PartialEq)]
pub struct Layout {
    pub candles: Bounds<Pixels>,
    pub volume: Bounds<Pixels>,
    pub price_axis: Bounds<Pixels>,
    pub time_axis: Bounds<Pixels>,
    pub visible: Range<usize>,
    pub low: f64,
    pub high: f64,
    pub max_volume: f64,
}

impl Layout {
    pub fn new(canvas: Bounds<Pixels>, bars: &[Bar], viewport: &Viewport) -> Self {
        let width = (canvas.size.width - px(PRICE_AXIS_WIDTH)).max(px(0.));
        let panes = (canvas.size.height - px(TIME_AXIS_HEIGHT)).max(px(0.));
        let volume_height = panes * VOLUME_SHARE;
        let candles = Bounds::new(canvas.origin, size(width, panes - volume_height));
        let volume = Bounds::new(
            point(canvas.origin.x, candles.bottom()),
            size(width, volume_height),
        );
        let price_axis = Bounds::new(
            point(candles.right(), canvas.origin.y),
            size(px(PRICE_AXIS_WIDTH), panes),
        );
        let time_axis = Bounds::new(
            point(canvas.origin.x, volume.bottom()),
            size(width, px(TIME_AXIS_HEIGHT)),
        );
        let visible = viewport.visible(bars.len(), width.as_f32());
        let on_screen = &bars[visible.clone()];
        let (mut low, mut high) = on_screen
            .iter()
            .fold((f64::MAX, f64::MIN), |(lo, hi), bar| {
                (lo.min(bar.low), hi.max(bar.high))
            });
        if on_screen.is_empty() {
            (low, high) = (0., 1.);
        }
        if high - low <= f64::EPSILON * high.abs() {
            let pad = (high.abs() * 0.01).max(1e-9);
            (low, high) = (low - pad, high + pad);
        }
        let pad = (high - low) * PRICE_PADDING;
        let max_volume = on_screen.iter().map(|bar| bar.volume).fold(0., f64::max);
        Self {
            candles,
            volume,
            price_axis,
            time_axis,
            visible,
            low: low - pad,
            high: high + pad,
            max_volume,
        }
    }

    pub fn width(&self) -> f32 {
        self.candles.size.width.as_f32()
    }

    pub fn y_of(&self, price: f64) -> Pixels {
        let share = (self.high - price) / (self.high - self.low);
        self.candles.origin.y + self.candles.size.height * share as f32
    }

    pub fn price_at(&self, y: Pixels) -> f64 {
        let share = ((y - self.candles.origin.y) / self.candles.size.height) as f64;
        self.high - share * (self.high - self.low)
    }

    /// The last-price tag's center: at `close`, kept whole on the candle pane while the price is
    /// off it. `max` then `min`: a pane shorter than the tag has top + edge > bottom - edge.
    pub fn last_tag_y(&self, close: f64) -> Pixels {
        let edge = px(PRICE_TAG_HEIGHT / 2.);
        self.y_of(close)
            .max(self.candles.top() + edge)
            .min(self.candles.bottom() - edge)
    }

    pub fn x_of(&self, viewport: &Viewport, index: usize, n: usize) -> Pixels {
        self.candles.origin.x + px(viewport.x_of(index, n, self.width()))
    }

    /// The candle under a window position, if the position is over the candle or volume pane.
    pub fn candle_at(
        &self,
        viewport: &Viewport,
        position: Point<Pixels>,
        n: usize,
    ) -> Option<usize> {
        let panes = self.candles.union(&self.volume);
        if !panes.contains(&position) {
            return None;
        }
        viewport.candle_at(
            (position.x - self.candles.origin.x).as_f32(),
            n,
            self.width(),
        )
    }
}

#[derive(Debug, Clone, Copy)]
pub struct Colors {
    pub up: Hsla,
    pub down: Hsla,
    pub grid: Hsla,
    pub axis_line: Hsla,
    pub axis_text: Hsla,
    pub crosshair: Hsla,
    /// The last-price tag: the web's `overlayTextColor` on `background`.
    pub tag: Hsla,
    pub tag_text: Hsla,
}

/// Everything one frame paints, owned so the canvas can outlive the render that built it.
pub struct Scene {
    pub layout: Layout,
    pub viewport: Viewport,
    pub n: usize,
    /// Candles `layout.visible`, with the one before them first when there is one.
    pub bars: Vec<Bar>,
    /// Local open times of `bars`, for the time axis.
    pub local_times: Vec<i64>,
    pub interval_ms: u64,
    pub price_decimals: u32,
    pub last: Option<Bar>,
    pub crosshair: Option<Point<Pixels>>,
    /// The account's lines on the pane, and their colors; lines pinned to an edge are left out.
    pub price_lines: Vec<(Pixels, Hsla)>,
    pub colors: Colors,
}

/// Whether the crosshair's price tag, centered at `crosshair_y`, covers the last-price tag at
/// `last_y`. The covered tag is not painted, so the two never show half over each other.
pub fn crosshair_covers_last(crosshair_y: Pixels, last_y: Pixels) -> bool {
    (crosshair_y - last_y).abs() < px(PRICE_TAG_HEIGHT)
}

impl Scene {
    fn first(&self) -> usize {
        self.layout.visible.start
    }

    /// `bars` without the one before the visible range.
    fn on_screen(&self) -> &[Bar] {
        let skip = self.bars.len() - self.layout.visible.len();
        &self.bars[skip..]
    }

    pub fn paint(&self, window: &mut Window, cx: &mut App) {
        let layout = &self.layout;
        let colors = self.colors;
        let font = window.text_style().font();
        let label = |text: String, color: Hsla, window: &mut Window| {
            let run = TextRun {
                len: text.len(),
                font: font.clone(),
                color,
                background_color: None,
                underline: None,
                strikethrough: None,
            };
            window
                .text_system()
                .shape_line(text.into(), px(FONT_SIZE), &[run], None)
        };
        let line_height = px(FONT_SIZE + 4.);

        window.with_content_mask(
            Some(ContentMask {
                bounds: layout
                    .candles
                    .union(&layout.price_axis)
                    .union(&layout.time_axis),
            }),
            |window| {
                // Grid and price labels.
                let (ticks, step) =
                    price_ticks(layout.low, layout.high, layout.candles.size.height.as_f32());
                let decimals = step_decimals(step);
                for price in ticks {
                    let y = layout.y_of(price);
                    window.paint_quad(fill(
                        Bounds::new(
                            point(layout.candles.origin.x, y),
                            size(layout.candles.size.width, px(1.)),
                        ),
                        colors.grid,
                    ));
                    let text = label(grouped(price, decimals), colors.axis_text, window);
                    text.paint(
                        point(layout.price_axis.origin.x + px(6.), y - line_height / 2.),
                        line_height,
                        TextAlign::Left,
                        None,
                        window,
                        cx,
                    )
                    .ok();
                }

                // Time labels and vertical grid.
                let ticks = time_ticks(
                    &self.local_times,
                    self.first(),
                    self.viewport.bar_width,
                    self.interval_ms,
                );
                let skip = self.local_times.len() - self.layout.visible.len();
                for index in ticks {
                    let x = layout.x_of(&self.viewport, index, self.n);
                    window.paint_quad(fill(
                        Bounds::new(
                            point(x, layout.candles.origin.y),
                            size(px(1.), layout.volume.bottom() - layout.candles.origin.y),
                        ),
                        colors.grid,
                    ));
                    let at = index - self.first() + skip;
                    let text = label(
                        axis::axis_time(
                            self.local_times[at],
                            self.local_times[at - 1],
                            self.interval_ms,
                        ),
                        colors.axis_text,
                        window,
                    );
                    let width = text.width();
                    text.paint(
                        point(x - width / 2., layout.time_axis.origin.y + px(5.)),
                        line_height,
                        TextAlign::Left,
                        None,
                        window,
                        cx,
                    )
                    .ok();
                }

                // Axis lines.
                window.paint_quad(fill(
                    Bounds::new(
                        layout.price_axis.origin,
                        size(px(1.), layout.price_axis.size.height),
                    ),
                    colors.axis_line,
                ));
                window.paint_quad(fill(
                    Bounds::new(
                        layout.time_axis.origin,
                        size(layout.time_axis.size.width, px(1.)),
                    ),
                    colors.axis_line,
                ));
                window.paint_quad(fill(
                    Bounds::new(layout.volume.origin, size(layout.volume.size.width, px(1.))),
                    colors.grid,
                ));
            },
        );

        window.with_content_mask(
            Some(ContentMask {
                bounds: layout.candles.union(&layout.volume),
            }),
            |window| {
                for (y, color) in &self.price_lines {
                    dashed_h(
                        window,
                        layout.candles.origin.x,
                        layout.candles.right(),
                        *y,
                        *color,
                        (4., 3.),
                    );
                }
                self.paint_candles(window);
            },
        );

        // The last price stays on the candle pane's edge while it is off the price range on screen.
        let candle_rows = Bounds::new(
            layout.candles.origin,
            size(
                layout.candles.size.width + layout.price_axis.size.width,
                layout.candles.size.height,
            ),
        );
        window.with_content_mask(
            Some(ContentMask {
                bounds: candle_rows,
            }),
            |window| {
                let covered = |y| {
                    self.crosshair.is_some_and(|at| {
                        layout.candles.contains(&at) && crosshair_covers_last(at.y, y)
                    })
                };
                if let Some(last) = self.last {
                    let y = layout.last_tag_y(last.close);
                    dashed_h(
                        window,
                        layout.candles.origin.x,
                        layout.candles.right(),
                        y,
                        colors.tag,
                        (4., 4.),
                    );
                    if !covered(y) {
                        let text = label(
                            legend_price(last.close, self.price_decimals),
                            colors.tag_text,
                            window,
                        );
                        let tag = Bounds::new(
                            point(
                                layout.price_axis.origin.x + px(1.),
                                y - px(PRICE_TAG_HEIGHT / 2.),
                            ),
                            size(text.width() + px(10.), px(PRICE_TAG_HEIGHT)),
                        );
                        window.paint_quad(fill(tag, colors.tag).corner_radii(px(2.)));
                        text.paint(
                            point(tag.origin.x + px(5.), tag.origin.y + px(2.)),
                            line_height,
                            TextAlign::Left,
                            None,
                            window,
                            cx,
                        )
                        .ok();
                    }
                }
            },
        );

        if let Some(at) = self.crosshair {
            window.with_content_mask(
                Some(ContentMask {
                    bounds: layout.candles.union(&layout.volume),
                }),
                |window| {
                    let x = self
                        .layout
                        .candle_at(&self.viewport, at, self.n)
                        .map_or(at.x, |i| layout.x_of(&self.viewport, i, self.n));
                    dashed_v(
                        window,
                        x,
                        layout.candles.origin.y,
                        layout.volume.bottom(),
                        colors.crosshair,
                        (4., 2.),
                    );
                    if layout.candles.contains(&at) {
                        dashed_h(
                            window,
                            layout.candles.origin.x,
                            layout.candles.right(),
                            at.y,
                            colors.crosshair,
                            (4., 2.),
                        );
                    }
                },
            );
        }
    }

    fn paint_candles(&self, window: &mut Window) {
        let layout = &self.layout;
        let colors = self.colors;
        let bar_width = self.viewport.bar_width;
        let body = (bar_width * BODY_SHARE).round().max(1.);
        let volume_scale = if layout.max_volume > 0. {
            layout.volume.size.height.as_f32() as f64 / layout.max_volume
        } else {
            0.
        };
        let up_volume = colors.up.opacity(0.5);
        let down_volume = colors.down.opacity(0.5);
        for (offset, bar) in self.on_screen().iter().enumerate() {
            let center = layout
                .x_of(&self.viewport, self.first() + offset, self.n)
                .round();
            let (color, volume_color) = if bar.is_up() {
                (colors.up, up_volume)
            } else {
                (colors.down, down_volume)
            };
            let left = center - px(body / 2.).round();
            let height = px((bar.volume * volume_scale) as f32);
            window.paint_quad(fill(
                Bounds::new(
                    point(left, layout.volume.bottom() - height),
                    size(px(body), height),
                ),
                volume_color,
            ));
            let high = layout.y_of(bar.high);
            let low = layout.y_of(bar.low);
            window.paint_quad(fill(
                Bounds::new(point(center, high), size(px(1.), (low - high).max(px(1.)))),
                color,
            ));
            let open = layout.y_of(bar.open);
            let close = layout.y_of(bar.close);
            let top = open.min(close);
            window.paint_quad(fill(
                Bounds::new(
                    point(left, top),
                    size(px(body), (open.max(close) - top).max(px(1.))),
                ),
                color,
            ));
        }
    }
}

/// A dashed line: `(dash, gap)` like the web's `dashedValue`.
fn dashed_h(
    window: &mut Window,
    from: Pixels,
    to: Pixels,
    y: Pixels,
    color: Hsla,
    (dash, gap): (f32, f32),
) {
    let mut x = from;
    while x < to {
        window.paint_quad(fill(
            Bounds::new(point(x, y), size(px(dash).min(to - x), px(1.))),
            color,
        ));
        x += px(dash + gap);
    }
}

fn dashed_v(
    window: &mut Window,
    x: Pixels,
    from: Pixels,
    to: Pixels,
    color: Hsla,
    (dash, gap): (f32, f32),
) {
    let mut y = from;
    while y < to {
        window.paint_quad(fill(
            Bounds::new(point(x, y), size(px(1.), px(dash).min(to - y))),
            color,
        ));
        y += px(dash + gap);
    }
}

#[cfg(test)]
mod tests {
    use gpui_kit::{Bounds, point, px, size};

    use super::Layout;
    use crate::chart::series::Bar;
    use crate::chart::series::tests::bar;
    use crate::chart::viewport::Viewport;

    #[test]
    fn panes_split_the_canvas_and_prices_map_both_ways() {
        let canvas = Bounds::new(point(px(10.), px(20.)), size(px(872.), px(524.)));
        let bars: Vec<Bar> = (0..200)
            .map(|i| bar(i * 60_000, 100. + i as f64 * 0.1))
            .collect();
        let layout = Layout::new(canvas, &bars, &Viewport::default());

        assert_eq!(layout.width(), 800.);
        assert_eq!(layout.candles.size.height, px(400.));
        assert_eq!(layout.volume.size.height, px(100.));
        assert_eq!(layout.price_axis.origin.x, px(810.));
        assert_eq!(layout.time_axis.origin.y, px(520.));
        // 100 slots, 10 of them empty right of the latest candle.
        assert_eq!(layout.visible, 110..200);
        assert!(layout.low < 99. + 11. && layout.high > 101. + 19.9);
        let y = layout.y_of(115.);
        assert!((layout.price_at(y) - 115.).abs() < 1e-3);
        assert!(layout.y_of(layout.high) == layout.candles.origin.y);
    }

    #[test]
    fn the_candle_under_the_pointer_is_found_only_over_the_panes() {
        let canvas = Bounds::new(point(px(0.), px(0.)), size(px(872.), px(524.)));
        let bars: Vec<Bar> = (0..200).map(|i| bar(i * 60_000, 100.)).collect();
        let view = Viewport::default();
        let layout = Layout::new(canvas, &bars, &view);
        let latest = layout.x_of(&view, 199, 200);
        assert_eq!(
            layout.candle_at(&view, point(latest, px(100.)), 200),
            Some(199)
        );
        assert_eq!(
            layout.candle_at(&view, point(latest, px(450.)), 200),
            Some(199),
            "volume pane"
        );
        assert_eq!(
            layout.candle_at(&view, point(latest, px(510.)), 200),
            None,
            "time axis"
        );
        assert_eq!(
            layout.candle_at(&view, point(px(830.), px(100.)), 200),
            None,
            "price axis"
        );
    }
}
