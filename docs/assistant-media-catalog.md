# 助手图片与视频模型核查

2026-12-15 核对了 [OFox 模型页](https://app.ofox.ai/models)使用的公开目录。[ofox.ai](https://api.ofox.ai/v1/models) 和 [ofox.io](https://api.ofox.io/v1/models) 返回相同的 19 个图片模型和 15 个视频模型。核查范围为桌面端助手的生成参数、工具请求和重新生成。

## 图片

原有目录解析已识别全部 19 个模型。只有 GPT Image 2、Seedream 5.0 Flash 和 5.5 能显示尺寸，其余 16 个缺少尺寸或比例选项。原界面没有图片输出格式控件。

| 模型 | 原先缺尺寸 | 现在可选的尺寸 | 输出格式 |
| --- | ---: | --- | --- |
| [Nano Banana 3](https://ofox.ai/zh/docs/develop/models/nano-banana/text-to-image) | 1 | 1K、2K、4K 和 14 种比例 | JPEG 或 PNG，模型自动决定 |
| Nano Banana 2.1、2、Pro、2 Lite、初代 | 5 | 依型号提供比例和分辨率。初代仅比例，2 Lite 仅 1K，2 另有 512 档 | 2 Lite 为 JPEG，其余为 PNG |
| [GPT Image 1.5、2](https://ofox.ai/zh/docs/develop/models/gpt-image) | 1 | 1.5 提供常用预设，2 增加自定义宽高 | PNG、JPEG、WebP |
| GPT Image 2.5 Flare、Sunburst | 2 | 预设和自定义宽高 | PNG、JPEG、WebP |
| [GPT Image 2.6 Flare、Sunburst](https://ofox.ai/zh/docs/develop/models/gpt-image/text-to-image) | 2 | 预设和自定义宽高，GIF 按帧数限制 | PNG、JPEG、WebP、GIF，单张文生图另有 SVG |
| [MAI Image 2.6、2.6 Flash](https://ofox.ai/zh/docs/develop/models/mai-image) | 2 | 常用比例的像素预设，实际像素由模型调整 | PNG |
| [Qwen Image 3.0、3.0 Pro](https://ofox.ai/zh/docs/develop/models/qwen-image) | 2 | 预设和自定义宽高，总像素 262,144 至 6,553,600 | PNG |
| [Seedream 5.0 Pro](https://ofox.ai/zh/docs/develop/models/seedream) | 1 | 1k、2k、横竖预设及自定义宽高，至少 921,600 像素 | JPEG |
| Seedream 5.0 Flash、5.5 | 0 | 1K、1.5K、2K | PNG、JPEG |

MAI、Qwen 和 Seedream 5.0 Pro 的格式取自接口示例，界面只显示格式。保存时检查实际文件内容。Nano Banana 3 的模型介绍提到 8K，桌面端按 OFox 接口表开放 1K 到 4K。指定分辨率或比例时使用 Gemini 原生接口。

## 视频

15 个模型的目录都提供分辨率、比例和时长范围。包括 HappyHorse 1.0 / 1.1、HappyWan / Prime、Wan 2.6 / 2.7 / 3.0 / 3.0 Prime、Seedance 2.0 / Fast / Mini、2.5 / Flash 和 Hailuo 3 / Max。[创建视频任务](https://ofox.ai/zh/docs/api/videos/create)没有可切换的容器参数。桌面端显示 MP4，按所选模型读取各项枚举。

## 选择和费用

- 对话中的明确参数优先。点名其他模型时，由桌面端按目标模型校验参数。模型切换不会沿用上一个模型的尺寸、格式等默认值。
- 当前模型无法保证指定格式时，助手先显示兼容模型和一次性切换确认。取消后不提交该请求。确认不改变会话默认模型。
- SVG 只允许单张文生图。使用当前 OpenAI 对话模型写入矢量文件，其他厂商对话固定使用 GPT-6.1 Sol。界面显示实际模型及独立计费提示。
- 带原图时，模型列表只列出支持编辑的候选项。已选模型无法编辑时保留其名称并提示切换。

## 维护与验证

目录有明确枚举时优先采用目录值。缺少枚举时仅为已核对的模型 ID 补值。更新时对比两区响应，刷新[脱敏目录样本](../src-tauri/tests/fixtures/assistant-catalog/media-2026-12-15.json)并运行 `both_regions_media_catalog_has_controls_for_every_model`。测试覆盖本地模拟请求和响应。实际计费及原生 Windows 验收范围见[已知限制](known-limitations.md#assistant-media-acceptance-and-downloads)。
