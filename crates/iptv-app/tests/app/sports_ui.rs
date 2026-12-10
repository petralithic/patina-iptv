//! Sports fixture journeys through the actual native screen on a controlled clock.

use std::time::Duration;

use nsh_core::{
    Size,
    platform::{Idiom, Os},
    prelude::px,
};
use nsh_engine::EngineConfig;

use crate::Headless;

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
    step(app.wait_for("id:sports-focused-event >> text:Northport – Lake City"));
    app
}

#[test]
fn remote_skips_certified_gap_and_returns_to_the_same_game() {
    let Some(_home) = isolated!() else { return };
    let mut app = open(Idiom::Tv);
    step(app.press_key("right"));
    step(app.wait_for("id:sports-focused-event >> text:Northport – Summit"));
    step(app.wait_for("id:sports-preview >> text:Arena 1"));

    step(app.press_key("enter"));
    step(app.wait_for("id:sports-details-title >> text:Northport – Summit"));
    step(app.press_key("escape"));
    step(app.wait_for_gone("id:sports-details-title", Duration::from_secs(3)));
    step(app.wait_for("id:sports-focused-event >> text:Northport – Summit"));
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
    step(app.wait_for("id:sports-focused-event >> text:Northport – Lake City"));
}
