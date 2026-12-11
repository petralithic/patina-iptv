//! Sports game details and organization actions use the guide's context-menu layout.

use iptv_core::sports::EventKey;
use iptv_presentation::sports::Scores;
use nsh_core::prelude::*;

use super::{channel_name, display_title, group_label, secondary};
use crate::kit::{
    facts::{Kit, TouchHook},
    i18n::{tr, trf},
    list_rows::{self, Mark},
    scale::Scale,
    sports_words::{event_time, league_name, watch_label},
    ui_kit,
};
use crate::stores::sports::{
    DetailChoice, DetailsAction, FollowState, OptionAction, OptionsTarget, Pane,
    REMINDER_LEAD_MINUTES, ReminderEdit, SportsFollow, SportsStore, details_index,
};
use crate::tint;

#[derive(Clone, PartialEq, Eq)]
enum Route {
    Details(EventKey, bool),
    Options(OptionsTarget),
}

pub(super) fn layer(store: SportsStore, kit: Kit, touch: TouchHook, size: Scale) -> View {
    let route = computed(move || match store.pane() {
        Pane::Details(key, _, failed) => Some(Route::Details(key, failed)),
        Pane::Options(target, _) => Some(Route::Options(target)),
        _ => None,
    });
    view()
        .absolute()
        .inset_0()
        .flex_row()
        .child(view().flex_1().bg(tint(0, 0x80)).on_press(move || {
            touch.notify();
            store.back();
        }))
        .child(dynamic(move || match route.get()? {
            Route::Details(key, failed) => {
                let event = store.event(&key);
                let heading = event.as_ref().map_or_else(
                    || tr("Game details").to_owned(),
                    |event| display_title(store, event),
                );
                let time = event
                    .as_ref()
                    .map(|event| event_time(event, store.scores()));
                let actions = store.details_actions(&key);
                let at = computed({
                    let actions = actions.clone();
                    move || {
                        let Pane::Details(_, selected, _) = store.pane() else {
                            return 0;
                        };
                        details_index(&actions, selected.as_ref())
                    }
                });
                let list = ui_kit::FocusScroll::new();
                let content = list
                    .view()
                    .test_id("sports-details-actions")
                    .flex_1()
                    .min_h(px(0.0))
                    .child(
                        view()
                            .child(
                                view()
                                    .px(move || size.px(list_rows::INSET))
                                    .py(move || size.px(6.0))
                                    .gap(move || size.px(2.0))
                                    .child(time.map(|time| secondary(size, move || time.clone())))
                                    .child(failed.then(|| {
                                        secondary(size, || {
                                            tr("This airing changed or is unavailable").to_owned()
                                        })
                                    }))
                                    .child(store.schedule_only(&key).then(|| {
                                        secondary(size, || {
                                            tr("Schedule only · No verified local channel")
                                                .to_owned()
                                        })
                                        .test_id("sports-details-watch-state")
                                    }))
                                    .children(store.choices(&key).into_iter().map(move |choice| {
                                        secondary(size, move || {
                                            format!(
                                                "{} · {} · {}",
                                                channel_name(store, &choice.option),
                                                if store.scores() == Scores::Visible {
                                                    choice.source.as_str()
                                                } else {
                                                    tr("Playlist")
                                                },
                                                watch_label(choice.option.status),
                                            )
                                        })
                                    })),
                            )
                            .children(actions.into_iter().enumerate().map(
                                move |(index, action)| {
                                    let name = details_label(store, &action);
                                    let item = DetailChoice {
                                        event: key.clone(),
                                        action,
                                    };
                                    let focused = move || index == at.get() && kit.keys_shown();
                                    list.control(
                                        action_row(size, touch, name, focused, move || {
                                            store.choose_detail(item.clone());
                                        }),
                                        focused,
                                    )
                                },
                            )),
                    );
                Some(
                    drawer_card(store, kit, touch, size, heading, content)
                        .test_id("sports-details"),
                )
            }
            Route::Options(target) => {
                let heading = match &target {
                    OptionsTarget::Group(group) => group_label(group),
                    OptionsTarget::Team { key, .. } => store.team_name(key),
                    OptionsTarget::Hidden => tr("Manage hidden items").to_owned(),
                };
                let choices = store.menu_choices();
                let selected = computed(move || match store.pane() {
                    Pane::Options(_, action) => action,
                    _ => None,
                });
                let list = ui_kit::FocusScroll::new();
                let content = list.view().flex_1().min_h(px(0.0)).child(view().children(
                    choices.into_iter().enumerate().map(move |(index, choice)| {
                        let name = option_label(store, &target, &choice.action);
                        let action = stored(choice.action.clone());
                        let focused = move || {
                            kit.keys_shown()
                                && selected.with(|selected| match selected {
                                    Some(selected) => action.with(|action| action == selected),
                                    None => index == 0,
                                })
                        };
                        list.control(
                            action_row(size, touch, name, focused, move || {
                                store.apply_option(choice.clone());
                            })
                            .role(AccessibilityRole::Menuitem),
                            focused,
                        )
                    }),
                ));
                Some(
                    drawer_card(store, kit, touch, size, heading, content)
                        .test_id("sports-options"),
                )
            }
        }))
}

fn drawer_card(
    store: SportsStore,
    kit: Kit,
    touch: TouchHook,
    size: Scale,
    heading: String,
    content: Scroll,
) -> View {
    view()
        .w(move || {
            px(size
                .whole(list_rows::CONTEXT_MENU_WIDTH)
                .min(crate::kit::viewport::size().width.0))
        })
        .pt_safe_area()
        .pb_safe_area()
        .px(px(12.0))
        .py(px(16.0))
        .bg(move || rgb(kit.with_theme(|theme| theme.background.panel)))
        .child(
            view()
                .flex_shrink_0()
                .px(move || size.px(list_rows::INSET))
                .py(move || size.px(12.0))
                .bg(move || rgb(kit.with_theme(|theme| theme.background.alt)))
                .child(
                    ui_kit::title(size, heading)
                        .test_id("sports-details-title")
                        .role(AccessibilityRole::Header)
                        .number_of_lines(2),
                ),
        )
        .child(content)
        .child(
            action_row(
                size,
                touch,
                tr("Back").to_owned(),
                || false,
                move || store.back(),
            )
            .flex_shrink_0(),
        )
}

fn action_row(
    size: Scale,
    touch: TouchHook,
    name: String,
    focused: impl Fn() -> bool + Copy + 'static,
    press: impl Fn() + 'static,
) -> View {
    let mark = move || Mark::of(focused(), false);
    list_rows::row_minimum(size, || list_rows::ROW, mark)
        .justify_center()
        .role(AccessibilityRole::Button)
        .label(name.clone())
        .accessibility_state(move || AccessibilityState {
            selected: focused(),
            ..Default::default()
        })
        .focusable(true)
        .on_press(move || {
            touch.notify();
            press();
        })
        .child(
            list_rows::name(size, name)
                .number_of_lines(0)
                .text_color(move || mark().text()),
        )
}

fn option_label(store: SportsStore, target: &OptionsTarget, action: &OptionAction) -> String {
    match action {
        OptionAction::Favorite(follow, state) => favorite_label(store, follow, *state),
        OptionAction::Hide => match target {
            OptionsTarget::Team { .. } => tr("Hide team"),
            _ => tr("Hide group"),
        }
        .to_owned(),
        OptionAction::Earlier => tr("Move up").to_owned(),
        OptionAction::Later => tr("Move down").to_owned(),
        OptionAction::ManageHidden => tr("Manage hidden items").to_owned(),
        OptionAction::ShowLeague(league) => {
            trf("Show {name}", &[("name", league_name(league).into())])
        }
        OptionAction::ShowTeam(team) => trf(
            "Show {name}",
            &[("name", store.team_name(team).as_str().into())],
        ),
        OptionAction::GameDetails(_) => tr("Game details").to_owned(),
    }
}

fn details_label(store: SportsStore, action: &DetailsAction) -> String {
    match action {
        DetailsAction::Watch(option) if option.airing.contains(store.now()) => trf(
            "Watch on {channel}",
            &[("channel", channel_name(store, option).as_str().into())],
        ),
        DetailsAction::Watch(_) => tr("Start from beginning").to_owned(),
        DetailsAction::Switch(option) => trf(
            "Switch playlist for {channel}",
            &[("channel", channel_name(store, option).as_str().into())],
        ),
        DetailsAction::Follow(target, state) => favorite_label(store, target, *state),
        DetailsAction::TeamOptions(team) => trf(
            "More options for {name}",
            &[("name", store.team_name(team).as_str().into())],
        ),
        DetailsAction::Reminder(ReminderEdit::Add(..)) => trf(
            "Remind me {count} minutes before kickoff",
            &[("count", REMINDER_LEAD_MINUTES.into())],
        ),
        DetailsAction::Reminder(ReminderEdit::Cancel(_)) => tr("Cancel reminder").to_owned(),
        DetailsAction::Multiview(option) => trf(
            "Add {channel} live to multiview",
            &[("channel", channel_name(store, option).as_str().into())],
        ),
        DetailsAction::Record(option) => trf(
            "Record now on {channel}",
            &[("channel", channel_name(store, option).as_str().into())],
        ),
        DetailsAction::Dismiss(option) => trf(
            "Wrong game on {channel}",
            &[("channel", channel_name(store, option).as_str().into())],
        ),
        DetailsAction::Guide => tr("Open Live TV guide").to_owned(),
        DetailsAction::AddPlaylist => tr("Add a playlist").to_owned(),
    }
}

fn favorite_label(store: SportsStore, target: &SportsFollow, state: FollowState) -> String {
    let name = match target {
        SportsFollow::League(league) => league_name(league).to_owned(),
        SportsFollow::Team(team) => store.team_name(team),
    };
    let args = &[("name", name.as_str().into())];
    match state {
        FollowState::Following => trf("Add {name} to Favorites", args),
        FollowState::Unfollowed => trf("Remove {name} from Favorites", args),
    }
}
