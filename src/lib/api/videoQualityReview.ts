export type VideoQualityReviewData = {
  audio: "aligned" | "mismatch" | "manual";
  captions: "aligned" | "mismatch" | "manual" | "none";
  issues: {
    kind: "jump" | "light" | "subtitle" | "audio";
    shot: number;
    frame: number;
    value: number;
  }[];
};
