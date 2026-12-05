//! A contact's profile picture: any bytes are refused or come out as the
//! square they claim, no bigger than allowed. Never a panic.
#![no_main]

libfuzzer_sys::fuzz_target!(|bytes: &[u8]| {
    if let Some((side, rgb)) = swarm_app::avatar::decode(bytes) {
        assert!(side <= swarm_core::profile::MAX_AVATAR_SIDE && rgb.len() == side * side * 3);
        let _ = swarm_app::avatar::shown(side, &rgb);
    }
});
