# 官方导演技能的版本和更新

商品广告分镜顶部显示本次使用的导演技能版本与 SHA-256 前十位，完整摘要可悬停查看。旧项目没有版本记录时不补写。补充商品事实、组合创意的续聊会继承原项目版本。已经报价或批准的制作，继续使用原项目记录的素材、模型、参数和金额。

## 发布配置

- 默认使用[随包技能](../assistant-runtime/skills/ofox-video-director/SKILL.md)。官方构建须同时提供 `OFOX_DIRECTOR_UPDATE_URL` 和 `OFOX_DIRECTOR_UPDATE_PUBKEY`。前者限桌面发布站 `desktop.ofox.ai` 上的 HTTPS JSON 文件，不允许凭据、重定向、查询或片段。后者是 Tauri 签名工具导出的 Base64 公钥。任一缺失或无效，禁用远程请求。仓库不提供可用发布地址或生产公钥。
- 助手初始化时在后台按账号检查。同一进程每个账号六小时内最多一次。请求不携带会话、素材、API 密钥或技能设置。仅接受 200，超时 10 秒，下载上限 96 KiB。下载后再次校验账号和会话授权代次。
- [宿主](../src-tauri/src/services/assistant/store/director_update.rs)用桌面更新程序同一版本的 Minisign 验签器验证原始字节，再校验固定名称、结构版本、递增整数版本号、十个已有章节、60,000 字节内的正文和受限元数据。只接受这一个 Markdown 文档。工具、权限、模型和报价由原有宿主流程决定。
- 成功后原子更新账号目录下的 `director-updates-v1.json`，保存本版和上一版。不会写入用户技能目录或启用设置。修改过的随包文件保留原内容，同名用户技能阻止自动注入。分镜提示可在资源库检查冲突。

## 视觉指导兼容性

旧文档可省略全部视觉指导。新版在 `## Continuity` 内依次包含 `#### Visual design`、六个 `#### Style` 和八个 `#### Skill` 子标题。发布脚本、宿主和运行时要求整组顺序一致且每段非空。具体顺序见[随包文档](../assistant-runtime/skills/ofox-video-director/SKILL.md)。已绑定旧版摘要的分镜沿用原文。新指导不改变模型、文件访问权或费用审批。

## 发布包的离线制作

以下命令只准备本地文件。正式发布需要发布方的签名和托管，测试公钥不能用于生产。示例中的版本号应替换为未经使用的更高版本，目录中不得已有同名输出。

```sh
pnpm assistant:prepare
node scripts/director-release.mjs payload 1 director-1.json
pnpm exec tauri signer sign -f "$DIRECTOR_SIGNING_KEY_PATH" director-1.json
node scripts/director-release.mjs pack director-1.json director-envelope.json
```

签名工具从发布环境指定的私钥文件签署准确的 JSON 字节。打包脚本只读取正文和同目录的 `.sig` 签名。待发布内容仅为 `director-envelope.json`。发布方应在审阅内容、离线验证签名及版本号后将信封交付既有固定发布站。此流程不上传文件，未验证线上签名源或生产部署。

发布前核对十个二级章节的顺序与正文。新版在 `Brief` 下依次列出八个非空三级章节，标题为 `Scene Product`、`Scene Brand`、`Scene Recommendation`、`Scene Knowledge`、`Scene Event`、`Scene Drama`、`Scene Lifestyle`、`Scene Lead`。发布脚本、宿主和运行时都会拒绝缺段、乱序或未知标题。没有三级章节的旧版仍可用于原有分镜流程，纯文稿不加载旧版商品制作指导。

## 回退和锁定

- 下载、验签、格式或版本校验失败，保留现有缓存。加载缓存时重新验签，当前版无效则使用可验证的上一版，两者均不可用则加载随包版并提示。网络中断不阻塞本轮策划。
- 无法读取缓存或无法验证最高版本时，停止覆盖该文件，避免降低防重放基线。恢复需要在关闭应用后从可信备份恢复该账号最后可验证的完整缓存。发布方要撤回一个签名有效但内容有问题的版本，可把审核过的上一版正文以更大的版本号重新签署。
- 签名版的校验凭据随项目保存，重新使用时验证签名、版本号和正文摘要。详情接口仅保留版本、摘要和提示。内置版按正文摘要锁定。升级前的商品导演可用[随包归档](../src-tauri/src/services/assistant/store/director_update/product-v1.md)核对旧摘要。若密钥变更、记录损坏或没有匹配的可信原件，跳过无法验证的指导并显示提示，保留项目与审批依据。
- 自动更新仅适用于官方导演技能。第三方仍须经资源库明确安装确认，模板只复用创意和制作设置。

## 本地回归

```sh
pnpm assistant:prepare
cargo test --manifest-path src-tauri/Cargo.toml --lib director_update
cargo test --manifest-path src-tauri/Cargo.toml --lib video_director
cargo test --manifest-path src-tauri/Cargo.toml --test assistant_host video_director
pnpm exec vitest run tests/components/VideoDirectorVersion.test.tsx
pnpm assistant:test
```

[离线测试信封](../src-tauri/tests/fixtures/assistant-director-signatures.json)使用一次性测试签名，仓库仅保留公开的验证材料。回归覆盖版本 1 到 2、拒绝重放、无效签名、有效签名携带多余权限或格式错误、撤销授权、回退到版本 1 与随包版、保留自定义内容和手动模式。检查更新前后项目文件字节相同，包括模型、预算上限、预览已花金额、制作中的预留额。双区域宿主测试覆盖追问、重启、创意组合。另用本地模拟会话在 Chrome 900 × 600 检查中英日双主题。未调用付费服务，未验证 Windows 安装包。
