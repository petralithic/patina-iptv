//! What a channel's row and name line show (#773):
//!
//! - With **Channel numbers** off (`guide.show_channel_numbers`), no line
//!   that names a channel carries its number: the guide, the banner over
//!   the video, the channel list.
//! - A list of favorites only (Favorites) marks no row with a star; the
//!   other lists still do.
//! - **The guide opens on** (`channels.playlist_opens`) Favorites opens
//!   the guide there when the playlist has favorites (on the combined
//!   guide, also when another playlist brings them a moment later), and on
//!   All channels when it has none. By default it opens on All channels.
use crate::AppHeadlessExt;
use crate::headless::Headless;
use crate::isolated::Home;
use iptv_providers::{
    SecretUrl,
    model::{M3uSourceConfig, Source, SourceConfig},
};
use iptv_settings::{Settings, Value};
use iptv_store_sqlite::SourcePolicy;
use std::time::Duration;

const M3U: &str = "#EXTM3U\n\
                   #EXTINF:-1 group-title=\"News\",Local A\n\
                   http://example.test/a\n\
                   #EXTINF:-1 group-title=\"News\",Local B\n\
                   http://example.test/b\n\
                   #EXTINF:-1 group-title=\"Sport\",Local C\n\
                   http://example.test/c\n";

/// Any line that starts with a channel number before a name.
const NUMBERED: &str = "text:/^[0-9]+  Local/";

#[track_caller]
fn step(result: Result<(), String>) {
    if let Err(error) = result {
        panic!("{error}");
    }
}

/// Starts the app on the generated playlist with `settings` stored and
/// the channels at `favorites` (0 is Local A) as its favorites.
fn launch(home: &Home, settings: &[(&str, Value)], favorites: &[usize]) -> Headless {
    let dir = crate::isolated::data_dir(home.path());
    std::fs::create_dir_all(&dir).unwrap();
    let mut stored = Settings::new();
    stored
        .set("general.resume_last_channel", Value::Bool(false))
        .unwrap();
    for (key, value) in settings {
        stored.set(key, value.clone()).unwrap();
    }
    std::fs::write(dir.join("settings.json"), stored.to_json_string()).unwrap();
    let playlist = home.path().join("synthetic.m3u");
    std::fs::write(&playlist, M3U).unwrap();
    let mut store = crate::isolated::open_database(dir.join("iptv.sqlite")).unwrap();
    let source = store
        .add_source(&Source {
            name: "Synthetic rows".into(),
            config: SourceConfig::M3u(M3uSourceConfig {
                location: SecretUrl::new(playlist.to_string_lossy()),
                user_agent: None,
                referrer: None,
                origin: None,
            }),
        })
        .unwrap();
    let m = iptv_providers::m3u::parse_m3u(M3U);
    store
        .replace_catalog(source, &m.groups, &m.channels.items, &[], &[])
        .unwrap();
    store
        .set_source_policy(
            source,
            SourcePolicy {
                refresh_on_start: false,
                ..Default::default()
            },
        )
        .unwrap();
    for &channel in favorites {
        store
            .set_favorite(source, &m.channels.items[channel].id, true)
            .unwrap();
    }
    store.set_active_source(source).unwrap();
    drop(store);
    let mut app = crate::cov_data::start();
    // A row of whichever list the guide opens on.
    step(app.wait_for_within(
        "id:guide-row >> text:/Local [ABC]$/",
        Duration::from_secs(20),
    ));
    app
}

fn opens_on_favorites() -> (&'static str, Value) {
    ("channels.playlist_opens", Value::choice("favorites"))
}

#[test]
fn hidden_channel_numbers_stay_hidden_over_the_video() {
    let Some(home) = isolated!() else { return };
    let mut app = launch(
        &home,
        &[("guide.show_channel_numbers", Value::Bool(false))],
        &[],
    );
    step(app.open_guide_groups());
    step(app.press_key("right"));
    // Choose to preview, choose again to watch full screen.
    step(app.press_key("enter"));
    step(app.run_for(Duration::from_millis(500)));
    step(app.wait_outside(
        "Local A plays in the preview",
        Duration::from_secs(5),
        || iptv_app::player_has_source(0),
    ));
    step(app.press_key("enter"));
    step(app.wait_for("id:player-banner >> text:Local A"));
    assert!(!app.screen().matches(NUMBERED).unwrap(), "the banner");
    // The channel list over the video.
    step(app.press_key("left"));
    step(app.wait_for("id:channel-list >> text:Local B"));
    assert!(
        !app.screen().matches(NUMBERED).unwrap(),
        "the channel list: {:?}",
        app.screen().texts()
    );
}

#[test]
fn favorites_rows_carry_no_star_and_other_lists_keep_it() {
    let Some(home) = isolated!() else { return };
    let mut app = launch(&home, &[], &[0, 2]);
    step(app.wait_for("role:grid[All channels]"));
    step(app.wait_for("id:guide-row >> text:★ Local A"));
    step(app.wait_for("id:guide-row >> text:Local B"));
    step(app.wait_for("id:guide-row >> text:★ Local C"));
    // Favorites, two groups further up.
    step(app.open_guide_groups());
    step(app.press_key("up"));
    step(app.press_key("up"));
    step(app.run_for(Duration::from_millis(300)));
    step(app.wait_for("role:grid[Favorites]"));
    step(app.wait_for("id:guide-row >> text:Local C"));
    assert!(
        !app.screen().matches("text:/★ Local/").unwrap(),
        "every row of Favorites is a favorite: {:?}",
        app.screen().texts()
    );
}

#[test]
fn the_guide_asked_to_open_on_favorites_opens_there() {
    let Some(home) = isolated!() else { return };
    let mut app = launch(&home, &[opens_on_favorites()], &[2]);
    step(app.wait_for("role:grid[Favorites]"));
    step(app.wait_for("id:guide-row >> text:Local C"));
    assert!(
        !app.screen()
            .matches("id:guide-ui >> label:Local B")
            .unwrap()
    );
}

/// The combined guide fills one stored playlist at a time: its first
/// screen can hold a playlist without any favorite while another one's
/// favorites arrive a moment later.
#[test]
fn the_combined_guide_opens_on_favorites_another_playlist_brings() {
    let Some(home) = isolated!() else { return };
    let dir = crate::isolated::data_dir(home.path());
    std::fs::create_dir_all(&dir).unwrap();
    let mut stored = Settings::new();
    stored
        .set("general.resume_last_channel", Value::Bool(false))
        .unwrap();
    let (key, value) = opens_on_favorites();
    stored.set(key, value).unwrap();
    std::fs::write(dir.join("settings.json"), stored.to_json_string()).unwrap();
    let mut store = crate::isolated::open_database(dir.join("iptv.sqlite")).unwrap();
    let mut sources = Vec::new();
    for (name, playlist) in [
        (
            "Without favorites",
            "#EXTM3U\n#EXTINF:-1 group-title=\"News\",Plain One\nhttp://example.test/p1\n",
        ),
        ("Synthetic rows", M3U),
    ] {
        let file = home.path().join(format!("{name}.m3u"));
        std::fs::write(&file, playlist).unwrap();
        let source = store
            .add_source(&Source {
                name: name.into(),
                config: SourceConfig::M3u(M3uSourceConfig {
                    location: SecretUrl::new(file.to_string_lossy()),
                    user_agent: None,
                    referrer: None,
                    origin: None,
                }),
            })
            .unwrap();
        let m = iptv_providers::m3u::parse_m3u(playlist);
        store
            .replace_catalog(source, &m.groups, &m.channels.items, &[], &[])
            .unwrap();
        store
            .set_source_policy(
                source,
                SourcePolicy {
                    refresh_on_start: false,
                    ..Default::default()
                },
            )
            .unwrap();
        sources.push((source, m));
    }
    let (first, _) = &sources[0];
    let (second, rows) = &sources[1];
    store
        .set_favorite(*second, &rows.channels.items[2].id, true)
        .unwrap();
    store.set_active_source(*first).unwrap();
    store.set_all_playlists(true).unwrap();
    drop(store);
    let mut app = crate::cov_data::start();
    // Both playlists are on screen.
    step(app.wait_for_within("id:guide-row >> text:/Local C$/", Duration::from_secs(20)));
    step(app.wait_for("role:grid[Favorites]"));
    assert!(
        !app.screen()
            .matches("id:guide-row >> text:Plain One")
            .unwrap(),
        "{:?}",
        app.screen().texts()
    );
}

#[test]
fn the_guide_opens_on_all_channels_by_default() {
    let Some(home) = isolated!() else { return };
    let mut app = launch(&home, &[], &[0]);
    step(app.wait_for("role:grid[All channels]"));
    step(app.wait_for("id:guide-row >> text:★ Local A"));
}

#[test]
fn the_guide_asked_to_open_on_favorites_opens_on_all_channels_without_any() {
    let Some(home) = isolated!() else { return };
    let mut app = launch(&home, &[opens_on_favorites()], &[]);
    step(app.wait_for("role:grid[All channels]"));
    assert!(
        app.screen()
            .matches("id:guide-ui >> label:Local B")
            .unwrap()
    );
}
