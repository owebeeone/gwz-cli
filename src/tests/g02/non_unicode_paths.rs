//! A path that is not valid Unicode cannot travel in a request: it is refused
//! rather than sent with its bytes replaced. Such names are built from bytes
//! here and never created on disk.

#[cfg(unix)]
mod unix {
    use std::os::unix::ffi::OsStrExt;

    use super::super::*;

    #[test]
    fn a_working_directory_that_is_not_unicode_is_refused_not_altered() {
        let cwd = std::path::Path::new(std::ffi::OsStr::from_bytes(b"/work/\xff"));
        for args in [vec!["status"], vec!["add", "."]] {
            let args = args.into_iter().map(str::to_owned).collect();

            let Err(error) = parse_args_with_request_id(args, "req_unicode", cwd) else {
                panic!("the path cannot be sent exactly");
            };

            assert!(
                error.message.contains("is not valid Unicode"),
                "{}",
                error.message
            );
            assert!(error.message.contains("\\xFF"), "{}", error.message);
        }
    }
}
