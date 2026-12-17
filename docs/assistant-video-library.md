# 视频项目与资源库

登录后可在「资源库 → 视频项目」按标题搜索已保存的分镜。「在助手中打开」返回对应会话与分镜，保留原素材、用量、任务进度和已保存的制作设置。同一会话有多份分镜时，入口按保存该分镜的回复定位。再次打开当前项目会重新读取保存状态，用户尚未发送的草稿继续保留。

## 数据边界

- 项目仍在助手会话中。资源库按当前账号、组织和服务区域生成轻量列表，显示标题、保存时间、镜头数和时长。长片另显示章节号和总章数，镜头数和时长只计本章。切换账号、区域、离开页面或登录过期时丢弃结果。发现损坏会话时提示列表可能不完整。
- 回收站、失败、被替换的回复和缺失地区归属的项目不会列出。还原原会话后可以再打开原项目。旧会话的文字仍可查阅。对话分支保留对话内容，项目与授权留在原会话。
- 点击时核对账号、授权代次和区域，再读取原会话。目标已移除、移入回收站或者读取失败时不自动打开另一份项目。列出和导航无需创作或付费请求。

## 复现

在仓库根目录依次运行。宿主用临时会话分别验证两个区域、不同账号、无项目的旧会话、重启恢复原素材引用及费用进度、回收站与还原。前端覆盖键盘进入、二次重开、切换身份、迟到结果、读取失败和目标移除。

```sh
pnpm assistant:prepare
cargo test --manifest-path src-tauri/Cargo.toml --test assistant_host video_project_library
cargo test --manifest-path src-tauri/Cargo.toml --lib video_project_stays_in_original_conversation_on_fork
pnpm exec vitest run tests/components/library/LibraryVideoProjects.test.tsx
pnpm exec vitest run tests/components/AssistantPage.test.tsx -t 'library storyboard|stale library|region-bound projects|storyboard from'
```

macOS 本地 Chrome 的 900 × 600 模拟资料检查覆盖中英日、明暗两种主题、搜索、Escape、Tab、Shift+Tab、Enter 和分镜标题接收焦点。六个场景均无横向溢出。未验证安装版和 Windows 原生行为。
