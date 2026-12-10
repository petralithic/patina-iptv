//! The Sports scene's presentation data and typed pointer actions.

use super::{GuideAction, GuideFonts, GuidePalette, GuideSnapshot, publish_slot};
use nsh_core::element::{JsHost, JsIn, JsOwned, JsValue, PropError, TsTypes};
use nsh_core::prelude::*;

/// The scene after Rust applied localization, focus and spoiler policy.
#[derive(Debug, Clone, Default, PartialEq, JsObject)]
pub struct SportsSceneSnapshot {
    pub scale: f32,
    pub text_factor: f32,
    #[prop(skip_none)]
    pub covered: Option<bool>,
    #[prop(skip_none)]
    pub palette: Option<GuidePalette>,
    #[prop(skip_none)]
    pub fonts: Option<GuideFonts>,
    pub header: SceneHeader,
    pub groups: Vec<SceneGroup>,
    #[prop(skip_none)]
    pub next_game: Option<SceneAction>,
    #[prop(skip_none)]
    pub empty: Option<SceneEmpty>,
    #[prop(skip_none)]
    pub guide: Option<GuideSnapshot>,
    #[prop(skip_none)]
    pub dialog: Option<SceneDialog>,
}

#[derive(Debug, Clone, Default, PartialEq, JsObject)]
pub struct SceneHeader {
    pub height: f32,
    pub preview: ScenePreview,
    pub league: String,
    pub title: String,
    #[prop(skip_none)]
    pub time: Option<String>,
    #[prop(skip_none)]
    pub watch: Option<String>,
    pub back: SceneAction,
    pub back_icon: String,
    pub controls: Vec<SceneAction>,
}

/// Geometry and labels for the existing native preview, which stays in Rust.
#[derive(Debug, Clone, Default, PartialEq, JsObject)]
pub struct ScenePreview {
    pub width: f32,
    pub height: f32,
    pub playing: bool,
    #[prop(skip_none)]
    pub label: Option<String>,
    #[prop(skip_none)]
    pub idle_label: Option<String>,
    #[prop(skip_none)]
    pub art_src: Option<String>,
}

/// An opaque ID resolves to the exact action in Rust's current scene.
#[derive(Debug, Clone, Default, PartialEq, JsObject)]
pub struct SceneAction {
    pub id: String,
    pub label: String,
    #[prop(skip_none)]
    pub focused: Option<bool>,
    #[prop(skip_none)]
    pub disabled: Option<bool>,
}

impl SceneAction {
    fn offers(&self, id: &str) -> bool {
        !id.is_empty() && self.id == id && !self.disabled.unwrap_or(false)
    }
}

#[derive(Debug, Clone, PartialEq, JsObject)]
pub struct SceneGroup {
    pub id: String,
    pub label: String,
    #[prop(skip_none)]
    pub focused: Option<bool>,
    #[prop(skip_none)]
    pub disabled: Option<bool>,
    #[prop(skip_none)]
    pub selected: Option<bool>,
}

#[derive(Debug, Clone, PartialEq, JsObject)]
pub struct SceneEmpty {
    pub title: String,
    pub refresh: SceneAction,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PropEnum)]
pub enum SceneDialogKind {
    Details,
    #[prop(rename = "start-over")]
    StartOver,
}

#[derive(Debug, Clone, PartialEq, JsObject)]
pub struct SceneDialog {
    pub kind: SceneDialogKind,
    pub title: String,
    #[prop(skip_none)]
    pub time: Option<String>,
    #[prop(skip_none)]
    pub message: Option<String>,
    #[prop(skip_none)]
    pub choices: Option<Vec<String>>,
    pub actions: Vec<SceneAction>,
    pub back: SceneAction,
}

#[derive(Debug, Clone, PartialEq)]
pub enum SportsSceneAction {
    Guide(GuideAction),
    Press(String),
}

impl JsValue for SportsSceneAction {
    fn ts_type(types: &mut TsTypes) -> String {
        types.declare("SportsSceneAction", |types| {
            let guide = GuideAction::ts_type(types);
            format!(
                "export type SportsSceneAction = {guide} | {{ type: \"press\"; id: string }};\n"
            )
        })
    }

    fn from_js(value: JsIn<'_>) -> Result<Self, PropError> {
        let kind = value.field("type")?;
        if kind.get().as_string().as_deref() == Some("press") {
            String::from_js(value.field("id")?.get()).map(Self::Press)
        } else {
            GuideAction::from_js(value).map(Self::Guide)
        }
    }

    fn to_js<'a>(&self, host: &'a dyn JsHost) -> Result<JsOwned<'a>, PropError> {
        match self {
            Self::Guide(action) => action.to_js(host),
            Self::Press(id) => {
                let value = JsOwned::new(host, host.new_object()?);
                let raw = value.get().raw();
                host.set_field(raw, "type", host.new_string("press")?)?;
                host.set_field(raw, "id", id.to_js(host)?.into_raw())?;
                Ok(value)
            }
        }
    }
}

impl SportsSceneSnapshot {
    pub(crate) fn permits(&self, action: &SportsSceneAction) -> bool {
        let visible = !self.covered.unwrap_or(false);
        match action {
            SportsSceneAction::Guide(action) => {
                let scroll = matches!(action, GuideAction::Scroll { .. });
                (scroll || visible && self.dialog.is_none())
                    && self
                        .guide
                        .as_ref()
                        .is_some_and(|guide| guide.permits(action))
            }
            SportsSceneAction::Press(id) if visible => {
                if let Some(dialog) = &self.dialog {
                    dialog.back.offers(id) || dialog.actions.iter().any(|action| action.offers(id))
                } else {
                    self.header.back.offers(id)
                        || self.header.controls.iter().any(|action| action.offers(id))
                        || self.groups.iter().any(|group| {
                            group.id == *id && !id.is_empty() && !group.disabled.unwrap_or(false)
                        })
                        || self
                            .next_game
                            .as_ref()
                            .is_some_and(|action| action.offers(id))
                        || self
                            .empty
                            .as_ref()
                            .is_some_and(|empty| empty.refresh.offers(id))
                }
            }
            SportsSceneAction::Press(_) => false,
        }
    }
}

#[derive(Clone, Copy)]
struct SceneSlot(Prop<Children>);

/// Registers the optional lazy TSX scene from the App's entry point.
pub fn provide_scene_slot(children: Prop<Children>) {
    provide_context(SceneSlot(children));
}

pub(crate) fn scene_slot_available() -> bool {
    use_context::<SceneSlot>().is_some()
}

/// Places the scene on the existing Rust overlay and exposes its state.
pub fn scene_slot(
    snapshot: impl Fn() -> SportsSceneSnapshot + 'static,
    interactive: impl Fn() -> bool + 'static,
    dispatch: impl Fn(SportsSceneAction) + 'static,
) -> Option<View> {
    let SceneSlot(children) = use_context()?;
    Some(publish_slot(children, snapshot, interactive, dispatch))
}
