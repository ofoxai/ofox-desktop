import { useTranslation } from "react-i18next";
import { Button } from "@/components/ui/button";
import type { AssistantVideoProject } from "@/lib/api/assistant";
import type { BudgetRow, ShotChoice } from "@/lib/api/videoBudget";

type Shot = AssistantVideoProject["shots"][number];

// Scope observations to the actual measured settings. The user still owns
// model selection and sees today's compatible quote in the switch dialog.
export function VideoTrial({
  shot,
  row,
  disabled,
  compare,
}: {
  shot?: Shot;
  row: BudgetRow;
  disabled: boolean;
  compare: (choice: ShotChoice) => void;
}) {
  const { t } = useTranslation();
  if (shot?.duration !== 5) return null;
  const description = shot.composition + " " + shot.camera;
  const kind = /水滴|水珠|しずく|雫|droplet|bead of water|water drop/i.test(
    description,
  )
    ? "drop"
    : /拉远|后拉|引き|引いて|ドリーアウト|pull[ -]?(back|out)|zoom out|dolly out/i.test(
          description,
        )
      ? "pull"
      : /推近|推进|寄り|ドリーイン|push[ -]?in|zoom in|dolly in/i.test(
            description,
          )
        ? "push"
        : undefined;
  if (!kind) return null;
  const model =
    kind === "drop" ? "alibaba/happywan" : "bytedance/seedance-2.0-mini";
  const choice = row.options.find(
    (o) =>
      o.model === model &&
      o.resolution === "480p" &&
      o.aspectRatio === "9:16" &&
      !o.generateAudio &&
      o.costUsd != null,
  );
  if (!choice) return null;
  return (
    <aside className="mt-1 space-y-1 rounded-ctl bg-surface p-2 text-note">
      <strong>{t("assistant.videoTrial.title")}</strong>
      <p>{t("assistant.videoTrial." + kind)}</p>
      <p className="text-ink-muted">{t("assistant.videoTrial.scope")}</p>
      {row.selected?.model !== model && (
        <Button
          disabled={disabled}
          variant="secondary"
          className="h-auto w-full whitespace-normal py-1"
          onClick={() => compare(choice)}
        >
          {t("assistant.videoTrial.compare", {
            name: kind === "drop" ? "HappyWan" : "Seedance 2.0 Mini",
            cost: choice.costUsd,
          })}
        </Button>
      )}
    </aside>
  );
}
