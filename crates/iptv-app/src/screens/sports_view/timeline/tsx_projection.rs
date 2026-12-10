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

pub(super) fn grid(
    store: SportsStore,
    kit: Kit,
    touch: TouchHook,
    size: Scale,
    rows: Memo<Vec<TeamRow>>,
    projection: Memo<Timeline>,
    covered: impl Fn() -> bool + Copy + 'static,
) -> Option<View> {
    let width = signal(0.0_f32);
    let scroll_left = signal(0.0_f32);
    let scroll_top = signal(0.0_f32);
    let offset = computed(move || (width.get() - size.of(TEAM_WIDTH)).max(0.0));
    let pixels_per_second = move || offset.get() / VIEW_SECONDS;
    let scroll_to = signal(None::<GuideScroll>);
    let revision = stored(0_u64);

    let view = sports_ui::slot(
        move || {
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
                let skip = (scroll_left.get() / scale.max(f32::EPSILON)) as i64;
                let shown = band
                    .instant(skip)
                    .or_else(|| {
                        band.breaks()
                            .find_map(|gap| (band.offset(gap.end())? >= skip).then_some(gap.end()))
                    })
                    .unwrap_or_else(|| band.window().start());
                let mut snapshot = GuideSnapshot {
                    scale: size.get(),
                    lane_width: size.of(TEAM_WIDTH),
                    timeline_width: band.duration() as f32 * scale,
                    clock_label: clock::time_only(store.now()),
                    date_label: clock::date_only(shown),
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
                build_ruler(&mut snapshot, band, scale, store.now());
                build_rows(&mut snapshot, band, scale, &rows.get(), store);
                snapshot
            })
        },
        move || !covered() && !matches!(store.pane(), Pane::Details(..) | Pane::StartOver(..)),
        move |action| match action {
            GuideAction::Focus(target) if matches!(store.pane(), Pane::Grid) => {
                if let Some((row, event)) = target_in(&rows.get_untracked(), target) {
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
        },
    )?;

    effect(move || {
        let focus = store.focus();
        let plot = offset.get();
        let scale = pixels_per_second();
        let anchor = projection.with(|band| band.offset(focus.anchor));
        if plot == 0.0 || !matches!(store.pane(), Pane::Grid) {
            return;
        }
        let row = rows.with(|rows| {
            rows.iter()
                .take_while(|row| Some(&row.key) != focus.row.as_ref())
                .map(|row| row.lanes)
                .sum::<usize>()
        });
        untracked(|| {
            let current = scroll_left.get_untracked();
            let left = anchor
                .map(|anchor| anchor as f32 * scale)
                .map_or(current, |x| {
                    if (current..current + plot * 0.83).contains(&x) {
                        current
                    } else {
                        (x - plot * 0.3).max(0.0)
                    }
                });
            let top = if kit.keys_shown() && focus.row.is_some() {
                (row.saturating_sub(3) as f32) * size.whole(ROW)
            } else {
                scroll_top.get_untracked()
            };
            let id = revision.with(|id| {
                *id = id.wrapping_add(1);
                id.to_string()
            });
            scroll_to.set(Some(GuideScroll { id, left, top }));
        });
    });
    Some(view.on_layout(move |bounds: &Bounds<Points>| width.set(bounds.size.width.0)))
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

fn build_ruler(snapshot: &mut GuideSnapshot, band: &Timeline, scale: f32, now: i64) {
    let window = band.window();
    let step = if crate::wiring::settings::font_factor() > 1.0 {
        TICK_STEP * 2
    } else {
        TICK_STEP
    };
    let (segments, ticks) = ruler_parts(
        band,
        window.start(),
        0.0,
        snapshot.timeline_width,
        scale,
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
                left: left as f32 * scale,
                width: (right - left) as f32 * scale,
                resumes_label: Some(clock::label(gap.end(), now)),
            });
        }
    }
    snapshot.ticks = ticks
        .into_iter()
        .map(|tick| GuideTick {
            id: tick.instant.to_string(),
            left: tick.x,
            label: clock::label(tick.instant, now),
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
            logo_src: None,
            initials: row.initials.clone(),
            mark_color: None,
            playing: None,
            lanes: u32::try_from(row.lanes).ok(),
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
                        lane: u32::try_from(cell.lane).ok(),
                        playing: None,
                    })
                })
                .collect(),
        });
    }
}
