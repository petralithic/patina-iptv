//! Sports fixture journeys through the actual native screen on a controlled clock.

use std::time::Duration;

use nsh_core::{
    Size,
    platform::{Idiom, Os},
    prelude::px,
};
use nsh_engine::EngineConfig;

use crate::{Headless, personalization::step};

pub(super) const FOCUSED_GAME: &str = "sports-focused-event";

pub(super) fn shows_text(screen: &nsh_testing::Screen, id: &str, expected: &str) -> bool {
    let nodes = screen.layout_nodes();
    let Some(target) = nodes
        .iter()
        .find(|node| !node.hidden && node.test_id.as_deref() == Some(id))
    else {
        return false;
    };
    nodes.iter().any(|node| {
        !node.hidden
            && (node.id == target.id || node.parent == target.id)
            && node
                .text
                .as_ref()
                .is_some_and(|text| text.text.text == expected)
    })
}

pub(super) fn wait_for_text(app: &mut Headless, id: &str, expected: &str, timeout: Duration) {
    step(
        app.wait_until(&format!("{id} shows {expected}"), timeout, |screen| {
            shows_text(screen, id, expected)
        }),
    );
}

fn open(idiom: Idiom) -> Headless {
    let mut config = EngineConfig {
        viewport: Size::new(px(1280.0), px(720.0)),
        ..EngineConfig::new(iptv_app::mount_page_state("sports-guide").unwrap())
    };
    config.environment.idiom = idiom;
    config.environment.os = match idiom {
        Idiom::Tv => Os::Android,
        _ => Os::Linux,
    };
    let mut app = Headless::start_controlled(config).unwrap();
    wait_for_text(
        &mut app,
        FOCUSED_GAME,
        "Northport – Lake City",
        Duration::from_secs(5),
    );
    app
}

#[test]
fn remote_skips_certified_gap_and_returns_to_the_same_game() {
    let Some(_home) = isolated!() else { return };
    let mut app = open(Idiom::Tv);
    step(app.press_key("right"));
    wait_for_text(
        &mut app,
        FOCUSED_GAME,
        "Northport – Summit",
        Duration::from_secs(5),
    );
    step(app.wait_for("id:sports-preview >> text:Arena 1"));

    step(app.press_key("enter"));
    wait_for_text(
        &mut app,
        "sports-details-title",
        "Northport – Summit",
        Duration::from_secs(5),
    );
    step(app.press_key("escape"));
    step(app.wait_for_gone("id:sports-details-title", Duration::from_secs(3)));
    wait_for_text(
        &mut app,
        FOCUSED_GAME,
        "Northport – Summit",
        Duration::from_secs(5),
    );
    step(app.wait_for("id:sports-preview >> text:Arena 1"));
}

#[test]
fn hidden_scores_offer_start_over_before_preview() {
    let Some(_home) = isolated!() else { return };
    let mut app = open(Idiom::Desktop);
    assert!(!app.screen().matches("text:/68–64/").unwrap());
    step(app.press_key("enter"));
    let start_over = "id:sports-start-over >> role:button[Start from beginning]";
    step(app.wait_for(start_over));
    assert!(
        app.screen()
            .accessibility_state(start_over)
            .unwrap()
            .selected
    );
    step(app.wait_for("id:sports-start-over >> role:button[Watch live]"));
    assert!(!app.screen().matches("label:/68–64/").unwrap());
    step(app.press_key("escape"));
    step(app.wait_for_gone("id:sports-start-over", Duration::from_secs(3)));
    wait_for_text(
        &mut app,
        FOCUSED_GAME,
        "Northport – Lake City",
        Duration::from_secs(5),
    );
}
