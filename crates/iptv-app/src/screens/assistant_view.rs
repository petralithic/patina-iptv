//! A TV receives a key with this short-lived QR panel.

use nsh_core::{element::ImageSrc, prelude::*};

use crate::kit::{
    facts::{Kit, TouchHook},
    i18n::tr,
    scale::Scale,
    ui_kit,
};

pub(crate) fn layer(
    panel: crate::stores::assistant::AssistantPanel,
    kit: Kit,
    touch: TouchHook,
    covered: impl Fn() -> bool + Copy + 'static,
) -> impl IntoElement {
    when(
        move || panel.is_open(),
        move || {
            let size = Scale::new();
            view()
            .absolute().inset_0()
            .justify_center().items_center()
            .bg(crate::tint(0x000000, 153))
            .test_id("assistant-key-transfer")
            .accessibility_elements_hidden(covered)
            .child(ui_kit::dialog_card_kit(kit, size, 420.0)
                .items_center()
                .child(ui_kit::heading(size, tr("Receive API key")))
                .child(ui_kit::body(size, tr("On your other device, select Send API key to TV and scan this code.")))
                .child(dynamic(move || {
                    match panel.code() {
                        Some(qr) => view().w(move || size.px(220.0)).h(move || size.px(220.0))
                            .child(svg(ImageSrc::svg_markup(&qr)).w(percentage(1.0)).h(percentage(1.0)))
                            .role(AccessibilityRole::Image).accessible(true)
                            .label(tr("API key transfer code")).test_id("assistant-transfer-qr"),
                        None => view().child(ui_kit::caption(size, tr("Waiting for your other device…"))),
                    }
                }))
                .child(ui_kit::button_kit(kit, touch, size, tr("Cancel"), || true, move || { panel.close(); })))
        },
    )
}
