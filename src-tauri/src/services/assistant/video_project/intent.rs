//! Classify the user's requested output before looking at a pending question.
//! A subject (e.g. "how to compose a photo") is not the deliverable.
use regex::Regex;
use std::{borrow::Cow, sync::LazyLock};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Intent {
    Other,
    // An explicit single clip or another media type keeps its normal path.
    Direct,
    Answer,
    Ideas,
    Script,
    Storyboard,
}

impl Intent {
    pub(crate) fn text_only(self) -> bool {
        matches!(self, Self::Answer | Self::Ideas | Self::Script)
    }

    pub(crate) fn writing(self) -> Option<&'static str> {
        match self {
            Self::Script => Some("script"),
            Self::Ideas => Some("ideas"),
            _ => None,
        }
    }
}

// Quotes often name a title inside a real request. Ignore the quoted span
// rather than discarding a whole request or treating a title as a command.
pub(crate) fn instructions(text: &str) -> Cow<'_, str> {
    static QUOTED: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(concat!(
            r#"(?m)^[\t ]*>[^\n]*|(?s:\x60\x60\x60.*?(?:\x60\x60\x60|\z))|\x60[^\x60\n]*(?:\x60|$)"#,
            r#"|“[^”]*(?:”|\z)|「[^」]*(?:」|\z)|『[^』]*(?:』|\z)|‘[^’]*(?:’|\z)|"[^"]*(?:"|\z)"#,
            r"|(?:^|[^\p{L}\d])'[^'\n]*(?:'|$)"
        )).expect("quoted material")
    });
    QUOTED.replace_all(text.trim(), " ")
}

pub(crate) fn director_disabled(text: &str) -> bool {
    static DISABLE: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(concat!(
            r"(?i)(?:不要|不用|别|禁用|停用|关闭|跳过|不)(?:启用|使用|调用|加载|用)?\s*(?:内置的?)?(?:视频导演|导演技能|导演\s*skill|ofox-video-director)",
            r"|\b(?:disable|skip|without|do not use|don['’]t use)\s+(?:the\s+)?(?:built-in\s+)?(?:video director|director skill|ofox-video-director)\b",
            r"|(?:動画ディレクター|ディレクタースキル|ofox-video-director)(?:を|は)?(?:無効|オフ|使わない|使わず)"
        )).expect("director opt-out")
    });
    DISABLE.is_match(&instructions(text))
}

/// Conversion can mention a script without asking for a new script.
pub(super) fn converting(text: &str) -> bool {
    static CONVERT: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(concat!(
            r"(?i)(?:转成?|转为|拆成|拆为|改成|做成)(?:[一二三四五六七八九十0-9]+镜)?分镜",
            r"|絵コンテに(?:して|する|変換|しない)",
            r"|\b(?:make|create|generate|produce|plan) (?:a |the )?storyboard (?:from|based on|using|for) [^,.?!;\n]{0,60}\bscript\b",
            r"|\b(?:turn|convert)\b[^.?!;\n]{0,80}\binto (?:a )?storyboard\b|^(?:please )?storyboard (?:the|this|my)\b"
        )).expect("convert an existing script")
    });
    CONVERT.is_match(text)
}

/// A conversion can be a fresh project. Do not carry previous images or
/// quote privileges unless the user points back to the existing draft.
pub(super) fn converts_prior(text: &str) -> bool {
    static NEW: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(concat!(
            r"(?i)新项目|另做|换(?:一|个|款|种)?(?:款|个)?(?:产品|商品|材料|素材|项目|主题)|新(?:的)?(?:脚本|稿|素材)|(?:不|别)(?:用|沿用|复用|要用).{0,10}(?:素材|原图|旧图|图片)",
            r"|\b(?:new|another|different|instead|without|discard|forget)\b|(?:別|新規|新しい|使わず|使わない)"
        )).expect("unrelated script")
    });
    static PRIOR: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(concat!(
            r"(?i)刚才|之前|上(?:一|个)?(?:稿|条|版|份|面|轮)|这(?:个|一|份|段|版|篇)?(?:稿|份|脚本|视频脚本|文稿|台本)|选定|原稿",
            r"|\b(?:this|chosen|selected|previous|last|above|that)\b|この台本|先ほど|前の台本"
        )).expect("selected earlier draft")
    });
    converting(text) && !NEW.is_match(text) && PRIOR.is_match(text)
}

pub(crate) fn classify(raw: &str) -> Intent {
    let clean = instructions(raw);
    let text = clean.trim();
    // Check the task framing before nested verbs in an example or a title.
    static DISCUSS: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(concat!(
        r"(?i)^(?:(?:请|麻烦|能否|帮我|请问|可以|给我|告诉我|你能|只想让你|用一句话)*\s*(?:怎么|如何|怎样|为什么|翻译|解释|分析|评价|改写|举例|示例|原文|例子|例如|以下是|假如|如果|教我|请教|我想知道|我想学|写一份如何)|",
        r"(?:(?:can|could|would) you\s+)?(?:please\s+)?(?:how\s+(?:do|can|should|would|to|could)|what|why|explain|translate|example|for example|summari[sz]e|analy[sz]e|describe|tell me how|teach me|if I)\b)",
        r"|(?:译为|翻译成|翻译[：:]|翻訳して|作り方|撮影方法|の方法を教えて|どうやって|とは何|作れますか|例文|(?:つく|作)らないで)",
        r"|\b(?:translation of|how (?:do|can|should) I)\b|(?:多少钱|费用多少|怎么收费|什么价格|要多久|需要多久|有何区别)[?？。]?$",
        r"|(?:这句话|这句|这段话|这段文字|这个需求).{0,15}(?:意思|含义|歧义|什么|对吗|评价)"
    )).expect("questions and transformations")
    });
    static TOPIC: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(concat!(
        r"(?i)视频|广告|短片|宣传片|分镜|拍摄|怎么拍|如何拍|脚本|旁白|镜头|品牌片|教学片|短剧|小剧情|情景剧|vlog",
        r"|広告|動画|絵コンテ|ブランドムービー|台本|撮影|ナレーション|ドラマ|寸劇",
        r"|\b(?:videos?|commercials?|ads?|advertisements?|storyboards?|tutorials?|brand film|film|screenplay|voiceover|skits?|short drama)\b"
    )).expect("moving image topic")
    });
    if text.is_empty() || DISCUSS.is_match(text) {
        return if TOPIC.is_match(raw) {
            Intent::Answer
        } else {
            Intent::Other
        };
    }
    // An unqualified "just give me topics" can be followed by a more
    // specific brief. A topic for a thesis is not a video task.
    static BARE_TOPICS: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(
        r"^(?:请|帮我)?(?:先|只|仅)?(?:给我?|想|提|列|出|看|提供|来)?\s*(?:一|两|三|几|[0-9]+)?(?:个|种|条|套)?选题[。！]?$"
    ).expect("standalone topics")
    });
    static IDEAS: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(concat!(
        r"(?i)(?:选题|(?:先|只|仅)(?:给我?|要|想|提|列|出|看|提供)?(?:一|两|三|几|[0-9]+)?(?:个|种|条|套)?(?:创意|方向|点子|方案))",
        r"|(?:企画案|アイデア|テーマ)(?:だけ|のみ|をください)|(?:まずは?|先に)(?:企画案|アイデア|テーマ)",
        r"|\b(?:(?:just|only|first)\s+(?:(?:give me|suggest)\s+)?(?:(?:three|some|\d+)\s+)?(?:ideas|topics|concepts)|(?:ideas|topics|concepts) (?:only|first)|(?:video|film) (?:ideas|topics)|(?:ideas|topics|concepts) for (?:a |an |the )?(?:short |brand )?(?:video|film|ad|commercial))\b"
    )).expect("ideas only")
    });
    static SCRIPT: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(concat!(
        r"(?i)(?:只|先|仅|暂时|单独)(?:需要|要|想要|给我?|写|出|提供|做|创作|起草|生成)\s*(?:一[份段条个篇]|完整的?|[0-9]+\s*秒的?|广告|视频|短片|品牌(?:宣传)?片|拍摄|分镜|开场|中文|英文|日文|\s)*(?:脚本|旁白|口播|文案|台词|剧本)",
        r"|(?:写|起草|润色|改写|编写|创作|给我).{0,24}(?:广告脚本|视频脚本|(?:小剧情|情景剧|短剧|带货|种草|引流|热点创意|生活方式|vlog)的?\s*脚本|旁白稿?|口播稿|剧本|台词)|(?:广告|短片|视频|品牌(?:宣传)?片|小剧情|情景剧|短剧|vlog)\s*的?\s*脚本(?:$|[，,。！])",
        r"|\b(?:write|draft|rewrite|give me|make|create|generate|produce|plan)\b[^,.?!;\n]{0,100}\bvideo script\b",
        r"|\b(?:write|draft|rewrite|give me|make|create|generate|only|just|first)\s+(?:(?:a|an|the|short|\d+[ -]?(?:s|seconds?))\s+)*(?:skit|drama|vlog|lifestyle|event|product comparison|lead[ -]generation|sign[ -]?up)(?: video)? script\b",
        r"|(?:台本|脚本|ナレーション原稿)(?:だけ|のみ|を書|を作)|(?:まずは?|先に)(?:台本|脚本)",
        r"|\b(?:(?:only|just|first|write|draft|rewrite)\s+(?:(?:a|the|me|an|short|video|ad|commercial|complete|full|\d+[ -]?(?:s|seconds?))\s+)*(?:script|screenplay|narration|voice[ -]?over)|(?:script|narration|voice[ -]?over) (?:only|first))\b"
    )).expect("script only")
    });
    static NO_BOARD: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(concat!(
        r"(?i)分镜(?:先|暂时|现在|就)?(?:不要|不用|不做|不出|稍后|以后|后面|下次|等会|晚点|回头)|\bstoryboards? (?:later|next time|afterwards)\b|絵コンテは後で|",
        r"(?i)(?:不要|不必|不用|无需|别|禁止|不)(?:做|出|写|生成|给|创建|建|画|制作)?(?:分镜|拆镜)|(?:脚本|文案|旁白)就好",
        r"|絵コンテ(?:は|が)?(?:不要|いらない|なし|なしで)|\b(?:no|without|skip|don['’]t|do not|never|avoid)(?: (?:make|create|generate|produce|plan|a|the|any))* storyboards?\b"
    )).expect("withheld storyboard")
    });
    if BARE_TOPICS.is_match(text)
        || IDEAS.is_match(text)
            && (TOPIC.is_match(text) || text.contains("企画案") || text.contains("アイデア"))
    {
        return Intent::Ideas;
    }
    if converting(text) {
        static DECLINED: LazyLock<Regex> = LazyLock::new(|| {
            Regex::new(concat!(
                r"(?i)(?:不要|别|不必|不需要|无需|不用|暂不|不想)[^。！？\n]{0,40}(?:转|改|做|拆)|分镜(?:吗|么|好不好)[?？。]?$",
                r"|\b(?:do not|don['’]t|never|avoid) (?:turn|convert|storyboard)|絵コンテに(?:しない|しますか)"
            )).expect("withheld conversion")
        });
        if NO_BOARD.is_match(text) || DECLINED.is_match(text) {
            return Intent::Answer;
        }
        return Intent::Storyboard;
    }
    if SCRIPT.is_match(text) {
        // An explicit list of deliverables can start with the script. Keep
        // "分镜脚本" alone (or a storyboard deferred to later) in writing mode.
        static SCRIPT_AND_BOARD: LazyLock<Regex> = LazyLock::new(|| {
            Regex::new(concat!(
                r"(?i)(?:脚本|剧本)\s*(?:[、，,]|和|与|及|以及|\+)\s*分镜",
                r"|(?:台本|脚本)\s*(?:と|、|\+)\s*絵コンテ",
                r"|\b(?:script|screenplay)\s*(?:,?\s*and|[+&,])\s*(?:a\s+|the\s+)?storyboards?\b",
            ))
            .expect("joint script and storyboard request")
        });
        if SCRIPT_AND_BOARD.is_match(text) && !NO_BOARD.is_match(text) {
            return Intent::Storyboard;
        }
        // Standalone code-generation requests must keep their normal tools.
        if !TOPIC.is_match(text)
            && text
                .to_ascii_lowercase()
                .split_once("script ")
                .is_some_and(|(_, suffix)| {
                    suffix.starts_with("to ")
                        || suffix.starts_with("that ")
                        || suffix.starts_with("which ")
                })
        {
            return Intent::Other;
        }
        return Intent::Script;
    }
    if NO_BOARD.is_match(text) {
        return Intent::Answer;
    }
    static SINGLE: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(concat!(
        r"(?i)单镜头|一镜到底|只(?:做|用|要|生成|拍)(?:一|1)(?:镜|段|个[^。！？,，\n]{0,20}镜头)|转动一下|ワンカット|回転させ",
        r"|\b(?:single[ -](?:clip|shot|take)|one[ -](?:shot|take|clip))\b"
    )).expect("single clip")
    });
    let mut denied = false;
    for shot in SINGLE.find_iter(text) {
        if DENIED.is_match(&text[..shot.start()]) {
            denied = true;
        } else {
            return Intent::Direct;
        }
    }
    // Remove only poster inputs from the intent check. Keep the original
    // brief intact, and let “don't use this poster to make …” stay negated.
    static POSTER_INPUT: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(concat!(
            r"(?i)(?:使用|用|根据|依据|参考|基于|把|将|展示|显示|呈现)[^。，！？,；;\n做拍画剪制成设写]{0,16}?海报(?P<convert>\s*[改转变][成为])?",
            r"|\b(?:use|using|from|with|based on|showing|displaying) (?:(?:the|an?|this|our|my|that|attached|supplied|event|original|uploaded) ){0,5}poster\b(?: to\b)?",
            r"|ポスター(?:から|で|を(?:使って|使い|参考に|もとに|元に|表示|見せ))"
        )).expect("poster as source material")
    });
    // Only normalize 改成 when it acts on a poster. A rename such as
    // “把文件名改成活动视频” must not turn into a production request.
    let without_inputs = POSTER_INPUT.replace_all(text, |m: &regex::Captures<'_>| {
        if m.name("convert").is_some() {
            "做"
        } else {
            " "
        }
    });
    let text = without_inputs.trim();
    static STILL: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(concat!(
        r"(?i)海报|(?:生成|画|绘制|设计)一?张(?:图片|图像|插画|照片)|\b(?:draw|paint|illustrate)\b|(?:做|制作|生成|画|设计)一?张.{0,15}广告|广告(?:主?图|语|文案|词|牌)|ポスター|広告文",
        r"|\b(?:poster|ad copy|slogan|banner|ad image|static ad)\b"
    )).expect("not a video output")
    });
    static EXPLICIT_VIDEO: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(
        r"(?i)短视频|教学视频|解说视频|教学片|解説動画|\b(?:tutorial|explainer|how-to|instructional|educational) video\b"
    ).expect("video about a visual subject")
    });
    // A thumbnail for a video is a still. Leave a lesson about thumbnail
    // design on the video path when the requested output is a tutorial.
    static VIDEO_ARTWORK: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(concat!(
            r"(?i)(?:视频|短片|教学片|短剧)的?(?:(?:做|设计|制作|生成|绘制)(?:个|一?张)?)?",
            r"(?:(?:封面|宣传)?海报|封面图?(?:$|[，。！？,；;：:\n]))",
            r"|\b(?:poster|thumbnail|cover) for [^,.?!;\n]{0,40}\bvideo\b|動画(?:用)?の?(?:ポスター|サムネイル)"
        )).expect("artwork for a video")
    });
    if VIDEO_ARTWORK.is_match(text) || STILL.is_match(text) && !EXPLICIT_VIDEO.is_match(text) {
        return Intent::Direct;
    }
    // A deck about advertising keeps the existing document workflow.
    static DECK: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(concat!(
            r"(?i)(?:幻灯片|演示文稿|スライド|pptx?|powerpoint)(?:$|[，,。！:：\n]|を作)",
            r"|\b(?:slides|pptx?|powerpoint)(?: deck)?\s+(?:on|about|for|covering)\b"
        ))
        .expect("presentation deliverable")
    });
    if DECK.is_match(text) {
        return Intent::Other;
    }
    static CREATE: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(concat!(
        r"(?i)(?:做|制作|拍|生成|创建|策划|设计|剪|来一|拆成|拆为|画)[^。，！？\n；]{0,72}",
        r"(?:广告|宣传(?:片|视频|短片)|品牌(?:短?片|视频)|(?:产品|商品)(?:片|短片|视频)|分镜|短视频|短片|教学片|讲课花絮|小剧情|剧情片|短剧|情景剧|vlog|视频教程",
        r"|(?:选购|选品|带货|种草|好物推荐|购物指南|教程|教学|科普|知识|示范|入门|解说|活动|事件|节日|时事|热搜|热点(?:创意)?",
        r"|剧情|戏剧|生活方式|生活记录|日常|夜归|下班后|引流|获客|报名|预约)视频)",
        r"|(?:做|拍|制作|生成|策划)[^。，！？,；;\n]{0,48}视频[，, ]{0,3}[^。，！？,；;\n]{0,18}(?:贯穿|跨越|跨|分|拆)(?:为|成)?(?:[两二三四五六七八九十多几2-9]个?|每个?|所有)镜头",
        r"|\b(?:make|create|generate|produce|film|shoot|plan)\b[^.?!;\n]{0,72}\b(?:video|film)\b[^.?!;\n]{0,60}\b(?:across|over|in|through) (?:all )?(?:two|three|four|five|six|multiple|every|[2-9]|[1-9][0-9]) shots?\b",
        r"|(?:全|複数の|[2-9])カット.{0,36}(?:動画|短編映画).{0,16}(?:作って|作りたい|制作|作成|お願い|生成|企画)",
        r"|给我(?:一条|一个|一期)\s*(?:[0-9]+\s*秒的?)?\s*(?:小剧情|短剧|情景剧|vlog|短视频|短片)",
        r"|(?:做|拍|制作|策划|生成)[^。！？,，；;]{0,32}视频[，, ]{0,3}(?:教|分成|包含.{0,5}镜|讲解|演示)",
        r"|(?:做|拍|制作|生成)[^。，！？\n；]{0,32}(?:教|讲解|科普)[^。，！？\n；]{0,48}视频",
        r"|(?:给我|写|出|提供|规划).{0,16}分镜",
        r"|(?:用|分成|拆成|安排)[两二三四五六七八九十多几2-9]\s*(?:个)?镜头",
        r"|(?:広告|(?:^|[^0-9a-z])(?-i:CM)|プロモーション動画|紹介動画|絵コンテ|ブランドムービー|解説動画|チュートリアル動画",
        r"|(?:おすすめ|お勧め|オススメ|商品比較|選び方の?|ショート|短い|暮らしの|日常の|帰宅後の|ライフスタイル|イベント|トレンド|ニュース|集客|予約|申し?込み?)動画|ドラマ|寸劇|短編劇).{0,24}(?:作って|作りたい|制作|作成|お願い|生成|企画)",
        r"|\b(?:make|create|generate|produce|film|shoot|plan|build|design|storyboard)\b[^,.?!;\n]{0,100}\b(?:ad|advert|commercial|advertisement|promo|promotional video|brand (?:film|video)|product video|storyboard",
        r"|(?:tutorial|explainer|educational|instructional|how-to|short|topical|day[ -]in[ -](?:the|my)[ -]life|lead[ -]generation|social media|lifestyle|routine|event|news|drama|trending topic|sign[ -]?up|registration|booking",
        r"|product comparison|(?:buying|buyer['’]s|shopping) guide|recommendation|multi-shot) video|short film|short drama|skit|vlog|video tutorial)\b",
        r"|^(?:please )?storyboard\b"
    )).expect("explicit video deliverables")
    });
    static DENIED: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(
        r"(?i)(?:(?:不想|不需要|不要|无需|别|禁止|不|不用|并非|不是让你)(?:帮我|给我|为我|用|做|拍|生成|制作)?|\b(?:do not|don['’]t|never|avoid|without)\s+(?:(?:make|use|create|a|an|the)\s+)*)\s*$"
    ).expect("negated action")
    });
    static DECLINE_JA: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(
            r"(?:作ってほしくない|作成しない|制作しない|作らない|作らなくて|作成不要|作成は不要)",
        )
        .expect("negated Japanese request")
    });
    for clause in text.split(['。', '！', '？', ';', '；', '\n']) {
        for intent in CREATE.find_iter(clause) {
            if DENIED.is_match(&clause[..intent.start()]) || DECLINE_JA.is_match(clause) {
                denied = true;
                continue;
            }
            return Intent::Storyboard;
        }
    }
    static NO_VIDEO: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(concat!(
            r"(?i)(?:(?:不要|不想|不需要|不用|无需|别|禁止|不)(?:做|制作|拍|生成|创建|给我)[^，。！？\n]{0,16}|不要|不需要|无需)视频",
            r"|\b(?:no|without|do not|don['’]t|never|avoid)(?:\s+(?:make|create|generate|shoot|produce|a|any|the))*\s+videos?\b",
            r"|動画(?:を|は)?(?:生成しない|作らない|不要|いらない)"
        )).expect("declined video generation")
    });
    if denied || NO_VIDEO.is_match(text) || (clean != raw.trim() && TOPIC.is_match(raw)) {
        Intent::Answer
    } else {
        Intent::Other
    }
}

/// Only relevant when the immediately preceding project offers three
/// directions. A production constraint after the choice can be negative.
pub(super) fn selects_concept(text: &str) -> bool {
    static REJECT: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(concat!(
            r"(?i)[?？]|吗[。.]?\s*$|取消|新项目|另做|翻译|翻訳|\b(?:cancel|stop|translate|new project|never mind)\b",
            // Only a numbered direction or another member of a combination.
            // 第5镜 and 12秒 can be valid edits to a three-concept proposal.
            r"|(?:方向|方案|创意|案|\b(?:concepts?|options?|ideas?|directions?)\b)\s*",
            r"(?:[04-9四五六七八九十丁]|[123][0-9]|[D-Z]\b)",
            r"|第\s*(?:[04-9四五六七八九十丁]|[123][0-9])\s*(?:个|种)?(?:方向|方案|创意|案)",
            r"|(?:[和配与、+＋]|\b(?:and|or|with)\b)\s*(?:[04-9四五六七八九十丁D-Z]|[0-9]{2,})\s*",
            r"(?:$|[的和配与，,。.!！、+＋]|方案|方向|创意|\b(?:and|or|with)\b)",
        )).expect("cancelled or unavailable concept")
    });
    // An isolated number only counts at the start of the reply. Otherwise
    // splitting "不要选 1、2" would turn the second number into a choice.
    static SHORT: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"(?i)^\s*[一二三甲乙丙123ABC](?:\s*[+＋]\s*[一二三甲乙丙123ABC])?\s*(?:[。.!！]?\s*$|[,，])")
            .expect("short concept selection")
    });
    // Start at an affirmative verb, never the 选 inside 不要选择 or use inside don't use.
    static CHOICE: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(concat!(
            r"(?i)^(?:(?:请|我想|我)?(?:帮我|就|分别)?(?:选用|选择|选|采用|用|把|组合|结合|混合|融合|改成)\s*",
            r"(?:(?:方向|方案|创意)\s*[一二三甲乙丙123ABC]|(?:第\s*)?[甲乙丙一二三123ABC]\s*(?:个|种)?(?:$|[。！和的配与、+＋]|方案|方向|创意|案))",
            r"|(?:please\s+)?(?:choose|use|mix|combine|blend|select|go with)\s+(?:the\s+)?",
            r"(?:(?:concepts?|ideas?|options?|directions?)\s*)?(?:[123ABC]|one|two|three)\b\s*(?:[.!]?$|\+|(?:and|or|with|for)\b)",
            r"|[甲乙丙]的.{1,16}(?:配|搭|结合)[甲乙丙]的)"
        )).expect("affirmative concept selection")
    });
    static JAPANESE: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(concat!(
            r"(?i)^(?:(?:第\s*)?[123ABC一二三](?:案|番)|案\s*[123ABC一二三]).{0,45}?",
            r"(?:組み合わせ|選ん|選び|選ぶ|選択|採用|使って|使う|決定|にし|混ぜ)"
        ))
        .expect("Japanese concept selection")
    });
    static DECLINE_JA: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"ない|ません|せず|しなく|使わず|選ばず|やめて|不要")
            .expect("declined Japanese choice")
    });
    if REJECT.is_match(text) {
        return false;
    }
    SHORT.is_match(text)
        || text
            .split(['，', ',', '。', '；', ';', '、', '\n'])
            .any(|part| {
                let part = part.trim();
                CHOICE.is_match(part) || JAPANESE.is_match(part) && !DECLINE_JA.is_match(part)
            })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn video_project_selects_only_available_concepts() {
        let accepted = [
            "选方案二，帮我制作广告",
            "选第二个方案",
            "选 2",
            "2",
            "B",
            "用甲的开头配乙的结尾",
            "分别采用甲的开场和乙的结尾",
            "组合甲方案的开头与乙方案的结尾",
            "组合 1 和 3",
            "Choose B",
            "2番を採用",
            "Combine concept 1 with concept 2",
            "第1案の冒頭と第3案の照明を組み合わせて",
            "选第3个方案，不用字幕",
            "Choose B, don't change the ending",
            "把方向 1 和方向 3 的转场组合起来",
        ];
        let rejected = [
            "不选方案2",
            "别采用方向1",
            "不要选方案一",
            "选 4",
            "选方案12",
            "选 1 和 4",
            "选 A 和 D",
            "Do not choose option 2",
            "选第三镜",
            "选 2 秒片段",
            "1分30秒",
            "2番を採用しない",
            "方案2可以吗？",
            "不要用方向1",
        ];
        let bad: Vec<_> = accepted
            .iter()
            .filter(|s| !selects_concept(s))
            .chain(rejected.iter().filter(|s| selects_concept(s)))
            .collect();
        assert!(bad.is_empty(), "{bad:?}");
    }

    #[test]
    fn video_project_concept_choice_is_separate_from_timing_and_edit_instructions() {
        for text in [
            "选方案2，改成12秒",
            "选方向1，保留前2秒",
            "选方案二，把第5镜的结尾去掉",
            "选 2，不用第三镜",
            "请帮我选择方案三、12秒",
            "B＋C。",
            "Use B and C, don't use subtitles",
            "Choose B, keep the first 2 seconds",
            "Use option 2 with 10 seconds of footage",
            "第1案を選んで、最初の2秒を残して",
            "第2案を採用、字幕は使わないで",
        ] {
            assert!(selects_concept(text), "{text}");
        }
    }

    #[test]
    fn video_project_refuses_declined_and_unavailable_directions() {
        for text in [
            "不要选择方案一",
            "不选择方案1",
            "不要再选择方案1",
            "不要选 1、2",
            "我不想选方案2",
            "选 1 和 4",
            "选择一个新的题材",
            "选方案二吗",
            "Choose 1 or 4",
            "Please don't use concept 2",
            "Use 2 seconds of the clip",
            "第1案を選択しないで",
            "第2案を使わないで",
            "第10案を採用",
        ] {
            assert!(!selects_concept(text), "{text}");
        }
    }

    #[test]
    fn draft_context_only_follows_a_reference_to_the_last_draft() {
        for text in [
            "把这稿转成分镜",
            "把刚才的稿子转成分镜",
            "Turn the chosen script into a storyboard.",
            "Create a storyboard from this video script.",
            "この台本を絵コンテにして",
        ] {
            assert!(converts_prior(text), "{text}");
        }
        for text in [
            "新项目，把新脚本转成分镜",
            "换个产品，把这稿转成分镜",
            "不用原素材，把刚才的脚本转成分镜",
            "Storyboard the new product",
            "Turn my new script into a storyboard",
            "Make a storyboard based on a new video script",
            "別の台本を絵コンテにして",
        ] {
            assert!(!converts_prior(text), "{text}");
        }
    }

    #[test]
    fn social_scene_requests_respect_writing_scope() {
        use Intent::*;
        let cases = [
            (
                "用这张海报做一条15秒活动宣传片，结尾定格报名二维码",
                Storyboard,
            ),
            ("根据活动海报做一条预约视频", Storyboard),
            ("制作一条活动视频，最后展示这张海报", Storyboard),
            ("把这张海报改成活动视频", Storyboard),
            ("不要把这张海报改成活动视频", Answer),
            ("把文件名改成活动视频", Other),
            ("设计一张活动视频封面", Direct),
            ("做一条教学视频，讲解短视频封面设计", Storyboard),
            ("Create an event video showing this poster", Storyboard),
            ("Create a thumbnail for an event video", Direct),
            ("イベント動画を作って、最後にポスターを表示して", Storyboard),
            ("イベント動画のサムネイルを作って", Direct),
            ("Create an event video from this poster", Storyboard),
            (
                "Use the attached poster to make a sign-up video",
                Storyboard,
            ),
            ("このポスターからイベント動画を作って", Storyboard),
            ("ポスターを使って集客動画を制作して", Storyboard),
            ("给活动视频做个海报", Direct),
            ("给教学视频设计一张海报", Direct),
            ("用这张图生成一张活动海报", Direct),
            ("用这张海报做一张新海报", Direct),
            ("拍个短视频教新手画海报", Storyboard),
            ("Make a poster for a tutorial video", Direct),
            (
                "Make a tutorial video on designing a poster for a club",
                Storyboard,
            ),
            ("イベント動画用のポスターを作って", Direct),
            ("解説動画のポスターを制作して", Direct),
            ("ポスターを作る解説動画を作って", Storyboard),
            ("用这张海报做一镜到底的活动视频", Direct),
            ("Create a single-shot event video from this poster", Direct),
            ("このポスターでワンカットのイベント動画を作って", Direct),
            ("根据海报只写活动视频脚本", Script),
            (
                "Write a registration video script based on this poster",
                Script,
            ),
            ("ポスターからイベント動画の台本だけを書いて", Script),
            ("不要做活动视频", Answer),
            ("不要用这张海报做活动视频", Answer),
            ("Do not make an event video from this poster", Answer),
            ("Do not use this poster to make a news video", Answer),
            ("ポスターでイベント動画を作らないで", Answer),
            ("拍个购物指南视频", Storyboard),
            ("做一个知识视频", Storyboard),
            ("做一条活动视频", Storyboard),
            ("拍一条剧情视频", Storyboard),
            ("拍个夜归视频", Storyboard),
            ("做一个报名视频", Storyboard),
            ("Create a news video", Storyboard),
            ("Make a drama video", Storyboard),
            ("Shoot a routine video", Storyboard),
            ("Create a registration video", Storyboard),
            ("選び方の動画を作って", Storyboard),
            ("ニュース動画を作って", Storyboard),
            ("帰宅後の動画を作って", Storyboard),
            ("予約動画を作って", Storyboard),
            ("拍一期背景纸选购视频", Storyboard),
            ("给我一条小剧情，结局由等车的人决定", Storyboard),
            ("拍个雨中短剧", Storyboard),
            ("做一期夜归 Vlog", Storyboard),
            ("制作一条热点创意视频", Storyboard),
            ("做一个预约引流视频", Storyboard),
            ("帮我拍一期带货视频", Storyboard),
            ("制作好物推荐视频", Storyboard),
            ("做个剧情短片", Storyboard),
            ("做个热搜视频", Storyboard),
            ("做一个生活记录视频", Storyboard),
            ("Create a product comparison video", Storyboard),
            ("Shoot a skit about the last bus", Storyboard),
            ("Film a day in my life video", Storyboard),
            (
                "Make a day-in-the-life video with ambient sounds.",
                Storyboard,
            ),
            ("Make a trending topic video", Storyboard),
            ("Create an event video", Storyboard),
            ("Make a sign-up video", Storyboard),
            ("Make a lead-generation video", Storyboard),
            ("商品比較動画を作って", Storyboard),
            ("お勧め動画を作って", Storyboard),
            ("トレンド動画を作って", Storyboard),
            ("日常の動画を作って", Storyboard),
            ("雨の寸劇を作って", Storyboard),
            ("暮らしの動画を作成して", Storyboard),
            ("イベント動画を作って", Storyboard),
            ("集客動画を制作して", Storyboard),
            ("只写 15 秒小剧情脚本", Script),
            ("帮我做个短剧脚本", Script),
            ("做一个夜归 Vlog 的脚本", Script),
            ("Make a skit script", Script),
            ("Create a lead-generation video script", Script),
            ("Make a day-in-the-life video script", Script),
            ("Make a buyer’s guide video script", Script),
            ("Create a trending topic video script", Script),
            ("Create a storyboard from this video script", Storyboard),
            ("Make a storyboard based on the video script", Storyboard),
            ("Write a video script based on the storyboard", Script),
            ("Don't make a storyboard from this video script", Answer),
            (
                "Never create a storyboard based on the video script",
                Answer,
            ),
            ("How do I make a storyboard from this video script?", Answer),
            ("Create a lifestyle video, only the script.", Script),
            ("拍个雨中短剧，先写短剧脚本", Script),
            ("Give me a vlog script", Script),
            ("Write a short drama script", Script),
            ("先给三个短剧选题", Ideas),
            ("翻译：给我一条小剧情", Answer),
            ("不要拍短剧", Answer),
            ("Do not shoot a skit.", Answer),
            ("作成したイベント動画を翻訳して", Answer),
            ("帮我写一篇选购指南", Other),
            ("写一个 Python 脚本整理短剧素材", Other),
            ("做一个短剧封面海报", Direct),
            ("做一个热点视频，只拍一个镜头", Direct),
        ];
        let failures: Vec<_> = cases
            .into_iter()
            .filter_map(|(text, want)| {
                let got = classify(text);
                (got != want).then_some((text, want, got))
            })
            .collect();
        assert!(failures.is_empty(), "{failures:?}");
    }

    #[test]
    fn writing_is_not_code_or_research() {
        use Intent::*;
        let cases = [
            ("给我三个论文选题", Other),
            ("生成一张图片，上面写“制作广告”", Direct),
            ("Draw a sign saying “make a video”", Direct),
            ("不要一镜到底，给我做一条 15 秒香水广告", Storyboard),
            ("Don’t use a single shot. Make a commercial.", Storyboard),
            ("Don’t make a single shot.", Answer),
            ("制作一条教新手如何翻译的教学视频", Storyboard),
            ("Can you explain how to make a commercial?", Answer),
            ("我想知道做一条广告要多少钱？", Answer),
            ("做一条 15 秒的香水广告要多少钱？", Answer),
            ("为香水广告先写完整脚本，暂时别拆镜。", Script),
            ("帮我做一个广告脚本", Script),
            ("不要生成视频，先给我分镜", Storyboard),
            ("不要生成视频", Answer),
            ("生成一个不带字幕的视频", Other),
            ("不要生成单镜头，帮我做一个15秒香水广告", Storyboard),
            ("制作一份关于短视频营销的 PPT", Other),
            ("制作一份关于广告投放的 PPT：共五页", Other),
            ("Create slides about how to make a tutorial video", Other),
            ("请帮我写一个香水广告的脚本", Script),
            ("制作一条15秒香水广告的脚本", Script),
            ("Write a 15-second script for a perfume commercial", Script),
            ("Give me three ideas for a short video", Ideas),
            ("香水の広告用に3つの企画案をください", Ideas),
            ("Don't generate a video.", Answer),
            ("動画を生成しないで", Answer),
            ("制作一份关于广告投放的 PPT", Other),
            ("Create slides about commercial photography", Other),
            ("制作一条讲解 PPT 的短视频", Storyboard),
            ("如何拍这条短片？", Answer),
            ("只想让你翻译：制作一条香水广告", Answer),
            ("不要生成一个视频，只做海报", Direct),
            ("帮我把这段文案做成一个短视频", Storyboard),
            ("请别做商品广告，拍一条品牌宣传片", Storyboard),
            (
                "Create a product ad without a single shot of the back",
                Storyboard,
            ),
            ("Write a script to parse CSV files", Other),
            ("Write a script that parses CSV files", Other),
            ("Make a tutorial video on how to draw a bottle.", Storyboard),
            ("做一条教新手画海报的短视频", Storyboard),
            ("为这个商品制作一张广告主图", Direct),
            ("只写一个 Python 脚本", Other),
            ("来三个短视频选题", Ideas),
            ("先给三个选题", Ideas),
            ("只写一份品牌宣传片脚本", Script),
            ("先写完整脚本", Script),
            ("先给脚本、分镜和报价，等我确认。", Storyboard),
            ("先写脚本和分镜", Storyboard),
            ("先给脚本，分镜和报价", Storyboard),
            ("先给脚本和分镜，分镜暂时不要", Script),
            ("先给脚本和分镜，分镜稍后再做", Script),
            ("先写脚本，分镜以后再说", Script),
            ("Write a video script, storyboard later", Script),
            ("先给脚本，分镜暂时不要", Script),
            ("先写分镜脚本", Script),
            ("Write a video script and a storyboard", Storyboard),
            ("まずは台本と絵コンテを作って", Storyboard),
            ("Write a script for our short film", Script),
            ("制作广告，只写旁白", Script),
            ("我不需要制作广告", Answer),
            ("请翻译：制作广告", Answer),
            ("不要做商品广告，拍一条品牌宣传片", Storyboard),
            ("Make a short drama.", Storyboard),
            ("イベントの短い動画を作って", Storyboard),
            ("只做一个5秒的推近镜头", Direct),
            ("帮我生成一个视频", Other),
            ("解释如何做广告", Answer),
            ("原文：制作广告", Answer),
            ("制作一条教人怎么拍的视频", Storyboard),
            ("教我怎么拍摄视频", Answer),
            ("Give me three video ideas", Ideas),
            ("用一句话解释如何生成广告", Answer),
            ("把这个脚本拆成三镜分镜", Storyboard),
            ("不要把这版转成分镜", Answer),
            ("这段脚本需要转成分镜吗？", Answer),
            ("把这个视频脚本，转成分镜", Storyboard),
            ("Turn the first script into a storyboard", Storyboard),
            ("Don't turn this into a storyboard.", Answer),
            ("不要把脚本拆成分镜", Answer),
            ("この台本を絵コンテにしないで", Answer),
        ];
        let failures: Vec<_> = cases
            .iter()
            .filter_map(|(s, want)| {
                let got = classify(s);
                (got != *want).then_some((s, want, got))
            })
            .collect();
        assert!(failures.is_empty(), "{failures:?}");
    }

    #[test]
    fn visual_briefs_separate_multi_shot_direction_from_single_clips() {
        for text in [
            "做一条日系动漫风格的香水品牌宣传片，女主角贯穿三个镜头",
            "生成一条日系动漫风格的视频，女主角贯穿三个镜头",
            "拍一条真人人像视频，分三个镜头，同一个模特",
            "Make a live-action portrait video with the same actor across three shots.",
            "同じ主人公が全カットに登場するアニメ動画を作って",
        ] {
            assert_eq!(classify(text), Intent::Storyboard, "{text}");
        }
        for text in [
            "只拍一个镜头的动漫视频",
            "设计一张动漫视频封面",
            "How do I keep a character across three shots?",
        ] {
            assert_ne!(classify(text), Intent::Storyboard, "{text}");
        }
    }
}
