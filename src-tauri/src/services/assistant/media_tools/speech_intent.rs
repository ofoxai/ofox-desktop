//! Current-turn speech consent, separate from saved model/voice preferences.
//! Only an explicit composer choice or a narrow direct request admits TTS.
use super::MediaDefaults;
use regex::Regex;
use std::sync::OnceLock;

fn instructions(text: &str) -> String {
    // Quoted material and code are data, not permission to make paid audio.
    let mut fenced = false;
    text.lines()
        .filter_map(|line| {
            let line = line.trim();
            if line.starts_with("```") || line.starts_with("~~~") {
                fenced = !fenced;
                return None;
            }
            if fenced || line.starts_with(['>', '"', '\'', '“', '「', '『']) {
                return None;
            }
            Some(line)
        })
        .collect::<Vec<_>>()
        .join("\n")
}

pub(super) fn denied(text: &str) -> bool {
    static DENIAL: OnceLock<Regex> = OnceLock::new();
    let denial = DENIAL.get_or_init(|| {
        Regex::new(concat!(
            r"(?i)\b(?:do\s+not|don't|dont|no|without|never|not|skip|avoid|omit|disable|stop|cancel)\b[^.!?\n;]{0,48}\b(?:audio|speech|tts|narration|voice[\s-]?over|read\b[^.!?\n;]{0,40}\b(?:aloud|out\s+loud))\b",
            r"|\b(?:audio|speech|tts|narration|voice[\s-]?over)\b[^.!?\n;]{0,24}\b(?:not\s+(?:needed|required|wanted)|unnecessary|off|disabled)\b",
            r"|(?:不要|不需要|不用|无需|禁止|不生成|不制作|不合成|不输出|别|勿)[^。！？\n；]{0,24}(?:语音|音频|朗读|配音)",
            r"|(?:语音|音频|朗读|配音)[^。！？\n；]{0,12}(?:不要|不需要|不用|无需|禁止|关闭|不生成|不制作|不合成|不输出|别)",
            r"|(?:音声|読み上げ|ナレーション)[^。！？\n；]{0,20}(?:不要|なし|しない|禁止|オフ|いらない|要らない|必要ない|付けない|作らない|出さない|ほしくない|いけません)",
            r"|\btext[\s-]+only\b|只(?:要|给|需)(?:文字|文本)|仅(?:文字|文本)|(?:テキスト|文字)(?:だけ|のみ)"
        ))
        .expect("fixed speech denial pattern")
    });
    denial.is_match(&instructions(text))
}

pub(super) fn requested(text: &str, defaults: &MediaDefaults) -> bool {
    // An explicit no-audio instruction also overrides a stale composer chip.
    if denied(text) {
        return false;
    }
    if defaults.hints.iter().any(|hint| hint == "speech") {
        return true;
    }
    let instructions = instructions(text);
    let opening = instructions
        .split(['\n', '\r', '。', '；', ';'])
        .find(|part| !part.trim().is_empty())
        .unwrap_or_default()
        .trim();
    let command = opening.split([':', '：']).next().unwrap_or_default();
    static ABOUT: OnceLock<Regex> = OnceLock::new();
    if ABOUT.get_or_init(|| Regex::new(
        r"(?i)\b(?:code|tutorial|script|function|component|player|button|interface|explain|how\s+to|pricing|price|cost|example|outline|transcript|transcription|recognition)\b|代码|教程|如何|怎么|方法|多少钱|价格|费用|收费|是否|什么|识别|转写|转录|转文字|功能|限制|介绍|解释|为什么|失败|报错|コード|説明|仕組み|いくら|料金|費用|文字起こし|認識|機能|できない|失敗|エラー"
    ).expect("fixed speech explanation pattern")).is_match(command) {
        return false;
    }
    static REQUEST: OnceLock<Regex> = OnceLock::new();
    REQUEST.get_or_init(|| Regex::new(concat!(
        r"(?i)^(?:(?:please|can you|could you|would you)\s+)?(?:read(?:\s+this|\s+it|\s+the following|\s+the reply|\s+the answer)?\s+(?:aloud|out\s+loud)\b|synthesi[sz]e\s+(?:speech|audio)\b|(?:generate|create|make)\s+(?:(?:a|an|some)\s+)?(?:(?:speech|voice[\s-]?over|narration)\s+audio|tts)\b)",
        r"|^(?:(?:请帮我|请你|帮我|请|麻烦你|麻烦|再|继续)\s*)?(?:朗读|念出|(?:生成|制作|合成|输出)(?:一段|一个|这段|以下|下列)?(?:语音|音频|配音)|为.{0,16}配音)",
        r"|^(?:(?:この|以下の)(?:文章|テキスト|内容|回答)を)?(?:読み上げ(?:て(?:ください|ほしい)?|を?お願いします)|音声(?:を|に)(?:生成|作成|合成|変換)して(?:ください|ほしい)?)(?:[。.!?！？:：\s]|$)"
    )).expect("fixed speech request pattern")).is_match(opening)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn saved_preferences_and_mentions_do_not_authorize_paid_speech() {
        let defaults = MediaDefaults {
            speech: Some(Default::default()),
            ..Default::default()
        };
        for text in [
            "Summarize Transformer in text.",
            "制作一个 PPT，并附上讲稿。",
            "Explain speech synthesis.",
            "Generate speech synthesis code.",
            "Create an audio player component.",
            "Read the attached document.",
            "Read: paper.pdf",
            "How to generate audio?",
            "Generate speech pricing information.",
            "生成语音要多少钱？",
            "Generate a speech outline for tomorrow's talk.",
            "Generate a speech for tomorrow's talk.",
            "Create an audio transcription of the recording.",
            "生成语音识别的文字结果",
            "生成语音转文字结果",
            "読み上げ用の原稿を書いて",
            "音声を生成してはいけません",
            "読み上げてはいけません",
            "朗读功能有哪些限制？",
            "生成语音失败了，为什么？",
            "読み上げができない",
            "音声を生成するといくらですか？",
            "以下是引用：生成语音。",
            "> Generate speech: hello",
            "```text\nGenerate speech: hello\n```",
            "\"Generate speech: hello\"",
            "「音声を生成して」について説明してください。",
        ] {
            assert!(!requested(text, &defaults), "{text}");
        }
    }

    #[test]
    fn explicit_no_audio_overrides_a_selected_speech_chip() {
        let defaults = MediaDefaults {
            hints: vec!["speech".into()],
            ..Default::default()
        };
        for text in [
            "制作 Transformer 的 PPT，不生成音频。",
            "生成讲稿，不需要配音。",
            "不要朗读，只给文字。",
            "请勿朗读。",
            "只要文字。",
            "不要生成“音频”。",
            "音频不生成。",
            "Read aloud: hello. Do not generate audio.",
            "Make a PPT without speech.",
            "Don't generate audio.",
            "Don't read this aloud.",
            "Skip narration.",
            "Text-only please.",
            "Do not read the answer aloud.",
            "Audio is not needed.",
            "音声は不要です。",
            "読み上げなしでお願いします。",
            "音声を生成しないでください。",
            "読み上げてほしくない。",
            "音声を生成してはいけません",
            "読み上げてはいけません",
            "テキストのみでお願いします。",
        ] {
            assert!(!requested(text, &defaults), "{text}");
        }
    }

    #[test]
    fn direct_requests_or_composer_selection_authorize_the_current_turn() {
        for text in [
            "Read aloud: Welcome in",
            "Please read this aloud: Welcome in",
            "Synthesize speech: Welcome in",
            "Create voice-over audio: Welcome in",
            "请朗读以下内容：欢迎。",
            "帮我生成一段语音：欢迎。",
            "为这段文字配音：欢迎。",
            "この文章を読み上げてください。",
            "音声を生成してください。",
        ] {
            assert!(requested(text, &Default::default()), "{text}");
        }
        let chosen = MediaDefaults {
            hints: vec!["speech".into()],
            ..Default::default()
        };
        assert!(requested("Welcome in", &chosen));
    }
}
