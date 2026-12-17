import { useRef, useState } from "react";
import { useTranslation } from "react-i18next";
import { Box, ChevronDown } from "lucide-react";
import { Button } from "@/components/ui/button";
import { MenuSelect } from "@/components/ui/menu-select";
import {
  assistantMediaUrl,
  type AssistantVideoProject,
} from "@/lib/api/assistant";
import { VideoModel, ModelReview } from "./VideoModel";
import { ReviewControls } from "./VideoCutPreview";
import { settingsApi } from "@/lib/api/settings";
import type {
  BlenderPreview,
  BlenderScene,
  CutAuthority,
  CutLibrary,
} from "@/lib/api/videoCut";

type Props = {
  authority: CutAuthority;
  library: CutLibrary;
  plan: AssistantVideoProject;
  disabled: boolean;
  detecting: boolean;
  onDetect: () => void;
  onImport: () => void;
  onRender: (shotId: string, scene: BlenderScene) => void;
  onUse: (preview: BlenderPreview) => void;
};

export function VideoPrevis({
  authority,
  library,
  plan,
  disabled,
  detecting,
  onDetect,
  onImport,
  onRender,
  onUse,
}: Props) {
  const { t } = useTranslation();
  const w = (key: string) =>
    t(
      key === "model"
        ? "assistant.videoModel.model"
        : "assistant.videoPrevis." + key,
    );
  const player = useRef<HTMLVideoElement>(null);
  const [open, setOpen] = useState(false);
  const toggle = useRef<HTMLButtonElement>(null);
  const [installFailed, setInstallFailed] = useState(false);
  const shots =
    library.timeline?.clips.flatMap((clip) =>
      plan.shots.filter((shot) => shot.id === clip.shotId),
    ) ?? plan.shots;
  const [chosenShot, setShotId] = useState<string>();
  const shotId = chosenShot ?? shots[0]?.id;
  const [shape, setShape] = useState<BlenderScene["shape"]>("bottle");
  const [camera, setCamera] = useState<BlenderScene["camera"]>("orbit");
  const [selection, setSelection] = useState<string>();
  const previews = library.previews?.filter((p) => p.shotId === shotId) ?? [];
  const active = previews.find((p) => p.id === selection) ?? previews.at(-1);
  const status = library.blender;
  const ready = status && status !== "missing" && status !== "limited";
  const seconds = plan.shots.find((shot) => shot.id === shotId)?.duration ?? 0;
  const install = async () => {
    setInstallFailed(false);
    try {
      await settingsApi.openExternal("https://www.blender.org/download/");
    } catch {
      setInstallFailed(true);
    }
  };
  return (
    <div className="min-w-0 space-y-2">
      <Button
        ref={toggle}
        variant="ghost"
        aria-expanded={open}
        onClick={() => setOpen(!open)}
      >
        <Box aria-hidden className="h-4 w-4 text-brand-ink" />
        {w("title")}
        <ChevronDown
          aria-hidden
          className={open ? "h-3 w-3 rotate-180" : "h-3 w-3"}
        />
      </Button>
      {open && (
        <div className="min-w-0 space-y-2 rounded-ctl border border-line p-2">
          <p>{w("scope")}</p>
          <div className="flex flex-wrap items-center gap-1">
            <Button
              variant="secondary"
              disabled={disabled}
              onClick={() => {
                setInstallFailed(false);
                onDetect();
              }}
            >
              {w("detect")}
            </Button>
            <Button
              variant="ghost"
              disabled={disabled}
              onClick={() => {
                setOpen(false);
                toggle.current?.focus();
              }}
            >
              {w("skip")}
            </Button>
          </div>
          {detecting ? (
            <p role="status">{w("searching")}</p>
          ) : status === "missing" ? (
            <>
              <p role="status">{w("missing")}</p>
              <Button
                variant="secondary"
                disabled={disabled}
                onClick={() => void install()}
              >
                {w("install")}
              </Button>
              {installFailed && <p role="alert">{w("installFailed")}</p>}
            </>
          ) : status === "limited" ? (
            <p role="status">{w("limited")}</p>
          ) : (
            ready && <p role="status">Blender {status}</p>
          )}
          {(ready || !!library.previews?.length) && (
            <MenuSelect
              aria-label={w("shot")}
              value={shotId}
              options={shots.map((shot, i) => ({
                value: shot.id,
                label: t("assistant.videoPrevis.shotLabel", {
                  number: i + 1,
                  seconds: shot.duration,
                }),
              }))}
              onChange={(id) => {
                setSelection(undefined);
                setShotId(id);
              }}
              disabled={disabled}
              triggerClassName="w-full max-w-none"
            />
          )}
          {ready && (
            <>
              <div className="grid grid-cols-2 gap-1">
                <MenuSelect
                  aria-label={w("shape")}
                  value={shape}
                  options={(["bottle", "box", "can", "model"] as const).map(
                    (value) => ({
                      value,
                      label: w(value),
                    }),
                  )}
                  onChange={setShape}
                  disabled={disabled}
                  triggerClassName="w-full"
                />
                <MenuSelect
                  aria-label={w("camera")}
                  value={camera}
                  options={(["orbit", "push", "crane"] as const).map(
                    (value) => ({ value, label: w(value) }),
                  )}
                  onChange={setCamera}
                  disabled={disabled}
                  triggerClassName="w-full"
                />
              </div>
              {seconds > 60 && <p>{w("duration")}</p>}
              {shape === "model" ? (
                <VideoModel
                  files={library.models ?? []}
                  disabled={disabled}
                  validDuration={seconds > 0 && seconds <= 60}
                  onImport={onImport}
                  onRender={(model) => {
                    setSelection(undefined);
                    onRender(shotId, { camera, shape, model });
                  }}
                />
              ) : (
                <Button
                  variant="secondary"
                  disabled={disabled || seconds === 0 || seconds > 60}
                  onClick={() => {
                    setSelection(undefined);
                    onRender(shotId, { shape, camera });
                  }}
                >
                  {w("render")}
                </Button>
              )}
            </>
          )}
          {active && (
            <>
              <MenuSelect
                aria-label={w("history")}
                value={active.id}
                options={previews.map((p, i) => ({
                  value: p.id,
                  label: `${i + 1} · ${w(p.scene.shape)} · ${w(p.scene.camera)}`,
                  note: p.name,
                }))}
                onChange={setSelection}
                disabled={disabled}
                triggerClassName="w-full max-w-none"
              />
              <video
                key={active.id}
                aria-label={w("player")}
                ref={player}
                playsInline
                preload="metadata"
                className="max-h-56 w-full rounded-ctl bg-pill object-contain"
                src={assistantMediaUrl(
                  authority.sessionId,
                  active.id,
                  authority.expectedOwner,
                  authority.expectedGeneration,
                )}
              />
              <ReviewControls key={active.id + "-controls"} player={player} />
              {active.scene.model ? (
                <ModelReview
                  key={active.id + "-review"}
                  disabled={disabled}
                  files={library.models ?? []}
                  settings={active.scene.model}
                  onUse={() => onUse(active)}
                />
              ) : (
                <Button disabled={disabled} onClick={() => onUse(active)}>
                  {w("use")}
                </Button>
              )}
            </>
          )}
        </div>
      )}
    </div>
  );
}
