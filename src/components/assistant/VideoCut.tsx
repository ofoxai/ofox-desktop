import { useEffect, useRef, useState } from "react";
import { useTranslation } from "react-i18next";
import { ChevronDown, Film, Plus, RefreshCw } from "lucide-react";
import { Button } from "@/components/ui/button";
import {
  videoCut,
  type Timeline,
  type CutAuthority,
  type CutLibrary,
  type CutOperation,
} from "@/lib/api/videoCut";
import { assistantApi, type AssistantVideoProject } from "@/lib/api/assistant";
import { VideoPhotoMotion } from "./VideoPhotoMotion";
import { VideoTimeline } from "./VideoTimeline";
import { VideoCutPreview } from "./VideoCutPreview";
import { checkBranding, scriptCaptions } from "@/lib/api/videoBrand";
import { VideoBranding } from "./VideoBranding";
import { VideoFraming } from "./VideoFraming";
import { VideoPrevis } from "./VideoPrevis";
import { VideoRetake } from "./VideoRetake";
import { VideoShotRepair } from "./VideoShotRepair";
import { VideoQuality } from "./VideoQuality";
import { usesSourceCopy } from "./VideoProduct";
import { VideoMixer } from "./VideoMixer";
import { VideoDelivery } from "./VideoDelivery";

type Props = {
  onTimeline?: (timeline: Timeline | null) => void;
  authority: CutAuthority;
  messageId: string;
  plan: AssistantVideoProject;
};

export function VideoCut(props: Props) {
  const { messageId, authority, plan } = props;
  const key = JSON.stringify([
    authority.expectedOwner,
    authority.expectedGeneration,
    authority.sessionId,
    messageId,
    plan.shots.map((s) => [s.id, s.duration]),
    plan.inputIds,
    plan.editHistory?.at(-1)?.id,
  ]);
  return <CutPanel key={key} {...props} />;
}

function CutPanel({ authority, messageId, plan, onTimeline }: Props) {
  const { t } = useTranslation();
  const scope = { ...authority, messageId };
  const [open, setOpen] = useState(false);
  const [showMotion, setShowMotion] = useState(false);
  const [reviewReady, setReviewReady] = useState(false);
  const [library, setLibrary] = useState<CutLibrary>();
  const [busy, setBusy] = useState<CutOperation["action"] | "save" | null>(
    null,
  );
  const [notice, setNotice] = useState<
    | "saved"
    | "cancelled"
    | "failed"
    | "errorSaving"
    | "unavailable"
    | "stale"
    | "brandInvalid"
    | "srtSaved"
    | "blenderFailed"
    | "modelInvalid"
    | "sync"
    | "voiceLong"
    | "deliveryFailed"
  >();
  const job = useRef<string | null>(null);
  const pending = useRef(false);
  const [cancelling, setCancelling] = useState(false);
  const { sessionId, expectedOwner, expectedGeneration } = authority;
  useEffect(
    () => () => {
      if (job.current) {
        void videoCut(
          { sessionId, expectedOwner, expectedGeneration, messageId },
          { action: "cancel", jobId: job.current },
        ).catch(() => {});
      }
    },
    [sessionId, expectedOwner, expectedGeneration, messageId],
  );

  const run = async (
    request: CutOperation | { action: "save"; attachmentId: string },
  ) => {
    if (pending.current) return;
    pending.current = true;
    setBusy(request.action);
    setNotice(undefined);
    try {
      if (request.action === "save") {
        if (
          await assistantApi.saveMedia({
            ...authority,
            attachmentId: request.attachmentId,
          })
        )
          setNotice(
            Object.values(library?.variants ?? {}).some(
              (v) => v.srtId === request.attachmentId,
            )
              ? "srtSaved"
              : "saved",
          );
        return;
      }
      if ("jobId" in request) job.current = request.jobId;
      const files = await videoCut(scope, request);
      if (
        files &&
        (request.action === "photoCut" || request.action === "replacePhoto")
      ) {
        setReviewReady(true);
        setShowMotion(false);
      }
      if (!files && request.action === "deliver") setNotice("cancelled");
      if (files)
        setLibrary((previous) => ({
          ...files,
          blender: files.blender ?? previous?.blender,
          // A completion event may inspect an already exported cut. Only
          // deliver returns the picker result, including files to retry.
          delivery:
            request.action === "inspect" &&
            files.timeline?.outputId &&
            files.timeline.outputId === previous?.timeline?.outputId &&
            files.timeline.version === previous.timeline.version
              ? previous.delivery
              : files.delivery,
        }));
    } catch (error) {
      setNotice(
        request.action === "save"
          ? "errorSaving"
          : request.action === "deliver" &&
              error !== "assistant_video_cut_cancelled" &&
              error !== "assistant_video_cut_stale"
            ? "deliveryFailed"
            : error === "assistant_video_sync_mismatch"
              ? "sync"
              : error === "assistant_video_voice_too_long"
                ? "voiceLong"
                : error === "assistant_video_model_invalid"
                  ? "modelInvalid"
                  : error === "assistant_video_blender_failed"
                    ? "blenderFailed"
                    : error === "assistant_video_brand_invalid"
                      ? "brandInvalid"
                      : error === "assistant_video_cut_unavailable"
                        ? "unavailable"
                        : error === "assistant_video_cut_stale"
                          ? "stale"
                          : error === "assistant_video_cut_cancelled"
                            ? "cancelled"
                            : "failed",
      );
    } finally {
      pending.current = false;
      job.current = null;
      setBusy(null);
      setCancelling(false);
    }
  };
  useEffect(() => {
    const onCutChange = (event: Event) => {
      const update = (event as CustomEvent<typeof scope>).detail;
      if (
        update?.sessionId !== sessionId ||
        update.messageId !== messageId ||
        update.expectedOwner !== expectedOwner ||
        update.expectedGeneration !== expectedGeneration
      )
        return;
      setOpen(true);
      setReviewReady(true);
      void run({ action: "inspect" });
    };
    window.addEventListener("ofox-video-cut-updated", onCutChange);
    return () =>
      window.removeEventListener("ofox-video-cut-updated", onCutChange);
  }, [sessionId, messageId, expectedOwner, expectedGeneration]);
  const cancel = async () => {
    if (!job.current || cancelling) return;
    const jobId = job.current;
    setCancelling(true);
    try {
      await videoCut(scope, { action: "cancel", jobId });
      if (job.current === jobId) job.current = null;
    } catch {
      if (job.current === jobId) setCancelling(false);
    }
  };
  useEffect(() => {
    if (library) onTimeline?.(library.timeline ?? null);
  }, [library, onTimeline]);
  const version = library?.timeline?.version ?? null;
  const clips =
    library?.timeline?.clips ??
    plan.shots.map((shot, i) => ({
      shotId: shot.id,
      sourceId: library?.outputs.at(-1)?.sourceIds[i] ?? null,
      startFrame: 0,
      frames: shot.duration * 24,
    }));
  const frames = clips.reduce((sum, clip) => sum + clip.frames, 0);
  const brand = library?.timeline?.layer?.brand;
  const invalidLayer = brand && checkBranding(brand, frames, "");
  const complete =
    clips.length > 0 &&
    clips.every((clip) => library?.sources.some((f) => f.id === clip.sourceId));
  const single =
    plan.inputIds?.length === 1 &&
    plan.shots.length >= 2 &&
    plan.shots.every((s) => (s.photo ?? 1) === 1)
      ? plan.inputIds[0]
      : undefined;
  const photo = single
    ? library?.logos?.find(
        (file) =>
          file.id === single && library.sources.some((s) => s.id === single),
      )
    : undefined;
  const active = plan.production?.filming;
  const available =
    (!active || ["completed", "cancelled", "paused"].includes(active.state)) &&
    (!library?.timeline || !!library.timeline.outputId);
  const missing = clips.flatMap((c, i) =>
    library?.sources.some((f) => f.id === c.sourceId) ? [] : [i + 1],
  );
  const rendering =
    busy === "deliver" ||
    busy === "render" ||
    busy === "replacePhoto" ||
    busy === "photoCut" ||
    busy === "previs" ||
    busy === "assemble" ||
    busy === "package" ||
    busy === "reframe";
  return (
    <section className="mt-3 min-w-0 border-t border-line pt-2">
      <VideoRetake scope={scope} initial={plan.production?.retakes?.at(-1)} />
      <Button
        variant="ghost"
        aria-expanded={open}
        onClick={() => {
          if (!open) void run({ action: "inspect" });
          setOpen(!open);
          setShowMotion(false);
        }}
      >
        <Film aria-hidden className="h-4 w-4 text-brand-ink" />
        {t("assistant.videoCut.toggle")}
        <ChevronDown
          aria-hidden
          className={open ? "h-3 w-3 rotate-180" : "h-3 w-3"}
        />
      </Button>
      {single && (!library || photo || showMotion) && (
        <Button
          variant="secondary"
          size="sm"
          disabled={!!busy}
          aria-expanded={showMotion}
          onClick={() => {
            if (!showMotion) {
              setOpen(true);
              void run({ action: "inspect" });
            }
            setShowMotion(!showMotion);
          }}
        >
          {t("assistant.photoMotion.title")}
        </Button>
      )}
      {open && (
        <div className="mt-2 space-y-2 text-sub text-ink-2">
          {busy === "inspect" && (
            <p role="status">{t("assistant.videoCut.loading")}</p>
          )}
          {showMotion &&
            library &&
            busy !== "inspect" &&
            (photo && available ? (
              <VideoPhotoMotion
                key={`motion:${photo.id}:${plan.production?.version ?? ""}`}
                authority={authority}
                messageId={messageId}
                source={photo}
                version={
                  plan.production?.product?.photos.includes(photo.id)
                    ? plan.production.version
                    : undefined
                }
                disabled={!!busy || !!invalidLayer}
                onCreate={(settings) =>
                  void run({
                    action: "photoCut",
                    jobId: crypto.randomUUID(),
                    version,
                    sourceId: photo.id,
                    ...settings,
                  })
                }
              />
            ) : (
              <p>{t("assistant.photoMotion.unavailable")}</p>
            ))}
          {library?.timeline?.outputId &&
            (!active || ["completed", "cancelled"].includes(active.state)) && (
              <VideoShotRepair
                library={library}
                key={library.timeline.version}
                disabled={!!busy || !!invalidLayer}
                onRender={(request) => void run(request)}
              />
            )}
          {library?.timeline?.outputId && (
            <VideoQuality
              key={`quality:${plan.production?.version ?? ""}`}
              scope={scope}
              sourcesOnly={usesSourceCopy(plan)}
              timeline={library.timeline}
              auto={reviewReady || !!plan.production?.filming}
              disabled={!!busy || !!invalidLayer}
              onTrim={(clips) => void run({ action: "edit", version, clips })}
              onRepair={() =>
                version &&
                void run({
                  action: "assemble",
                  version,
                  jobId: crypto.randomUUID(),
                })
              }
            />
          )}
          {library && (
            <div className="grid grid-cols-[repeat(auto-fit,minmax(min(100%,240px),1fr))] gap-3">
              <div className="min-w-0 space-y-2">
                <p>{t("assistant.videoCut.hint")}</p>
                {!active && plan.production?.review?.state === "paused" && (
                  <div className="space-y-2">
                    <p>{t("assistant.videoCut.interrupted")}</p>
                    <Button
                      variant="secondary"
                      disabled={!!busy}
                      onClick={() => void run({ action: "importImage" })}
                    >
                      <Plus aria-hidden className="h-3 w-3" />
                      {t("assistant.videoCut.localImage")}
                    </Button>
                  </div>
                )}
                {!showMotion && !!missing.length && (
                  <p>
                    {t("assistant.photoMotion.missing", {
                      shots: missing.join(", "),
                    })}
                  </p>
                )}
                <VideoTimeline
                  clips={clips}
                  sources={library.sources}
                  plan={plan}
                  disabled={!!busy}
                  onChange={(clips) =>
                    void run({ action: "edit", version, clips })
                  }
                />
                <VideoPrevis
                  authority={authority}
                  library={library}
                  plan={plan}
                  disabled={!!busy}
                  detecting={busy === "blenderStatus"}
                  onDetect={() => void run({ action: "blenderStatus" })}
                  onImport={() => void run({ action: "importModel" })}
                  onRender={(shotId, scene) =>
                    void run({
                      action: "previs",
                      jobId: crypto.randomUUID(),
                      shotId,
                      scene,
                    })
                  }
                  onUse={(preview) =>
                    void run({
                      action: "edit",
                      version,
                      clips: clips.map((clip) =>
                        clip.shotId === preview.shotId
                          ? {
                              ...clip,
                              sourceId: preview.id,
                              photoMove: undefined,
                              holdFrames: undefined,
                            }
                          : clip,
                      ),
                    })
                  }
                />
                <VideoMixer
                  mix={library.timeline?.mix}
                  audio={library.audio ?? []}
                  narration={library.narration}
                  cuts={clips
                    .slice(1)
                    .map((_, i) =>
                      clips
                        .slice(0, i + 1)
                        .reduce((sum, c) => sum + c.frames, 0),
                    )}
                  frames={frames}
                  disabled={!!busy}
                  onChange={(mix) =>
                    void run({ action: "edit", version, clips, mix })
                  }
                  onImport={() => void run({ action: "importAudio" })}
                />
                {invalidLayer && (
                  <p role="alert" className="text-danger">
                    {t("assistant.videoBrand.title")} ·{" "}
                    {t("assistant.videoBrand." + invalidLayer)}
                  </p>
                )}
                {version && complete && (
                  <VideoBranding
                    key={JSON.stringify(library.timeline?.layer)}
                    initial={library.timeline?.layer?.brand}
                    script={scriptCaptions(plan, clips)}
                    logos={library.logos ?? []}
                    frames={frames}
                    revision={version}
                    disabled={!!busy}
                    onImport={() => void run({ action: "importImage" })}
                    onRender={(brand, atlas) =>
                      void run({
                        action: "package",
                        version,
                        jobId: crypto.randomUUID(),
                        brand,
                        atlas,
                      })
                    }
                  />
                )}
                {version && complete && (
                  <VideoFraming
                    key={JSON.stringify([
                      library.timeline?.framing,
                      library.canMatchEdges,
                    ])}
                    initial={library.timeline?.framing}
                    canMatchEdges={library.canMatchEdges}
                    disabled={!!busy || !!invalidLayer}
                    onRender={(framing) =>
                      void run({
                        action: "reframe",
                        jobId: crypto.randomUUID(),
                        version,
                        framing,
                      })
                    }
                  />
                )}
                <div className="flex flex-wrap gap-2">
                  <Button
                    variant="icon"
                    disabled={!!busy}
                    aria-label={t("assistant.videoCut.retry")}
                    title={t("assistant.videoCut.retry")}
                    onClick={() => void run({ action: "inspect" })}
                  >
                    <RefreshCw aria-hidden className="h-3.5 w-3.5" />
                  </Button>
                  <Button
                    variant="secondary"
                    disabled={!!busy}
                    onClick={() => void run({ action: "import" })}
                  >
                    <Plus aria-hidden className="h-3 w-3" />
                    {t("assistant.videoCut.pick")}
                  </Button>
                  {rendering ? (
                    <Button
                      variant="dangerGhost"
                      disabled={cancelling}
                      onClick={() => void cancel()}
                    >
                      {t("assistant.videoCut.cancel")}
                    </Button>
                  ) : (
                    <Button
                      disabled={!!busy || !complete || !!invalidLayer}
                      onClick={() => {
                        const jobId = crypto.randomUUID();
                        void run(
                          version
                            ? { action: "assemble", version, jobId }
                            : {
                                action: "render",
                                jobId,
                                sourceIds: clips.map((c) => c.sourceId ?? ""),
                              },
                        );
                      }}
                    >
                      {t("assistant.videoCut.render")}
                    </Button>
                  )}
                </div>
                {rendering && (
                  <p role="status">
                    {t(
                      busy === "photoCut"
                        ? "assistant.photoMotion.progress"
                        : busy === "deliver"
                          ? "assistant.videoDelivery.busy"
                          : busy === "previs"
                            ? "assistant.videoPrevis.rendering"
                            : "assistant.videoCut.rendering",
                    )}
                  </p>
                )}
              </div>
              <VideoCutPreview
                key={
                  library.timeline?.outputId ??
                  "draft-" + library.outputs.at(-1)?.id
                }
                library={library}
                authority={authority}
                disabled={!!busy}
                onSave={(attachmentId) =>
                  void run({ action: "save", attachmentId })
                }
                onRestore={(attachmentId) =>
                  void run({ action: "restore", version, attachmentId })
                }
              />
            </div>
          )}
          {version && library?.timeline?.outputId && (
            <VideoDelivery
              number={
                library.outputs.findIndex(
                  (output) => output.id === library.timeline?.outputId,
                ) + 1
              }
              result={library.delivery}
              disabled={!!busy}
              onExport={() =>
                void run({
                  action: "deliver",
                  jobId: crypto.randomUUID(),
                  version,
                })
              }
            />
          )}
          {notice && (
            <p
              role={
                notice === "srtSaved" ||
                notice === "saved" ||
                notice === "cancelled"
                  ? "status"
                  : "alert"
              }
            >
              {t(
                notice === "modelInvalid"
                  ? "assistant.videoModel.invalid"
                  : notice === "blenderFailed"
                    ? "assistant.videoPrevis.limited"
                    : notice === "brandInvalid"
                      ? "assistant.videoBrand.invalid"
                      : notice === "srtSaved"
                        ? "assistant.videoBrand.saved"
                        : "assistant.videoCut." + notice,
              )}
            </p>
          )}
          {!library && !busy && (
            <Button
              variant="secondary"
              onClick={() => void run({ action: "inspect" })}
            >
              {t("assistant.videoCut.retry")}
            </Button>
          )}
        </div>
      )}
    </section>
  );
}
