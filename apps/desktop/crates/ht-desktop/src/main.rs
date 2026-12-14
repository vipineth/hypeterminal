mod theme;

use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::label::Label;
use gpui_kit::component::*;
use gpui_kit::*;

struct Shell;

impl Render for Shell {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        div()
            .v_flex()
            .size_full()
            .items_center()
            .justify_center()
            .gap_3()
            .bg(theme.background)
            .text_color(theme.foreground)
            .child(div().text_2xl().child(ht_core::APP_NAME))
            .child(
                Button::new("specimen-primary")
                    .primary()
                    .label("Place order"),
            )
            .child(Label::new("Muted label").text_color(theme.muted_foreground))
            .child(Label::new("+2.45% success").text_color(theme.success))
            .child(Label::new("-1.10% error").text_color(theme.danger))
    }
}

fn main() {
    gpui_kit::application()
        .with_assets(gpui_kit::assets::Assets)
        .run(|cx| {
            gpui_kit::init(cx);
            theme::init(cx);
            gpui_kit::open_window(WindowOptions::default(), cx, |_, cx| cx.new(|_| Shell))
                .detach_and_log_err(cx);
        });
}
