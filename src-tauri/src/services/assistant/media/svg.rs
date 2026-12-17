//! Generated vectors are static images. Do not admit active or externally
//! referenced content, including when reading an attachment restored from backup.
use quick_xml::{events::Event, Reader};

pub(super) fn is_static(bytes: &[u8]) -> bool {
    if bytes.len() > 8 * 1024 * 1024 {
        return false;
    }
    let Ok(text) = std::str::from_utf8(bytes) else {
        return false;
    };
    let mut reader = Reader::from_str(text.trim_start_matches('\u{feff}'));
    reader.config_mut().expand_empty_elements = true;
    let mut depth = 0;
    let mut found = false;
    loop {
        match reader.read_event() {
            Ok(Event::Start(tag)) => {
                if depth == 0 {
                    if found || tag.name().as_ref() != b"svg" {
                        return false;
                    }
                    found = true;
                }
                if depth >= 128
                    || !matches!(
                        tag.name().as_ref(),
                        b"svg"
                            | b"g"
                            | b"defs"
                            | b"path"
                            | b"rect"
                            | b"circle"
                            | b"ellipse"
                            | b"line"
                            | b"polyline"
                            | b"polygon"
                            | b"text"
                            | b"tspan"
                            | b"textPath"
                            | b"title"
                            | b"desc"
                            | b"linearGradient"
                            | b"radialGradient"
                            | b"stop"
                            | b"clipPath"
                            | b"mask"
                            | b"pattern"
                            | b"symbol"
                            | b"use"
                            | b"marker"
                            | b"filter"
                            | b"feGaussianBlur"
                            | b"feOffset"
                            | b"feFlood"
                            | b"feComposite"
                            | b"feMerge"
                            | b"feMergeNode"
                            | b"feColorMatrix"
                            | b"feDropShadow"
                    )
                {
                    return false;
                }
                for attr in tag.attributes() {
                    let Ok(attr) = attr else {
                        return false;
                    };
                    let key = attr.key.as_ref();
                    let Ok(value) = std::str::from_utf8(&attr.value) else {
                        return false;
                    };
                    if key == b"xmlns" && value == "http://www.w3.org/2000/svg"
                        || key == b"xmlns:xlink" && value == "http://www.w3.org/1999/xlink"
                    {
                        continue;
                    }
                    if key == b"href" || key == b"xlink:href" {
                        if !value.starts_with('#') {
                            return false;
                        }
                        continue;
                    }
                    if key.get(..2).is_some_and(|k| k.eq_ignore_ascii_case(b"on"))
                        || key.contains(&b':')
                        || key == b"xmlns"
                        || value.contains(['&', '\\', '<', '@'])
                        || value.contains("/*")
                    {
                        return false;
                    }
                    let lower = value.to_ascii_lowercase();
                    if lower
                        .split("url(")
                        .skip(1)
                        .any(|u| !u.trim_start().starts_with('#'))
                        || lower.contains("javascript:")
                    {
                        return false;
                    }
                }
                depth += 1;
            }
            Ok(Event::End(_)) if depth > 0 => depth -= 1,
            Ok(Event::Text(t)) if depth > 0 || t.iter().all(u8::is_ascii_whitespace) => {}
            Ok(Event::Comment(_)) => {}
            Ok(Event::Decl(_)) if !found => {}
            Ok(Event::GeneralRef(_)) if depth > 0 => {}
            Ok(Event::Eof) => return found && depth == 0,
            _ => return false,
        }
    }
}

#[test]
fn only_static_vectors() {
    assert!(is_static(br##"<?xml version="1.0"?><svg xmlns="http://www.w3.org/2000/svg"><path fill="url(#a)" d="M0 0"/><use href="#a"/></svg>"##));
    for active in [
        "<svg onload='x'/>",
        "<svg><script/></svg>",
        "<svg><foreignObject/></svg>",
        "<svg><use href='https://example.com'/></svg>",
        "<svg><path style='fill:url(https://example.com)'/></svg>",
        "<svg/><svg/>",
        "<!DOCTYPE svg><svg/>",
        "<svg>",
    ] {
        assert!(!is_static(active.as_bytes()), "{active}");
    }
}
