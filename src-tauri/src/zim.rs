//! Reading the fixed header of a ZIM archive.
//!
//! Only two things are taken from the file itself: proof that it is a ZIM
//! (the magic number) and its UUID, which is the id kiwix-serve reports the
//! archive under. Everything else comes from kiwix-serve.

use std::fs::File;
use std::io::Read;
use std::path::Path;

/// `ZIM\x04`, the first four bytes of every ZIM file.
pub const MAGIC: [u8; 4] = [0x5A, 0x49, 0x4D, 0x04];

/// Magic (4), major and minor version (2 + 2), UUID (16).
const HEADER_PREFIX_LEN: usize = 24;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ZimHeader {
    /// Lower-case, hyphenated, exactly as kiwix-serve prints it.
    pub uuid: String,
}

#[derive(Debug, PartialEq, Eq, thiserror::Error)]
pub enum ZimError {
    #[error("the file could not be read: {0}")]
    Unreadable(String),
    #[error("the file is too small to be a ZIM archive")]
    TooShort,
    #[error("the file is not a ZIM archive (it does not start with the ZIM signature)")]
    NotZim,
}

pub fn read_header(path: &Path) -> Result<ZimHeader, ZimError> {
    let mut file = File::open(path).map_err(|e| ZimError::Unreadable(e.to_string()))?;
    let mut prefix = [0u8; HEADER_PREFIX_LEN];
    let mut filled = 0;
    while filled < prefix.len() {
        match file.read(&mut prefix[filled..]) {
            Ok(0) => break,
            Ok(n) => filled += n,
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {}
            Err(e) => return Err(ZimError::Unreadable(e.to_string())),
        }
    }
    parse_header(&prefix[..filled])
}

fn parse_header(prefix: &[u8]) -> Result<ZimHeader, ZimError> {
    // Judge the signature on whatever was read, so a short text file is
    // reported as "not a ZIM" rather than "too small".
    let signature = &prefix[..prefix.len().min(MAGIC.len())];
    if signature != &MAGIC[..signature.len()] {
        return Err(ZimError::NotZim);
    }
    if prefix.len() < HEADER_PREFIX_LEN {
        return Err(ZimError::TooShort);
    }
    Ok(ZimHeader {
        uuid: format_uuid(&prefix[8..24]),
    })
}

fn format_uuid(bytes: &[u8]) -> String {
    let hex: String = bytes.iter().map(|b| format!("{b:02x}")).collect();
    format!(
        "{}-{}-{}-{}-{}",
        &hex[0..8],
        &hex[8..12],
        &hex[12..16],
        &hex[16..20],
        &hex[20..32]
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The first 24 bytes of wikipedia_ts_all_maxi_2026-07.zim.
    const REAL_PREFIX: [u8; 24] = [
        0x5a, 0x49, 0x4d, 0x04, 0x06, 0x00, 0x03, 0x00, 0x64, 0xf3, 0xbf, 0x3a, 0xb4, 0x3b, 0xf2,
        0x8a, 0xe7, 0x67, 0x31, 0xf0, 0x2f, 0xc4, 0x16, 0xa8,
    ];

    #[test]
    fn reads_the_uuid_the_way_kiwix_serve_reports_it() {
        // kiwix-serve lists this archive as urn:uuid:64f3bf3a-b43b-f28a-e767-31f02fc416a8.
        assert_eq!(
            parse_header(&REAL_PREFIX),
            Ok(ZimHeader {
                uuid: "64f3bf3a-b43b-f28a-e767-31f02fc416a8".to_owned()
            })
        );
    }

    #[test]
    fn rejects_a_file_with_the_wrong_signature() {
        let mut bytes = REAL_PREFIX;
        bytes[3] = 0x05;
        assert_eq!(parse_header(&bytes), Err(ZimError::NotZim));
        assert_eq!(
            parse_header(b"PK\x03\x04 this is a zip file....."),
            Err(ZimError::NotZim)
        );
        assert_eq!(parse_header(b"hi"), Err(ZimError::NotZim));
    }

    #[test]
    fn rejects_a_truncated_header() {
        assert_eq!(parse_header(&REAL_PREFIX[..10]), Err(ZimError::TooShort));
        assert_eq!(parse_header(&MAGIC), Err(ZimError::TooShort));
        assert_eq!(parse_header(b""), Err(ZimError::TooShort));
    }

    #[test]
    fn reads_from_disk() {
        let dir = tempfile::tempdir().unwrap();
        let good = dir.path().join("good.zim");
        let mut content = REAL_PREFIX.to_vec();
        content.extend_from_slice(&[0u8; 100]);
        std::fs::write(&good, content).unwrap();
        assert_eq!(
            read_header(&good).unwrap().uuid,
            "64f3bf3a-b43b-f28a-e767-31f02fc416a8"
        );

        let fake = dir.path().join("fake.zim");
        std::fs::write(&fake, vec![0u8; 1024]).unwrap();
        assert_eq!(read_header(&fake), Err(ZimError::NotZim));

        assert!(matches!(
            read_header(&dir.path().join("missing.zim")),
            Err(ZimError::Unreadable(_))
        ));
    }
}
