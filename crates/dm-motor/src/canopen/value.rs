use std::fmt;

/// Basic data types of CiA 301 by their object dictionary code.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum DataType {
    Boolean,
    Integer8,
    Integer16,
    Integer24,
    Integer32,
    Integer64,
    Unsigned8,
    Unsigned16,
    Unsigned24,
    Unsigned32,
    Unsigned64,
    Real32,
    Real64,
    VisibleString,
    OctetString,
    Domain,
    Other(u16),
}

/// Byte order of a value as shown. CANopen itself transfers little-endian.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ByteOrder {
    #[default]
    Little,
    Big,
}

impl DataType {
    /// The types offered for a transfer without a dictionary entry.
    pub const CHOICES: [Self; 15] = [
        Self::Unsigned8,
        Self::Unsigned16,
        Self::Unsigned24,
        Self::Unsigned32,
        Self::Unsigned64,
        Self::Integer8,
        Self::Integer16,
        Self::Integer24,
        Self::Integer32,
        Self::Integer64,
        Self::Real32,
        Self::Real64,
        Self::Boolean,
        Self::VisibleString,
        Self::OctetString,
    ];

    pub fn from_code(code: u16) -> Self {
        match code {
            0x01 => Self::Boolean,
            0x02 => Self::Integer8,
            0x03 => Self::Integer16,
            0x04 => Self::Integer32,
            0x05 => Self::Unsigned8,
            0x06 => Self::Unsigned16,
            0x07 => Self::Unsigned32,
            0x08 => Self::Real32,
            0x09 => Self::VisibleString,
            0x0a => Self::OctetString,
            0x0f => Self::Domain,
            0x10 => Self::Integer24,
            0x11 => Self::Real64,
            0x15 => Self::Integer64,
            0x16 => Self::Unsigned24,
            0x1b => Self::Unsigned64,
            other => Self::Other(other),
        }
    }

    pub fn code(self) -> u16 {
        match self {
            Self::Boolean => 0x01,
            Self::Integer8 => 0x02,
            Self::Integer16 => 0x03,
            Self::Integer32 => 0x04,
            Self::Unsigned8 => 0x05,
            Self::Unsigned16 => 0x06,
            Self::Unsigned32 => 0x07,
            Self::Real32 => 0x08,
            Self::VisibleString => 0x09,
            Self::OctetString => 0x0a,
            Self::Domain => 0x0f,
            Self::Integer24 => 0x10,
            Self::Real64 => 0x11,
            Self::Integer64 => 0x15,
            Self::Unsigned24 => 0x16,
            Self::Unsigned64 => 0x1b,
            Self::Other(code) => code,
        }
    }

    /// Bytes on the wire. None for types whose length the value decides.
    pub fn size(self) -> Option<usize> {
        Some(match self {
            Self::Boolean | Self::Integer8 | Self::Unsigned8 => 1,
            Self::Integer16 | Self::Unsigned16 => 2,
            Self::Integer24 | Self::Unsigned24 => 3,
            Self::Integer32 | Self::Unsigned32 | Self::Real32 => 4,
            Self::Integer64 | Self::Unsigned64 | Self::Real64 => 8,
            Self::VisibleString | Self::OctetString | Self::Domain | Self::Other(_) => {
                return None;
            }
        })
    }

    fn signed(self) -> bool {
        matches!(
            self,
            Self::Integer8 | Self::Integer16 | Self::Integer24 | Self::Integer32 | Self::Integer64
        )
    }

    /// Parse decimal, 0x-prefixed hexadecimal, a float, text or hex bytes.
    pub fn encode(self, text: &str, order: ByteOrder) -> Result<Vec<u8>, String> {
        let text = text.trim();
        let mut bytes = match self {
            Self::VisibleString => return Ok(text.as_bytes().to_vec()),
            Self::OctetString | Self::Domain | Self::Other(_) => {
                return hex_bytes(text);
            }
            Self::Real32 => parse_float(text).map(|v| (v as f32).to_le_bytes().to_vec()),
            Self::Real64 => parse_float(text).map(|v| v.to_le_bytes().to_vec()),
            Self::Boolean => match text {
                "1" | "true" => Some(vec![1]),
                "0" | "false" => Some(vec![0]),
                _ => None,
            },
            _ => self.integer(text),
        }
        .ok_or_else(|| format!("{text:?} is not a {self}"))?;
        if order == ByteOrder::Big {
            bytes.reverse();
        }
        Ok(bytes)
    }

    fn integer(self, text: &str) -> Option<Vec<u8>> {
        let size = self.size()?;
        let value = parse_integer(text)?;
        let bits = 8 * size as u32;
        let fits = if self.signed() {
            let half = 1i128 << (bits - 1);
            (-half..half).contains(&value)
        } else {
            (0..1i128 << bits).contains(&value)
        };
        fits.then(|| value.to_le_bytes()[..size].to_vec())
    }

    /// Bytes of another length are shown as hex with the reason.
    pub fn decode(self, bytes: &[u8], order: ByteOrder) -> String {
        match self {
            Self::VisibleString => return String::from_utf8_lossy(bytes).into_owned(),
            Self::OctetString | Self::Domain | Self::Other(_) => return hex_text(bytes),
            _ => {}
        }
        let size = self.size().unwrap_or(0);
        if bytes.len() != size {
            return format!(
                "{} · {} bytes, {self} has {size}",
                hex_text(bytes),
                bytes.len()
            );
        }
        let mut le = bytes.to_vec();
        if order == ByteOrder::Big {
            le.reverse();
        }
        match self {
            Self::Real32 => f32::from_le_bytes(le.try_into().unwrap()).to_string(),
            Self::Real64 => f64::from_le_bytes(le.try_into().unwrap()).to_string(),
            Self::Boolean => (le[0] != 0).to_string(),
            _ => {
                let fill = if self.signed() && le[size - 1] & 0x80 != 0 {
                    0xff
                } else {
                    0
                };
                let mut wide = [fill; 16];
                wide[..size].copy_from_slice(&le);
                i128::from_le_bytes(wide).to_string()
            }
        }
    }
}

impl fmt::Display for DataType {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let name = match self {
            Self::Boolean => "BOOLEAN",
            Self::Integer8 => "INTEGER8",
            Self::Integer16 => "INTEGER16",
            Self::Integer24 => "INTEGER24",
            Self::Integer32 => "INTEGER32",
            Self::Integer64 => "INTEGER64",
            Self::Unsigned8 => "UNSIGNED8",
            Self::Unsigned16 => "UNSIGNED16",
            Self::Unsigned24 => "UNSIGNED24",
            Self::Unsigned32 => "UNSIGNED32",
            Self::Unsigned64 => "UNSIGNED64",
            Self::Real32 => "REAL32",
            Self::Real64 => "REAL64",
            Self::VisibleString => "VISIBLE_STRING",
            Self::OctetString => "OCTET_STRING",
            Self::Domain => "DOMAIN",
            Self::Other(code) => return write!(f, "type 0x{code:04X}"),
        };
        f.write_str(name)
    }
}

/// Decimal, 0x hexadecimal or a leading-zero octal number as in EDS files.
pub fn parse_integer(text: &str) -> Option<i128> {
    let text = text.trim();
    let (negative, digits) = match text.strip_prefix('-') {
        Some(rest) => (true, rest),
        None => (false, text),
    };
    let value = if let Some(hex) = digits
        .strip_prefix("0x")
        .or_else(|| digits.strip_prefix("0X"))
    {
        i128::from_str_radix(hex, 16).ok()?
    } else if digits.len() > 1 && digits.starts_with('0') {
        i128::from_str_radix(&digits[1..], 8).ok()?
    } else {
        digits.parse().ok()?
    };
    Some(if negative { -value } else { value })
}

fn parse_float(text: &str) -> Option<f64> {
    text.parse::<f64>().ok().filter(|v| v.is_finite())
}

fn hex_bytes(text: &str) -> Result<Vec<u8>, String> {
    let digits: String = text.split_whitespace().collect();
    hex_decode(&digits).ok_or_else(|| format!("{text:?} is not hex bytes"))
}

fn hex_decode(digits: &str) -> Option<Vec<u8>> {
    if !digits.len().is_multiple_of(2) {
        return None;
    }
    (0..digits.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(digits.get(i..i + 2)?, 16).ok())
        .collect()
}

pub(crate) fn hex_text(bytes: &[u8]) -> String {
    bytes
        .iter()
        .map(|b| format!("{b:02X}"))
        .collect::<Vec<_>>()
        .join(" ")
}
