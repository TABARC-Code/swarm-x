//! A call's sound as a contact might send it: frames one after another
//! into one decoder, empty ones (lost) included. Never a panic, never
//! more than a frame's worth back. libopus itself is C, and not
//! instrumented here: this catches crashes, not much more.
#![no_main]
use swarm_core::call::{AudioDecoder, FRAME_SAMPLES};

libfuzzer_sys::fuzz_target!(|frames: Vec<Vec<u8>>| {
    let mut decoder = AudioDecoder::new().expect("a decoder");
    for frame in frames.iter().take(64) {
        if let Ok(pcm) = decoder.decode(frame) {
            assert!(pcm.len() <= FRAME_SAMPLES);
        }
    }
});
