//! Lossless event identities: canonical digests stay binary in memory.
use serde::{de, Deserialize, Deserializer, Serialize, Serializer};
use std::{
    cmp::Ordering,
    fmt,
    hash::{Hash, Hasher},
    sync::Arc,
};

#[derive(Clone)]
pub struct EventKey(Kind);
#[derive(Clone)]
enum Kind {
    Digest([u8; 32]),
    Text(Arc<str>),
}
const HEX: &[u8; 16] = b"0123456789abcdef";
fn digest(text: &str) -> Option<[u8; 32]> {
    if text.len() != 64 {
        return None;
    }
    let nibble = |byte| match byte {
        b'0'..=b'9' => Some(byte - b'0'),
        b'a'..=b'f' => Some(byte - b'a' + 10),
        _ => None,
    };
    let mut value = [0; 32];
    for (out, pair) in value.iter_mut().zip(text.as_bytes().chunks_exact(2)) {
        *out = nibble(pair[0])? * 16 + nibble(pair[1])?;
    }
    Some(value)
}
impl EventKey {
    pub(crate) fn from_digest(value: [u8; 32]) -> Self {
        Self(Kind::Digest(value))
    }
    pub(crate) fn as_digest(&self) -> Option<&[u8; 32]> {
        match &self.0 {
            Kind::Digest(value) => Some(value),
            Kind::Text(_) => None,
        }
    }
    pub(crate) fn text_allocation(&self) -> Option<&Arc<str>> {
        match &self.0 {
            Kind::Text(value) => Some(value),
            Kind::Digest(_) => None,
        }
    }
    pub fn is_empty(&self) -> bool {
        matches!(&self.0, Kind::Text(value) if value.is_empty())
    }
    fn bytes(&self) -> Bytes<'_> {
        match &self.0 {
            Kind::Digest(value) => Bytes::Digest(value, 0),
            Kind::Text(value) => Bytes::Text(value.bytes()),
        }
    }
}
impl Default for EventKey {
    fn default() -> Self {
        "".into()
    }
}
impl From<&str> for EventKey {
    fn from(value: &str) -> Self {
        match digest(value) {
            Some(value) => Self::from_digest(value),
            None => Self(Kind::Text(value.into())),
        }
    }
}
impl From<String> for EventKey {
    fn from(value: String) -> Self {
        match digest(&value) {
            Some(value) => Self::from_digest(value),
            None => Self(Kind::Text(value.into())),
        }
    }
}
impl PartialEq for EventKey {
    fn eq(&self, other: &Self) -> bool {
        match (&self.0, &other.0) {
            (Kind::Digest(a), Kind::Digest(b)) => a == b,
            (Kind::Text(a), Kind::Text(b)) => a == b,
            _ => false,
        }
    }
}
impl Eq for EventKey {}
impl PartialOrd for EventKey {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}
impl Ord for EventKey {
    fn cmp(&self, other: &Self) -> Ordering {
        match (&self.0, &other.0) {
            (Kind::Digest(a), Kind::Digest(b)) => a.cmp(b),
            (Kind::Text(a), Kind::Text(b)) => a.cmp(b),
            _ => self.bytes().cmp(other.bytes()),
        }
    }
}
impl Hash for EventKey {
    fn hash<H: Hasher>(&self, state: &mut H) {
        match &self.0 {
            Kind::Digest(value) => {
                0u8.hash(state);
                value.hash(state)
            }
            Kind::Text(value) => {
                1u8.hash(state);
                value.hash(state)
            }
        }
    }
}
impl PartialEq<str> for EventKey {
    fn eq(&self, other: &str) -> bool {
        self.bytes().eq(other.bytes())
    }
}
impl PartialEq<&str> for EventKey {
    fn eq(&self, other: &&str) -> bool {
        self == *other
    }
}
impl PartialEq<String> for EventKey {
    fn eq(&self, other: &String) -> bool {
        self == other.as_str()
    }
}
impl PartialEq<EventKey> for String {
    fn eq(&self, other: &EventKey) -> bool {
        other == self
    }
}
impl fmt::Display for EventKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match &self.0 {
            Kind::Text(value) => f.write_str(value),
            Kind::Digest(value) => {
                let mut out = [0; 64];
                for (pair, byte) in out.chunks_exact_mut(2).zip(value) {
                    pair[0] = HEX[usize::from(byte >> 4)];
                    pair[1] = HEX[usize::from(byte & 15)];
                }
                f.write_str(std::str::from_utf8(&out).expect("hex ASCII"))
            }
        }
    }
}
impl fmt::Debug for EventKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Debug::fmt(&self.to_string(), f)
    }
}
impl Serialize for EventKey {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        match &self.0 {
            Kind::Text(value) => s.serialize_str(value),
            Kind::Digest(value) => {
                let mut out = [0; 64];
                for (pair, byte) in out.chunks_exact_mut(2).zip(value) {
                    pair[0] = HEX[usize::from(byte >> 4)];
                    pair[1] = HEX[usize::from(byte & 15)];
                }
                s.serialize_str(std::str::from_utf8(&out).expect("hex ASCII"))
            }
        }
    }
}
impl<'de> Deserialize<'de> for EventKey {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        struct KeyVisitor;
        impl de::Visitor<'_> for KeyVisitor {
            type Value = EventKey;
            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("a string")
            }
            fn visit_str<E: de::Error>(self, value: &str) -> Result<EventKey, E> {
                Ok(value.into())
            }
            fn visit_string<E: de::Error>(self, value: String) -> Result<EventKey, E> {
                Ok(value.into())
            }
        }
        d.deserialize_str(KeyVisitor)
    }
}
enum Bytes<'a> {
    Digest(&'a [u8; 32], usize),
    Text(std::str::Bytes<'a>),
}
impl Iterator for Bytes<'_> {
    type Item = u8;
    fn next(&mut self) -> Option<u8> {
        match self {
            Self::Text(bytes) => bytes.next(),
            Self::Digest(value, offset) => {
                if *offset == 64 {
                    return None;
                }
                let n = *offset;
                *offset += 1;
                let byte = value[n / 2];
                Some(HEX[usize::from(if n % 2 == 0 { byte >> 4 } else { byte & 15 })])
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn identities_keep_json_equality_hash_and_mixed_string_order() {
        let mut strings: Vec<String> = vec![
            "".into(),
            "0".into(),
            "0".repeat(63),
            "0".repeat(64),
            "f".repeat(64),
            "F".repeat(64),
            "a".repeat(65),
            "é/会话".into(),
            "\0".into(),
            "g".into(),
            "0123456789abcdef".repeat(4),
            format!("{:064x}", 0x123456u64),
            ":".into(),
            "@".into(),
            "Z".into(),
            "`".into(),
        ];
        let mut keys: Vec<EventKey> = strings.iter().cloned().map(Into::into).collect();
        for (key, text) in keys.iter().zip(&strings) {
            assert_eq!(
                serde_json::to_value(key).unwrap(),
                serde_json::to_value(text).unwrap()
            );
            assert_eq!(
                serde_json::from_str::<EventKey>(&serde_json::to_string(text).unwrap()).unwrap(),
                *key
            );
            let mut a = std::collections::hash_map::DefaultHasher::new();
            let mut b = std::collections::hash_map::DefaultHasher::new();
            key.hash(&mut a);
            EventKey::from(text.as_str()).hash(&mut b);
            assert_eq!(a.finish(), b.finish());
        }
        strings.sort();
        keys.sort();
        assert_eq!(
            keys.iter().map(ToString::to_string).collect::<Vec<_>>(),
            strings
        );
        assert!(EventKey::from("a".repeat(64)).as_digest().is_some());
        assert!(EventKey::from("A".repeat(64)).as_digest().is_none());
    }
    #[test]
    fn non_string_keys_stay_refused() {
        for raw in ["null", "3", "[]", "{}"] {
            assert!(serde_json::from_str::<EventKey>(raw).is_err());
        }
    }
}
