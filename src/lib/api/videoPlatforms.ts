import { invoke } from "@tauri-apps/api/core";
import type { AssistantVideoProject } from "@/lib/api/assistant";
import type { ProjectScope } from "@/lib/api/videoBudget";

export const channels = [
  "douyin",
  "xiaohongshu",
  "wechat",
  "kuaishou",
  "bilibili",
  "tiktok",
  "shorts",
  "reels",
  "facebook",
  "x",
  "custom",
] as const;
export type Channel = (typeof channels)[number];
export const deliverables = [
  "hook",
  "ending",
  "speech",
  "subtitle",
  "cover",
  "title",
  "caption",
  "tags",
] as const;
export type PlatformDraft = Record<(typeof deliverables)[number], string> & {
  channel: Channel;
  language: string;
  seconds: number;
  ratio: string;
  safe: string[];
  reshoot: string[];
};
export interface PlatformVariant {
  revision: string;
  basis: string[];
  draft: PlatformDraft;
}
export interface PlatformView {
  version: string;
  basis: string[];
  plan: AssistantVideoProject;
}
export const videoPlatforms = (
  scope: ProjectScope,
  change:
    | { action: "inspect" }
    | { action: "save"; version: string; draft: PlatformDraft },
) =>
  invoke<PlatformView>("assistant_video_platforms", {
    request: { ...scope, ...change },
  });
