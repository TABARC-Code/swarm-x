//! A file name someone else offered: what it's saved as is always one
//! name, inside the folder chosen, that every system will take.
#![no_main]

use std::path::{Component, Path};

libfuzzer_sys::fuzz_target!(|bytes: &[u8]| {
    let name = swarm_core::transfer::sanitise_name(&String::from_utf8_lossy(bytes));
    let parts: Vec<Component> = Path::new(&name).components().collect();
    assert!(matches!(parts[..], [Component::Normal(_)]), "{name:?}");
    assert!(name.len() <= 200 && !name.contains(['/', '\\', ':', '\0']), "{name:?}");
    assert!(!name.starts_with('.') && !name.ends_with(['.', ' ']), "{name:?}");
    let stem = name.split('.').next().unwrap_or("").trim_end().to_ascii_uppercase();
    assert!(!["CON", "PRN", "AUX", "NUL", "COM1", "LPT1"].contains(&stem.as_str()), "{name:?}");
});
