//! Where everything sits in the chart's canvas, and the painting. The canvas holds the candle
//! pane, the volume pane under it, the price axis on the right and the time axis at the bottom.

use std::ops::Range;

use gpui_kit::*;

use super::axis::{self, grouped, legend_price, price_ticks, step_decimals, time_ticks};
use super::series::Bar;
use super::viewport::Viewport;
use super::volume::{self, Volume};

const PRICE_AXIS_WIDTH: f32 = 60.;
pub const LEVEL_GUTTER: f32 = 22.;

/// Reserve the full precision of small spot prices and room for a grouped
/// six-digit quote. The plot, pointer mapping and legends share this inset.
pub fn price_axis_width(bars: &[Bar]) -> f32 {
    match bars.last() {
        Some(bar) if bar.close.abs() < 1. || bar.close.abs() >= 100_000. => 74.,
        _ => PRICE_AXIS_WIDTH,
    }
}
pub const TIME_AXIS_HEIGHT: f32 = 22.;
/// A candle body's share of its slot.
const BODY_SHARE: f32 = 0.7;
/// klinecharts' grid `dashedValue`.
const GRID_DASH: (f32, f32) = (2., 2.);
/// How far the high and low marks reach from their candle.
const MARK_LENGTH: f32 = 9.;
const FONT_SIZE: f32 = 10.;
/// The web's `priceMark.high.textSize`.
const MARK_TEXT_SIZE: f32 = 10.;
/// The last-price tag's height; the crosshair's price tag is as tall.
pub const PRICE_TAG_HEIGHT: f32 = FONT_SIZE + 5.;

/// How the candles are drawn: the web's `CHART_TYPES`, in its order. Not saved, like the web.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ChartType {
    #[default]
    Candles,
    /// Every body an outline, like klinecharts' `candle_stroke`.
    Hollow,
    Ohlc,
    /// A line through the closes over a fading fill.
    Area,
}

impl ChartType {
    pub const ALL: [Self; 4] = [Self::Candles, Self::Hollow, Self::Ohlc, Self::Area];

    pub fn label(self) -> &'static str {
        match self {
            Self::Candles => "Candles",
            Self::Hollow => "Hollow",
            Self::Ohlc => "OHLC",
            Self::Area => "Area",
        }
    }
}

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
}

impl Layout {
    pub fn new(canvas: Bounds<Pixels>, bars: &[Bar], viewport: &Viewport) -> Self {
        let axis = px(price_axis_width(bars));
        let width = (canvas.size.width - axis).max(px(0.));
        let panes = (canvas.size.height - px(TIME_AXIS_HEIGHT)).max(px(0.));
        let volume_height = (panes * 0.24).min(px(100.));
        let candles = Bounds::new(canvas.origin, size(width, panes - volume_height));
        let volume = Bounds::new(
            point(canvas.origin.x, candles.bottom()),
            size(width, volume_height),
        );
        let price_axis = Bounds::new(point(candles.right(), canvas.origin.y), size(axis, panes));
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
        // Leave room for the OHLC legend and the high/low annotations.
        let span = high - low;
        Self {
            candles,
            volume,
            price_axis,
            time_axis,
            visible,
            low: low - span * 0.1,
            high: high + span * 0.2,
        }
    }

    fn volume_plot(&self) -> Bounds<Pixels> {
        let height = self.volume.size.height;
        Bounds::new(
            point(self.volume.left(), self.volume.top() + height * 0.16),
            size(self.volume.size.width, height * 0.76),
        )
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
    pub averages: [Hsla; 3],
    pub up: Hsla,
    pub down: Hsla,
    pub grid: Hsla,
    pub axis_line: Hsla,
    pub axis_text: Hsla,
    pub crosshair: Hsla,
    /// The area line and the high and low marks: the web's `textSecondary`.
    pub secondary: Hsla,
    /// The last-price tag: the web's `overlayTextColor` on `background`.
    pub tag: Hsla,
    pub tag_text: Hsla,
}

/// Everything one frame paints, owned so the canvas can outlive the render that built it.
pub struct Scene {
    pub volume: Volume,
    pub layout: Layout,
    pub viewport: Viewport,
    pub n: usize,
    /// Candles `layout.visible`, with the one before them first when there is one.
    pub bars: Vec<Bar>,
    /// Local open times of `bars`, for the time axis.
    pub local_times: Vec<i64>,
    pub interval_ms: u64,
    pub chart_type: ChartType,
    pub price_decimals: u32,
    pub last: Option<Bar>,
    pub crosshair: Option<Point<Pixels>>,
    /// The account's lines on the pane, and their colors; lines pinned to an edge are left out.
    pub price_lines: Vec<(Pixels, Hsla)>,
    /// A displaced label's center and the actual price on the axis.
    pub leaders: Vec<(Pixels, Pixels, Hsla)>,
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
                let decimals = step_decimals(step).max(self.price_decimals.min(2) as usize);
                let last_y = self.last.map(|bar| layout.last_tag_y(bar.close));
                for price in ticks {
                    let y = layout.y_of(price);
                    dashed_h(
                        window,
                        layout.candles.origin.x,
                        layout.candles.right(),
                        y,
                        colors.grid,
                        GRID_DASH,
                    );
                    // A partly covered tick looks like a different price.
                    if y < layout.candles.top() + line_height / 2.
                        || y > layout.candles.bottom() - line_height / 2.
                        || last_y.is_some_and(|last| crosshair_covers_last(last, y))
                        || self.crosshair.is_some_and(|at| {
                            layout.candles.contains(&at) && crosshair_covers_last(at.y, y)
                        })
                    {
                        continue;
                    }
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

                // The volume pane's own scale, as klinecharts' VOL pane has.
                let volume_plot = layout.volume_plot();
                if self.volume.max > 0. {
                    let (ticks, _) =
                        price_ticks(0., self.volume.max, volume_plot.size.height.as_f32() * 2.);
                    for volume in ticks.into_iter().filter(|v| *v > 0.) {
                        let y = volume_plot.bottom()
                            - volume_plot.size.height * (volume / self.volume.max) as f32;
                        dashed_h(
                            window,
                            volume_plot.left(),
                            volume_plot.right(),
                            y,
                            colors.grid,
                            GRID_DASH,
                        );
                        let text = label(volume::amount(volume), colors.axis_text, window);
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
                    dashed_v(
                        window,
                        x,
                        layout.candles.origin.y,
                        layout.volume.bottom(),
                        colors.grid,
                        GRID_DASH,
                    );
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
                    if x - width / 2. < layout.time_axis.left() + px(2.)
                        || x + width / 2. > layout.time_axis.right() - px(2.)
                    {
                        continue;
                    }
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
                    colors.axis_line,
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
                self.paint_series(window);
                self.paint_averages(window);
                self.paint_high_low(window, cx);
                for &(label, level, color) in &self.leaders {
                    let axis = layout.candles.right();
                    let mut line = PathBuilder::stroke(px(1.));
                    line.move_to(point(axis - px(LEVEL_GUTTER), label));
                    line.line_to(point(axis - px(2.), level));
                    if let Ok(path) = line.build() {
                        window.paint_path(path, color.opacity(0.7));
                    }
                }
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
                            size(text.width() + px(8.), px(PRICE_TAG_HEIGHT)),
                        );
                        window.paint_quad(fill(tag, colors.tag).corner_radii(px(2.)));
                        text.paint(
                            point(tag.origin.x + px(4.), tag.origin.y + px(0.5)),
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

    /// Volume bars, then the candles as the chart type draws them.
    fn paint_series(&self, window: &mut Window) {
        let layout = &self.layout;
        let colors = self.colors;
        let body = (self.viewport.bar_width * BODY_SHARE).round().max(1.);
        let volume_plot = layout.volume_plot();
        let volume_scale = if self.volume.max > 0. {
            volume_plot.size.height.as_f32() as f64 / self.volume.max
        } else {
            0.
        };
        for (offset, bar) in self.on_screen().iter().enumerate() {
            let center = layout
                .x_of(&self.viewport, self.first() + offset, self.n)
                .round();
            let color = if bar.is_up() { colors.up } else { colors.down };
            let left = center - px(body / 2.).round();
            let height = px((bar.volume * volume_scale) as f32);
            window.paint_quad(fill(
                Bounds::new(
                    point(left, volume_plot.bottom() - height),
                    size(px(body), height),
                ),
                color.opacity(0.5),
            ));
            let (high, low) = (layout.y_of(bar.high), layout.y_of(bar.low));
            let (open, close) = (layout.y_of(bar.open), layout.y_of(bar.close));
            let (top, bottom) = (open.min(close), open.max(close));
            let body_rect =
                Bounds::new(point(left, top), size(px(body), (bottom - top).max(px(1.))));
            let wick = |from: Pixels, to: Pixels| {
                fill(
                    Bounds::new(point(center, from), size(px(1.), (to - from).max(px(1.)))),
                    color,
                )
            };
            match self.chart_type {
                ChartType::Candles => {
                    window.paint_quad(wick(high, low));
                    window.paint_quad(fill(body_rect, color));
                }
                ChartType::Hollow => {
                    if top > high {
                        window.paint_quad(wick(high, top));
                    }
                    if low > bottom {
                        window.paint_quad(wick(bottom, low));
                    }
                    window.paint_quad(outline(body_rect, color, BorderStyle::Solid));
                }
                ChartType::Ohlc => {
                    let tick = px((body / 2.).round().max(1.));
                    window.paint_quad(wick(high, low));
                    window.paint_quad(fill(
                        Bounds::new(point(center - tick, open), size(tick, px(1.))),
                        color,
                    ));
                    window.paint_quad(fill(
                        Bounds::new(point(center + px(1.), close), size(tick, px(1.))),
                        color,
                    ));
                }
                ChartType::Area => {}
            }
        }
        if self.chart_type == ChartType::Area {
            self.paint_area(window);
        }
    }

    /// The web's area: a 2 px line through the closes in `textSecondary`, over a fill fading from
    /// 18% to 2%. Straight segments; the web smooths them.
    fn paint_area(&self, window: &mut Window) {
        let layout = &self.layout;
        let from = self.first() + self.layout.visible.len() - self.bars.len();
        let points: Vec<Point<Pixels>> = self
            .bars
            .iter()
            .enumerate()
            .map(|(k, bar)| {
                point(
                    layout.x_of(&self.viewport, from + k, self.n),
                    layout.y_of(bar.close),
                )
            })
            .collect();
        let (Some(first), Some(last)) = (points.first(), points.last()) else {
            return;
        };
        let mut area = PathBuilder::fill();
        area.move_to(point(first.x, layout.candles.bottom()));
        for at in &points {
            area.line_to(*at);
        }
        area.line_to(point(last.x, layout.candles.bottom()));
        area.close();
        let color = self.colors.secondary;
        if let Ok(path) = area.build() {
            window.paint_path(
                path,
                linear_gradient(
                    180.,
                    linear_color_stop(color.opacity(0.18), 0.),
                    linear_color_stop(color.opacity(0.02), 1.),
                ),
            );
        }
        let mut line = PathBuilder::stroke(px(2.));
        line.move_to(*first);
        for at in &points[1..] {
            line.line_to(*at);
        }
        if let Ok(path) = line.build() {
            window.paint_path(path, color);
        }
    }

    fn paint_averages(&self, window: &mut Window) {
        let plot = self.layout.volume_plot();
        if self.volume.max <= 0. || plot.size.height <= px(0.) {
            return;
        }
        for (ma, color) in self.colors.averages.iter().enumerate() {
            let mut points = self
                .volume
                .points
                .iter()
                .enumerate()
                .filter_map(|(i, values)| {
                    let x = self.layout.x_of(&self.viewport, self.first() + i, self.n);
                    let y =
                        plot.bottom() - plot.size.height * (values[ma]? / self.volume.max) as f32;
                    Some(point(x, y))
                });
            let Some(start) = points.next() else { continue };
            let mut path = PathBuilder::stroke(px(1.));
            path.move_to(start);
            for at in points {
                path.line_to(at);
            }
            if let Ok(line) = path.build() {
                window.paint_path(line, *color);
            }
        }
    }

    /// The web's `priceMark.high` and `.low`: the highest high and lowest low on screen, each
    /// marked with a short line toward the middle of the pane and its price.
    fn paint_high_low(&self, window: &mut Window, cx: &mut App) {
        let layout = &self.layout;
        let on_screen = self.on_screen();
        let extreme = |better: fn(f64, f64) -> bool, value: fn(&Bar) -> f64| {
            on_screen
                .iter()
                .enumerate()
                .reduce(|best, next| {
                    if better(value(next.1), value(best.1)) {
                        next
                    } else {
                        best
                    }
                })
                .map(|(offset, bar)| (self.first() + offset, value(bar)))
        };
        let marks = [
            extreme(|a, b| a > b, |bar| bar.high),
            extreme(|a, b| a < b, |bar| bar.low),
        ];
        let font = window.text_style().font();
        let middle = layout.candles.origin.x
            + layout.candles.size.width * if self.viewport.has_labels { 0.27 } else { 0.5 };
        for (index, price) in marks.into_iter().flatten() {
            let x = layout.x_of(&self.viewport, index, self.n).round();
            let y = layout.y_of(price).round();
            let toward_right = x < middle;
            let end = if toward_right {
                x + px(MARK_LENGTH)
            } else {
                x - px(MARK_LENGTH)
            };
            window.paint_quad(fill(
                Bounds::new(point(x.min(end), y), size(px(MARK_LENGTH), px(1.))),
                self.colors.secondary,
            ));
            let text = legend_price(price, self.price_decimals);
            let run = TextRun {
                len: text.len(),
                font: font.clone(),
                color: self.colors.secondary,
                background_color: None,
                underline: None,
                strikethrough: None,
            };
            let line =
                window
                    .text_system()
                    .shape_line(text.into(), px(MARK_TEXT_SIZE), &[run], None);
            let height = px(MARK_TEXT_SIZE + 4.);
            let left = if toward_right {
                end + px(3.)
            } else {
                end - px(3.) - line.width()
            };
            line.paint(
                point(left, y - height / 2.),
                height,
                TextAlign::Left,
                None,
                window,
                cx,
            )
            .ok();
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

    use super::{Layout, PRICE_AXIS_WIDTH, TIME_AXIS_HEIGHT};
    use crate::chart::series::Bar;
    use crate::chart::series::tests::bar;
    use crate::chart::viewport::Viewport;

    #[test]
    fn wide_prices_also_move_the_crosshair_and_candle_boundary() {
        let canvas = Bounds::new(point(px(0.), px(0.)), size(px(410.), px(270.)));
        for close in [0.00001013, 120_100.5] {
            let bars = [Bar {
                close,
                ..bar(0, close)
            }];
            let layout = Layout::new(canvas, &bars, &Viewport::default());
            assert!(layout.price_axis.size.width >= px(72.));
            assert_eq!(layout.price_axis.right(), canvas.right());
            assert_eq!(layout.volume.right(), layout.price_axis.left());
            assert_eq!(layout.candles.right(), layout.price_axis.left());
            assert_eq!(layout.time_axis.right(), layout.price_axis.left());
        }
    }

    #[test]
    fn panes_split_the_canvas_and_prices_map_both_ways() {
        let canvas = Bounds::new(
            point(px(10.), px(20.)),
            size(px(800. + PRICE_AXIS_WIDTH), px(500. + TIME_AXIS_HEIGHT)),
        );
        let bars: Vec<Bar> = (0..200)
            .map(|i| bar(i * 60_000, 100. + i as f64 * 0.1))
            .collect();
        let layout = Layout::new(canvas, &bars, &Viewport::default());

        assert_eq!(layout.width(), 800.);
        assert_eq!(layout.candles.size.height, px(400.));
        assert_eq!(layout.volume.size.height, px(100.));
        assert_eq!(layout.price_axis.origin.x, px(810.));
        assert_eq!(layout.time_axis.origin.y, px(520.));
        // 80 slots, 8 of them empty right of the latest candle.
        assert_eq!(layout.visible, 128..200);
        assert!(layout.low < 99. + 11. && layout.high > 101. + 19.9);
        let y = layout.y_of(115.);
        assert!((layout.price_at(y) - 115.).abs() < 1e-3);
        assert!(layout.y_of(layout.high) == layout.candles.origin.y);
    }

    #[test]
    fn the_candle_under_the_pointer_is_found_only_over_the_panes() {
        let canvas = Bounds::new(
            point(px(0.), px(0.)),
            size(px(800. + PRICE_AXIS_WIDTH), px(500. + TIME_AXIS_HEIGHT)),
        );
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
