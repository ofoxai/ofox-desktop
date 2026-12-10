use super::*;
use serde::de::{self, Visitor};

struct RefuseContent<D>(D);
impl<'de, D: Deserializer<'de>> Deserializer<'de> for RefuseContent<D> {
    type Error = D::Error;
    fn deserialize_any<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Self::Error> {
        if std::any::type_name::<V>().contains("ContentVisitor") {
            return Err(de::Error::custom(
                "generic Content buffering is not permitted",
            ));
        }
        self.0.deserialize_any(visitor)
    }
    serde::forward_to_deserialize_any! {
        bool i8 i16 i32 i64 i128 u8 u16 u32 u64 u128 f32 f64 char str string
        bytes byte_buf option unit unit_struct newtype_struct seq tuple tuple_struct
        map struct enum identifier ignored_any
    }
    fn is_human_readable(&self) -> bool {
        self.0.is_human_readable()
    }
}

fn canonical() -> String {
    serde_json::to_string(&Runs {
        runs: vec![Run {
            session: "session".into(),
            stream: "stream".into(),
            main: true,
            events: B64.encode([17; 64]),
            at: vec![1, 3],
        }],
    })
    .unwrap()
}

#[test]
fn canonical_run_objects_do_not_buffer_generic_content() {
    let raw = canonical();
    let mut parser = serde_json::Deserializer::from_str(&raw);
    let events = activity::deserialize(RefuseContent(&mut parser)).unwrap();
    parser.end().unwrap();
    assert_eq!(events.len(), 2);
    assert_eq!(events[1].at_ms, 4);
}

#[test]
fn packed_identities_do_not_buffer_generic_content() {
    let raw = serde_json::to_string(&B64.encode([17; 64])).unwrap();
    let mut parser = serde_json::Deserializer::from_str(&raw);
    let identities = identities::deserialize(RefuseContent(&mut parser)).unwrap();
    parser.end().unwrap();
    assert_eq!(identities.len(), 2);
}

fn legacy_activity<'de, D: Deserializer<'de>>(d: D) -> Result<Vec<NativeActivityEvent>, D::Error> {
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum Form {
        Runs(Runs),
        Plain(Vec<NativeActivityEvent>),
    }
    match Form::deserialize(d)? {
        Form::Runs(value) => {
            events(value).ok_or_else(|| de::Error::custom("invalid activity runs"))
        }
        Form::Plain(value) => Ok(value),
    }
}

#[derive(Deserialize)]
struct ActivityField {
    #[serde(deserialize_with = "activity::deserialize")]
    activity: Vec<NativeActivityEvent>,
}
#[derive(Deserialize)]
struct LegacyField {
    #[serde(deserialize_with = "legacy_activity")]
    activity: Vec<NativeActivityEvent>,
}

fn parse(raw: &str, legacy: bool) -> Result<Value, ()> {
    let mut parser = serde_json::Deserializer::from_str(raw);
    let value = if legacy {
        legacy_activity(&mut parser)
    } else {
        activity::deserialize(&mut parser)
    }
    .map_err(|_| ())?;
    parser.end().map_err(|_| ())?;
    serde_json::to_value(value).map_err(|_| ())
}

#[test]
fn activity_map_streaming_preserves_original_json_shapes_and_refusals() {
    let base = canonical();
    let value: Value = serde_json::from_str(&base).unwrap();
    let run = value["runs"][0].clone();
    let positional = json_run(&run);
    let mut cases = vec![
        base.clone(),
        "[]".into(),
        "[[]]".into(),
        format!("[[{run}]]"),
        format!("[[{positional}]]"),
        format!("{{\"runs\":[{positional}]}}"),
        serde_json::to_string(&events(serde_json::from_str(&base).unwrap()).unwrap()).unwrap(),
        "{}".into(),
        "null".into(),
        "false".into(),
        "1".into(),
        format!("{base} trailing"),
    ];
    for prefix in ["[]", "null", "true"] {
        cases.push(base.replacen("\"runs\":", &format!("\"runs\":{prefix},\"runs\":"), 1));
        cases.push(base.replacen("\"at\":[1,3]", &format!("\"at\":{prefix},\"at\":[1,3]"), 1));
    }
    for extra in [
        "1e400".to_owned(),
        "1e100".into(),
        "{\"$serde_json::private::RawValue\":\"1e400\"}".into(),
        "{\"\\u0024serde_json::private::RawValue\":\"3\"}".into(),
    ] {
        cases.push(base.replacen("{", &format!("{{\"future\":{extra},"), 1));
        cases.push(base.replacen("\"at\":", &format!("\"future\":{extra},\"at\":"), 1));
        cases.push(format!("{},\"future\":{extra}}}", &base[..base.len() - 1]));
    }
    for depth in 120..=132 {
        let extra = format!("{}0{}", "[".repeat(depth), "]".repeat(depth));
        cases.push(base.replacen("\"at\":", &format!("\"future\":{extra},\"at\":"), 1));
    }
    for (keys, times) in [
        ("?".into(), vec![1, 3]),
        (B64.encode([1]), vec![1]),
        (B64.encode([1; 32]), vec![]),
        (B64.encode([1; 64]), vec![i64::MAX, 1]),
        (B64.encode([1; 64]), vec![i64::MIN, -1]),
    ] {
        let mut value = value.clone();
        value["runs"][0]["events"] = Value::String(keys);
        value["runs"][0]["at"] = serde_json::to_value(times).unwrap();
        cases.push(value.to_string());
    }
    for (case, raw) in cases.iter().enumerate() {
        assert_eq!(
            parse(raw, false),
            parse(raw, true),
            "bare case {case}: {raw}"
        );
        let framed = format!("[[[{{\"activity\":{raw}}}]]]");
        let actual = crate::session_manager::source_cache::checked_json_from_str::<
            [[[ActivityField; 1]; 1]; 1],
        >(&framed)
        .map(|[[[v]]]| serde_json::to_value(v.activity).unwrap())
        .map_err(|_| ());
        let expected = crate::session_manager::source_cache::checked_json_from_str::<
            [[[LegacyField; 1]; 1]; 1],
        >(&framed)
        .map(|[[[v]]]| serde_json::to_value(v.activity).unwrap())
        .map_err(|_| ());
        assert_eq!(actual, expected, "checked framed case {case}");
    }
}

fn json_run(run: &Value) -> Value {
    serde_json::json!([
        run["session"],
        run["stream"],
        run["main"],
        run["events"],
        run["at"]
    ])
}

fn legacy_identities<'de, D: Deserializer<'de>>(d: D) -> Result<Vec<EventKey>, D::Error> {
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum Form {
        Packed(String),
        Plain(Vec<EventKey>),
    }
    match Form::deserialize(d)? {
        Form::Packed(raw) => unpack(&raw)
            .map(|values| values.into_iter().map(Into::into).collect())
            .ok_or_else(|| de::Error::custom("invalid packed digests")),
        Form::Plain(values) => Ok(values),
    }
}
fn parse_identities(raw: &str, legacy: bool) -> Result<Value, ()> {
    let mut parser = serde_json::Deserializer::from_str(raw);
    let values = if legacy {
        legacy_identities(&mut parser)
    } else {
        identities::deserialize(&mut parser)
    }
    .map_err(|_| ())?;
    parser.end().map_err(|_| ())?;
    serde_json::to_value(values).map_err(|_| ())
}

#[test]
fn direct_identity_shapes_match_original_packed_plain_and_refusal_behavior() {
    let packed = serde_json::to_string(&B64.encode([17; 64])).unwrap();
    let mut cases = vec![
        packed.clone(),
        packed.replace('E', "\\u0045"),
        "\"\"".into(),
        "[]".into(),
        "null".into(),
        "true".into(),
        "0".into(),
        "{}".into(),
        "[1]".into(),
        "[null]".into(),
        "[[]]".into(),
        "[{}]".into(),
        "\"?\"".into(),
        serde_json::to_string(&B64.encode([17])).unwrap(),
        format!("{packed} trailing"),
    ];
    for values in [
        vec!["ABC".to_owned(), "活动\0".into(), "".into()],
        vec!["A".repeat(64), "f".repeat(64)],
    ] {
        cases.push(serde_json::to_string(&values).unwrap());
    }
    for raw in cases {
        assert_eq!(
            parse_identities(&raw, false),
            parse_identities(&raw, true),
            "{raw}"
        );
    }
}

enum BytesSource<'a> {
    Borrowed(&'a [u8]),
    Owned(Vec<u8>),
}
impl<'de> Deserializer<'de> for BytesSource<'de> {
    type Error = serde::de::value::Error;
    fn deserialize_any<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Self::Error> {
        match self {
            Self::Borrowed(value) => visitor.visit_borrowed_bytes(value),
            Self::Owned(value) => visitor.visit_byte_buf(value),
        }
    }
    serde::forward_to_deserialize_any! {
        bool i8 i16 i32 i64 i128 u8 u16 u32 u64 u128 f32 f64 char str string
        bytes byte_buf option unit unit_struct newtype_struct seq tuple tuple_struct
        map struct enum identifier ignored_any
    }
}

#[test]
fn identity_byte_protocol_retains_original_utf8_and_base64_checks() {
    let packed = B64.encode([17; 64]).into_bytes();
    let cases = vec![packed, vec![], vec![255], b"?".to_vec()];
    for bytes in cases {
        let expected = legacy_identities(BytesSource::Borrowed(&bytes)).map_err(|_| ());
        let actual = identities::deserialize(BytesSource::Borrowed(&bytes)).map_err(|_| ());
        assert_eq!(actual, expected);
        let expected = legacy_identities(BytesSource::Owned(bytes.clone())).map_err(|_| ());
        let actual = identities::deserialize(BytesSource::Owned(bytes)).map_err(|_| ());
        assert_eq!(actual, expected);
    }
}
