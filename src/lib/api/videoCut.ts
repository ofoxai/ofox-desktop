import { invoke } from "@tauri-apps/api/core";
import type { FilePreviewRequest } from "@/lib/api/assistantPreview";
import type { Brand, Layer, Variants } from "@/lib/api/videoBrand";
import type { MixChange, VideoMix } from "@/lib/api/videoMix";
import type { LocalMotion } from "@/lib/api/videoBudget";

export type CutAuthority = Omit<FilePreviewRequest, "attachmentId">;
type CutScope = CutAuthority & { messageId: string };
export type CutFile = { id: string; name: string };
export type PhotoSettings = {
  pushIn: boolean;
  zoom: number;
  x: number;
  y: number;
};
export type TimelineClip = {
  photoMove?: {
    startZoom: number;
    endZoom: number;
    peakZoom?: number;
    ambient?: boolean;
    x: number;
    y: number;
  };
  holdFrames?: number;
  shotId: string;
  sourceId: string | null;
  startFrame: number;
  frames: number;
};
export type Framing = {
  shape: "portrait" | "landscape" | "square";
  fit: "safe" | "cover" | "contain";
  matchEdges?: boolean;
  anchor: "center" | "left" | "right" | "top" | "bottom";
};
export type Timeline = {
  framing?: Framing;
  layer?: Layer;
  mix?: VideoMix;
  clips: TimelineClip[];
  version: string;
  outputId: string | null;
};
export type MeshFile = CutFile & {
  vertices: number;
  faces: number;
  extent: [number, number, number];
};
export type MeshSettings = {
  id: string;
  lighting: "studio" | "warm" | "rim";
  material: "steel" | "ceramic" | "clay";
  motion: "still" | "spin" | "drop";
  axis: "y" | "z";
};
export type BlenderScene = {
  shape: "bottle" | "box" | "can" | "model";
  model?: MeshSettings;
  camera: "orbit" | "push" | "crane";
};
export type BlenderPreview = CutFile & {
  digest?: string;
  seconds: number;
  shotId: string;
  scene: BlenderScene;
};
export type CutLibrary = {
  canMatchEdges?: boolean;
  delivery?: {
    folder: string;
    written: number;
    reused: number;
    failed: string[];
  };
  blender?: string;
  previews?: BlenderPreview[];
  models?: MeshFile[];
  audio?: CutFile[];
  narration?: CutFile;
  logos?: CutFile[];
  images?: CutFile[];
  variants?: Record<string, Variants>;
  layouts?: Record<string, Framing>;
  repairSources?: Record<string, string>;
  sources: CutFile[];
  outputs: (CutFile & { sourceIds: string[] })[];
  timeline?: Timeline | null;
};
export type CutOperation =
  | {
      action: "replacePhoto";
      sourceId: string;
      jobId: string;
      version: string;
      shotId: string;
      motion: LocalMotion;
    }
  | ({
      action: "photoCut";
      jobId: string;
      version: string | null;
      sourceId: string;
    } & PhotoSettings)
  | { action: "deliver"; jobId: string; version: string }
  | { action: "blenderStatus" | "importModel" }
  | { action: "previs"; jobId: string; shotId: string; scene: BlenderScene }
  | { action: "reframe"; jobId: string; version: string; framing: Framing }
  | { action: "inspect" | "import" | "importAudio" | "importImage" }
  | {
      action: "package";
      jobId: string;
      version: string;
      brand: Brand;
      atlas?: string;
    }
  | {
      action: "edit";
      version: string | null;
      clips: TimelineClip[];
      mix?: VideoMix;
    }
  | { action: "remix"; version: string; jobId: string; change: MixChange }
  | { action: "restore"; version: string | null; attachmentId: string }
  | { action: "assemble"; version: string; jobId: string }
  | { action: "render"; jobId: string; sourceIds: string[] }
  | { action: "cancel"; jobId: string };
export function videoCut(scope: CutScope, operation: CutOperation) {
  return invoke<CutLibrary | null>("assistant_video_cut", {
    request: { ...scope, ...operation },
  });
}
