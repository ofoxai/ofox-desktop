//! Keep frame labels, burn-in and text export on the same zero-based clock.
fn time(frame: u64) -> String {
    let ms = (frame * 1000 + 12) / 24;
    format!(
        "{:02}:{:02}:{:02},{:03}",
        ms / 3600000,
        ms / 60000 % 60,
        ms / 1000 % 60,
        ms % 1000
    )
}
pub(super) fn srt<'a>(cues: impl IntoIterator<Item = (u64, u64, &'a str)>) -> String {
    let mut text = String::new();
    for (index, (start, end, line)) in cues.into_iter().enumerate() {
        text.push_str(&format!(
            "{}\r\n{} --> {}\r\n{line}\r\n\r\n",
            index + 1,
            time(start),
            time(end)
        ));
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn video_cut_srt_rounds_each_absolute_frame_and_excludes_end() {
        assert_eq!(srt([(1,24,"青柠"),(24,1452,"Fresh")]),"1\r\n00:00:00,042 --> 00:00:01,000\r\n青柠\r\n\r\n2\r\n00:00:01,000 --> 00:01:00,500\r\nFresh\r\n\r\n");
        assert_eq!(
            srt([(86399, 86400, "End")]),
            "1\r\n00:59:59,958 --> 01:00:00,000\r\nEnd\r\n\r\n"
        );
    }
}
