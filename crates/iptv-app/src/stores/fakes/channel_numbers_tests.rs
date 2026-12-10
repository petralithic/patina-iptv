//! Lines that name a channel put its number before the name only while
//! channels show their numbers (`guide.show_channel_numbers`), also when
//! the setting changes while they are on screen (#773).
use std::rc::Rc;

use iptv_presentation::chooser::Kind;
use iptv_search::ChannelId;
use nsh_core::element::{Runtime, create_root};
use nsh_core::prelude::*;

use super::{NoTasks, chooser, search};
use crate::stores::{
    chooser::{ChooserStore, HistoryItem},
    ports::{KeyboardPort, NoticePort, StoreNotice},
    search::{SearchRegistry, SearchStore},
};

struct NoUi;

impl NoticePort for NoUi {
    fn notify(&self, notice: StoreNotice) {
        panic!("unexpected store notice: {notice:?}");
    }
}

impl KeyboardPort for NoUi {
    fn dismiss_keyboard(&self) {}
}

#[test]
fn an_open_history_drops_its_numbers_when_they_are_turned_off() {
    let runtime = Runtime::default();
    let _entered = runtime.enter();
    let (owner, (store, shown)) = create_root(|| {
        let shown = signal(true);
        let mut hooks = chooser::hooks();
        hooks.channel_number = Rc::new(move |channel| shown.get().then_some(channel as u32 + 1));
        let port = history_of_local_e();
        let store = ChooserStore::new(port, NoTasks, hooks);
        store.open(Kind::History);
        (store, shown)
    });
    let label = || store.row(0).unwrap().label;
    assert!(label().starts_with("5  Local E · "), "{}", label());
    shown.set(false);
    assert!(label().starts_with("Local E · "), "{}", label());
    owner.dispose();
}

/// A History of Local E, channel 4 of the catalog by its key.
fn history_of_local_e() -> chooser::FakeChooserPort {
    let port = chooser::FakeChooserPort {
        history: vec![HistoryItem {
            name: "Local E".into(),
            listing: None,
            key: "e".into(),
        }],
        ..Default::default()
    };
    port.channels.borrow_mut().insert("e".into(), 4);
    port
}

/// A refresh that moves or removes the channel while the History is open:
/// the number is the channel's in the catalog now, or none.
#[test]
fn an_open_history_numbers_its_channels_in_the_current_catalog() {
    let runtime = Runtime::default();
    let _entered = runtime.enter();
    let port = history_of_local_e();
    let channels = Rc::clone(&port.channels);
    let (owner, store) = create_root(|| {
        let mut hooks = chooser::hooks();
        hooks.channel_number = Rc::new(|channel| Some(channel as u32 + 1));
        let store = ChooserStore::new(port, NoTasks, hooks);
        store.open(Kind::History);
        store
    });
    let label = || store.row(0).unwrap().label;
    assert!(label().starts_with("5  Local E · "), "{}", label());
    channels.borrow_mut().insert("e".into(), 7);
    assert!(label().starts_with("8  Local E · "), "{}", label());
    channels.borrow_mut().clear();
    assert!(label().starts_with("Local E · "), "{}", label());
    owner.dispose();
}

#[test]
fn a_channel_search_result_drops_its_number_when_numbers_are_turned_off() {
    let runtime = Runtime::default();
    let _entered = runtime.enter();
    let (owner, (store, shown)) = create_root(|| {
        let shown = signal(true);
        let mut hooks = search::hooks();
        hooks.channel_numbers_shown = Rc::new(move || shown.get());
        let mut port = search::FakeSearchPort::default();
        port.channel = Some((4, 5, "Local E".into()));
        let store = SearchStore::new(1, SearchRegistry::new(), port, NoTasks, NoUi, NoUi, hooks);
        (store, shown)
    });
    let line = || {
        store
            .channel_row_info(&ChannelId::new(None, "e"))
            .unwrap()
            .0
    };
    assert_eq!(line(), "5   Local E");
    shown.set(false);
    assert_eq!(line(), "Local E");
    owner.dispose();
}
