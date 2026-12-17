import { invoke } from "@tauri-apps/api/core";
import type { ProjectScope } from "./videoBudget";
import type { VideoQualityReviewData } from "./videoQualityReview";

type QualityReport = {
  shotId: string;
  sourceId: string;
  severity: number;
  penalty: number;
  manual: string[];
  frames: number;
  zoom: number | null;
  references: {
    kind: "product" | "opening" | "ending";
    id: string;
    difference?: number;
  }[];
  issues: {
    kind: string;
    severity: number;
    value: number;
    frame: number;
    compareFrame?: number;
    patch: [number, number] | null;
    cut: boolean;
  }[];
};
export type QualityReview = {
  review?: VideoQualityReviewData;
  version: string;
  budgetVersion: string | null;
  outputId: string | null;
  reports: QualityReport[];
};

export function videoQuality(scope: ProjectScope, version: string) {
  return invoke<QualityReview>("assistant_video_quality", {
    request: { ...scope, version },
  });
}
