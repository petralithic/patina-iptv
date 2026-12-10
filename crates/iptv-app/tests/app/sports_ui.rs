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
            (
                "PATINA_TEST_SPORTS_ARTWORK",
                if cfg!(all(
                    feature = "sports-hub-tsx",
                    any(target_os = "linux", target_os = "macos", windows)
                )) {
                    "1"
                } else {
                    "0"
                },
            ),
        ],
    ) else {
        return;
    };
    let mut app = open_setup();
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
    #[cfg(all(
        feature = "sports-hub-tsx",
        any(target_os = "linux", target_os = "macos", windows)
    ))]
    assert_fixture_artwork(&mut app);
    step(app.wait_for("id:sports-screen >> role:button[Add a playlist]"));
    step(app.press_key("escape"));
    step(app.wait_for_gone("id:sports-screen", Duration::from_secs(3)));
    step(app.wait_for(from_setup));
}

#[cfg(all(
    feature = "sports-hub-tsx",
    any(target_os = "linux", target_os = "macos", windows)
))]
#[test]
fn nba_shows_the_next_game_in_the_grid_when_the_schedule_arrives_hours_before_tipoff() {
    fn here() {}
    let Some(_home) = crate::isolated::run_with_env(
        std::any::type_name_of_val(&here),
        &[
            ("PATINA_SPORTS_HUB", "1"),
            ("PATINA_TEST_SPORTS_FIXTURES", "late"),
        ],
    ) else {
        return;
    };
    let mut app = open_setup();
    step(app.press("id:wizard-welcome-sports"));
    step(app.press("id:sports-groups >> role:tab[NBA]"));
    step(app.press("id:sports-screen >> role:button[Turn on NBA fixture data]"));
    wait_for_text(
        &mut app,
        FOCUSED_GAME,
        "Northport – Lake City",
        Duration::from_secs(5),
    );
    step(app.wait_until(
        "the upcoming fixture is inside the Sports grid viewport",
        Duration::from_secs(5),
        fixture_in_grid,
    ));
    step(app.press("id:sports-screen >> role:button[Now]"));
    step(app.wait_until(
        "Now shows the overnight timeline before the upcoming fixture",
        Duration::from_secs(5),
        |screen| {
            screen.matches("id:sports-guide-grid").unwrap()
                && shows_text(screen, FOCUSED_GAME, "Northport – Lake City")
                && !fixture_in_grid(screen)
        },
    ));
}

#[cfg(all(
    feature = "sports-hub-tsx",
    any(target_os = "linux", target_os = "macos", windows)
))]
fn fixture_in_grid(screen: &nsh_testing::Screen) -> bool {
    let nodes = screen.layout_nodes();
    let Some(grid) = nodes
        .iter()
        .find(|node| !node.hidden && node.test_id.as_deref() == Some("sports-guide-grid"))
    else {
        return false;
    };
    let Some(plot) = nodes.iter().find(|node| {
        !node.hidden
            && node.scroll.as_ref().is_some_and(|scroll| scroll.horizontal)
            && node.bounds.origin.x.0 > grid.bounds.origin.x.0
            && node.bounds.origin.y.0 > grid.bounds.origin.y.0
    }) else {
        return false;
    };
    nodes.iter().any(|node| {
        let left = node.bounds.origin.x.0.max(plot.bounds.origin.x.0);
        let right = (node.bounds.origin.x.0 + node.bounds.size.width.0)
            .min(plot.bounds.origin.x.0 + plot.bounds.size.width.0);
        !node.hidden
            && node
                .test_id
                .as_ref()
                .is_some_and(|id| id.starts_with("sports-cell/"))
            && right - left >= 32.0
            && node.bounds.origin.y.0 >= grid.bounds.origin.y.0
            && node.bounds.origin.y.0 + 16.0 < grid.bounds.origin.y.0 + grid.bounds.size.height.0
    })
}

fn open_setup() -> Headless {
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
    Headless::start_controlled(config).unwrap()
}

#[cfg(all(
    feature = "sports-hub-tsx",
    any(target_os = "linux", target_os = "macos", windows)
))]
fn assert_fixture_artwork(app: &mut Headless) {
    use nsh_core::{EventKind, EventPayload, prelude::DevicePixels};

    let find_logo = |screen: &nsh_testing::Screen| {
        screen
            .layout_nodes()
            .into_iter()
            .find(|node| node.test_id.as_deref() == Some("sports-team-logo"))
            .map(|node| node.id)
    };
    step(app.wait_until(
        "approved artwork reaches the Sports guide",
        Duration::from_secs(5),
        |screen| find_logo(screen).is_some(),
    ));
    let image = find_logo(app.screen()).expect("mounted artwork image");
    // Headless records image nodes. The platform normally dispatches this once
    // it loads the approved PNG.
    app.engine().control().dispatch_event(
        image,
        EventKind::Load,
        EventPayload::Image(Size::new(DevicePixels(16), DevicePixels(16))),
    );
    step(app.wait_until(
        "the loaded team mark replaces its initials",
        Duration::from_secs(5),
        |screen| {
            !screen.layout_nodes().iter().any(|node| {
                !node.hidden
                    && node
                        .text
                        .as_ref()
                        .is_some_and(|text| text.text.text == "NP")
            })
        },
    ));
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
