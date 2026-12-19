//! Phosphor glyphs shared with the web app. Market logos use the market model's icon URL.

use std::sync::{Arc, LazyLock};
use std::time::Duration;

use gpui_kit::component::ActiveTheme as _;
use gpui_kit::*;
use ht_core::market::{Market, TOKEN_ICON_BASE_URL};

use crate::hl::Hyperliquid;

macro_rules! glyphs {
    ($($name:ident => $asset:literal),+ $(,)?) => {
        $(pub fn $name(size: f32, color: Hsla) -> Svg {
            svg().data(include_bytes!(concat!("../assets/", $asset, ".svg")))
                .size(px(size)).flex_none().text_color(color)
        })+
    };
}

glyphs!(
    terminal => "Terminal", wallet => "Wallet", wifi_high => "WifiHigh",
    book_bookmark => "BookBookmark", list_bullets => "ListBullets",
    pencil_simple => "PencilSimple", fire => "Fire", arrows_down_up => "ArrowsDownUp",
    caret_down => "CaretDown", github_logo => "GithubLogo", arrow_square_out => "ArrowSquareOut",
    magnifying_glass => "MagnifyingGlass", arrows_out_simple => "ArrowsOutSimple",
    arrows_in_simple => "ArrowsInSimple", eye => "Eye", sun => "Sun", moon => "Moon",
    gear_six => "GearSix",
    crosshair => "Crosshair",
    arrows_left_right => "ArrowsLeftRight",
);

struct Logo;

impl Asset for Logo {
    type Source = SharedString;
    type Output = Option<Arc<RenderImage>>;

    fn load(
        url: SharedString,
        cx: &mut App,
    ) -> impl Future<Output = Self::Output> + Send + 'static {
        let runtime = cx.try_global::<Hyperliquid>().map(|hl| hl.runtime.clone());
        let renderer = cx.svg_renderer();
        async move {
            let bytes = runtime?.spawn(fetch(url)).await.ok()??;
            let tree = renderer.parse_svg(&bytes).ok()?;
            renderer
                .render_parsed(&tree, SvgSize::ExactSize(size(48.into(), 48.into())))
                .ok()
        }
    }
}

async fn fetch(url: SharedString) -> Option<Vec<u8>> {
    static CLIENT: LazyLock<Option<reqwest::Client>> = LazyLock::new(|| {
        reqwest::Client::builder()
            .timeout(Duration::from_secs(5))
            .redirect(reqwest::redirect::Policy::none())
            .build()
            .ok()
    });
    static SLOTS: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(6);
    let filename = url
        .strip_prefix(TOKEN_ICON_BASE_URL)?
        .strip_prefix('/')?
        .strip_suffix(".svg")?;
    if filename.contains(['/', '\\', '?', '#', '%']) || filename.is_empty() {
        return None;
    }
    let _permit = SLOTS.acquire().await.ok()?;
    let mut response = CLIENT
        .as_ref()?
        .get(url.as_str())
        .send()
        .await
        .ok()?
        .error_for_status()
        .ok()?;
    let mut data = Vec::new();
    while let Some(chunk) = response.chunk().await.ok()? {
        if data.len() + chunk.len() > 512 * 1024 {
            return None;
        }
        data.extend_from_slice(&chunk);
    }
    Some(data)
}

#[derive(IntoElement)]
pub struct Coin {
    url: Option<SharedString>,
    initial: String,
    size: Pixels,
}

pub fn coin(market: Option<&Market>, size: f32) -> Coin {
    let (url, symbol) = match market {
        Some(Market::Perp(m) | Market::BuilderPerp(m)) => {
            (Some(m.icon_url.clone().into()), m.short_name.as_str())
        }
        Some(Market::Spot(m)) => (
            Some(m.icon_url.clone().into()),
            m.base.display_name.as_str(),
        ),
        _ => (None, ""),
    };
    Coin {
        url,
        initial: symbol.chars().take(1).collect(),
        size: px(size),
    }
}

impl RenderOnce for Coin {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let logo = self
            .url
            .and_then(|url| window.use_asset::<Logo>(&url, cx).flatten());
        let frame = div()
            .flex_none()
            .size(self.size)
            .rounded_full()
            .overflow_hidden();
        if let Some(logo) = logo {
            frame.child(img(logo).size_full().rounded_full())
        } else {
            frame
                .flex()
                .items_center()
                .justify_center()
                .bg(cx.theme().muted)
                .text_color(cx.theme().muted_foreground)
                .text_size(self.size * 0.6)
                .child(self.initial)
        }
    }
}
