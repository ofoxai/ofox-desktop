//! Calculate only the next chapter. A short tail borrows time from its
//! neighbour, so a 61-second brief yields 30, 16 and 15, never a 1s request.
use super::{id, Message, VideoChapter};
use regex::Regex;
use std::sync::LazyLock;

const CHAPTER: u32 = 30;

impl VideoChapter {
    pub(super) fn first(duration: Option<u32>) -> Option<Self> {
        let total = duration.filter(|n| *n > CHAPTER)?;
        Self::at(id(), total, 0, 1)
    }

    fn at(series_id: String, total_seconds: u32, offset_seconds: u32, number: u32) -> Option<Self> {
        let remaining = total_seconds.checked_sub(offset_seconds)?;
        let seconds = match remaining {
            0 => return None,
            1..=CHAPTER => remaining,
            31..=44 => remaining - 15,
            _ => CHAPTER,
        };
        Some(Self {
            series_id,
            number,
            count: total_seconds.div_ceil(CHAPTER),
            offset_seconds,
            total_seconds,
            seconds,
        })
    }

    pub(super) fn next(&self) -> Option<Self> {
        // Only the final chapter can start off the 30-second grid.
        // Rebuild the current chapter to detect inconsistent saved timing.
        if self.number >= self.count || self.series_id.is_empty() {
            return None;
        }
        let start = self.number.checked_sub(1)?.checked_mul(CHAPTER)?;
        if Self::at(
            self.series_id.clone(),
            self.total_seconds,
            start,
            self.number,
        )? != *self
        {
            return None;
        }
        let offset = self.offset_seconds.checked_add(self.seconds)?;
        Self::at(
            self.series_id.clone(),
            self.total_seconds,
            offset,
            self.number.checked_add(1)?,
        )
    }
}

pub(super) fn next_requested(text: &str) -> bool {
    static NEXT: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(concat!(
            r"(?i)^\s*(?:(?:请)?(?:继续|接着)?(?:规划|制作|做)?下一章(?:的?分镜)?",
            r"|(?:(?:continue with|plan|create|make) (?:the )?)?next chapter",
            r"|次の章(?:を(?:作成|作って|制作|計画)|へ)?(?:してください)?)\s*[。.!！]?\s*$"
        ))
        .expect("fixed chapter continuation")
    });
    NEXT.is_match(text)
}

/// A casual turn after reopening should not orphan a chapter. Stop at a new
/// project or unresolved fact request. Never search past a different region.
pub(super) fn previous<'a>(text: &str, messages: &'a [Message]) -> Option<&'a Message> {
    let next = next_requested(text);
    messages.iter().rev().find(|m| {
        !m.superseded && (!next || m.video_project.is_some() || m.video_fact_request.is_some())
    })
}

/// Accept one unambiguous whole-number duration, optionally in descending
/// units. Do not turn a range or separate shot timings into a total.
pub(super) fn requested_duration(text: &str) -> Option<u32> {
    static UNITS: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(concat!(
            r"(?i)([0-9]+)\s*-?\s*(?:(小时|小時|時間|h(?:rs?|ours?)?(?-u:\b))",
            r"|(分钟|分鐘|分間|分|min(?:ute)?s?(?-u:\b))",
            r"|秒(?:間)?|s(?:ec(?:ond)?s?)?(?-u:\b))"
        ))
        .expect("fixed duration pattern")
    });
    static RANGE: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"(?i)[0-9]\s*(?:至|到|to|[-–—~～])\s*$").expect("fixed range pattern")
    });
    static PART: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"(?i)(?:前|后|开场|开头|结尾|最后|每镜|每个镜头|每镜头|最初の|最後の|冒頭の|\bfirst|\blast|\bopening|\bfinal)\s*$").expect("local timing")
    });
    let mut end = None;
    let mut last = u32::MAX;
    let mut seconds = 0u32;
    for capture in UNITS.captures_iter(text) {
        let span = capture.get(0)?;
        if capture.get(3).is_some_and(|unit| unit.as_str() == "分")
            && text[span.end()..].starts_with(['镜', '鏡', '辨'])
        {
            continue;
        }
        let scale = if capture.get(2).is_some() {
            3600
        } else if capture.get(3).is_some() {
            60
        } else {
            1
        };
        if scale >= last {
            return None;
        }
        if let Some(start) = end {
            let gap = &text[start..span.start()];
            if !matches!(
                gap.trim().to_ascii_lowercase().as_str(),
                "" | "and" | "又" | "と"
            ) {
                return None;
            }
        } else {
            let prefix = &text[..span.start()];
            if prefix.ends_with('.') || RANGE.is_match(prefix) || PART.is_match(prefix) {
                return None;
            }
        }
        seconds = seconds.checked_add(capture[1].parse::<u32>().ok()?.checked_mul(scale)?)?;
        last = scale;
        end = Some(span.end());
    }
    (seconds >= 2).then_some(seconds)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn video_chapter_rejects_bad_local_timing_before_advancing() {
        let valid = VideoChapter::first(Some(75)).unwrap();
        for (number, count, offset_seconds, seconds) in [
            (0, 3, 0, 30),
            (1, 2, 0, 30),
            (1, 3, 5, 30),
            (1, 3, 0, 31),
            (2, 3, 0, 30),
            (u32::MAX, 3, 0, 30),
        ] {
            let invalid = VideoChapter {
                number,
                count,
                offset_seconds,
                seconds,
                ..valid.clone()
            };
            assert!(invalid.next().is_none(), "{invalid:?}");
        }
    }

    #[test]
    fn video_chapter_schedules_without_preallocating_or_stranding_a_short_tail() {
        for (text, total) in [
            ("1 分 15 秒", 75),
            ("2-minute commercial", 120),
            ("1時間30分間", 5400),
            ("1 hour and 5 minutes", 3900),
            ("31秒", 31),
            ("61s", 61),
        ] {
            assert_eq!(requested_duration(text), Some(total));
            let mut chapter = VideoChapter::first(Some(total));
            let mut offset = 0;
            let mut number = 0;
            while let Some(c) = chapter {
                number += 1;
                assert_eq!(c.number, number);
                assert_eq!(c.offset_seconds, offset);
                assert!((15..=30).contains(&c.seconds));
                offset += c.seconds;
                chapter = c.next();
            }
            assert_eq!(offset, total);
            assert_eq!(number, total.div_ceil(30));
        }
        assert_eq!(VideoChapter::first(Some(u32::MAX)).unwrap().seconds, 30);
        assert!(VideoChapter::first(Some(30)).is_none());
        for invalid in [
            "1.5 minutes",
            "10–20秒",
            "30s or 60s",
            "5秒、5秒",
            "5 min ad with 5s shots",
            "30ml",
            "做一个 3 分镜的广告",
            "选方向1，保留前2秒",
            "Choose B, keep the last 2 seconds",
            "最初の2秒を残す",
        ] {
            assert_eq!(requested_duration(invalid), None, "{invalid}");
        }
    }
}
