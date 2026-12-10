//! Presents the Sports schedule in TSX while Rust owns the route and actions.

use std::rc::Rc;

#[path = "tsx/scene.rs"]
mod scene;
pub use scene::*;

use nsh_core::element::{JsHost, JsIn, JsOwned, JsValue, PropError, TsTypes};
use nsh_core::prelude::*;

/// The visible Sports guide after Rust applied formatting and spoiler policy.
#[derive(Debug, Clone, Default, PartialEq, JsObject)]
pub struct GuideSnapshot {
    /// Patina UI scale.
    pub scale: f32,
    /// Width of the fixed team lane, in points.
    pub lane_width: f32,
    /// Width of the full time band, in points.
    pub timeline_width: f32,
    /// Localized wall clock.
    pub clock_label: String,
    /// Localized date at the start of the visible time band.
    pub date_label: String,
    /// Position of the current-time marker in the band.
    #[prop(skip_none)]
    pub now_left: Option<f32>,
    /// Ruled or collapsed intervals.
    pub segments: Vec<GuideSegment>,
    /// The ticks shown above the guide cells.
    pub ticks: Vec<GuideTick>,
    /// The rows of the current group.
    pub rows: Vec<GuideRow>,
    /// The cell that currently has Rust's focus.
    #[prop(skip_none)]
    pub focus: Option<GuideCellId>,
    /// Events without an announced time.
    #[prop(skip_none)]
    pub unscheduled: Option<GuideUnscheduled>,
    /// Shown when the current group has no listed events.
    #[prop(skip_none)]
    pub empty_label: Option<String>,
    /// Rust's latest request to reveal a focus or return to now.
    #[prop(skip_none)]
    pub scroll_to: Option<GuideScroll>,
    /// Colors that differ from the default Live TV guide.
    #[prop(skip_none)]
    pub palette: Option<GuidePalette>,
    /// Font family overrides supplied by the shell.
    #[prop(skip_none)]
    pub fonts: Option<GuideFonts>,
}

#[derive(Debug, Clone, PartialEq, JsObject)]
pub struct GuideSegment {
    pub id: String,
    pub left: f32,
    pub width: f32,
    #[prop(skip_none)]
    pub resumes_label: Option<String>,
}

#[derive(Debug, Clone, PartialEq, JsObject)]
pub struct GuideTick {
    pub id: String,
    pub left: f32,
    pub width: f32,
    pub label: String,
}

#[derive(Debug, Clone, PartialEq, JsObject)]
pub struct GuideRow {
    pub id: String,
    pub label: String,
    #[prop(skip_none)]
    pub logo_src: Option<String>,
    #[prop(skip_none)]
    pub initials: Option<String>,
    #[prop(skip_none)]
    pub mark_color: Option<String>,
    #[prop(skip_none)]
    pub playing: Option<bool>,
    /// Number of stacked tracks. Omitted for a single track.
    #[prop(skip_none)]
    pub lanes: Option<u32>,
    pub cells: Vec<GuideProgram>,
}

#[derive(Debug, Clone, PartialEq, JsObject)]
pub struct GuideProgram {
    pub id: String,
    pub label: String,
    pub accessible_label: String,
    pub left: f32,
    pub width: f32,
    /// Zero-based track within the row. Omitted for the first track.
    #[prop(skip_none)]
    pub lane: Option<u32>,
    #[prop(skip_none)]
    pub playing: Option<bool>,
}

/// Both identities are needed when an event appears in multiple rows.
#[derive(Debug, Clone, PartialEq, Eq, JsObject)]
pub struct GuideCellId {
    pub row_id: String,
    pub event_id: String,
}

#[derive(Debug, Clone, PartialEq, JsObject)]
pub struct GuideUnscheduled {
    pub id: String,
    pub label: String,
    pub cells: Vec<GuideUnscheduledProgram>,
}

#[derive(Debug, Clone, PartialEq, JsObject)]
pub struct GuideUnscheduledProgram {
    pub id: String,
    pub label: String,
    pub accessible_label: String,
    #[prop(skip_none)]
    pub playing: Option<bool>,
}

/// An offset requested by Rust. Each new request has a distinct ID.
#[derive(Debug, Clone, PartialEq, JsObject)]
pub struct GuideScroll {
    pub id: String,
    pub left: f32,
    pub top: f32,
}

#[derive(Debug, Clone, Default, PartialEq, JsObject)]
pub struct GuidePalette {
    #[prop(skip_none)]
    pub window: Option<String>,
    #[prop(skip_none)]
    pub panel: Option<String>,
    #[prop(skip_none)]
    pub raised: Option<String>,
    #[prop(skip_none)]
    pub row_cell: Option<String>,
    #[prop(skip_none)]
    pub ink: Option<String>,
    #[prop(skip_none)]
    pub bright: Option<String>,
    #[prop(skip_none)]
    pub resting_title: Option<String>,
    #[prop(skip_none)]
    pub secondary: Option<String>,
    #[prop(skip_none)]
    pub accent: Option<String>,
    #[prop(skip_none)]
    pub focus: Option<String>,
    #[prop(skip_none)]
    pub focus_ink: Option<String>,
    #[prop(skip_none)]
    pub modal_panel: Option<String>,
    #[prop(skip_none)]
    pub resting: Option<String>,
    #[prop(skip_none)]
    pub scrim: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, JsObject)]
pub struct GuideFonts {
    #[prop(skip_none)]
    pub sans: Option<String>,
    #[prop(skip_none)]
    pub condensed: Option<String>,
    #[prop(skip_none)]
    pub medium: Option<String>,
}

/// Pointer actions and viewport reports accepted from the rendered schedule.
#[derive(Debug, Clone, PartialEq)]
pub enum GuideAction {
    Focus(GuideCellId),
    Activate(GuideCellId),
    Scroll { left: f32, top: f32 },
}

impl JsValue for GuideAction {
    fn ts_type(types: &mut TsTypes) -> String {
        types.declare("GuideAction", |types| {
            let cell = GuideCellId::ts_type(types);
            format!(
                "export type GuideAction = ({{ type: \"focus\" | \"activate\" }} & {cell}) \
                 | {{ type: \"scroll\"; left: number; top: number }};\n"
            )
        })
    }

    fn from_js(value: JsIn<'_>) -> Result<Self, PropError> {
        let kind = value.field("type")?;
        match kind.get().as_string().as_deref() {
            Some("focus") => GuideCellId::from_js(value).map(Self::Focus),
            Some("activate") => GuideCellId::from_js(value).map(Self::Activate),
            Some("scroll") => Ok(Self::Scroll {
                left: f32::from_js(value.field("left")?.get())?,
                top: f32::from_js(value.field("top")?.get())?,
            }),
            _ => Err(value.expected("a Sports guide focus, activate, or scroll action")),
        }
    }

    fn to_js<'a>(&self, host: &'a dyn JsHost) -> Result<JsOwned<'a>, PropError> {
        let (value, kind) = match self {
            Self::Focus(cell) => (cell.to_js(host)?, "focus"),
            Self::Activate(cell) => (cell.to_js(host)?, "activate"),
            Self::Scroll { left, top } => {
                let value = JsOwned::new(host, host.new_object()?);
                let raw = value.get().raw();
                host.set_field(raw, "left", left.to_js(host)?.into_raw())?;
                host.set_field(raw, "top", top.to_js(host)?.into_raw())?;
                (value, "scroll")
            }
        };
        host.set_field(value.get().raw(), "type", host.new_string(kind)?)?;
        Ok(value)
    }
}

impl GuideSnapshot {
    pub(super) fn permits(&self, action: &GuideAction) -> bool {
        match action {
            GuideAction::Focus(cell) | GuideAction::Activate(cell) => {
                self.rows.iter().any(|row| {
                    row.id == cell.row_id && row.cells.iter().any(|item| item.id == cell.event_id)
                }) || self.unscheduled.as_ref().is_some_and(|row| {
                    row.id == cell.row_id && row.cells.iter().any(|item| item.id == cell.event_id)
                })
            }
            GuideAction::Scroll { left, top } => {
                left.is_finite() && *left >= 0.0 && top.is_finite() && *top >= 0.0
            }
        }
    }
}

/// The Rust-owned state and input of the Sports guide.
#[module]
pub struct SportsUi;

#[module]
impl SportsUi {
    /// A reactive, read-only snapshot of the currently mounted guide.
    pub fn guide(_cx: &mut ModuleCx) -> Signal<GuideSnapshot> {
        global::<GuideSnapshot>()
    }

    /// Reports an action to the active Sports guide.
    pub fn action(action: GuideAction, _cx: &mut ModuleCx) {
        let scroll = matches!(action, GuideAction::Scroll { .. });
        dispatch(action, GuideSnapshot::permits, scroll);
    }

    /// A reactive, read-only snapshot of the Sports scene.
    pub fn scene(_cx: &mut ModuleCx) -> Signal<SportsSceneSnapshot> {
        global::<SportsSceneSnapshot>()
    }

    /// Reports a pointer action to the active scene.
    pub fn scene_action(action: SportsSceneAction, _cx: &mut ModuleCx) {
        let scroll = matches!(action, SportsSceneAction::Guide(GuideAction::Scroll { .. }));
        dispatch(action, SportsSceneSnapshot::permits, scroll);
    }
}

fn dispatch<A: 'static, S: Default + 'static>(
    action: A,
    permits: fn(&S, &A) -> bool,
    scroll: bool,
) {
    let Some(route) = global::<Option<Rc<Route<A>>>>().get_untracked() else {
        return;
    };
    if route.owner.is_live() && global::<S>().with_untracked(|snapshot| permits(snapshot, &action))
    {
        route.owner.run(|| {
            if scroll || (route.interactive)() {
                (route.dispatch)(action);
            }
        });
    }
}

struct Route<A> {
    owner: Owner,
    interactive: Box<dyn Fn() -> bool>,
    dispatch: Box<dyn Fn(A)>,
}

#[derive(Clone, Copy)]
struct GuideSlot(Prop<Children>);

pub(crate) fn provide_slot(children: Prop<Children>) {
    provide_context(GuideSlot(children));
}

pub(crate) fn has_slot() -> bool {
    use_context::<GuideSlot>().is_some() || scene_slot_available()
}

/// Places the lazy JSX child inside an active Sports route. A Rust-only
/// root has no slot and continues through the normal Rust guide rendering.
///
/// Make the snapshot with the route's Rust state. Dispatch receives only
/// visible content identities. It still uses the store's ordinary commands,
/// which revalidate selection and playback. The interactive predicate can
/// reject queued input while another Rust overlay owns focus.
pub fn slot(
    snapshot: impl Fn() -> GuideSnapshot + 'static,
    interactive: impl Fn() -> bool + 'static,
    dispatch: impl Fn(GuideAction) + 'static,
) -> Option<View> {
    let GuideSlot(children) = use_context()?;
    Some(publish_slot(children, snapshot, interactive, dispatch))
}

fn publish_slot<S: Clone + PartialEq + Default + 'static, A: 'static>(
    children: Prop<Children>,
    snapshot: impl Fn() -> S + 'static,
    interactive: impl Fn() -> bool + 'static,
    dispatch: impl Fn(A) + 'static,
) -> View {
    let bridge = global::<Option<Rc<Route<A>>>>();
    let published = global::<S>();
    let route = Rc::new(Route {
        owner: Owner::current(),
        interactive: Box::new(interactive),
        dispatch: Box::new(dispatch),
    });
    bridge.set(Some(Rc::clone(&route)));
    let snapshot = computed(snapshot);
    let publisher = Rc::clone(&route);
    effect(move || {
        if bridge.with_untracked(|current| {
            current
                .as_ref()
                .is_some_and(|route| Rc::ptr_eq(route, &publisher))
        }) {
            published.set(snapshot.get());
        }
    });
    cleanup(move || {
        if bridge.with_untracked(|current| {
            current
                .as_ref()
                .is_some_and(|current| Rc::ptr_eq(current, &route))
        }) {
            bridge.set(None);
            published.set(S::default());
        }
    });
    view()
        .flex_1()
        .min_w(px(0.0))
        .min_h(px(0.0))
        .child(children)
}
