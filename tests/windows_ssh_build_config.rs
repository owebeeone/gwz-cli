//! The Windows build must enable libssh2's WinCNG ECDH key exchanges.
//!
//! Without `LIBSSH2_ECDSA_WINCNG`, gwz on Windows offers only the
//! diffie-hellman-group key exchanges, which GitHub no longer accepts, so every
//! SSH connection fails ("Unable to exchange encryption keys"). `.cargo/config.toml`
//! sets the define for the Windows release target; this test fails if that
//! setting is removed or renamed.

use std::path::Path;

#[test]
fn windows_build_enables_wincng_ecdh_key_exchange() {
    let config = Path::new(env!("CARGO_MANIFEST_DIR")).join(".cargo/config.toml");
    let text = std::fs::read_to_string(&config)
        .unwrap_or_else(|error| panic!("cannot read {}: {error}", config.display()));
    let setting = text
        .lines()
        .map(str::trim)
        .find(|line| line.starts_with("CFLAGS_x86_64_pc_windows_msvc"))
        .unwrap_or_else(|| {
            panic!(
                "{} does not set CFLAGS_x86_64_pc_windows_msvc",
                config.display()
            )
        });
    assert!(
        setting.contains("-DLIBSSH2_ECDSA_WINCNG"),
        "CFLAGS_x86_64_pc_windows_msvc must define LIBSSH2_ECDSA_WINCNG: {setting}"
    );
}
