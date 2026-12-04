// RUSTSEC-2026-0620: the 4.x AVX-512 backend must never be selected.
// This, .cargo/config.toml and the audit ignore all go once nothing in
// either lockfile is on curve25519-dalek 4.x.
// Cargo-fuzz and environment RUSTFLAGS can replace .cargo/config.toml.
// Check the actual target cfg, not the host architecture.
fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    if std::env::var("CARGO_CFG_TARGET_ARCH").as_deref() == Ok("x86_64") {
        assert_eq!(
            std::env::var("CARGO_CFG_CURVE25519_DALEK_BACKEND").as_deref(),
            Ok("serial"),
            "curve25519-dalek 4.x requires --cfg curve25519_dalek_backend=\"serial\" (RUSTSEC-2026-0620)"
        );
    }
}
