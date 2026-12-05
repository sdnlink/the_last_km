use std::{
    collections::BTreeSet,
    fmt,
    fs::File,
    io::{self, Read},
    path::Path,
};

use serde::{
    de::{self, DeserializeSeed, MapAccess, SeqAccess, Visitor},
    Deserialize, Deserializer,
};

pub const CONTROL_FILE: &str = "control.json";
const MAX_BYTES: u64 = 4096;

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq)]
#[serde(rename_all = "snake_case")]
pub enum ControlAction {
    Pause,
    Continue,
    Stop,
}

/// Missing requests are distinct from unreadable or malformed requests.
pub fn read_control(path: impl AsRef<Path>) -> io::Result<Option<ControlAction>> {
    let file = match File::open(path) {
        Ok(file) => file,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error),
    };
    let mut bytes = Vec::new();
    file.take(MAX_BYTES + 1).read_to_end(&mut bytes)?;
    if bytes.len() as u64 > MAX_BYTES {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "control request exceeds 4096 bytes",
        ));
    }
    let mut parser = serde_json::Deserializer::from_slice(&bytes);
    let action = parser.deserialize_map(ControlRequest)?;
    parser.end()?;
    Ok(Some(action))
}

struct ControlRequest;

impl<'de> Visitor<'de> for ControlRequest {
    type Value = ControlAction;

    fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("a control request object")
    }

    fn visit_map<M: MapAccess<'de>>(self, mut map: M) -> Result<Self::Value, M::Error> {
        let mut seen = BTreeSet::new();
        let mut action = None;
        while let Some(key) = map.next_key::<String>()? {
            if key == "action" {
                if action.is_some() {
                    return Err(de::Error::duplicate_field("action"));
                }
                action = Some(map.next_value::<ControlAction>()?);
            } else {
                if !seen.insert(key) {
                    return Err(de::Error::custom("duplicate control request field"));
                }
                map.next_value_seed(CheckedMetadata)?;
            }
        }
        action.ok_or_else(|| de::Error::missing_field("action"))
    }
}

// Metadata is discarded, but every object must still have unique keys.
struct CheckedMetadata;

impl<'de> DeserializeSeed<'de> for CheckedMetadata {
    type Value = ();

    fn deserialize<D: Deserializer<'de>>(self, deserializer: D) -> Result<(), D::Error> {
        deserializer.deserialize_any(self)
    }
}

impl<'de> Visitor<'de> for CheckedMetadata {
    type Value = ();

    fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("a JSON value with unique object keys")
    }

    fn visit_map<M: MapAccess<'de>>(self, mut map: M) -> Result<(), M::Error> {
        let mut seen = BTreeSet::new();
        while let Some(key) = map.next_key::<String>()? {
            if !seen.insert(key) {
                return Err(de::Error::custom("duplicate control request field"));
            }
            map.next_value_seed(Self)?;
        }
        Ok(())
    }

    fn visit_seq<S: SeqAccess<'de>>(self, mut seq: S) -> Result<(), S::Error> {
        while seq.next_element_seed(Self)?.is_some() {}
        Ok(())
    }

    fn visit_unit<E: de::Error>(self) -> Result<(), E> {
        Ok(())
    }

    fn visit_bool<E: de::Error>(self, _: bool) -> Result<(), E> {
        Ok(())
    }

    fn visit_i64<E: de::Error>(self, _: i64) -> Result<(), E> {
        Ok(())
    }

    fn visit_u64<E: de::Error>(self, _: u64) -> Result<(), E> {
        Ok(())
    }

    fn visit_f64<E: de::Error>(self, _: f64) -> Result<(), E> {
        Ok(())
    }

    fn visit_str<E: de::Error>(self, _: &str) -> Result<(), E> {
        Ok(())
    }
}
