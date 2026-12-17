//! User choices for a creative turn. Attachment text, quoted titles, provider
//! defaults and a previous search do not constitute a current instruction.
use super::{instructions, VideoProject, INVALID};
use regex::Regex;
use std::sync::LazyLock;

pub(super) fn directions(raw: &str) -> String {
    static URL: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"(?i)https?://[^\s，。！？；、]+").expect("URL in creative brief")
    });
    URL.replace_all(&instructions(raw), " ")
        .to_ascii_lowercase()
}

pub(super) fn enables_sound(text: &str) -> bool {
    static ENABLE: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(concat!(
            r"(?i)(?:^|[、。！？，；,;.!?\n])\s*(?:",
            r"(?:请|并|再|改为)*(?:打开声音|开启声音|改成有声|启用音频)",
            r"|(?:please )?(?:enable audio|turn on (?:sound|audio))\b",
            r"|音声をオン(?:にして)?(?:[、。！]|$))"
        ))
        .expect("explicit audio change")
    });
    ENABLE.is_match(text)
}

pub(in crate::services::assistant) fn asks_to_search(raw: &str) -> bool {
    static ASK: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(concat!(
            r"(?i)(?:^|[。！？，、；,;.!?\n]|\band\s+)\s*(?:",
            r"(?:请|帮我|麻烦|先|再|并|可以|也|务必)*(?:联网|上网|在网上)(?:搜索|搜|查|核实|核查|找)",
            r"|(?:(?:please|first|then|also|and)\s+)*(?:search (?:online|the (?:web|internet))|look (?:it |this )?up online|browse the web)\b",
            r"|(?:まず|次に|必ず)*(?:ウェブ|ネット|web)(?:で検索して|検索して|で調べて))"
        )).expect("fixed explicit research pattern")
    });
    static EXCLUSION: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(concat!(
            concat!(
                r"(?i)^\s*(?:[？?]|(?:功能)?\s*[:：]?\s*(?:请|已|必须|保持|仍然)*",
                r"(?:不要|不用|禁止|关闭|关掉|不可用|禁用)|はいけない|はならない|ほしくない)",
            ),
            r"|(?:不要|不得|禁止|不用)(?:上网|联网|搜索)|\b(?:no web search|do not search|don't search|without searching)\b"
        )).expect("search exclusion")
    });
    let text = directions(raw);
    ASK.find_iter(&text)
        .any(|matched| !EXCLUSION.is_match(&text[matched.end()..]))
}

pub(super) fn silent_film(text: &str) -> bool {
    static MUTE: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(concat!(
            r"(?i)完全静音|全片(?:保持)?(?:静音|无声)|(?:静音|无声)(?:版|视频|短片|短视频)|关闭声音|不要(?:任何)?声音",
            r"|(?:^|[，。；,;.!?]\s*)(?:静音|无声|mute|無音)(?:$|[，。；,;.!?])",
            r"|\b(?:(?:fully|entirely|completely) silent|silent (?:version|film|video|cut)|without any (?:audio|sound)|no audio|disable audio|mute (?:the )?(?:entire |whole )?(?:video|film|track)|turn off (?:sound|audio))\b",
            r"|完全に?無音|全編無音|無音版|音声をオフ"
        )).expect("fixed silent delivery pattern")
    });
    static EXCEPT: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(concat!(
            r"(?i)(?:不要|不用|无需|不必|不能|别|并非|不是|不要求)(?:做成|改成|做)?$",
            r"|(?:开头|结尾|片尾|片头|第一镜|最后一镜|(?:前|后|第)\s*[0-9一二三四五六七八九十]+\s*秒|这一段|全片不|the first shot|the ending|the intro)$",
            r"|\b(?:no|not|never|don['’]t|do not)(?: make| keep| use| want)?(?: it| a)?\s*$"
        )).expect("fixed silent delivery negation")
    });
    MUTE.find_iter(text).any(|hit| {
        let before = text[..hit.start()].trim_end();
        let after = text[hit.end()..].trim_start();
        !EXCEPT.is_match(before)
            && ![
                "也",
                "时也",
                "下也",
                "でも",
                "にしない",
                "は不要",
                "ではない",
            ]
            .iter()
            .any(|s| after.starts_with(s))
    })
}

pub(super) fn inherit_silence(
    plan: &mut VideoProject,
    prior: &str,
    current: &str,
) -> Result<(), String> {
    if !prior.is_empty() && silent_film(&directions(prior)) && !enables_sound(&directions(current))
    {
        apply_silence(plan)?;
    }
    Ok(())
}

pub(super) fn apply_silence(plan: &mut VideoProject) -> Result<(), String> {
    if plan
        .script
        .as_ref()
        .is_some_and(|s| s.rows.iter().any(|r| r.silence != Some(true)))
    {
        return Err(format!(
            "{INVALID}: a silent film needs silence on every script row and no speech or sound"
        ));
    }
    for shot in &mut plan.shots {
        shot.generate_audio = Some(false);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn video_project_search_is_per_instruction_not_a_title() {
        for text in [
            "请联网搜索校刊原文",
            "制作短视频，先上网核实日期",
            "Please search the web for the date",
            "まずネットで検索して",
            "Make an event video and search the web for its source.",
            "イベント動画を作って、ネットで検索して",
        ] {
            assert!(asks_to_search(text), "{text}");
        }
        for text in [
            "只用校刊，勿联网搜索",
            "不用联网搜索",
            "标题是“联网搜索”",
            "Don't search the web",
            "ネットで検索しないで",
            "https://example.com/search?q=search",
            "https://example.com/register?联网搜索=1",
            "制作活动短片。联网搜索功能不要用",
            "只用已有材料，联网搜索请关闭",
            "制作一条热点短片，联网搜索已关闭",
            "做活动宣传短片，联网搜索：关闭，只用我的资料",
            "联网搜索功能保持关闭",
            "联网搜索功能：请保持关闭",
            "Search the web? No, only use my notes.",
            "ネットで検索してはいけない",
        ] {
            assert!(!asks_to_search(text), "{text}");
        }
    }

    #[test]
    fn video_project_muted_shots_override_an_audio_default_and_reject_an_audible_script() {
        let mut plan: VideoProject = serde_json::from_value(serde_json::json!({
            "title":"夜归","shots":[{"duration":5,"purpose":"放松","composition":"坐下","camera":"固定","generateAudio":true}],
            "script":{"beats":[{"startMs":0,"endMs":5000,"purpose":"放松","change":"坐下"}],
            "rows":[{"startMs":0,"endMs":5000,"visual":"坐下","sound":"一声轻叹"}]}
        })).unwrap();
        assert!(apply_silence(&mut plan).is_err());
        assert!(inherit_silence(
            &mut plan,
            "全片无声，请提醒观众报名",
            "https://example.com/register?x=开启声音"
        )
        .is_err());
        inherit_silence(&mut plan, "全片无声，请提醒观众报名", "改成有声").unwrap();
        let row = &mut plan.script.as_mut().unwrap().rows[0];
        row.sound = None;
        row.silence = Some(true);
        let prior = super::super::VideoDefaults {
            generate_audio: Some(true),
            ..Default::default()
        };
        super::super::carry_choices(&[prior], &mut plan, "改成完全静音版").unwrap();
        assert_eq!(plan.shots[0].generate_audio, Some(false));
        for text in [
            "不要打开声音",
            "Do not turn on audio",
            "https://example.com/?x=开启声音",
        ] {
            let prior = super::super::VideoDefaults {
                generate_audio: Some(false),
                ..Default::default()
            };
            plan.shots[0].generate_audio = Some(true);
            assert!(
                super::super::carry_choices(&[prior], &mut plan, text).is_err(),
                "{text}"
            );
        }
    }

    #[test]
    fn video_project_mute_is_not_a_legibility_request() {
        for text in [
            "改成完全静音版",
            "全片无声",
            "制作15秒完全静音版短视频",
            "做一个静音视频",
            "做一个无声短片",
            "Make a fully silent cut",
            "全編無音で",
        ] {
            assert!(silent_film(&instructions(text)), "{text}");
        }
        for text in [
            "静音可懂",
            "开头完全静音，随后有声",
            "前 3 秒完全静音，随后有声",
            "完全静音也能看懂",
            "保留环境声，不要旁白",
            "不要完全静音",
            "片名是“完全静音”",
            "Make it work on mute",
            "Do not make a silent film",
            "無音でもわかる",
        ] {
            assert!(!silent_film(&instructions(text)), "{text}");
        }
    }
}
