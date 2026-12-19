//! A motor firmware file and the header fields DMTool reads from it
//! (docs/protocol/can-protocol.md#v0-の更新手順, docs/protocol/v0-fields.md#0002-要求-24-b).
use sha2::{Digest, Sha256};
use std::fmt;

/// DMTool parses a header only from files of at least this length.
pub const HEADER_LENGTH: usize = 1024;
const VERSION_AT: usize = 8;
const PROJECT_AT: usize = 60;
const PROJECT_LENGTH: usize = 16;

/// The identifier at the start of an image. A mismatch is reported but does
/// not decide whether the device accepts the file.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Magic {
    Dmkj,
    Jkmd,
    Other,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ImageError {
    Empty,
    /// Shorter than the header DMTool parses before a V0 update.
    NoHeader(usize),
}

impl fmt::Display for ImageError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Empty => f.write_str("the file is empty"),
            Self::NoHeader(n) => write!(
                f,
                "{n} B is shorter than the {HEADER_LENGTH} B image header"
            ),
        }
    }
}

impl std::error::Error for ImageError {}

#[derive(Clone, PartialEq, Eq)]
pub struct Image {
    bytes: Vec<u8>,
}

impl fmt::Debug for Image {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Image({} B)", self.bytes.len())
    }
}

impl Image {
    pub fn new(bytes: Vec<u8>) -> Result<Self, ImageError> {
        if bytes.is_empty() {
            return Err(ImageError::Empty);
        }
        Ok(Self { bytes })
    }

    pub fn bytes(&self) -> &[u8] {
        &self.bytes
    }

    pub fn len(&self) -> usize {
        self.bytes.len()
    }

    pub fn is_empty(&self) -> bool {
        self.bytes.is_empty()
    }

    /// The V0 update needs the parsed header.
    pub fn check_header(&self) -> Result<(), ImageError> {
        if self.len() < HEADER_LENGTH {
            return Err(ImageError::NoHeader(self.len()));
        }
        Ok(())
    }

    /// Image version at +8.
    pub fn version(&self) -> Option<u32> {
        let b = self.bytes.get(VERSION_AT..VERSION_AT + 4)?;
        Some(u32::from_le_bytes(b.try_into().unwrap()))
    }

    /// Project name at +60, copied without trimming.
    pub fn project(&self) -> Option<[u8; PROJECT_LENGTH]> {
        let b = self.bytes.get(PROJECT_AT..PROJECT_AT + PROJECT_LENGTH)?;
        Some(b.try_into().unwrap())
    }

    /// The project name up to the first NUL, one character per byte.
    pub fn project_text(&self) -> Option<String> {
        let raw = self.project()?;
        Some(
            raw.iter()
                .take_while(|&&b| b != 0)
                .map(|&b| char::from(b))
                .collect(),
        )
    }

    pub fn magic(&self) -> Magic {
        match self.bytes.get(..4) {
            Some(b"DMKJ") => Magic::Dmkj,
            Some(b"JKMD") => Magic::Jkmd,
            _ => Magic::Other,
        }
    }

    /// The 24-byte payload of 00/02: file length, image version, project.
    pub fn update_request(&self) -> [u8; 24] {
        let mut p = [0; 24];
        p[..4].copy_from_slice(&(self.len() as u32).to_le_bytes());
        p[4..8].copy_from_slice(&self.version().unwrap_or(0).to_le_bytes());
        p[8..].copy_from_slice(&self.project().unwrap_or_default());
        p
    }

    /// SHA-256 of the whole file, sent with 00/05.
    pub fn digest(&self) -> [u8; 32] {
        Sha256::digest(&self.bytes).into()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// DMTool's check vector: DMKJ, then 48 + (i mod 64) at position i.
    fn vector() -> Vec<u8> {
        let mut bytes: Vec<u8> = (0..1024).map(|i| 48 + (i % 64) as u8).collect();
        bytes[..4].copy_from_slice(b"DMKJ");
        bytes
    }

    #[test]
    fn reads_the_header_fields_at_their_file_offsets() {
        let image = Image::new(vector()).unwrap();
        assert_eq!(image.magic(), Magic::Dmkj);
        assert_eq!(image.version(), Some(0x3B3A_3938));
        assert_eq!(image.project().unwrap()[0], 0x6C);
        let request = image.update_request();
        assert_eq!(request[..4], 1024u32.to_le_bytes());
        assert_eq!(request[4..8], [0x38, 0x39, 0x3A, 0x3B]);
        assert_eq!(request[8..], image.bytes()[60..76]);
        assert!(image.check_header().is_ok());
    }

    #[test]
    fn a_short_or_unmarked_file_is_described_not_refused() {
        assert_eq!(Image::new(vec![]), Err(ImageError::Empty));
        let short = Image::new(vec![0; 1023]).unwrap();
        assert_eq!(short.check_header(), Err(ImageError::NoHeader(1023)));
        assert_eq!(short.magic(), Magic::Other);
        let mut reversed = vector();
        reversed[..4].copy_from_slice(b"JKMD");
        assert_eq!(Image::new(reversed).unwrap().magic(), Magic::Jkmd);
        assert_eq!(Image::new(vec![1; 20]).unwrap().project(), None);
    }

    #[test]
    fn digest_is_sha256_of_the_file() {
        let image = Image::new(b"abc".to_vec()).unwrap();
        assert_eq!(
            image.digest()[..4],
            [0xba, 0x78, 0x16, 0xbf],
            "SHA-256(\"abc\") starts with ba7816bf"
        );
    }
}
