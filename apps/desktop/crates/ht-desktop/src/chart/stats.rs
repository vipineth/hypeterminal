//! Frame timing for the chart, on when `HT_CHART_STATS=<csv path>` is set. Each frame appends
//! `t_ms,work_ms,interval_ms,visible,dragging`: when it painted, the time from the chart's render to the
//! end of its paint, the time since the previous frame's paint, the candles on screen, and
//! whether a drag is panning.

use std::cell::RefCell;
use std::fs::File;
use std::io::{BufWriter, Write as _};
use std::rc::Rc;
use std::time::Instant;

use gpui_kit::{IntoElement, Styled, canvas};

struct Samples {
    out: BufWriter<File>,
    first_paint: Option<Instant>,
    last_paint: Option<Instant>,
}

pub struct FrameStats(Rc<RefCell<Samples>>);

impl FrameStats {
    pub fn from_env() -> Option<Self> {
        let path = std::env::var_os("HT_CHART_STATS")?;
        let mut out = BufWriter::new(File::create(path).ok()?);
        writeln!(out, "t_ms,work_ms,interval_ms,visible,dragging").ok()?;
        Some(Self(Rc::new(RefCell::new(Samples {
            out,
            first_paint: None,
            last_paint: None,
        }))))
    }

    /// An empty element painted after the chart: it closes the frame `started` opened.
    pub fn probe(&self, started: Instant, visible: usize, dragging: bool) -> impl IntoElement {
        let samples = self.0.clone();
        canvas(
            |_, _, _| {},
            move |_, _, _, _| {
                let now = Instant::now();
                let mut samples = samples.borrow_mut();
                let first = *samples.first_paint.get_or_insert(now);
                let interval = samples.last_paint.replace(now).map(|last| ms(now - last));
                let line = format!(
                    "{:.1},{:.3},{},{visible},{}",
                    ms(now - first),
                    ms(now - started),
                    interval.map_or(String::new(), |i| format!("{i:.3}")),
                    u8::from(dragging),
                );
                writeln!(samples.out, "{line}").ok();
                samples.out.flush().ok();
            },
        )
        .absolute()
        .size_0()
    }
}

fn ms(duration: std::time::Duration) -> f64 {
    duration.as_secs_f64() * 1000.
}
