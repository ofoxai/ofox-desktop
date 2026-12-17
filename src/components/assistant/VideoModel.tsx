import { useState } from "react";
import { useTranslation } from "react-i18next";
import { Button } from "@/components/ui/button";
import { MenuSelect } from "@/components/ui/menu-select";
import { Switch } from "@/components/ui/switch";
import type { MeshFile, MeshSettings } from "@/lib/api/videoCut";

const k = "assistant.videoModel.";
function Geometry({ file }: { file: MeshFile }) {
  const { t } = useTranslation();
  return (
    <p className="text-note text-ink-muted">
      {t(k + "geometry", {
        vertices: file.vertices,
        faces: file.faces,
        extent: file.extent
          .map((n) => String(Number(n.toPrecision(5))))
          .join(" × "),
      })}
    </p>
  );
}

const choices = {
  lighting: ["studio", "warm", "rim"],
  material: ["steel", "ceramic", "clay"],
  motion: ["still", "drop", "spin"],
  axis: ["z", "y"],
} as const;

type Props = {
  files: MeshFile[];
  disabled: boolean;
  validDuration: boolean;
  onImport: () => void;
  onRender: (settings: MeshSettings) => void;
};

export function VideoModel({
  files,
  disabled,
  validDuration,
  onImport,
  onRender,
}: Props) {
  const { t } = useTranslation();
  const [chosen, setChosen] = useState<string>();
  const [settings, setSettings] = useState<Omit<MeshSettings, "id">>({
    lighting: "studio",
    material: "steel",
    motion: "still",
    axis: "z",
  });
  const current = files.find((f) => f.id === chosen) ?? files.at(-1);
  return (
    <>
      <p>{t(k + "limits")}</p>
      <Button
        variant="secondary"
        disabled={disabled}
        onClick={() => {
          setChosen(undefined);
          onImport();
        }}
      >
        {t(k + "import")}
      </Button>
      {current && (
        <>
          <MenuSelect
            triggerClassName="w-full max-w-none"
            aria-label={t(k + "choose")}
            value={current.id}
            options={files.map((f, i) => ({
              value: f.id,
              label: `${i + 1} · ${f.name}`,
            }))}
            onChange={setChosen}
            disabled={disabled}
          />
          <Geometry file={current} />
          <div className="grid grid-cols-2 gap-1">
            {(Object.keys(choices) as (keyof typeof choices)[]).map((field) => (
              <div key={field} className="min-w-0 space-y-1">
                <p className="text-note text-ink-muted">{t(k + field)}</p>
                <MenuSelect
                  triggerClassName="w-full max-w-none"
                  aria-label={t(k + field)}
                  value={settings[field]}
                  options={choices[field].map((value) => ({
                    value,
                    label: t(k + value),
                  }))}
                  onChange={(value) =>
                    setSettings({ ...settings, [field]: value })
                  }
                  disabled={disabled}
                />
              </div>
            ))}
          </div>
          <Button
            variant="secondary"
            disabled={disabled || !validDuration}
            onClick={() => onRender({ id: current.id, ...settings })}
          >
            {t(k + "render")}
          </Button>
        </>
      )}
    </>
  );
}

export function ModelReview({
  files,
  settings,
  disabled,
  onUse,
}: Pick<Props, "files" | "disabled"> & {
  settings: MeshSettings;
  onUse: () => void;
}) {
  const { t } = useTranslation();
  const [reviewed, setReviewed] = useState(false);
  const mesh = files.find((f) => f.id === settings.id);
  return (
    <>
      <p className="break-words">
        {[
          mesh?.name,
          ...[
            settings.lighting,
            settings.material,
            settings.motion,
            settings.axis,
          ].map((key) => t(k + key)),
        ]
          .filter(Boolean)
          .join(" · ")}
      </p>
      {mesh && <Geometry file={mesh} />}
      <p>{t(k + "note")}</p>
      <div className="flex items-center gap-2">
        <Switch
          disabled={disabled || !mesh}
          aria-label={t(k + "review")}
          checked={reviewed}
          onCheckedChange={setReviewed}
        />
        <span>{t(k + "review")}</span>
      </div>
      <Button disabled={disabled || !reviewed || !mesh} onClick={onUse}>
        {t("assistant.videoPrevis.use")}
      </Button>
    </>
  );
}
