//! Group membership entries from a few people, signed properly but saying
//! anything, in any shape. Whatever order they come in, everyone works out
//! the same group; and turning away signers with no way in (merge_roster)
//! never changes who that is.
#![no_main]
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::OnceLock;

use arbitrary::Arbitrary;
use swarm_core::channel::{self, ChannelId, RosterAction, RosterEvent};
use swarm_core::identity::Identity;
use swarm_core::store;

#[derive(Arbitrary, Debug)]
struct Entry {
    by: u8,
    subject: u8,
    action: u8,
    /// Which of the earlier entries it comes after.
    after: u16,
}

fn people() -> &'static [Identity] {
    static PEOPLE: OnceLock<Vec<Identity>> = OnceLock::new();
    PEOPLE.get_or_init(|| (0..5).map(|_| Identity::generate()).collect())
}

libfuzzer_sys::fuzz_target!(|entries: Vec<Entry>| {
    let people = people();
    let owner = &people[0];
    let id = ChannelId::new_group(owner.public_key_bytes());
    let first = channel::sign_roster_event(&id, owner, Vec::new(), owner.public_key_bytes(), RosterAction::Joined);
    let mut events: Vec<RosterEvent> = vec![first.clone()];
    for e in entries.iter().take(12) {
        let prev = events.iter().enumerate().filter(|(i, _)| e.after & (1 << i) != 0).map(|(_, p)| channel::event_id(&id, p)).collect();
        let action = match e.action % 4 {
            0 => RosterAction::Joined,
            1 => RosterAction::Left,
            2 => RosterAction::Named { text: "x".into() },
            _ => RosterAction::Timer { seconds: 60 },
        };
        events.push(channel::sign_roster_event(&id, &people[usize::from(e.by % 5)], prev, people[usize::from(e.subject % 5)].public_key_bytes(), action));
    }
    let members = |events: &[RosterEvent]| {
        let mut m: Vec<[u8; 32]> = channel::replay(&id, events).members.into_keys().collect();
        m.sort();
        m
    };
    let all = members(&events);
    let backwards: Vec<RosterEvent> = events.iter().rev().cloned().collect();
    assert_eq!(all, members(&backwards), "the order they arrive in makes no difference");

    // A folder of its own each time, in a vault with a key of zeros.
    static ROUND: AtomicU64 = AtomicU64::new(0);
    static VAULT: OnceLock<PathBuf> = OnceLock::new();
    let vault = VAULT.get_or_init(|| {
        let root = std::env::temp_dir().join(format!("swarm-fuzz-roster-{}", std::process::id()));
        std::fs::create_dir_all(&root).expect("a folder");
        store::open_vault(&root, &store::Keys { seal: Default::default(), names: Default::default() });
        root
    });
    let dir = vault.join(ROUND.fetch_add(1, Ordering::Relaxed).to_string());
    channel::merge_roster(&dir, &id, std::slice::from_ref(&first)).expect("stored");
    // One at a time, as passed on live, then all together, as caught up.
    for event in &backwards {
        channel::merge_roster(&dir, &id, std::slice::from_ref(event)).expect("stored");
    }
    channel::merge_roster(&dir, &id, &backwards).expect("stored");
    let kept = channel::load_roster(&dir, &id).expect("read back");
    assert_eq!(all, members(&kept), "nothing that counts is turned away");
    let _ = std::fs::remove_dir_all(&dir);
});
