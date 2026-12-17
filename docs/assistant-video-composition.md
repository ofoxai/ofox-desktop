# 助手视频制作 · 本地合成选型

2026-12-16 · Fizzy #2358 / 02 · 独立原型，尚未集成桌面应用

## 建议

**任务 08 的多镜头初剪优先采用 FFmpeg。** 它能完成本轮全部交付，实测占用和等待时间都更少。使用已经排好版的透明字幕、品牌图层以及经宿主验证的时间码，允许换字幕、调音量、换镜头后直接在本机重新合成。宿主应当始终控制文件访问与渲染参数。

HyperFrames 在需要复杂 HTML 动态包装时值得单独评估。Remotion 适合继续验证 React 模板的复用价值。两者本轮均能完成相同编辑，额外引入的浏览器、内存、启动开销及分发条件没有带来可测的同步改善。这次没有比较复杂动效、剪辑交互、长片、HDR 或高分辨率吞吐，不能据此排除上述用途。

## 实测

Apple M2 Pro、16 GiB，macOS 27.2.1 arm64，Python 3.14.5。所有成片在本地生成，使用合成素材，未连接 Ofox 计费服务。未执行 Windows 原生渲染或安装包测试。

| 工具及版本          | 三轮合成耗时（秒）       | 中位耗时（秒） | 峰值 RSS（MiB） | 工具安装体积（MiB） | MP4（字节） |
| ------------------- | ------------------------ | -------------- | --------------- | ------------------- | ----------- |
| FFmpeg 9.0.2        | 0.906 / 1.035 / 1.057    | 1.035          | 266.11          | 37.87               | 626,825     |
| HyperFrames 0.10.46 | 9.909 / 9.628 / 10.041   | 9.909          | 1,086.28        | 154.88              | 1,528,621   |
| Remotion 4.0.550    | 19.232 / 17.899 / 20.919 | 19.232         | 1,099.84        | 206.95              | 1,555,297   |

三套工具均生成 **144 帧、6 秒**的 H.264/AAC MP4。按零起始帧号，切点应为 48、96。每镜 48 帧中第 6 至 41 帧应显示该镜独有的中文字幕，左上角 Logo 应全程出现。用瓶身和背景区域与三段源片逐帧对比，用透明图层的字形位置检查叠加，用音轨与原始 WAV 中切点处的短扫频信号做互相关，并计入容器起始时间。

含预热共 12 次渲染，全部通过。每次解码的 144 帧都在预期镜头内，字幕和标识无错帧。视频时间戳相对 24 fps 网格的最大误差为 0.00033 ms。两个切点的音频测得偏移均为 0 个采样点。FFmpeg 和 HyperFrames 音轨长度均为 6.000 秒。Remotion 音轨长 6.016 秒，尾部比视频多 16 ms，低于一帧（41.67 ms），剪辑后仍应按项目长度核对尾部。

负对照用实际编码的视频遮掉第 7 帧字幕和第 75 帧 Logo，并把音频延后 80 ms。验收程序准确定位两处缺帧和两次 +80 ms，判定该片失败。该检查针对本套标定素材，未评估任意商业广告的语义或美感。

## 测量口径

- [独立原型](../scripts/video-composition-bench/bench.py) 生成三段原创几何瓶身动画、三张透明中文字幕、一张透明标识和一条 48 kHz 合成音轨。每镜 2 秒，960 × 540，24 fps。渲染前核对每个输入副本的 SHA-256。预先栅格化的字幕可消除三套排版系统差异，文字排版能力不在此次计时内。
- FFmpeg 使用 concat 和定时 overlay，HyperFrames 使用本地 HTML 时间片，Remotion 使用 React Sequence 和 OffthreadVideo。三个引擎均指定 CRF 18。浏览器路径统一使用本机 Chrome 159.0.8154.60，每次启动一个渲染 worker 或标签页。原生编解码线程和浏览器内部策略沿用各自默认值，CRF 一致不代表编码质量或文件大小一致。
- 每种方案先预热一次，然后轮换起始顺序串行测三轮。每次计时从创建渲染进程开始，到进程退出为止，包含浏览器启动、打包与编码，不含安装、生成素材和验收。运行中保留原有构建缓存。机器同时有其他开发任务，结果适合比较本负载下的数量级。
- 每次枚举子进程树并累计 RSS，之后等待 20 ms。含预热采集 3,384 次完整读数，另有 66 次不完整读数因进程退出或访问受限被丢弃。采样可能漏掉瞬时峰值，共享内存可能重复计数，未计独立 GPU 内存。表中给出三轮耗时中位数和三轮采样峰值的最大值。
- 安装体积按解包后的文件逻辑字节数统计，排除符号链接和构建缓存。FFmpeg 项包含 ffmpeg、ffprobe 和按动态链接关系追溯并去重的 Homebrew 动态库。HyperFrames 的 npm 包为 117.01 MiB，另需上述 FFmpeg 工具。Remotion 的 npm 包为 206.95 MiB，包含当前架构的合成器及其媒体工具。两种浏览器路线均复用了已有的 Node 22.23.4（107.77 MiB）与 Chrome（当前版本框架和共享文件约 754 MiB，剔除这台机器上并存的旧版本）。表内未重复计入这些已有组件。桌面端的最终安装包增量需按选定的签名构建重新测量。

## 分发前还需确认

| 工具        | macOS 与 Windows 的落地条件                                                                                                                                                                                                                                                                                                                                 |
| ----------- | ----------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| FFmpeg      | [上游下载页](https://ffmpeg.org/download.html)列出不同平台的构建来源。当前 Homebrew 版启用了 GPL 和 libx264，复现实验所用二进制不直接随应用发布。两平台分别确定构建来源、架构、编码器、校验值和签名，核对[版权与分发说明](https://ffmpeg.org/legal.html)，更换编码器后重跑本套样例。                                                                        |
| HyperFrames | [项目源码及许可](https://github.com/heygen-com/hyperframes)和[Windows 验证流程](https://github.com/heygen-com/hyperframes/blob/main/.github/workflows/windows-render.yml)可供核对。0.10.46 的 CLI 声明 Node ≥ 22.19.0，包标注 Apache-2.0。两平台都需落实浏览器及 FFmpeg/ffprobe 的来源、版本探测、隔离和独立许可。Windows 还需验证含空格与非 ASCII 的路径。 |
| Remotion    | 本次 4.0.550 安装包列出 macOS arm64/x64 及 Windows x64 的原生合成器。需验证实际目标架构、[浏览器与截图方式](https://www.remotion.dev/docs/shared-memory-capture)，另按[许可条款](https://github.com/remotion-dev/remotion/blob/main/LICENSE.md)与[商业许可说明](https://www.remotion.dev/pricing)核对组织和分发方式。本次技术评估不代表已有商业分发许可。   |

## 复现

在仓库根目录用 macOS shell 执行。准备好上述版本的 FFmpeg（含 libx264）与 ffprobe、Chrome、Node、npm、Python 及 uv。若仓库已准备内置 Node，优先使用它。依赖与输出放在新临时目录中。原型不改应用依赖，不读取账号配置或业务素材。

```sh
set -eu
export PATH="$PWD/assistant-runtime/resources/node:$PATH"
D=$(mktemp -d /tmp/ofox-shotbench.XXXXXXXX)
export D
echo "$D"
export HOME="$D/home" TMPDIR="$D/tmp" XDG_CACHE_HOME="$D/cache"
export npm_config_cache="$D/npm-cache" PYTHONPYCACHEPREFIX="$D/cache"
export CHROME_BIN="/Applications/Google Chrome.app/Contents/MacOS/Google Chrome"
export PUPPETEER_SKIP_DOWNLOAD=1
mkdir -p "$HOME" "$TMPDIR" "$XDG_CACHE_HOME" "$D/hf" "$D/rmtn"
uv venv --python "$(command -v python3)" "$D/bench"
uv pip install --python "$D/bench/bin/python" pillow==13.0.0 numpy==2.5.5 psutil==7.2.2
for dir in hf rmtn; do printf '%s\n' '{"private":true}' > "$D/$dir/package.json"; done
(cd "$D/hf" && npm install --no-fund --no-audit --save-exact hyperframes@0.10.46)
(cd "$D/rmtn" && npm install --no-fund --no-audit --save-exact @remotion/cli@4.0.550 remotion@4.0.550 react@19.3.1 react-dom@19.3.1)
"$D/bench/bin/python" scripts/video-composition-bench/bench.py
"$D/bench/bin/python" scripts/video-composition-bench/test_signals.py -v
```

字体默认取系统 Didot 与宋体。可用环境变量 `SERIF`、`HAN` 指向本机已获授权的替代字体。替换字体或依赖后要重新核对输入摘要。npm 在各自子目录生成锁文件，复测同一依赖树时保留两个子目录的清单与锁文件并在新工作目录使用 npm ci。

结果在临时目录的 `results` 下。检查 `inputs.json` 的输入摘要及安装体积、`measurements.jsonl` 的逐轮测量、`summary.json` 的汇总及第一轮样片 SHA-256，以及同名日志与视频。轮次 0 只用于预热，轮次 1–3 用于统计。所有输出必须可解码、分辨率和编码匹配、每帧的镜头归属和叠加正确、帧时间戳误差不超过 1 ms，两个音频标记与两轨时长各自的误差不超过一帧。任何一项未通过会返回失败状态。
