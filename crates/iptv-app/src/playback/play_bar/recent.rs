//! The recently watched live channels under the bar's controls (#770):
//! each a logo (or its number, without one) over its name, scrolled
//! sideways. A press, a click or OK on the remote's focus plays it live;
//! the remote reaches the row with Down from the controls
//! (`iptv_presentation::play_bar::recent`).

use iptv_presentation::play_bar::Control;
use nsh_core::platform::Idiom;
use nsh_core::prelude::*;

use super::WHITE;
use crate::kit::content_image::no_logo;
use crate::kit::facts::{Kit, TouchHook};
use crate::kit::fonts::{OSD_BADGE, OSD_COMPACT_DETAIL};
use crate::kit::i18n::tr;
use crate::stores::play_bar::PlayBarStore;
use crate::theme::{RADIUS, RESTING_ALPHA, TEXT_SECONDARY_ALPHA};
use crate::tint;

/// A channel's size: its logo over one line of its name.
const TILE_WIDTH: f32 = 96.0;
const LOGO_HEIGHT: f32 = 42.0;
const TILE_PADDING: f32 = 4.0;
const TILE_GAP: f32 = 6.0;
const NAME_GAP: f32 = 2.0;
/// The name's line at the default text size; larger text (the app's text
/// size, the system's font scale) grows it, and the tile with it.
const NAME_HEIGHT: f32 = 18.0;

fn name_height() -> f32 {
    crate::kit::scale::text_room(NAME_HEIGHT).ceil()
}

/// A tile's height (reactive): the logo, the name's line, padding.
fn tile_height() -> f32 {
    TILE_PADDING * 2.0 + LOGO_HEIGHT + NAME_GAP + name_height()
}

/// Whether the bar has the row now.
pub(super) fn shown(store: PlayBarStore) -> bool {
    !store.recent_entries().is_empty()
}

fn name_size() -> f32 {
    if idiom() == Idiom::Tv {
        OSD_COMPACT_DETAIL
    } else {
        OSD_BADGE
    }
}

pub(super) fn row(store: PlayBarStore, kit: Kit, touch: TouchHook) -> impl IntoElement {
    when(move || shown(store), move || row_now(store, kit, touch))
}

fn row_now(store: PlayBarStore, kit: Kit, touch: TouchHook) -> impl IntoElement {
    let entries = computed(move || store.recent_entries());
    let handle = element_ref();
    let offset = signal(0.0_f32);
    let width = signal(0.0_f32);
    // Keeps the remote's channel in view.
    effect(move || {
        let keys: Vec<String> = entries.with(|e| e.iter().map(|(_, key)| key.clone()).collect());
        let Some(at) = store.recent_index(&keys) else {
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
    scroll()
        .horizontal()
        .element_ref(&handle)
        .test_id("play-bar-recent")
        .label(move || tr("Recently watched"))
        .h(move || px(tile_height()))
        .on_layout(move |b: &Bounds<Points>| width.set(b.size.width.0))
        .on_scroll(move |e: &ScrollEvent| offset.set(e.offset.x.0))
        .child(view().flex_row().gap(px(TILE_GAP)).child(each(
            move || entries.get(),
            |(_, key)| key.clone(),
            move |entry, index| tile(store, kit, touch, entry, index),
        )))
}

fn tile(
    store: PlayBarStore,
    kit: Kit,
    touch: TouchHook,
    entry: ReadSignal<(usize, String)>,
    index: ReadSignal<usize>,
) -> impl IntoElement {
    let hooks = store.hooks();
    let channel = move || entry.with(|(channel, _)| *channel);
    let focused = move || {
        idiom() == Idiom::Tv
            && (store.hooks().keys_shown)()
            && store.focus() == Some(Control::Recent)
            && {
                let keys: Vec<String> = store.recent_keys();
                store.recent_index(&keys) == Some(index.get())
            }
    };
    let number = hooks.channel_number.clone();
    let name = hooks.channel_name.clone();
    let label_number = hooks.channel_number.clone();
    let label_name = hooks.channel_name.clone();
    let catalog = hooks.catalog.clone();
    let logo = computed(move || crate::kit::content_image::channel_logo(&*catalog(), channel()));
    let play = hooks.play_recent.clone();
    view()
        .role(AccessibilityRole::Button)
        .test_id("play-bar-recent-channel")
        .label(move || format!("{}  {}", label_number(channel()), label_name(channel())))
        .accessibility_state(move || AccessibilityState {
            selected: focused(),
            ..Default::default()
        })
        .flex_shrink_0()
        .w(px(TILE_WIDTH))
        .h(move || px(tile_height()))
        .p(px(TILE_PADDING))
        .gap(px(NAME_GAP))
        .rounded(px(RADIUS))
        .border(px(2.0))
        .border_color(move || {
            kit.with_theme(|t| tint(t.accent.light, if focused() { 255 } else { 0 }))
        })
        .bg(tint(WHITE, RESTING_ALPHA))
        .hover(|s| s.bg(tint(WHITE, RESTING_ALPHA * 3)))
        .on_press(move || {
            touch.notify();
            play(channel());
        })
        .child(
            // The logo's place stays when a channel has none: its number.
            view()
                .w_full()
                .flex_1()
                .min_h(px(0.0))
                .rounded(px(RADIUS))
                .items_center()
                .justify_center()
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
                    move || logo.with(Option::is_none),
                    move || {
                        let number = number.clone();
                        text(move || number(channel()).to_string())
                            .text_size(px(name_size() + 6.0))
                            .font_weight(FontWeight::BOLD)
                            .text_color(tint(WHITE, TEXT_SECONDARY_ALPHA))
                    },
                )),
        )
        .child(
            text(move || name(channel()))
                .h(move || px(name_height()))
                .number_of_lines(1)
                .text_center()
                .text_size(px(name_size()))
                .text_color(rgb(WHITE)),
        )
}
