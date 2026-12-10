//! Sports fixture journeys through the actual native screen on a controlled clock.

use std::time::Duration;

use nsh_core::{
    Size,
    platform::{Idiom, Os},
    prelude::px,
};
use nsh_engine::EngineConfig;

use crate::{Headless, personalization::step};

#[test]
fn fixture_browsing_waits_for_consent_and_back_returns_to_setup() {
    fn here() {}
    let Some(_home) = crate::isolated::run_with_env(
        std::any::type_name_of_val(&here),
        &[
            ("PATINA_SPORTS_HUB", "1"),
            ("PATINA_TEST_SPORTS_FIXTURES", "1"),
        ],
    ) else {
        return;
    };
    let mut config = EngineConfig {
        viewport: Size::new(px(1280.0), px(720.0)),
        ..EngineConfig::new(nsh_core::element::Root::of::<iptv_app::App>())
    };
    config.environment.idiom = Idiom::Desktop;
    #[cfg(all(
        feature = "sports-hub-tsx",
        any(target_os = "linux", target_os = "macos", windows)
    ))]
    {
        config.app = nsh_engine::Bundle::source(
            include_str!(concat!(env!("OUT_DIR"), "/patina.js")).to_owned(),
        )
        .into();
        config.ui_sets.extend([
            nsh_base::registry_of([nsh_base::parts::core as nsh_base::parts::Part]),
            iptv_app::registry(),
        ]);
    }
    let mut app = Headless::start_controlled(config).unwrap();
    let from_setup = "id:wizard-welcome-sports";
    let consent = "id:sports-screen >> role:button[Turn on NBA fixture data]";
    step(app.press(from_setup));
    step(app.wait_for(consent));
    assert!(!app.screen().matches("text:Northport – Lake City").unwrap());

    step(app.press(consent));
    wait_for_text(
        &mut app,
        FOCUSED_GAME,
        "Northport – Lake City",
        Duration::from_secs(5),
    );
    wait_for_text(
        &mut app,
        "sports-watch-state",
        "No verified local channel",
        Duration::from_secs(5),
    );
    step(app.wait_for("id:sports-screen >> role:button[Add a playlist]"));
    step(app.press_key("escape"));
    step(app.wait_for_gone("id:sports-screen", Duration::from_secs(3)));
    step(app.wait_for(from_setup));
}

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
