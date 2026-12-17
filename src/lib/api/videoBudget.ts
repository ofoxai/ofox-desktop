import { invoke } from "@tauri-apps/api/core";

export type ProjectScope = {
  sessionId: string;
  expectedOwner: string;
  expectedGeneration: number;
  messageId: string;
};
export interface ShotChoice {
  supportsGuide?: boolean;
  model: string;
  resolution: string;
  aspectRatio: string | null;
  generateAudio: boolean;
  costUsd: string | null;
}
export type LocalMotion = {
  kind: "still" | "push" | "pull" | "ambient";
  zoom: number;
  x: number;
  y: number;
};
export interface BudgetRow {
  localMotion?: LocalMotion | null;
  shotId: string;
  requestedModel: string | null;
  selected: ShotChoice | null;
  issue: "model" | "parameters" | "duration" | "materials" | "noMatch" | null;
  options: ShotChoice[];
}
export type FrameEdge = "start" | "end";
export type FrameOffer = {
  openingId?: string | null;
  version: string;
  shotId: string;
  edge: FrameEdge;
  model: string;
  costUsd: string;
  totalUsd: string;
  limitUsd: string;
  overLimit: boolean;
};
export type FrameSource =
  | { action: "replace"; attachmentId: string }
  | { action: "remove" }
  | { action: "generate"; offer: FrameOffer };
export const videoFrameQuote = (
  scope: ProjectScope,
  version: string,
  shotId: string,
  edge: FrameEdge,
) =>
  invoke<FrameOffer>("assistant_video_frame_quote", {
    request: { ...scope, version, shotId, edge },
  });
export type ProductFacts = Partial<
  Record<"shape" | "material" | "color" | "packaging" | "logo", string>
>;
export interface ProductView {
  shotId: string;
  imageId?: string | null;
  frontOnly: boolean;
}
export interface ProductReview {
  /** Host-selected source and angle checks. Omitted for product and legacy projects. */
  sourcesOnly?: boolean;
  allowAngle?: string[];
  facts: ProductFacts;
  views: ProductView[];
  photos: string[];
  verified: boolean;
  required: boolean;
}
export interface Narrator {
  model: string;
  voice: string;
}
export interface NarrationScript extends Narrator {
  language: string;
  text: string;
  offsetMs: number;
}
export interface Narration {
  script: NarrationScript;
  estimateUsd: string;
  costUsd?: string | null;
  status: string;
  durationMs?: number | null;
  outputId?: string | null;
}
export interface MotionGuide {
  previewId: string;
  shotId: string;
  apex: string;
  model: string;
  digest: string;
  confirmViews?: boolean;
  acceptUnknownCost: true;
}
export interface VideoBudgetState {
  guideRefused?: boolean;
  retakes?: import("./videoRetake").RetakeRecord[];
  narrators?: Narrator[];
  narration?: Narration;
  priceChange?: {
    previousUsd: string;
    currentUsd: string;
    deltaUsd: string;
    partial?: boolean;
  };
  product?: ProductReview;
  filming?: {
    outputId?: string | null;
    state: string;
    jobs: {
      guide?: MotionGuide;
      shotId: string;
      callId?: string;
      status: string;
      heldUsd: string;
      costUsd?: string | null;
      outputId?: string | null;
    }[];
  };
  generateFrames?: boolean;
  review?: {
    state: "declined" | "making" | "paused" | "ready";
    spentUsd: string;
    frames: { shotId: string; attachmentId: string; endId?: string | null }[];
  };
  version: string;
  quotedAt: number;
  inputIds: string[];
  rows: BudgetRow[];
  planningUsd: string | null;
  videoUsd: string;
  previewUsd: string | null;
  previewModel: string | null;
  firstUsd: string;
  reserveUsd: string;
  limitUsd: string;
  customLimit: boolean;
  belowEstimate: boolean;
  complete: boolean;
}
export type BudgetAction =
  | {
      action: "bindFrames";
      version: string;
      frames: { shotId: string; attachmentId: string }[];
    }
  | {
      action: "route";
      version: string;
      shotId: string;
      motion: LocalMotion | null;
    }
  | { action: "produceGuided"; version: string; guide: MotionGuide }
  | { action: "pause" | "resume" | "resumeOnce" | "cancel"; version: string }
  | { action: "narrate"; version: string; script: NarrationScript | null }
  | { action: "produceNarrated"; version: string }
  | { action: "produceOnce"; version: string }
  | {
      action: "product";
      version: string;
      facts: ProductFacts;
      views: ProductView[];
    }
  | {
      action: "frame";
      version: string;
      edit: { shotId: string; edge: FrameEdge; source: FrameSource };
    }
  | { action: "produce" | "declineVideo"; version: string }
  | { action: "frameMode"; version: string; generate: boolean }
  | { action: "preview" | "declinePreview"; version: string }
  | { action: "quote" }
  | { action: "refresh"; version: string }
  | { action: "switch"; version: string; shotId: string; model: string }
  | { action: "switchAll"; version: string; model: string }
  | { action: "limit"; version: string; limitUsd: string };

export const videoBudget = (scope: ProjectScope, action: BudgetAction) =>
  invoke<VideoBudgetState>("assistant_video_budget", {
    request: { ...scope, ...action },
  });
