use super::*;
use iptv_core::sports::{Interval, WatchStatus};
use iptv_epg::{MatchIndex, Overrides, ParseOptions, PlaylistChannel, parse_xmltv};

fn install_listing(f: &mut Fixture, title: &str, marker: &str, second_feed: bool) -> SourceId {
    let source = f.sources[0];
    let mut guides = vec![feed()];
    if second_feed {
        guides.push(GuideSource {
            feed: FeedId(2),
            url: SecretUrl::new("https://synthetic.invalid/guide-2.xml"),
            ..feed()
        });
    }
    f.store.set_guide_sources(source, &guides).unwrap();

    let xml = format!(
        "<tv><channel id='synthetic.0'><display-name>Synthetic Amber</display-name></channel>
         <programme start='20261114120000 +0000' stop='20261114130000 +0000' channel='synthetic.0'>
         <title>{title}</title><category>NBA</category>{marker}</programme></tv>"
    );
    let parsed = parse_xmltv(xml.as_bytes(), ParseOptions::default()).unwrap();
    let mut index = MatchIndex::new();
    let scratch = tempfile::tempdir().unwrap();
    let mut stage = EpgStage::create_in_store(&f.store, scratch.path()).unwrap();
    let mut listed = Vec::new();
    let mut metas = Vec::new();
    for (i, guide) in guides.into_iter().enumerate() {
        let mut channels = parsed.channels.clone();
        if i > 0 {
            channels[0].display_names = vec!["Synthetic Different Affiliate".into()];
        }
        let priority = 2 - i as i32;
        index.add_source(guide.feed, priority, &channels);
        listed.push((
            guide.feed,
            channels
                .into_iter()
                .map(|channel| ListedChannel {
                    id: channel.id,
                    name: channel.display_names.first().cloned(),
                })
                .collect(),
        ));
        let mut builder = SourceBuilder::new(guide.feed, priority, StoreOptions::default(), NOW);
        for program in parsed.programs.iter().cloned() {
            builder.push_program(program);
        }
        stage
            .begin_feed(guide.feed, priority, StoreOptions::default(), NOW)
            .unwrap();
        for program in builder.finish().schedule("synthetic.0").unwrap().iter() {
            stage.program("synthetic.0", &program.data()).unwrap();
        }
        stage.finish_feed().unwrap();
        metas.push(EpgFeedMeta {
            config: EpgSourceConfig::new(guide.feed, guide.url),
            fetched_at: NOW,
            etag: None,
            last_modified: None,
            bytes: 512,
        });
    }
    let key = ChannelKey::new("synthetic-00");
    let mut matches = index
        .match_channels(
            [PlaylistChannel {
                key: &key,
                tvg_id: Some("synthetic.0"),
                name: "Synthetic Amber",
                tvg_name: None,
            }],
            &Overrides::default(),
        )
        .matches;
    let candidates = matches.remove(&key).unwrap();
    assert_eq!(candidates.len(), if second_feed { 2 } else { 1 });
    let import = EpgImport {
        bindings: vec![(key, candidates[0].clone())],
        listed,
        ..EpgImport::default()
    };
    f.store
        .replace_epg(source, &mut stage, &import, &metas, 0)
        .unwrap();
    let successful = metas
        .iter()
        .map(|meta| (meta.config.id, None))
        .collect::<Vec<_>>();
    f.store
        .record_epg_feed_results(source, &successful)
        .unwrap();
    source
}

fn option_statuses(f: &Fixture) -> Vec<WatchStatus> {
    let snapshot = block_on(f.owner.query_sports(
        Interval::new(NOW, NOW + 2 * HOUR).unwrap(),
        NOW + 10,
        InspectionControl::default(),
    ))
    .unwrap();
    snapshot
        .options
        .iter()
        .map(|choice| choice.option.status)
        .collect()
}

#[test]
fn a_repeated_tvg_id_needs_an_explicit_feed_and_no_guide_overrides_it() {
    let mut f = Fixture::new();
    let source = install_listing(&mut f, "NBA Northport at Lake City", "<live />", true);
    assert_eq!(option_statuses(&f), [WatchStatus::Possible]);

    let target = f.channel(source, 0);
    f.store
        .set_epg_override(
            source,
            &target.content,
            Some(&EpgOverride::for_feed(FEED, "synthetic.0")),
        )
        .unwrap();
    assert!(
        f.store
            .rebind_epg(
                source,
                &ChannelKey::new(target.content.as_str()),
                Some((FEED, "synthetic.0")),
                0
            )
            .unwrap()
    );
    assert_eq!(option_statuses(&f), [WatchStatus::Confirmed]);

    f.store
        .set_epg_override(source, &target.content, Some(&EpgOverride::Disabled))
        .unwrap();
    assert!(option_statuses(&f).is_empty());
}

#[test]
fn xmltv_replay_takes_precedence_over_positive_live_text_and_marker() {
    let mut f = Fixture::new();
    install_listing(
        &mut f,
        "NBA Northport at Lake City Live",
        "<previously-shown /><live />",
        false,
    );
    assert!(option_statuses(&f).is_empty());
}

#[test]
fn a_bare_matchup_is_possible_and_positive_live_evidence_confirms() {
    let mut f = Fixture::new();
    install_listing(&mut f, "NBA Northport at Lake City", "", false);
    assert_eq!(option_statuses(&f), [WatchStatus::Possible]);

    install_listing(&mut f, "NBA Northport at Lake City", "<live />", false);
    assert_eq!(option_statuses(&f), [WatchStatus::Confirmed]);

    install_listing(&mut f, "NBA Northport at Lake City Live", "", false);
    assert_eq!(option_statuses(&f), [WatchStatus::Confirmed]);
}
