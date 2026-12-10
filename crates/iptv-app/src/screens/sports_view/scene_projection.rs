//! Projects Sports chrome and controls from the same store as the Rust guide.

use iptv_core::sports::{EventKey, WatchOption};
use iptv_presentation::sports::GroupKey;
use nsh_core::prelude::*;

use super::{
    GROUP_WIDTH, Preview, choice_label, control_label, details_label, empty_label, group_label,
    next_followed, next_label, preview_label, timeline, watch_summary,
};
use crate::kit::{
    facts::{Kit, TouchHook},
    i18n::tr,
    layout::GuideHeader,
    scale::Scale,
    sports_words::{event_time, league_name, sport_title},
};
use crate::sports_ui::{
    self, GuidePalette, GuideSnapshot, SceneAction, SceneDialog, SceneDialogKind, SceneEmpty,
    SceneGroup, SceneHeader, ScenePreview, SportsSceneAction, SportsSceneSnapshot,
};
use crate::stores::sports::{
    DetailsAction, Pane, PlaybackIntent, SportsControl, SportsStore, details_index,
};
use crate::theme::RESTING_ALPHA;

#[derive(Clone, PartialEq, Eq)]
enum Press {
    HeaderBack,
    DialogBack(EventKey, SceneDialogKind),
    Group(GroupKey),
    Control(SportsControl, Option<EventKey>),
    Next(EventKey),
    Refresh,
    Details(EventKey, DetailsAction),
    StartOver(WatchOption, PlaybackIntent),
}

impl Press {
    fn apply(self, store: SportsStore) {
        match self {
            Self::HeaderBack | Self::DialogBack(..) => store.back(),
            Self::Group(group) => store.select_group(group),
            Self::Control(control, _) => store.control(control),
            Self::Next(key) => store.jump_to_next(&key),
            Self::Refresh => store.refresh_guide(),
            Self::Details(_, action) => store.details_action(action),
            Self::StartOver(option, intent) => store.play(option, intent),
        }
    }
}

#[derive(Clone, PartialEq, Eq)]
struct Binding {
    id: String,
    press: Press,
}

#[derive(Clone, Copy, Default)]
struct Epoch(u64);

struct PressIds {
    epoch: u64,
    next: u64,
    previous: Vec<Binding>,
}

impl PressIds {
    fn new() -> Self {
        let epoch = global::<Epoch>();
        let next = epoch.get_untracked().0.wrapping_add(1);
        epoch.set(Epoch(next));
        Self {
            epoch: next,
            next: 0,
            previous: Vec::new(),
        }
    }
}

struct Controls<'a> {
    ids: &'a mut PressIds,
    current: Vec<Binding>,
}

impl Controls<'_> {
    fn action(&mut self, press: Press, label: String, focused: bool) -> SceneAction {
        let id = self
            .ids
            .previous
            .iter()
            .find(|binding| {
                binding.press == press && self.current.iter().all(|used| used.id != binding.id)
            })
            .map(|binding| binding.id.clone())
            .unwrap_or_else(|| {
                let id = format!("{}-{}", self.ids.epoch, self.ids.next);
                self.ids.next = self.ids.next.wrapping_add(1);
                id
            });
        self.current.push(Binding {
            id: id.clone(),
            press,
        });
        SceneAction {
            id,
            label,
            focused: focused.then_some(true),
            disabled: None,
        }
    }

    fn finish(self) -> Vec<Binding> {
        self.ids.previous.clone_from(&self.current);
        self.current
    }
}

#[derive(Clone, PartialEq)]
struct Frame {
    snapshot: SportsSceneSnapshot,
    bindings: Vec<Binding>,
}

pub(super) fn mount(
    store: SportsStore,
    kit: Kit,
    touch: TouchHook,
    size: Scale,
    preview: &Preview<
        impl Fn() -> GuideHeader + Copy + 'static,
        impl Fn() -> bool + Copy + 'static,
        impl Fn() -> String + Copy + 'static,
    >,
    covered: impl Fn() -> bool + Copy + 'static,
) -> Option<View> {
    if !sports_ui::scene_slot_available() {
        return None;
    }
    let fixture = preview.fixture.is_some();
    let (preview_layout, playing, label) = (preview.layout, preview.playing, preview.label);
    let (guide, guide_width, guide_input) = timeline::scene_projection(store, kit, touch, size);
    let width = signal(0.0_f32);
    effect(move || guide_width.set((width.get() - size.of(GROUP_WIDTH)).max(0.0)));
    let ids = stored(PressIds::new());
    let frame = computed(move || {
        let layout = preview_layout();
        let playing = playing();
        let preview = ScenePreview {
            width: layout.preview.0,
            height: layout.preview.1,
            playing,
            label: playing.then(|| preview_label(store, fixture, label)),
            idle_label: (!playing).then(|| tr("Nothing playing").to_owned()),
            art_src: None,
        };
        ids.with(|ids| {
            let mut controls = Controls {
                ids,
                current: Vec::new(),
            };
            let snapshot = project(
                store,
                kit,
                size,
                (layout.height, preview),
                covered(),
                guide,
                &mut controls,
            );
            Frame {
                snapshot,
                bindings: controls.finish(),
            }
        })
    });
    sports_ui::scene_slot(
        move || frame.with(|frame| frame.snapshot.clone()),
        move || !covered(),
        move |action| {
            // The generated view may send an event after a Rust refresh but
            // before it has painted. Resolve only a still-offered exact target.
            if !frame.with_untracked(|frame| frame.snapshot.permits(&action)) {
                return;
            }
            match action {
                SportsSceneAction::Guide(action) => guide_input(action),
                SportsSceneAction::Press(id) => {
                    let binding = frame.with_untracked(|frame| {
                        frame
                            .bindings
                            .iter()
                            .find(|binding| binding.id == id)
                            .cloned()
                    });
                    if let Some(binding) = binding {
                        touch.notify();
                        binding.press.apply(store);
                    }
                }
            }
        },
    )
    .map(|view| view.on_layout(move |bounds: &Bounds<Points>| width.set(bounds.size.width.0)))
}

fn project(
    store: SportsStore,
    kit: Kit,
    size: Scale,
    (height, preview): (f32, ScenePreview),
    covered: bool,
    guide: Memo<GuideSnapshot>,
    view: &mut Controls<'_>,
) -> SportsSceneSnapshot {
    let focus = store.focus();
    let pane = store.pane();
    let scores = store.scores();
    let event = focus.event.as_ref().and_then(|key| store.event(key));
    let header = SceneHeader {
        height,
        preview,
        league: event.as_ref().map_or_else(
            || tr("Sports").to_owned(),
            |event| league_name(&event.league).to_owned(),
        ),
        title: event
            .as_ref()
            .map_or_else(|| group_label(&focus.group), sport_title),
        time: event.as_ref().map(|event| event_time(event, scores)),
        watch: event.as_ref().map(|event| watch_summary(store, event)),
        back: view.action(Press::HeaderBack, tr("Back").to_owned(), false),
        back_icon: crate::kit::ui_kit::back_chevron_uri().to_owned(),
        controls: store
            .controls()
            .iter()
            .copied()
            .enumerate()
            .map(|(index, control)| {
                let event = (control == SportsControl::Details)
                    .then(|| focus.event.clone())
                    .flatten();
                view.action(
                    Press::Control(control, event),
                    control_label(control, store).to_owned(),
                    pane == Pane::Controls(index),
                )
            })
            .collect(),
    };
    let groups = store
        .groups()
        .into_iter()
        .map(|group| {
            let selected = group == focus.group;
            let label = group_label(&group);
            let action = view.action(Press::Group(group), label, selected && pane == Pane::Groups);
            SceneGroup {
                id: action.id,
                label: action.label,
                focused: action.focused,
                disabled: action.disabled,
                selected: selected.then_some(true),
            }
        })
        .collect();
    let next_game = (focus.group == GroupKey::Following)
        .then(|| next_followed(store))
        .flatten()
        .map(|event| {
            let label = next_label(&event);
            view.action(Press::Next(event.key), label, false)
        });
    let empty = store.group_events(&focus.group).is_empty();
    let palette = kit.with_theme(|theme| {
        let guide = theme.guide();
        let hex = |color| format!("#{color:06x}");
        GuidePalette {
            window: Some(hex(guide.window)),
            panel: Some(hex(guide.cell)),
            raised: Some(hex(guide.separator)),
            row_cell: Some(hex(guide.row_cell)),
            accent: Some(hex(guide.now_line)),
            modal_panel: Some(hex(theme.background.panel)),
            resting: Some(format!("#ffffff{RESTING_ALPHA:02x}")),
            ..Default::default()
        }
    });
    SportsSceneSnapshot {
        scale: size.get(),
        text_factor: size.text_factor(),
        covered: covered.then_some(true),
        palette: Some(palette),
        fonts: None,
        header,
        groups,
        next_game,
        empty: empty.then(|| SceneEmpty {
            title: empty_label(store),
            refresh: view.action(Press::Refresh, tr("Update guide").to_owned(), false),
        }),
        guide: (!empty).then(|| guide.get()),
        dialog: dialog(store, &pane, view),
    }
}

fn dialog(store: SportsStore, pane: &Pane, view: &mut Controls<'_>) -> Option<SceneDialog> {
    let (kind, key, message, choices, actions) = match pane {
        Pane::Details(key, selected, failed) => {
            let choices = store
                .choices(key)
                .iter()
                .map(|choice| choice_label(store, choice))
                .collect();
            let actions = store.details_actions(key);
            let focus = details_index(&actions, selected.as_ref());
            (
                SceneDialogKind::Details,
                key,
                failed.then(|| tr("This airing changed or is unavailable").to_owned()),
                Some(choices),
                actions
                    .into_iter()
                    .enumerate()
                    .map(|(index, action)| {
                        let label = details_label(store, key, &action);
                        view.action(Press::Details(key.clone(), action), label, index == focus)
                    })
                    .collect(),
            )
        }
        Pane::StartOver(option, focus, _) => (
            SceneDialogKind::StartOver,
            &option.event,
            Some(tr("How would you like to watch?").to_owned()),
            None,
            [
                (PlaybackIntent::StartOver, tr("Start from beginning")),
                (PlaybackIntent::Live, tr("Watch live")),
            ]
            .into_iter()
            .enumerate()
            .map(|(index, (intent, label))| {
                view.action(
                    Press::StartOver(option.clone(), intent),
                    label.to_owned(),
                    index == *focus,
                )
            })
            .collect(),
        ),
        _ => return None,
    };
    let event = store.event(key);
    Some(SceneDialog {
        kind,
        title: event
            .as_ref()
            .map_or_else(|| tr("Game details").to_owned(), sport_title),
        time: event
            .as_ref()
            .map(|event| event_time(event, store.scores())),
        message,
        choices,
        actions,
        back: view.action(
            Press::DialogBack(key.clone(), kind),
            tr("Back").to_owned(),
            false,
        ),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use iptv_core::sports::LeagueKey;

    #[test]
    fn matching_labels_and_reordered_groups_preserve_exact_press_ids() {
        let group_a = Press::Group(GroupKey::League(LeagueKey("a".into())));
        let group_b = Press::Group(GroupKey::League(LeagueKey("b".into())));
        let mut ids = PressIds {
            epoch: 1,
            next: 0,
            previous: Vec::new(),
        };
        let mut frame = Controls {
            ids: &mut ids,
            current: Vec::new(),
        };
        let first_a = frame.action(group_a.clone(), "League".into(), false).id;
        let first_b = frame.action(group_b.clone(), "League".into(), false).id;
        assert_ne!(first_a, first_b);
        frame.finish();

        let mut reordered = Controls {
            ids: &mut ids,
            current: Vec::new(),
        };
        assert_eq!(reordered.action(group_b, "League".into(), true).id, first_b);
        reordered.finish();

        let mut returned = Controls {
            ids: &mut ids,
            current: Vec::new(),
        };
        assert_ne!(returned.action(group_a, "League".into(), false).id, first_a);
    }

    #[test]
    fn repeated_exact_actions_keep_distinct_renderer_keys() {
        let mut ids = PressIds {
            epoch: 1,
            next: 0,
            previous: Vec::new(),
        };
        let mut render = || {
            let mut frame = Controls {
                ids: &mut ids,
                current: Vec::new(),
            };
            let keys = [
                frame.action(Press::Refresh, "Refresh".into(), false).id,
                frame.action(Press::Refresh, "Refresh".into(), false).id,
            ];
            frame.finish();
            keys
        };
        let keys = render();
        assert_ne!(keys[0], keys[1]);
        assert_eq!(render(), keys);
    }
}
