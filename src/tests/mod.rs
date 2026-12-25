pub(crate) use super::*;
pub(crate) use clap::Parser;

/// A fake caller directory that is absolute on every platform: parsing refuses a
/// relative `caller_cwd`, and `/cwd` is not absolute on Windows.
pub(crate) fn test_cwd() -> std::path::PathBuf {
    if cfg!(windows) {
        std::path::PathBuf::from(r"C:\cwd")
    } else {
        std::path::PathBuf::from("/cwd")
    }
}

/// An absolute Unix-style operand as the parser resolves it against
/// [`test_cwd`]: unchanged off Windows, on that drive with backslashes on Windows.
pub(crate) fn test_abs(path: &str) -> String {
    if cfg!(windows) {
        format!("C:{}", path.replace('/', "\\"))
    } else {
        path.to_owned()
    }
}

/// A `/`-separated relative or rooted path spelled with the platform separator.
pub(crate) fn native_separators(path: &str) -> String {
    path.replace('/', std::path::MAIN_SEPARATOR_STR)
}

mod g00;
mod g01;
mod g02;
mod g03;
mod g04;
mod g05;
mod g06;
mod g07;
mod g08;
mod g09;
mod g10;
mod g11;
mod g12;
mod g13;
mod g14;
mod g15;
mod m2c;
pub(crate) mod temp_dir;
mod temp_dir_tests;
