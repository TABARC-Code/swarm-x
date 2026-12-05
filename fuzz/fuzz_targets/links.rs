//! Someone's message, looked over for web addresses and made into what
//! the window shows: never a panic, and every address found is one that
//! may be opened (http or https, nothing unseen in it).
#![no_main]

libfuzzer_sys::fuzz_target!(|bytes: &[u8]| {
    let text = String::from_utf8_lossy(bytes);
    for range in swarm_app::links::find(&text) {
        let link = &text[range];
        let lower = link.to_ascii_lowercase();
        assert!(lower.starts_with("http://") || lower.starts_with("https://"), "{link:?}");
        assert!(!link.chars().any(|c| c.is_whitespace() || c.is_control()), "{link:?}");
    }
    let _ = swarm_app::links::markdown(&text, false);
    let _ = swarm_app::links::markdown(&text, true);
});
