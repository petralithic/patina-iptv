//! The recently watched strip (#770) in the play bar's place: TV Guide,
//! the live channels watched before this one, each a logo over its name
//! (without a logo, its number while channel numbers show, else a plain
//! block), and Clear, scrolled sideways
//! (`iptv_presentation::play_bar::strip`). A TV's Long OK over live video
//! opens it; the remote moves along it and OK acts on its focus. A press
//! (a screen reader's) acts as OK on that item.

use iptv_presentation::play_bar::strip::{Item, clear_enabled};
use nsh_core::prelude::*;

use super::{BAR_BOTTOM_MARGIN, PANEL_ALPHA, PANEL_PAD_Y, PANEL_PADDING, WHITE, bar_margin};
use crate::kit::content_image::no_logo;
use crate::kit::facts::{Kit, TouchHook};
use crate::kit::fonts::OSD_COMPACT_DETAIL;
use crate::kit::i18n::tr;
use crate::kit::ui_kit::icons::{self, Icon};
use crate::stores::play_bar::{PlayBarCommand, PlayBarStore};
use crate::theme::{
    RADIUS, RADIUS_LARGE, RESTING_ALPHA, TEXT_DISABLED_ALPHA, TEXT_SECONDARY_ALPHA,
};
use crate::tint;

/// An item's size: its logo (or icon) over one line of its name.
const TILE_WIDTH: f32 = 112.0;
/// Clear: its icon alone.
const CLEAR_WIDTH: f32 = 64.0;
const LOGO_HEIGHT: f32 = 48.0;
const ICON_SIZE: f32 = 28.0;
const TILE_PADDING: f32 = 6.0;
const TILE_GAP: f32 = 8.0;
const NAME_GAP: f32 = 2.0;
/// The name's line at the default text size; larger text (the app's text
/// size, the system's font scale) grows it, and the tile with it.
const NAME_HEIGHT: f32 = 20.0;

fn name_height() -> f32 {
    crate::kit::scale::text_room(NAME_HEIGHT).ceil()
}

/// A tile's height (reactive): the logo, the name's line, padding.
fn tile_height() -> f32 {
    TILE_PADDING * 2.0 + LOGO_HEIGHT + NAME_GAP + name_height()
}

/// The strip at the bottom of the video, where the bar shows.
pub(super) fn strip(store: PlayBarStore, kit: Kit, touch: TouchHook) -> impl IntoElement {
    // Hidden, the strip is unmounted: forget its height, as the bar's.
    cleanup(move || {
        store.clear_size_if_live();
    });
    let entries = computed(move || store.strip_entries());
    let keys = computed(move || {
        entries.with(|e| e.iter().map(|(_, key)| key.clone()).collect::<Vec<_>>())
    });
    let focus = computed(move || keys.with(|keys| store.strip_index(keys)));
    let handle = element_ref();
    let offset = signal(0.0_f32);
    let width = signal(0.0_f32);
    // Keeps the remote's item in view.
    effect(move || {
        let Some(at) = focus.get() else {
            return;
        };
        let viewport = width.get();
        if viewport <= 0.0 {
            return;
        }
        let left = at as f32 * (TILE_WIDTH + TILE_GAP);
        let right = left + TILE_WIDTH;
        let now = offset.get_untracked();
        let to = if left < now {
            left
        } else if right > now + viewport {
            right - viewport
        } else {
            return;
        };
        offset.set(to);
        handle.scroll_to(Point::new(px(to), px(0.0)), false);
    });
    let focused = move |at: usize| focus.get() == Some(at);
    let panel = move || kit.with_theme(|t| tint(t.background.panel, PANEL_ALPHA));
    view()
        .absolute()
        .left(px(0.0))
        .right(px(0.0))
        .bottom(px(0.0))
        .px(move || px(bar_margin()))
        .pb_safe_area_plus(px(BAR_BOTTOM_MARGIN))
        .on_layout(move |b: &Bounds<Points>| {
            store.set_size(Some(b.size));
        })
        .pointer_events(PointerEvents::BoxNone)
        .child(
            view()
                .test_id("recent-strip")
                .px(px(PANEL_PADDING))
                .py(px(PANEL_PAD_Y * 2.0))
                .rounded(px(RADIUS_LARGE))
                .bg(panel)
                .child(
                    scroll()
                        .horizontal()
                        .element_ref(&handle)
                        .label(move || tr("Recently watched"))
                        .h(move || px(tile_height()))
                        .on_layout(move |b: &Bounds<Points>| width.set(b.size.width.0))
                        .on_scroll(move |e: &ScrollEvent| offset.set(e.offset.x.0))
                        .child(
                            view()
                                .flex_row()
                                .gap(px(TILE_GAP))
                                .child(guide(store, kit, touch, focused))
                                .child(each(
                                    move || entries.get(),
                                    |(_, key)| key.clone(),
                                    move |entry, index| {
                                        channel(store, kit, touch, entry, move || {
                                            focused(index.get() + 1)
                                        })
                                    },
                                ))
                                .child(clear(store, kit, touch, keys, move || {
                                    keys.with(|keys| focused(keys.len() + 1))
                                })),
                        ),
                ),
        )
}

/// A tile's frame: focus ring, resting fill, a press acting on `item`.
fn tile(
    store: PlayBarStore,
    kit: Kit,
    touch: TouchHook,
    item: impl Fn() -> Item + 'static,
    focused: impl Fn() -> bool + Copy + 'static,
    width: f32,
) -> View {
    view()
        .role(AccessibilityRole::Button)
        .accessibility_state(move || AccessibilityState {
            selected: focused(),
            ..Default::default()
        })
        .flex_shrink_0()
        .w(px(width))
        .h(move || px(tile_height()))
        .p(px(TILE_PADDING))
        .gap(px(NAME_GAP))
        .rounded(px(RADIUS))
        .border(px(2.0))
        .border_color(move || {
            kit.with_theme(|t| tint(t.accent.light, if focused() { 255 } else { 0 }))
        })
        .bg(tint(WHITE, RESTING_ALPHA))
        .items_center()
        .on_press(move || {
            touch.notify();
            store.command(PlayBarCommand::PickStrip(Some(item())));
        })
}

/// The tile's upper part: a logo, a number or an icon, centred.
fn picture() -> View {
    view()
        .w_full()
        .flex_1()
        .min_h(px(0.0))
        .rounded(px(RADIUS))
        .items_center()
        .justify_center()
}

fn name(text_of: impl Fn() -> String + 'static) -> impl IntoElement {
    text(text_of)
        .w_full()
        .h(move || px(name_height()))
        .number_of_lines(1)
        .text_center()
        .text_size(px(OSD_COMPACT_DETAIL))
        .text_color(rgb(WHITE))
}

fn guide(
    store: PlayBarStore,
    kit: Kit,
    touch: TouchHook,
    focused: impl Fn(usize) -> bool + Copy + 'static,
) -> impl IntoElement {
    tile(
        store,
        kit,
        touch,
        || Item::Guide,
        move || focused(0),
        TILE_WIDTH,
    )
    .test_id("recent-strip-guide")
    .label(move || tr("TV guide"))
    .child(
        picture().child(
            svg(move || icons::src(Icon::Guide))
                .size(px(ICON_SIZE))
                .text_color(rgb(WHITE)),
        ),
    )
    .child(name(move || tr("TV guide").to_owned()))
}

fn channel(
    store: PlayBarStore,
    kit: Kit,
    touch: TouchHook,
    entry: ReadSignal<(usize, String)>,
    focused: impl Fn() -> bool + Copy + 'static,
) -> impl IntoElement {
    let hooks = store.hooks();
    let channel = move || entry.with(|(channel, _)| *channel);
    let number = hooks.channel_number.clone();
    let shown = computed(move || number(channel()));
    let channel_name = hooks.channel_name.clone();
    let label_number = hooks.channel_number.clone();
    let label_name = hooks.channel_name.clone();
    let catalog = hooks.catalog.clone();
    let logo = computed(move || crate::kit::content_image::channel_logo(&*catalog(), channel()));
    tile(
        store,
        kit,
        touch,
        move || Item::Channel(entry.with(|(_, key)| key.clone())),
        focused,
        TILE_WIDTH,
    )
    .test_id("recent-strip-channel")
    .label(move || {
        crate::kit::listing_labels::numbered(label_number(channel()), &label_name(channel()))
    })
    .child(
        // The logo's place stays when a channel has none: its number while
        // channel numbers show (`guide.show_channel_numbers`), else a plain
        // block, so the tiles keep one shape.
        picture()
            .child(when(
                move || logo.with(Option::is_some),
                move || {
                    image(crate::kit::content_image::source(move || {
                        logo.get().unwrap_or_else(no_logo)
                    }))
                    .w_full()
                    .h_full()
                    .object_fit(ResizeMode::Contain)
                },
            ))
            .child(when(
                move || logo.with(Option::is_none) && shown.with(Option::is_some),
                move || {
                    text(move || shown.get().map(|n| n.to_string()).unwrap_or_default())
                        .text_size(px(OSD_COMPACT_DETAIL + 8.0))
                        .font_weight(FontWeight::BOLD)
                        .text_color(tint(WHITE, TEXT_SECONDARY_ALPHA))
                },
            ))
            .child(when(
                move || logo.with(Option::is_none) && shown.with(Option::is_none),
                move || {
                    view()
                        .test_id("recent-strip-no-logo")
                        .w(px(LOGO_HEIGHT))
                        .h_full()
                        .rounded(px(RADIUS))
                        .bg(tint(WHITE, RESTING_ALPHA))
                },
            )),
    )
    .child(name(move || channel_name(channel())))
}

/// Clear: an icon with its name for screen readers; with nothing left to
/// clear, it shows dimmed and the remote passes it by.
fn clear(
    store: PlayBarStore,
    kit: Kit,
    touch: TouchHook,
    keys: Memo<Vec<String>>,
    focused: impl Fn() -> bool + Copy + 'static,
) -> impl IntoElement {
    let enabled = move || keys.with(|keys| clear_enabled(keys));
    tile(store, kit, touch, || Item::Clear, focused, CLEAR_WIDTH)
        .test_id("recent-strip-clear")
        .label(move || tr("Clear recently watched"))
        .disabled(move || !enabled())
        .justify_center()
        .child(
            svg(move || icons::src(Icon::Trash))
                .size(px(ICON_SIZE))
                .text_color(move || {
                    tint(WHITE, if enabled() { 0xFF } else { TEXT_DISABLED_ALPHA })
                }),
        )
}
