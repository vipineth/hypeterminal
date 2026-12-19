//! Which candles the plot shows and how wide each one is. Anchored to the latest candle, so live
//! candles and older pages arriving never move what the user is looking at.

use std::ops::Range;

pub const MIN_BAR_WIDTH: f32 = 1.;
pub const MAX_BAR_WIDTH: f32 = 50.;
const DEFAULT_BAR_WIDTH: f32 = 10.;
/// Space right of the latest candle, like klinecharts' `offsetRightDistance` (80 px at the default).
const DEFAULT_RIGHT_OFFSET: f32 = 8.;
/// Pan and zoom stop with at least this many candles on screen.
const MIN_VISIBLE: f32 = 5.;
/// Older candles load once fewer than this many are left off the left edge.
const LOAD_OLDER_WITHIN: f32 = 50.;

/// Positions are in pixels from the plot's left edge; `n` is the number of candles held.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Viewport {
    /// Pixels per candle slot.
    pub bar_width: f32,
    /// Candle slots between the latest candle's right edge and the plot's right edge.
    /// Negative once the user pans back far enough that the latest candle is off screen.
    pub right_offset: f32,
    /// Leave the latest candle clear of the account's price labels.
    pub has_labels: bool,
}

impl Default for Viewport {
    fn default() -> Self {
        Self {
            bar_width: DEFAULT_BAR_WIDTH,
            right_offset: DEFAULT_RIGHT_OFFSET,
            has_labels: false,
        }
    }
}

impl Viewport {
    fn right_edge(&self, width: f32) -> f32 {
        if self.has_labels {
            width - (width * 0.55 - 80.).clamp(0., 136.)
        } else {
            width
        }
    }

    /// The x of candle `i`'s center.
    pub fn x_of(&self, i: usize, n: usize, width: f32) -> f32 {
        self.right_edge(width) - (self.right_offset + (n - i) as f32 - 0.5) * self.bar_width
    }

    /// The fractional candle index at `x`; whole numbers are candle centers.
    pub fn index_at(&self, x: f32, n: usize, width: f32) -> f32 {
        self.right_offset + n as f32 - 0.5 - (self.right_edge(width) - x) / self.bar_width
    }

    /// The candle whose slot holds `x`, if there is one.
    pub fn candle_at(&self, x: f32, n: usize, width: f32) -> Option<usize> {
        let i = self.index_at(x, n, width).round();
        (i >= 0. && i < n as f32).then_some(i as usize)
    }

    /// Candles at least partly on screen.
    pub fn visible(&self, n: usize, width: f32) -> Range<usize> {
        let first = self.index_at(0., n, width).round().max(0.) as usize;
        let last = (self.index_at(width, n, width).round() + 1.).clamp(0., n as f32) as usize;
        first.min(last)..last
    }

    /// The latest candle is on screen, so new candles scroll into view.
    pub fn follows_latest(&self) -> bool {
        self.right_offset >= 0.
    }

    /// A drag or scroll by `dx` pixels: positive moves the candles right, toward older ones.
    pub fn pan(&mut self, dx: f32, n: usize, width: f32) {
        self.right_offset -= dx / self.bar_width;
        self.clamp(n, width);
    }

    /// Scales candle width by `factor`, keeping the candle under `anchor_x` where it is.
    pub fn zoom(&mut self, factor: f32, anchor_x: f32, n: usize, width: f32) {
        let anchor = self.index_at(anchor_x, n, width);
        self.bar_width = (self.bar_width * factor).clamp(MIN_BAR_WIDTH, MAX_BAR_WIDTH);
        self.right_offset =
            anchor - n as f32 + 0.5 + (self.right_edge(width) - anchor_x) / self.bar_width;
        self.clamp(n, width);
    }

    /// Where keyboard zoom holds still: the latest candle while it is on screen, else the middle.
    pub fn zoom_anchor(&self, n: usize, width: f32) -> f32 {
        if self.follows_latest() && n > 0 {
            self.x_of(n - 1, n, width)
        } else {
            width / 2.
        }
    }

    /// A candle was appended. The view follows it unless the user panned away, in which case
    /// it holds still (klinecharts: `lastBarRightSideDiffBarCount < 0`).
    pub fn appended(&mut self) {
        if !self.follows_latest() {
            self.right_offset -= 1.;
        }
    }

    pub fn back_to_latest(&mut self) {
        self.right_offset = DEFAULT_RIGHT_OFFSET;
    }

    /// The left edge is close enough to the oldest candle held that the next page should load.
    pub fn wants_older(&self, n: usize, width: f32) -> bool {
        n > 0 && self.index_at(0., n, width) < LOAD_OLDER_WITHIN
    }

    fn clamp(&mut self, n: usize, width: f32) {
        let on_screen = self.right_edge(width) / self.bar_width;
        let max = on_screen - MIN_VISIBLE;
        let min = -(n as f32 - MIN_VISIBLE);
        self.right_offset = self.right_offset.clamp(min.min(max), max.max(0.));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const W: f32 = 800.;

    fn at(bar_width: f32, right_offset: f32) -> Viewport {
        Viewport {
            bar_width,
            right_offset,
            has_labels: false,
        }
    }

    #[test]
    fn chart_labels_make_room_without_breaking_zoom_or_hover() {
        let mut view = Viewport {
            has_labels: true,
            ..Viewport::default()
        };
        let latest = view.x_of(99, 100, W);
        assert!(W - latest >= 190.);
        assert_eq!(view.candle_at(latest, 100, W), Some(99));
        view.zoom(1.25, latest, 100, W);
        assert!((view.x_of(99, 100, W) - latest).abs() < 1e-3);
        assert_eq!(view.visible(100, W).end, 100);
    }

    #[test]
    fn positions_and_indices_invert() {
        let view = at(10., 2.);
        // The latest of 100 candles sits 2 slots in from the right edge.
        assert_eq!(view.x_of(99, 100, W), W - 25.);
        assert_eq!(view.index_at(W - 25., 100, W), 99.);
        assert_eq!(view.candle_at(W - 21., 100, W), Some(99));
        assert_eq!(view.candle_at(W - 5., 100, W), None, "right of the latest");
        assert_eq!(view.candle_at(W - 29., 100, W), Some(99));
        assert_eq!(view.candle_at(W - 31., 100, W), Some(98));
    }

    #[test]
    fn the_visible_range_covers_the_plot() {
        let view = at(10., 2.);
        // 80 slots wide, 2 of them empty: candles 22..100.
        assert_eq!(view.visible(100, W), 22..100);
        assert_eq!(view.visible(10, W), 0..10, "fewer candles than slots");
        assert_eq!(view.visible(0, W), 0..0);
    }

    #[test]
    fn panning_moves_by_whole_pixels_and_stops_at_the_ends() {
        let mut view = at(10., 2.);
        view.pan(100., 1000, W);
        assert_eq!(view.right_offset, -8.);
        assert!(!view.follows_latest());

        view.pan(1e6, 1000, W);
        assert_eq!(
            view.right_offset, -995.,
            "the oldest 5 candles stay on screen"
        );
        assert_eq!(view.visible(1000, W).start, 0);

        view.pan(-1e6, 1000, W);
        assert_eq!(
            view.right_offset, 75.,
            "the latest 5 candles stay on screen"
        );
    }

    #[test]
    fn zoom_holds_the_anchor_and_clamps_width() {
        let mut view = at(10., 2.);
        let anchor = view.index_at(300., 1000, W);
        view.zoom(2., 300., 1000, W);
        assert_eq!(view.bar_width, 20.);
        assert!((view.index_at(300., 1000, W) - anchor).abs() < 1e-3);

        view.zoom(100., 300., 1000, W);
        assert_eq!(view.bar_width, MAX_BAR_WIDTH);
        view.zoom(1e-6, 300., 1000, W);
        assert_eq!(view.bar_width, MIN_BAR_WIDTH);
    }

    #[test]
    fn keyboard_zoom_keeps_the_latest_candle_in_place() {
        let mut view = at(10., 2.);
        let anchor = view.zoom_anchor(1000, W);
        let before = view.x_of(999, 1000, W);
        view.zoom(1.25, anchor, 1000, W);
        assert!((view.x_of(999, 1000, W) - before).abs() < 1e-3);
        assert!(view.follows_latest());
    }

    #[test]
    fn new_candles_scroll_in_unless_panned_away() {
        let mut following = at(10., 2.);
        following.appended();
        assert_eq!(
            following.right_offset, 2.,
            "the view moves with the new candle"
        );

        let mut panned = at(10., -30.);
        let first = panned.visible(1000, W);
        panned.appended();
        assert_eq!(
            panned.visible(1001, W),
            first,
            "the same candles stay on screen"
        );

        panned.back_to_latest();
        assert!(panned.follows_latest());
    }

    #[test]
    fn older_pages_load_near_the_left_edge() {
        let view = at(10., 2.);
        assert!(!view.wants_older(1000, W));
        assert!(view.wants_older(100, W));
        assert!(!view.wants_older(0, W));
    }
}
