use serde::Deserialize;

#[cfg(test)]
thread_local! {
    static READABILITY_VISITS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}
#[cfg(test)]
pub(crate) fn reset_readability_visits() {
    READABILITY_VISITS.set(0);
}
#[cfg(test)]
pub(crate) fn readability_visits() -> usize {
    READABILITY_VISITS.get()
}

pub(crate) struct MapOnly<T>(pub(crate) T);
impl<'de, T: Deserialize<'de>> Deserialize<'de> for MapOnly<T> {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        map_only(deserializer).map(Self)
    }
}

pub(crate) fn map_only<'de, D, T>(deserializer: D) -> Result<T, D::Error>
where
    D: serde::Deserializer<'de>,
    T: Deserialize<'de>,
{
    struct ObjectVisitor<T>(std::marker::PhantomData<T>);
    impl<'de, T: Deserialize<'de>> serde::de::Visitor<'de> for ObjectVisitor<T> {
        type Value = T;
        fn expecting(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            formatter.write_str("a JSON object")
        }
        fn visit_map<A: serde::de::MapAccess<'de>>(self, map: A) -> Result<T, A::Error> {
            T::deserialize(serde::de::value::MapAccessDeserializer::new(map))
        }
    }
    // Only wrappers that the shared decoder checks with Value::as_object are
    // constrained here. Entry and its contents retain their original serde
    // behavior, including compatible positional representations.
    deserializer.deserialize_map(ObjectVisitor(std::marker::PhantomData))
}

pub(crate) fn present_part<'de, D, T>(deserializer: D) -> Result<Option<T>, D::Error>
where
    D: serde::Deserializer<'de>,
    T: Deserialize<'de>,
{
    // A present null wrapper is invalid in the shared contract. Ordinary
    // Option<T> deserialization would confuse it with an absent part.
    map_only(deserializer).map(Some)
}

/// Validate opaque extensions with the same numeric and recursion checks as
/// serde_json::Value, without allocating maps, vectors or owned JSON strings.
/// IgnoredAny/derived unknown-field skipping alone can accept out-of-range
/// numbers or skip the normal depth budget, so it cannot establish readability.
/// serde_json's private RawValue map token has additional Value-decoder
/// semantics. Such maps require the original decoder instead of any fast path.
#[cfg(test)]
pub(crate) struct ReadableJson;
#[cfg(test)]
impl<'de> Deserialize<'de> for ReadableJson {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        #[cfg(test)]
        READABILITY_VISITS.set(READABILITY_VISITS.get().saturating_add(1));
        struct JsonKey(bool);
        impl<'de> Deserialize<'de> for JsonKey {
            fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
                struct KeyVisitor;
                impl serde::de::Visitor<'_> for KeyVisitor {
                    type Value = JsonKey;
                    fn expecting(
                        &self,
                        formatter: &mut std::fmt::Formatter<'_>,
                    ) -> std::fmt::Result {
                        formatter.write_str("a JSON object key")
                    }
                    fn visit_str<E: serde::de::Error>(self, key: &str) -> Result<JsonKey, E> {
                        Ok(JsonKey(key == "$serde_json::private::RawValue"))
                    }
                }
                deserializer.deserialize_str(KeyVisitor)
            }
        }
        struct JsonVisitor;
        impl<'de> serde::de::Visitor<'de> for JsonVisitor {
            type Value = ReadableJson;

            fn expecting(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                formatter.write_str("readable bounded JSON")
            }
            fn visit_unit<E: serde::de::Error>(self) -> Result<ReadableJson, E> {
                Ok(ReadableJson)
            }
            fn visit_bool<E: serde::de::Error>(self, _: bool) -> Result<ReadableJson, E> {
                Ok(ReadableJson)
            }
            fn visit_i64<E: serde::de::Error>(self, _: i64) -> Result<ReadableJson, E> {
                Ok(ReadableJson)
            }
            fn visit_u64<E: serde::de::Error>(self, _: u64) -> Result<ReadableJson, E> {
                Ok(ReadableJson)
            }
            fn visit_f64<E: serde::de::Error>(self, value: f64) -> Result<ReadableJson, E> {
                if value.is_finite() {
                    Ok(ReadableJson)
                } else {
                    Err(E::custom("number out of range"))
                }
            }
            fn visit_str<E: serde::de::Error>(self, _: &str) -> Result<ReadableJson, E> {
                Ok(ReadableJson)
            }
            fn visit_seq<A: serde::de::SeqAccess<'de>>(
                self,
                mut sequence: A,
            ) -> Result<ReadableJson, A::Error> {
                while sequence.next_element::<ReadableJson>()?.is_some() {}
                Ok(ReadableJson)
            }
            fn visit_map<A: serde::de::MapAccess<'de>>(
                self,
                mut map: A,
            ) -> Result<ReadableJson, A::Error> {
                while let Some(key) = map.next_key::<JsonKey>()? {
                    if key.0 {
                        return Err(serde::de::Error::custom("requires Value decoding"));
                    }
                    map.next_value::<ReadableJson>()?;
                }
                Ok(ReadableJson)
            }
        }
        deserializer.deserialize_any(JsonVisitor)
    }
}
