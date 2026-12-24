//! Reading the three input files without letting a hostile one hang or
//! exhaust memory.
//!
//! Real `grub.cfg`, `grubenv` and `/etc/default/grub` files are 10 to 100 KB.
//! A symlink to `/dev/zero` would otherwise be read until the process dies, and
//! a FIFO with no writer blocks `open` forever. Planting either takes root, so
//! this is hardening, not a boundary.

use std::fs::{self, File};
use std::io::{self, Read};
use std::path::Path;

const MAX_INPUT_BYTES: u64 = 64 * 1024 * 1024;

fn not_regular() -> io::Error {
    io::Error::new(
        io::ErrorKind::InvalidInput,
        "not a regular file (a directory, FIFO or device)",
    )
}

/// Reads the file at `path` as UTF-8 text, refusing anything that isn't a
/// regular file and anything over 64 MiB.
pub(crate) fn read_text(path: &Path) -> io::Result<String> {
    // Looking at the path before opening it is what keeps a FIFO from blocking
    // the open. The second look at the open handle catches a swap in between.
    let before = fs::metadata(path)?;
    if !before.is_file() {
        return Err(not_regular());
    }
    let file = File::open(path)?;
    if !file.metadata()?.is_file() {
        return Err(not_regular());
    }
    read_capped(file, MAX_INPUT_BYTES)
}

/// Some regular files report a size of zero and still produce data (files in
/// `/proc`), so the cap is enforced on the bytes actually read.
fn read_capped(reader: impl Read, cap: u64) -> io::Result<String> {
    let mut bytes = Vec::new();
    reader.take(cap + 1).read_to_end(&mut bytes)?;
    if bytes.len() as u64 > cap {
        return Err(io::Error::new(
            io::ErrorKind::FileTooLarge,
            format!("larger than the {} MiB limit", cap / (1024 * 1024)),
        ));
    }
    String::from_utf8(bytes).map_err(|_| {
        io::Error::new(
            io::ErrorKind::InvalidData,
            "stream did not contain valid UTF-8",
        )
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_reader_that_never_ends_stops_at_the_cap() {
        let err = read_capped(io::repeat(b'a'), 1024 * 1024).unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::FileTooLarge);
        assert!(err.to_string().contains("1 MiB"), "{err}");
    }

    #[test]
    fn exactly_the_cap_is_accepted() {
        assert_eq!(read_capped(&b"abcd"[..], 4).unwrap(), "abcd");
        assert!(read_capped(&b"abcde"[..], 4).is_err());
    }

    #[test]
    fn invalid_utf8_keeps_its_old_message() {
        let err = read_capped(&[0xff, 0xfe][..], 16).unwrap_err();
        assert_eq!(err.to_string(), "stream did not contain valid UTF-8");
    }
}
