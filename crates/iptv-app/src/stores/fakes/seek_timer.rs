//! Exercises a seek draft timer on a live and a retired player window.

use nsh_core::element::{Root, create_root};

use crate::stores::window::FixtureStores;

use super::*;

fn timer_controller(owner: Owner, player: PlayerStore, native: Player) -> SeekController {
    let shared = SharedStore::new();
    let chrome = crate::root::chrome::build_chrome_store(owner, shared.settings_facts());
    let panels = crate::root::panels::build_panels_store(shared.epoch());
    crate::root::player::build_seek_controller(owner, player, native, shared, chrome, panels)
}

#[component]
fn SeekTimerHarness() -> impl IntoElement {
    let main_owner = Owner::current();
    let (main, native) = crate::root::player::build_player_store();
    FixtureStores::default().with(main).provide();
    let main_seek = timer_controller(main_owner, main, native);
    let (secondary_owner, (secondary, secondary_seek)) = create_root(|| {
        let (secondary, native) = crate::root::player::build_secondary_player_store(main_owner, 1);
        FixtureStores::default().with(secondary).provide();
        (
            secondary,
            timer_controller(Owner::current(), secondary, native),
        )
    });
    cleanup(move || {
        if secondary_owner.is_live() {
            secondary_owner.dispose();
        }
    });
    view()
        .child(
            view()
                .label("Arm seek")
                .w(px(220.))
                .h(px(40.))
                .on_press(move || {
                    main.command(PlayerCommand::SetSeekTarget(Some(200)));
                    main_seek.commit_later(COMMIT_AFTER);
                }),
        )
        .child(
            view()
                .label("Arm and retire secondary")
                .w(px(220.))
                .h(px(40.))
                .on_press(move || {
                    main.command(PlayerCommand::SetSeekTarget(Some(333)));
                    secondary.command(PlayerCommand::SetSeekTarget(Some(400)));
                    secondary_seek.commit_later(COMMIT_AFTER);
                    secondary_owner.dispose();
                }),
        )
        .child(text(move || match main.seek_target() {
            Some(target) => format!("Main seek {target}"),
            None => "Main seek clear".to_owned(),
        }))
}

#[test]
fn seek_timer_runs_on_its_live_window_and_leaves_main_alone_after_secondary_close() {
    let mut config = nsh_engine::EngineConfig::new(Root::of::<SeekTimerHarness>());
    config.clock = nsh_core::time::Clock::manual(std::time::SystemTime::UNIX_EPOCH);
    let mut app = nsh_testing::Headless::start(config).unwrap();
    app.wait_for("text:Main seek clear").unwrap();
    app.press("label:Arm seek").unwrap();
    app.wait_for("text:Main seek 200").unwrap();
    app.fast_forward(COMMIT_AFTER).unwrap();
    app.wait_for("text:Main seek clear").unwrap();

    app.press("label:Arm and retire secondary").unwrap();
    app.fast_forward(COMMIT_AFTER).unwrap();
    app.wait_for("text:Main seek 333").unwrap();
}
