# 旧版视频模板

助手已移除输入框「＋」菜单中的「视频模板」和分镜面板中的「存为视频模板」。如需调整视频模型和参数，使用「＋ → 生成视频」。如需制作分镜，可以直接在对话里描述商品和广告需求。已保存的[视频项目](assistant-video-library.md)仍可从资源库打开。

旧版模板文件保留在本机原账号目录，按服务区域区分。当前版本没有创建、套用或删除模板的入口，宿主也不再注册模板命令。更新应用无需迁移或清理旧文件。

## 复验

```sh
pnpm exec vitest run tests/components/AssistantPage.test.tsx -t 'without video templates'
pnpm exec vitest run tests/components/VideoTemplates.test.tsx tests/components/ComposerPlus.test.tsx
pnpm assistant:prepare
cargo test --manifest-path src-tauri/Cargo.toml --test assistant_host retired_video_templates
```

前端检查中英日三种界面中的新对话和已有草稿、菜单焦点与分镜预算入口。宿主在临时目录中分别模拟两个服务区域，检查新建会话和重启后旧文件内容是否保持不变。
