use super::{DataType, parse_integer};
use configparser::ini::{Ini, IniDefault};
use std::{collections::HashMap, fmt};

/// The object dictionary of an Electronic Data Sheet (CiA 306).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Dictionary {
    /// Ordered by index.
    pub objects: Vec<Object>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Object {
    pub index: u16,
    pub name: String,
    /// One entry at sub-index 0 for a variable, or the sub-entries of an
    /// array or record ordered by sub-index.
    pub entries: Vec<Entry>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Entry {
    pub index: u16,
    pub sub: u8,
    pub name: String,
    pub data_type: DataType,
    pub access: Access,
    pub default: String,
    pub pdo_mapping: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Access {
    ReadOnly,
    WriteOnly,
    ReadWrite,
    Constant,
}

impl Access {
    fn parse(text: &str) -> Option<Self> {
        Some(match text.trim().to_ascii_lowercase().as_str() {
            "ro" => Self::ReadOnly,
            "wo" => Self::WriteOnly,
            "rw" | "rwr" | "rww" => Self::ReadWrite,
            "const" => Self::Constant,
            _ => return None,
        })
    }
    pub fn readable(self) -> bool {
        self != Self::WriteOnly
    }
    pub fn writable(self) -> bool {
        matches!(self, Self::WriteOnly | Self::ReadWrite)
    }
    pub fn label(self) -> &'static str {
        match self {
            Self::ReadOnly => "ro",
            Self::WriteOnly => "wo",
            Self::ReadWrite => "rw",
            Self::Constant => "const",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EdsError {
    /// The section in brackets, if one is at fault.
    pub section: Option<String>,
    pub reason: String,
}

impl fmt::Display for EdsError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match &self.section {
            Some(section) => write!(f, "[{section}] {}", self.reason),
            None => f.write_str(&self.reason),
        }
    }
}

impl std::error::Error for EdsError {}

type Section = HashMap<String, Option<String>>;

fn fail(section: &str, reason: impl Into<String>) -> EdsError {
    EdsError {
        section: Some(section.to_owned()),
        reason: reason.into(),
    }
}

fn text<'a>(fields: &'a Section, key: &str) -> Option<&'a str> {
    fields
        .get(&key.to_ascii_lowercase())?
        .as_deref()
        .map(str::trim)
}

fn number(fields: &Section, section: &str, key: &str) -> Result<Option<i128>, EdsError> {
    let Some(value) = text(fields, key).filter(|v| !v.is_empty()) else {
        return Ok(None);
    };
    parse_integer(value)
        .map(Some)
        .ok_or_else(|| fail(section, format!("{key} {value:?} is not a number")))
}

const VAR: i128 = 0x7;
const DOMAIN: i128 = 0x2;

impl Dictionary {
    /// Objects are the sections named by a four-digit hex index; their
    /// sub-entries are the `<index>sub<n>` sections or a compact array.
    pub fn parse(source: &str) -> Result<Self, EdsError> {
        let mut defaults = IniDefault::default();
        defaults.comment_symbols = vec![';'];
        defaults.inline_comment_symbols = Some(vec![]);
        defaults.delimiters = vec!['='];
        let mut ini = Ini::new_from_defaults(defaults);
        let sections = ini.read(source.to_owned()).map_err(|reason| EdsError {
            section: None,
            reason,
        })?;
        let mut names: Vec<_> = sections.keys().collect();
        names.sort();
        let mut objects = vec![];
        for name in &names {
            if let Some(index) = object_index(name) {
                objects.push(parse_object(&sections, name, index, &sections[*name])?);
            }
        }
        for name in names {
            if let Some((index, _)) = sub_section(name)
                && !objects.iter().any(|o| o.index == index)
            {
                return Err(fail(name, format!("no object [{index:04X}]")));
            }
        }
        if objects.is_empty() {
            return Err(EdsError {
                section: None,
                reason: "no object dictionary entries".into(),
            });
        }
        objects.sort_by_key(|o| o.index);
        Ok(Self { objects })
    }

    pub fn object(&self, index: u16) -> Option<&Object> {
        self.objects.iter().find(|o| o.index == index)
    }

    pub fn entry(&self, index: u16, sub: u8) -> Option<&Entry> {
        self.object(index)?.entries.iter().find(|e| e.sub == sub)
    }
}

fn object_index(name: &str) -> Option<u16> {
    (name.len() == 4)
        .then(|| u16::from_str_radix(name, 16).ok())
        .flatten()
}

fn sub_section(name: &str) -> Option<(u16, u8)> {
    let (index, sub) = name.split_once("sub")?;
    Some((object_index(index)?, u8::from_str_radix(sub, 16).ok()?))
}

fn parse_object(
    sections: &HashMap<String, Section>,
    name: &str,
    index: u16,
    fields: &Section,
) -> Result<Object, EdsError> {
    let title = text(fields, "ParameterName")
        .filter(|t| !t.is_empty())
        .ok_or_else(|| fail(name, "ParameterName is missing"))?
        .to_owned();
    let kind = number(fields, name, "ObjectType")?.unwrap_or(VAR);
    let mut entries = vec![];
    if kind == VAR || kind == DOMAIN {
        entries.push(parse_entry(name, index, 0, fields)?);
    } else if let Some(count) = number(fields, name, "CompactSubObj")?.filter(|n| *n > 0) {
        entries = compact_entries(sections, name, index, fields, count)?;
    } else {
        for (section, sub_fields) in sections {
            if let Some((owner, sub)) = sub_section(section)
                && owner == index
            {
                entries.push(parse_entry(section, index, sub, sub_fields)?);
            }
        }
        entries.sort_by_key(|e| e.sub);
    }
    Ok(Object {
        index,
        name: title,
        entries,
    })
}

fn parse_entry(section: &str, index: u16, sub: u8, fields: &Section) -> Result<Entry, EdsError> {
    let name = text(fields, "ParameterName")
        .filter(|t| !t.is_empty())
        .ok_or_else(|| fail(section, "ParameterName is missing"))?;
    let code =
        number(fields, section, "DataType")?.ok_or_else(|| fail(section, "DataType is missing"))?;
    let code = u16::try_from(code).map_err(|_| fail(section, "DataType is out of range"))?;
    let access =
        text(fields, "AccessType").ok_or_else(|| fail(section, "AccessType is missing"))?;
    let access = Access::parse(access)
        .ok_or_else(|| fail(section, format!("AccessType {access:?} is unknown")))?;
    Ok(Entry {
        index,
        sub,
        name: name.to_owned(),
        data_type: DataType::from_code(code),
        access,
        default: text(fields, "DefaultValue").unwrap_or_default().to_owned(),
        pdo_mapping: number(fields, section, "PDOMapping")?.is_some_and(|v| v != 0),
    })
}

/// CompactSubObj: sub 0 holds the count, subs 1..=n share the object's type
/// and access, and names may come from the `<index>Name` section.
fn compact_entries(
    sections: &HashMap<String, Section>,
    name: &str,
    index: u16,
    fields: &Section,
    count: i128,
) -> Result<Vec<Entry>, EdsError> {
    let count = u8::try_from(count).map_err(|_| fail(name, "CompactSubObj is out of range"))?;
    let template = parse_entry(name, index, 1, fields)?;
    let names = sections.get(&format!("{index:04x}name"));
    let mut entries = vec![Entry {
        sub: 0,
        name: "Number of entries".into(),
        data_type: DataType::Unsigned8,
        access: Access::ReadOnly,
        default: count.to_string(),
        pdo_mapping: false,
        ..template.clone()
    }];
    for sub in 1..=count {
        let named = names.and_then(|n| text(n, &sub.to_string()));
        entries.push(Entry {
            sub,
            name: named.map_or_else(|| format!("{}{sub}", template.name), str::to_owned),
            ..template.clone()
        });
    }
    Ok(entries)
}
