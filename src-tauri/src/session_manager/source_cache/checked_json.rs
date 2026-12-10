//! Typed JSON projection with bounded validation of ignored extensions.
//!
//! serde_json's ignored-value scanner skips number-range and depth checks.
//! Walk ignored values through deserialize_any instead, while retaining the
//! original typed parser for known fields. All container seeds stay wrapped.
use serde::de::{self, DeserializeSeed, EnumAccess, MapAccess, SeqAccess, VariantAccess, Visitor};
use serde::Deserialize;

pub(crate) fn from_str<'de, T: Deserialize<'de>>(raw: &'de str) -> Result<T, serde_json::Error> {
    let mut parser = serde_json::Deserializer::from_str(raw);
    let value = T::deserialize(Checked {
        inner: &mut parser,
        key: false,
        private_keys: true,
    })?;
    parser.end()?;
    Ok(value)
}

/// Keep Content's ordinary-map key semantics while checking ignored JSON.
/// An outer strict Checked adapter remains in force; this is not cache proof.
pub(crate) fn content_compatible<'de, T: Deserialize<'de>, D: de::Deserializer<'de>>(
    deserializer: D,
) -> Result<T, D::Error> {
    T::deserialize(Checked {
        inner: deserializer,
        key: false,
        private_keys: false,
    })
}

struct Checked<D> {
    inner: D,
    key: bool,
    private_keys: bool,
}
struct CheckedVisitor<V> {
    inner: V,
    key: bool,
    private_keys: bool,
}
struct Seed<S> {
    inner: S,
    key: bool,
    private_keys: bool,
}
struct Sequence<A>(A, bool);
struct Map<A>(A, bool);
struct Enum<A>(A, bool);
struct Variant<A>(A, bool);

macro_rules! forward {
    ($method:ident $(, $arg:ident: $ty:ty)*) => {
        fn $method<V: Visitor<'de>>(self, $($arg: $ty,)* visitor: V) -> Result<V::Value, Self::Error> {
            self.inner.$method($($arg,)* CheckedVisitor { inner: visitor, key: self.key, private_keys: self.private_keys })
        }
    };
}
impl<'de, D: de::Deserializer<'de>> de::Deserializer<'de> for Checked<D> {
    type Error = D::Error;
    forward!(deserialize_any);
    forward!(deserialize_bool);
    forward!(deserialize_i8);
    forward!(deserialize_i16);
    forward!(deserialize_i32);
    forward!(deserialize_i64);
    forward!(deserialize_i128);
    forward!(deserialize_u8);
    forward!(deserialize_u16);
    forward!(deserialize_u32);
    forward!(deserialize_u64);
    forward!(deserialize_u128);
    forward!(deserialize_f32);
    forward!(deserialize_f64);
    forward!(deserialize_char);
    forward!(deserialize_str);
    forward!(deserialize_string);
    forward!(deserialize_bytes);
    forward!(deserialize_byte_buf);
    forward!(deserialize_option);
    forward!(deserialize_unit);
    forward!(deserialize_unit_struct, name: &'static str);
    fn deserialize_newtype_struct<V: Visitor<'de>>(
        self,
        name: &'static str,
        visitor: V,
    ) -> Result<V::Value, Self::Error> {
        if name == "$serde_json::private::RawValue" {
            // Explicit RawValue capture uses a synthetic map with this token.
            // Its caller validates the captured payload before trusting it.
            self.inner.deserialize_newtype_struct(name, visitor)
        } else {
            self.inner.deserialize_newtype_struct(
                name,
                CheckedVisitor {
                    inner: visitor,
                    key: self.key,
                    private_keys: self.private_keys,
                },
            )
        }
    }
    forward!(deserialize_seq);
    forward!(deserialize_tuple, len: usize);
    forward!(deserialize_tuple_struct, name: &'static str, len: usize);
    forward!(deserialize_map);
    forward!(deserialize_struct, name: &'static str, fields: &'static [&'static str]);
    forward!(deserialize_enum, name: &'static str, variants: &'static [&'static str]);
    forward!(deserialize_identifier);
    fn deserialize_ignored_any<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Self::Error> {
        self.inner.deserialize_any(CheckedVisitor {
            inner: Ignored,
            key: self.key,
            private_keys: self.private_keys,
        })?;
        visitor.visit_unit()
    }
    fn is_human_readable(&self) -> bool {
        self.inner.is_human_readable()
    }
}

struct Ignored;
impl<'de> Visitor<'de> for Ignored {
    type Value = ();
    fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("bounded JSON")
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
    fn visit_seq<A: SeqAccess<'de>>(self, mut access: A) -> Result<(), A::Error> {
        while access.next_element::<de::IgnoredAny>()?.is_some() {}
        Ok(())
    }
    fn visit_map<A: MapAccess<'de>>(self, mut access: A) -> Result<(), A::Error> {
        while access.next_key::<de::IgnoredAny>()?.is_some() {
            access.next_value::<de::IgnoredAny>()?;
        }
        Ok(())
    }
}

fn key<E: de::Error>(is_key: bool, value: &[u8]) -> Result<(), E> {
    if is_key && value == b"$serde_json::private::RawValue" {
        // Value treats this private token specially. Keep that compatibility
        // path separate, including when the source escaped the key's bytes.
        Err(E::custom("requires Value decoding"))
    } else {
        Ok(())
    }
}
macro_rules! primitive {
    ($method:ident, $ty:ty) => {
        fn $method<E: de::Error>(self, value: $ty) -> Result<Self::Value, E> {
            self.inner.$method(value)
        }
    };
}
impl<'de, V: Visitor<'de>> Visitor<'de> for CheckedVisitor<V> {
    type Value = V::Value;
    fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        self.inner.expecting(f)
    }
    primitive!(visit_bool, bool);
    primitive!(visit_i8, i8);
    primitive!(visit_i16, i16);
    primitive!(visit_i32, i32);
    primitive!(visit_i64, i64);
    primitive!(visit_i128, i128);
    primitive!(visit_u8, u8);
    primitive!(visit_u16, u16);
    primitive!(visit_u32, u32);
    primitive!(visit_u64, u64);
    primitive!(visit_u128, u128);
    primitive!(visit_char, char);
    fn visit_f32<E: de::Error>(self, value: f32) -> Result<Self::Value, E> {
        self.inner.visit_f32(value)
    }
    fn visit_f64<E: de::Error>(self, value: f64) -> Result<Self::Value, E> {
        if !value.is_finite() {
            return Err(E::custom("number out of range"));
        }
        self.inner.visit_f64(value)
    }
    fn visit_str<E: de::Error>(self, value: &str) -> Result<Self::Value, E> {
        key(self.key && self.private_keys, value.as_bytes())?;
        self.inner.visit_str(value)
    }
    fn visit_borrowed_str<E: de::Error>(self, value: &'de str) -> Result<Self::Value, E> {
        key(self.key && self.private_keys, value.as_bytes())?;
        self.inner.visit_borrowed_str(value)
    }
    fn visit_string<E: de::Error>(self, value: String) -> Result<Self::Value, E> {
        key(self.key && self.private_keys, value.as_bytes())?;
        self.inner.visit_string(value)
    }
    fn visit_bytes<E: de::Error>(self, value: &[u8]) -> Result<Self::Value, E> {
        key(self.key && self.private_keys, value)?;
        self.inner.visit_bytes(value)
    }
    fn visit_borrowed_bytes<E: de::Error>(self, value: &'de [u8]) -> Result<Self::Value, E> {
        key(self.key && self.private_keys, value)?;
        self.inner.visit_borrowed_bytes(value)
    }
    fn visit_byte_buf<E: de::Error>(self, value: Vec<u8>) -> Result<Self::Value, E> {
        key(self.key && self.private_keys, &value)?;
        self.inner.visit_byte_buf(value)
    }
    fn visit_unit<E: de::Error>(self) -> Result<Self::Value, E> {
        self.inner.visit_unit()
    }
    fn visit_none<E: de::Error>(self) -> Result<Self::Value, E> {
        self.inner.visit_none()
    }
    fn visit_some<D: de::Deserializer<'de>>(self, inner: D) -> Result<Self::Value, D::Error> {
        self.inner.visit_some(Checked {
            inner,
            key: false,
            private_keys: self.private_keys,
        })
    }
    fn visit_newtype_struct<D: de::Deserializer<'de>>(
        self,
        inner: D,
    ) -> Result<Self::Value, D::Error> {
        self.inner.visit_newtype_struct(Checked {
            inner,
            key: false,
            private_keys: self.private_keys,
        })
    }
    fn visit_seq<A: SeqAccess<'de>>(self, access: A) -> Result<Self::Value, A::Error> {
        self.inner.visit_seq(Sequence(access, self.private_keys))
    }
    fn visit_map<A: MapAccess<'de>>(self, access: A) -> Result<Self::Value, A::Error> {
        self.inner.visit_map(Map(access, self.private_keys))
    }
    fn visit_enum<A: EnumAccess<'de>>(self, access: A) -> Result<Self::Value, A::Error> {
        self.inner.visit_enum(Enum(access, self.private_keys))
    }
}
impl<'de, S: DeserializeSeed<'de>> DeserializeSeed<'de> for Seed<S> {
    type Value = S::Value;
    fn deserialize<D: de::Deserializer<'de>>(self, inner: D) -> Result<Self::Value, D::Error> {
        self.inner.deserialize(Checked {
            inner,
            key: self.key,
            private_keys: self.private_keys,
        })
    }
}
impl<'de, A: SeqAccess<'de>> SeqAccess<'de> for Sequence<A> {
    type Error = A::Error;
    fn next_element_seed<S: DeserializeSeed<'de>>(
        &mut self,
        inner: S,
    ) -> Result<Option<S::Value>, Self::Error> {
        self.0.next_element_seed(Seed {
            inner,
            key: false,
            private_keys: self.1,
        })
    }
    fn size_hint(&self) -> Option<usize> {
        self.0.size_hint()
    }
}
impl<'de, A: MapAccess<'de>> MapAccess<'de> for Map<A> {
    type Error = A::Error;
    fn next_key_seed<S: DeserializeSeed<'de>>(
        &mut self,
        inner: S,
    ) -> Result<Option<S::Value>, Self::Error> {
        self.0.next_key_seed(Seed {
            inner,
            key: true,
            private_keys: self.1,
        })
    }
    fn next_value_seed<S: DeserializeSeed<'de>>(
        &mut self,
        inner: S,
    ) -> Result<S::Value, Self::Error> {
        self.0.next_value_seed(Seed {
            inner,
            key: false,
            private_keys: self.1,
        })
    }
    fn size_hint(&self) -> Option<usize> {
        self.0.size_hint()
    }
}
impl<'de, A: EnumAccess<'de>> EnumAccess<'de> for Enum<A> {
    type Error = A::Error;
    type Variant = Variant<A::Variant>;
    fn variant_seed<S: DeserializeSeed<'de>>(
        self,
        inner: S,
    ) -> Result<(S::Value, Self::Variant), Self::Error> {
        self.0
            .variant_seed(Seed {
                inner,
                key: true,
                private_keys: self.1,
            })
            .map(|(value, variant)| (value, Variant(variant, self.1)))
    }
}
impl<'de, A: VariantAccess<'de>> VariantAccess<'de> for Variant<A> {
    type Error = A::Error;
    fn unit_variant(self) -> Result<(), Self::Error> {
        self.0.unit_variant()
    }
    fn newtype_variant_seed<S: DeserializeSeed<'de>>(
        self,
        inner: S,
    ) -> Result<S::Value, Self::Error> {
        self.0.newtype_variant_seed(Seed {
            inner,
            key: false,
            private_keys: self.1,
        })
    }
    fn tuple_variant<V: Visitor<'de>>(self, len: usize, inner: V) -> Result<V::Value, Self::Error> {
        self.0.tuple_variant(
            len,
            CheckedVisitor {
                inner,
                key: false,
                private_keys: self.1,
            },
        )
    }
    fn struct_variant<V: Visitor<'de>>(
        self,
        fields: &'static [&'static str],
        inner: V,
    ) -> Result<V::Value, Self::Error> {
        self.0.struct_variant(
            fields,
            CheckedVisitor {
                inner,
                key: false,
                private_keys: self.1,
            },
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    struct UnitOnly;
    impl<'de> Deserialize<'de> for UnitOnly {
        fn deserialize<D: de::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
            struct UnitVisitor;
            impl Visitor<'_> for UnitVisitor {
                type Value = UnitOnly;
                fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                    f.write_str("ignored JSON")
                }
                fn visit_unit<E: de::Error>(self) -> Result<UnitOnly, E> {
                    Ok(UnitOnly)
                }
            }
            d.deserialize_ignored_any(UnitVisitor)
        }
    }
    #[test]
    fn ignored_extensions_keep_unit_protocol_and_readability_refusals() {
        let mut cases = vec![
            "null".into(),
            "true".into(),
            "17".into(),
            "1e400".into(),
            "[1,{\"x\":[true,null,2.5]}]".into(),
            "{} {}".into(),
            "{} garbage".into(),
            "{\"$serde_json::private::RawValue\":\"3\"}".into(),
            "{\"\\u0024serde_json::private::RawValue\":\"1e400\"}".into(),
        ];
        for depth in 120..=132 {
            cases.push(format!("{}0{}", "[".repeat(depth), "]".repeat(depth)));
        }
        for raw in cases {
            let expected =
                serde_json::from_str::<super::super::readable_json::ReadableJson>(&raw).is_ok();
            assert_eq!(from_str::<UnitOnly>(&raw).is_ok(), expected, "{raw}");
        }
    }
    #[test]
    fn explicit_raw_capture_keeps_its_synthetic_protocol_and_checks_the_end() {
        #[derive(Deserialize)]
        struct Capture<'a> {
            #[serde(borrow)]
            payload: &'a serde_json::value::RawValue,
        }
        let capture: Capture<'_> = from_str("{\"payload\":{\"value\":[1,true]}}").unwrap();
        assert_eq!(capture.payload.get(), "{\"value\":[1,true]}");
        assert!(from_str::<UnitOnly>(capture.payload.get()).is_ok());
        assert!(from_str::<Capture<'_>>("{\"payload\":{}} trailing").is_err());
        assert!(from_str::<Capture<'_>>("{\"payload\":{}} {}").is_err());
    }
}
