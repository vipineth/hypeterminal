//! Starred markets and the strip under the header that shows them.
//! Port of `favoriteMarkets` in `apps/terminal/src/stores/use-market-store.ts` and
//! `apps/terminal/src/components/trade/header/favorites-strip.tsx`.

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::{ActiveTheme as _, Disableable as _};
use gpui_kit::component::{Icon, Sizable as _, h_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use crate::format;
use crate::markets::{Markets, pair_name};
use crate::selector;
use crate::store::{SelectedMarket, Store};
use crate::theme;

/// The starred market names, in the order they were starred. Writes through to the settings file.
pub struct Favorites {
    names: Vec<String>,
    store: Store,
}

impl Favorites {
    pub fn new(store: Store) -> Self {
        let names = store
            .load()
            .favorites
            .unwrap_or_else(|| selector::catalog().default_favorites.clone());
        Self { names, store }
    }

    pub fn names(&self) -> &[String] {
        &self.names
    }

    pub fn contains(&self, name: &str) -> bool {
        self.names.iter().any(|favorite| favorite == name)
    }

    /// The web's `toggleFavoriteMarket`: unstar if starred, else star at the end.
    pub fn toggle(&mut self, name: &str, cx: &mut Context<Self>) {
        if self.contains(name) {
            self.names.retain(|favorite| favorite != name);
        } else {
            self.names.push(name.to_owned());
        }
        let mut settings = self.store.load();
        settings.favorites = Some(self.names.clone());
        self.store.save(&settings);
        cx.notify();
    }
}

/// Compact chips show the live mark on hover. Large windows have space to
/// display it beside each market, as well as the 24h change.
pub struct FavoritesStrip {
    favorites: Entity<Favorites>,
    markets: Entity<Markets>,
    selected: Entity<SelectedMarket>,
    _observers: [Subscription; 3],
}

impl FavoritesStrip {
    pub fn new(
        favorites: Entity<Favorites>,
        markets: Entity<Markets>,
        selected: Entity<SelectedMarket>,
        cx: &mut Context<Self>,
    ) -> Self {
        let observers = [
            cx.observe(&favorites, |_, _, cx| cx.notify()),
            cx.observe(&markets, |_, _, cx| cx.notify()),
            cx.observe(&selected, |_, _, cx| cx.notify()),
        ];
        Self {
            favorites,
            markets,
            selected,
            _observers: observers,
        }
    }
}

impl Render for FavoritesStrip {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let show_prices = window.viewport_size().width >= px(1600.);
        let theme = cx.theme();
        let tokens = theme::tokens(cx);
        let markets = self.markets.read(cx);
        let active = self.selected.read(cx).name().clone();
        let names = self.favorites.read(cx).names();
        let strip = h_flex()
            .id("favorites-strip")
            .h(px(32.))
            .min_w_0()
            .gap_1p5()
            .flex_1()
            .overflow_x_scroll()
            .text_xs();
        if names.is_empty() {
            return strip
                .text_color(theme.muted_foreground)
                .child(Icon::new(IconName::Star).xsmall())
                .child("Star a market in the picker to add it here");
        }
        let chips = names.iter().enumerate().map(|(index, name)| {
            let market = markets.market(name);
            let ctx = markets.ctx(name);
            let label: SharedString = market.map_or(name.as_str(), pair_name).to_owned().into();
            let price = ctx
                .and_then(|ctx| ctx.mark_px.as_deref())
                .map(|mark| format::price(Some(mark), market.map_or(2, |m| m.price_decimals())));
            let change = ctx.and_then(|ctx| ctx.change_24h());
            let change_color = theme::direction(change, cx);
            let is_active = *name == active;
            let available = market.is_some_and(|market| !market.is_delisted());
            let name = name.clone();
            let tip = match &price {
                Some(price) => format!("{label}  {price}"),
                None if !available => format!("{label} is unavailable"),
                None => label.to_string(),
            };
            let content = h_flex()
                .gap_1p5()
                .text_xs()
                .font_weight(FontWeight::NORMAL)
                .child(
                    div()
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(if is_active {
                            theme.foreground
                        } else {
                            theme.muted_foreground
                        })
                        .child(label.clone()),
                )
                .children(price.filter(|_| show_prices).map(|price| {
                    let price: SharedString = price.into();
                    div()
                        .id(("favorite-price", index))
                        .aria_label(price.clone())
                        .test_support()
                        .child(price)
                }))
                .when_some(change, |chip, change| {
                    let change: SharedString = format::change(Some(change)).into();
                    chip.child(
                        div()
                            .id(("favorite-change", index))
                            .aria_label(change.clone())
                            .test_support()
                            .text_color(change_color)
                            .child(change),
                    )
                });
            h_flex()
                .id(("favorite-wrap", index))
                .group("favorite")
                .relative()
                .flex_none()
                .child(
                    Button::new(("favorite-chip", index))
                        .ghost()
                        .small()
                        .h(px(26.))
                        .px_2()
                        .border_1()
                        .border_color(theme.border.opacity(if is_active { 1. } else { 0.4 }))
                        .when(is_active, |chip| chip.bg(theme.accent))
                        .accessibility_label(label.clone())
                        .aria_selected(is_active)
                        .tooltip(tip)
                        .disabled(!available)
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.selected
                                .update(cx, |selected, cx| selected.select(&name, cx));
                        }))
                        .child(content),
                )
                .child(
                    div()
                        .id(("remove-favorite", index))
                        .aria_label(format!("Remove {label} from favorites"))
                        .test_support()
                        .absolute()
                        .top(-px(3.))
                        .right(-px(4.))
                        .size(px(14.))
                        .flex()
                        .justify_center()
                        .items_center()
                        .rounded_full()
                        .bg(theme.popover)
                        .text_color(theme.muted_foreground)
                        .invisible()
                        .group_hover("favorite", |style| style.visible())
                        .hover(|style| style.text_color(theme.foreground))
                        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                        .on_click(cx.listener({
                            let name = names[index].clone();
                            move |this, _, _, cx| {
                                cx.stop_propagation();
                                this.favorites
                                    .update(cx, |favorites, cx| favorites.toggle(&name, cx))
                            }
                        }))
                        .child(Icon::new(IconName::Close).xsmall()),
                )
        });
        strip
            .child(
                Icon::new(IconName::StarFill)
                    .xsmall()
                    .text_color(tokens.fill_yellow.hsla()),
            )
            .children(chips)
    }
}

#[cfg(test)]
mod tests {
    use super::Favorites;
    use crate::markets::MarketsUpdate;
    use crate::markets::tests::ctx;
    use crate::shell::tests::{Opened, WAIT, header, open_shell_with, row_labels};
    use crate::store::Store;
    use gpui_kit::test::{TestAppContextExt as _, TestWindowExt as _};
    use gpui_kit::{
        AnyWindowHandle, AppContext as _, ElementId, TestAppContext, VisualTestContext, Window,
    };

    fn shell_dir(name: &str) -> std::path::PathBuf {
        std::env::temp_dir().join(format!("ht-desktop-shell-{name}-{}", std::process::id()))
    }

    fn label(window: &Window, id: impl Into<ElementId>) -> Option<String> {
        window.try_find(id)?.label().map(str::to_owned)
    }

    async fn open_selector(cx: &mut TestAppContext, window: AnyWindowHandle) {
        cx.update_window(window, |_, window, cx| window.click("market-button", cx))
            .unwrap();
        cx.wait_for(window, WAIT, |window, _| {
            window.try_find("market-search").is_some()
        })
        .await;
    }

    #[gpui_kit::test]
    async fn a_star_pins_the_market_and_persists_without_selecting(cx: &mut TestAppContext) {
        let window = open_shell_with(cx, "star", None).window;
        open_selector(cx, window).await;
        cx.update_window(window, |_, window, cx| {
            assert_eq!(
                row_labels(window)[..3],
                ["BTC-USDC", "ETH-USDC", "SOL-USDC"]
            );
            assert_eq!(
                label(window, ("favorite-toggle", 4usize)).as_deref(),
                Some("Add UETH/USDC to favorites")
            );
            window.click(("favorite-toggle", 4usize), cx);
        })
        .unwrap();
        cx.wait_for(window, WAIT, |window, _| {
            row_labels(window).get(2).map(String::as_str) == Some("UETH/USDC")
        })
        .await;
        cx.update_window(window, |_, window, _| {
            assert_eq!(
                window.find(("favorite-toggle", 2usize)).selected(),
                Some(true),
                "the starred spot pair joins the pinned group"
            );
            assert!(
                window.try_find("market-search").is_some(),
                "a star does not pick the row"
            );
            assert_eq!(header(window), "BTC-USDC");
            assert_eq!(
                label(window, ("favorite-chip", 3usize)).as_deref(),
                Some("UETH/USDC")
            );
        })
        .unwrap();
        let saved = Store::in_dir(&shell_dir("star")).load().favorites;
        assert_eq!(
            saved.as_deref(),
            Some(&["BTC", "ETH", "HYPE", "@1"].map(String::from)[..])
        );

        cx.update_window(window, |_, window, cx| {
            window.click(("favorite-toggle", 0usize), cx)
        })
        .unwrap();
        cx.wait_for(window, WAIT, |window, _| {
            row_labels(window)[..2] == ["ETH-USDC", "UETH/USDC"]
        })
        .await;
        cx.update_window(window, |_, window, _| {
            assert_eq!(
                label(window, ("favorite-chip", 0usize)).as_deref(),
                Some("ETH-USDC"),
                "unstarring BTC drops it from the strip"
            );
        })
        .unwrap();
    }

    #[gpui_kit::test]
    async fn chips_narrow_each_scope_and_reset_with_it(cx: &mut TestAppContext) {
        let window = open_shell_with(cx, "chips", None).window;
        open_selector(cx, window).await;
        cx.update_window(window, |_, window, cx| {
            assert!(
                window.try_find("subcategory-all").is_none(),
                "All has no chips"
            );
            window.click("scope-perp", cx);
            window.render_frame(cx);
            assert_eq!(window.find("subcategory-all").selected(), Some(true));
            assert_eq!(
                window.find("subcategory-layer1").label(),
                Some("Filter by L1")
            );
            window.click("subcategory-defi", cx);
            window.render_frame(cx);
            assert_eq!(row_labels(window), ["ETH-USDC"]);
            window.click("subcategory-meme", cx);
            window.render_frame(cx);
            assert_eq!(
                window.find("market-list-status").label(),
                Some("No markets found.")
            );
            window.click("scope-spot", cx);
            window.render_frame(cx);
            assert_eq!(window.find("subcategory-all").selected(), Some(true));
            window.click("subcategory-USDC", cx);
            window.render_frame(cx);
            assert_eq!(row_labels(window), ["UETH/USDC", "PURR/USDC"]);
            window.click("scope-builders-perp", cx);
            window.render_frame(cx);
            window.click("subcategory-xyz", cx);
            window.render_frame(cx);
            assert_eq!(row_labels(window), ["ETHX-USDC"]);
        })
        .unwrap();
    }

    #[gpui_kit::test]
    async fn the_strip_shows_live_prices_and_selects_on_click(cx: &mut TestAppContext) {
        let Opened { window, feed, .. } = open_shell_with(cx, "strip", None);
        cx.update_window(window, |_, window, cx| {
            window.render_frame(cx);
            assert!(
                window.try_find(("favorite-price", 0usize)).is_none(),
                "compact strip"
            );
            assert!(window.try_find(("favorite-change", 0usize)).is_some());
        })
        .unwrap();
        cx.simulate_window_resize(
            window,
            gpui_kit::size(gpui_kit::px(1680.), gpui_kit::px(900.)),
        );
        cx.update_window(window, |_, window, cx| {
            window.render_frame(cx);
            assert_eq!(
                label(window, ("favorite-chip", 0usize)).as_deref(),
                Some("BTC-USDC")
            );
            assert_eq!(
                window.find(("favorite-chip", 0usize)).selected(),
                Some(true)
            );
            assert_eq!(
                label(window, ("favorite-price", 0usize)).as_deref(),
                Some("$100,000")
            );
            assert_eq!(
                label(window, ("favorite-change", 0usize)).as_deref(),
                Some("+5.26%")
            );
            assert_eq!(
                label(window, ("favorite-change", 1usize)).as_deref(),
                Some("-3.23%")
            );
            assert_eq!(
                label(window, ("favorite-chip", 2usize)).as_deref(),
                Some("HYPE"),
                "a favourite the market list lacks shows its name alone"
            );
            assert!(window.try_find(("favorite-price", 2usize)).is_none());
        })
        .unwrap();

        feed.send(MarketsUpdate::Ctxs(vec![(
            "ETH".into(),
            ctx("3200", "3100", "500"),
        )]))
        .unwrap();
        cx.executor().advance_clock(crate::markets::FRAME);
        cx.wait_for(window, WAIT, |window, _| {
            label(window, ("favorite-price", 1usize)).as_deref() == Some("$3,200")
        })
        .await;
        cx.update_window(window, |_, window, cx| {
            assert_eq!(
                label(window, ("favorite-change", 1usize)).as_deref(),
                Some("+3.23%")
            );
            window.click(("favorite-chip", 1usize), cx);
        })
        .unwrap();
        cx.wait_for(window, WAIT, |window, _| header(window) == "ETH-USDC")
            .await;
        cx.update_window(window, |_, window, _| {
            assert_eq!(
                window.find(("favorite-chip", 1usize)).selected(),
                Some(true)
            );
            assert_eq!(
                window.find(("favorite-chip", 0usize)).selected(),
                Some(false)
            );
        })
        .unwrap();
    }

    #[gpui_kit::test]
    async fn the_selector_closes_when_the_window_loses_focus(cx: &mut TestAppContext) {
        let window = open_shell_with(cx, "blur", None).window;
        cx.update_window(window, |_, window, _| window.activate_window())
            .unwrap();
        cx.run_until_parked();
        open_selector(cx, window).await;
        cx.update_window(window, |_, window, _| assert!(window.is_window_active()))
            .unwrap();
        VisualTestContext::from_window(window, cx).deactivate_window();
        cx.wait_for(window, WAIT, |window, _| {
            window.try_find("market-search").is_none()
        })
        .await;
        cx.update_window(window, |_, window, _| {
            assert_eq!(header(window), "BTC-USDC", "blur selects nothing")
        })
        .unwrap();
    }

    #[gpui_kit::test]
    fn stars_survive_a_relaunch(cx: &mut TestAppContext) {
        let dir = std::env::temp_dir().join(format!("ht-desktop-favs-{}", std::process::id()));
        std::fs::remove_dir_all(&dir).ok();
        let first = cx.new(|_| Favorites::new(Store::in_dir(&dir)));
        first.read_with(cx, |favorites, _| {
            assert_eq!(
                favorites.names(),
                ["BTC", "ETH", "HYPE"],
                "the web's defaults"
            )
        });
        first.update(cx, |favorites, cx| {
            favorites.toggle("ETH", cx);
            favorites.toggle("SOL", cx);
        });

        let second = cx.new(|_| Favorites::new(Store::in_dir(&dir)));
        second.read_with(cx, |favorites, _| {
            assert_eq!(favorites.names(), ["BTC", "HYPE", "SOL"])
        });
        second.update(cx, |favorites, cx| {
            for name in ["BTC", "HYPE", "SOL"] {
                favorites.toggle(name, cx);
            }
        });
        let third = cx.new(|_| Favorites::new(Store::in_dir(&dir)));
        third.read_with(cx, |favorites, _| {
            assert!(favorites.names().is_empty(), "an emptied list stays empty")
        });
        std::fs::remove_dir_all(dir).ok();
    }
}
