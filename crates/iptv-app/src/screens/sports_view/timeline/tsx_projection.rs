//! Adapts the native Sports store and timeline to the TSX guide.

use iptv_core::sports::EventKey;
use nsh_core::prelude::*;

use super::{
    Pane, ROW, RowKey, SportsStore, TEAM_WIDTH, TICK_STEP, TeamRow, Timeline, VIEW_SECONDS,
    event_time, ruler_parts, sport_title,
};
use crate::kit::{
    clock,
    facts::{Kit, TouchHook},
    i18n::tr,
    scale::Scale,
};
use crate::sports_ui::{
    self, GuideAction, GuideCellId, GuidePalette, GuideProgram, GuideRow, GuideScroll,
    GuideSegment, GuideSnapshot, GuideTick, GuideUnscheduled, GuideUnscheduledProgram,
};

use crate::stores::sports::artwork::TeamArtwork;

#[derive(Clone, Copy, Default, PartialEq)]
struct ScrollRevision(u64);

pub(super) fn grid(
    store: SportsStore,
    kit: Kit,
    touch: TouchHook,
    size: Scale,
    rows: Memo<Vec<TeamRow>>,
    projection: Memo<Timeline>,
    covered: impl Fn() -> bool + Copy + 'static,
) -> Option<View> {
    if !sports_ui::has_slot() {
        return None;
    }
    let (snapshot, width, input) = project(store, kit, touch, size, rows, projection);
    sports_ui::slot(
        move || snapshot.get(),
        move || !covered() && !matches!(store.pane(), Pane::Details(..) | Pane::StartOver(..)),
        input,
    )
    .map(|view| view.on_layout(move |bounds: &Bounds<Points>| width.set(bounds.size.width.0)))
}

pub(super) fn project(
    store: SportsStore,
    kit: Kit,
    touch: TouchHook,
    size: Scale,
    rows: Memo<Vec<TeamRow>>,
    projection: Memo<Timeline>,
) -> (
    Memo<GuideSnapshot>,
    Signal<f32>,
    impl Fn(GuideAction) + Copy + 'static,
) {
    let width = signal(0.0_f32);
    let scroll_left = signal(0.0_f32);
    let scroll_top = signal(0.0_f32);
    let offset = computed(move || (width.get() - size.of(TEAM_WIDTH)).max(0.0));
    let pixels_per_second = move || offset.get() / VIEW_SECONDS;
    let scroll_to = signal(None::<GuideScroll>);
    let revision = global::<ScrollRevision>();
    let pointer_target = stored(None::<(RowKey, EventKey)>);
    let previous_view = stored(None);
    let follow_focus = computed(move || {
        let focus = store.focus();
        (
            focus.group,
            focus.row,
            focus.event,
            focus.anchor,
            store.pan_reset(),
            matches!(store.pane(), Pane::Grid),
        )
    });

    let snapshot = computed(move || {
        let focus = store.focus();
        let palette = kit.with_theme(|theme| {
            let guide = theme.guide();
            let hex = |color| format!("#{color:06x}");
            GuidePalette {
                window: Some(hex(theme.background.window)),
                panel: Some(hex(guide.cell)),
                row_cell: Some(hex(guide.row_cell)),
                accent: Some(hex(guide.now_line)),
                ..Default::default()
            }
        });
        projection.with(|band| {
            let scale = pixels_per_second();
            let mut snapshot = GuideSnapshot {
                scale: size.get(),
                lane_width: size.of(TEAM_WIDTH),
                timeline_width: band.duration() as f32 * scale,
                clock_label: clock::time_only(store.now()),
                date_label: clock::date_only(store.now()),
                now_left: band.offset(store.now()).map(|time| time as f32 * scale),
                focus: match (&focus.row, &focus.event, store.pane()) {
                    (Some(row), Some(event), Pane::Grid) => Some(GuideCellId {
                        row_id: row_id(row),
                        event_id: event.0.clone(),
                    }),
                    _ => None,
                },
                palette: Some(palette),
                scroll_to: scroll_to.get(),
                ..Default::default()
            };
            let tick_step = if size.enlarged_text() {
                TICK_STEP * 2
            } else {
                TICK_STEP
            };
            build_ruler(&mut snapshot, band, scale, tick_step, store.now());
            build_rows(&mut snapshot, band, scale, &rows.get(), store);
            snapshot
        })
    });
    let input = move |action| match action {
        GuideAction::Focus(target) if matches!(store.pane(), Pane::Grid) => {
            if let Some((row, event)) = target_in(&rows.get_untracked(), target) {
                pointer_target.with(|previous| *previous = Some((row.clone(), event.clone())));
                store.focus_event(&row, &event);
            }
        }
        GuideAction::Activate(target) => {
            if let Some((row, event)) = target_in(&rows.get_untracked(), target) {
                super::click(store, touch, &row, &event);
            }
        }
        GuideAction::Scroll { left, top } => {
            scroll_left.set(left);
            scroll_top.set(top);
        }
        GuideAction::Focus(_) => {}
    };

    effect(move || {
        let (group, row, event, anchor, reset, grid) = follow_focus.get();
        let plot = offset.get();
        let scale = pixels_per_second();
        if plot == 0.0 || !grid {
            return;
        }
        untracked(|| {
            let view = (group, reset);
            let snap = previous_view
                .with(|previous| previous.replace(view.clone()).as_ref() != Some(&view));
            let from_pointer =
                pointer_target
                    .with(Option::take)
                    .is_some_and(|(pointer_row, pointer_event)| {
                        row.as_ref() == Some(&pointer_row) && event.as_ref() == Some(&pointer_event)
                    });
            if !snap && (from_pointer || !kit.keys_shown()) {
                return;
            }
            let current = scroll_left.get_untracked();
            let left = projection
                .with_untracked(|band| band.offset(anchor))
                .map(|anchor| anchor as f32 * scale)
                .map_or(current, |x| {
                    if !snap && (current..current + plot * 0.83).contains(&x) {
                        current
                    } else {
                        (x - plot * 0.3).max(0.0)
                    }
                });
            let current_top = scroll_top.get_untracked();
            let top = if row.is_some() {
                let lane = rows.with_untracked(|rows| {
                    rows.iter()
                        .take_while(|item| Some(&item.key) != row.as_ref())
                        .filter(|item| item.key != RowKey::Unscheduled)
                        .map(|item| item.lanes)
                        .sum::<usize>()
                });
                (lane.saturating_sub(3) as f32) * size.whole(ROW)
            } else {
                current_top
            };
            if left != current || top != current_top {
                let id = revision.get_untracked().0.wrapping_add(1);
                revision.set(ScrollRevision(id));
                scroll_to.set(Some(GuideScroll {
                    id: id.to_string(),
                    left,
                    top,
                }));
            }
        });
    });
    (snapshot, width, input)
}

fn row_id(key: &RowKey) -> String {
    match key {
        RowKey::Team(key) => format!("team:{}", key.0),
        RowKey::Unresolved => "unresolved".to_owned(),
        RowKey::Unscheduled => "unscheduled".to_owned(),
    }
}

fn target_in(rows: &[TeamRow], target: GuideCellId) -> Option<(RowKey, EventKey)> {
    let row = rows.iter().find(|row| row_id(&row.key) == target.row_id)?;
    let item = row
        .cells
        .iter()
        .find(|cell| cell.event.key.0 == target.event_id)?;
    Some((row.key.clone(), item.event.key.clone()))
}

fn build_ruler(
    snapshot: &mut GuideSnapshot,
    band: &Timeline,
    pixels_per_second: f32,
    step: i64,
    now: i64,
) {
    let window = band.window();
    let (segments, ticks) = ruler_parts(
        band,
        window.start(),
        0.0,
        snapshot.timeline_width,
        pixels_per_second,
        step,
    );
    snapshot.segments = segments
        .into_iter()
        .enumerate()
        .map(|(index, (left, end))| GuideSegment {
            id: format!("ruled-{index}"),
            left,
            width: end - left,
            resumes_label: None,
        })
        .collect();
    for gap in band.breaks() {
        if let (Some(left), Some(right)) = (band.offset(gap.start()), band.offset(gap.end())) {
            snapshot.segments.push(GuideSegment {
                id: format!("break-{}", gap.start()),
                left: left as f32 * pixels_per_second,
                width: (right - left) as f32 * pixels_per_second,
                resumes_label: Some(clock::label(gap.end(), now)),
            });
        }
    }
    snapshot.ticks = ticks
        .into_iter()
        .map(|tick| GuideTick {
            id: tick.instant.to_string(),
            left: tick.x,
            width: tick.width,
            label: tick.label(),
        })
        .collect();
}

fn build_rows(
    snapshot: &mut GuideSnapshot,
    band: &Timeline,
    scale: f32,
    rows: &[TeamRow],
    store: SportsStore,
) {
    let artwork = TeamArtwork::current();
    let scores = store.scores();
    let window = band.window();
    for row in rows {
        let id = row_id(&row.key);
        if row.key == RowKey::Unscheduled {
            snapshot.unscheduled = Some(GuideUnscheduled {
                id,
                label: tr("Time to be announced").into(),
                cells: row
                    .cells
                    .iter()
                    .map(|cell| {
                        let label = sport_title(&cell.event);
                        GuideUnscheduledProgram {
                            id: cell.event.key.0.clone(),
                            accessible_label: label.clone(),
                            label,
                            playing: None,
                        }
                    })
                    .collect(),
            });
            continue;
        }
        snapshot.rows.push(GuideRow {
            id,
            label: row
                .name
                .clone()
                .unwrap_or_else(|| tr("Other sports").to_owned()),
            logo_src: artwork
                .and_then(|artwork| artwork.logo(&row.key))
                .map(|src| src.to_string()),
            initials: row.initials.clone(),
            mark_color: None,
            playing: None,
            lanes: u32::try_from(row.lanes).ok().filter(|lanes| *lanes > 1),
            cells: row
                .cells
                .iter()
                .filter_map(|cell| {
                    let interval = cell.event.interval?;
                    let left = band.offset(interval.start().max(window.start()))? as f32 * scale;
                    let right = band.offset(interval.end().min(window.end()))? as f32 * scale;
                    let label = sport_title(&cell.event);
                    (right > left).then(|| GuideProgram {
                        id: cell.event.key.0.clone(),
                        accessible_label: format!("{label} · {}", event_time(&cell.event, scores)),
                        label,
                        left,
                        width: right - left,
                        lane: u32::try_from(cell.lane).ok().filter(|lane| *lane > 0),
                        playing: None,
                    })
                })
                .collect(),
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use iptv_core::sports::Interval;
    use iptv_presentation::sports::Coverage;

    #[test]
    fn ruler_ticks_use_the_plot_time_scale() {
        let start = 1_800_000_000;
        let window = Interval::new(start, start + 4 * 60 * 60).unwrap();
        let band = Timeline::new(window, start, Coverage::Unverified, &[]);
        let mut snapshot = GuideSnapshot {
            scale: 0.875,
            timeline_width: 800.0,
            ..Default::default()
        };
        let pixels_per_second = snapshot.timeline_width / VIEW_SECONDS;

        build_ruler(&mut snapshot, &band, pixels_per_second, TICK_STEP, start);

        assert!(snapshot.ticks.len() >= 6);
        assert_eq!(snapshot.segments[0].width, snapshot.timeline_width);
        for tick in snapshot.ticks {
            let instant = tick.id.parse::<i64>().unwrap();
            let expected = band.offset(instant).unwrap() as f32 * pixels_per_second;
            assert_eq!(tick.left, expected);
        }
    }
}
