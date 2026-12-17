import { useTranslation } from "react-i18next";
import { Button } from "@/components/ui/button";
import type { CutLibrary } from "@/lib/api/videoCut";

export function VideoDelivery({
  number,
  result,
  disabled,
  onExport,
}: {
  number: number;
  result?: CutLibrary["delivery"];
  disabled: boolean;
  onExport: () => void;
}) {
  const { t } = useTranslation();
  const k = "assistant.videoDelivery.";
  const missing = !!result?.failed.length;
  return (
    <section className="space-y-2 rounded-ctl border border-line p-2 [overflow-wrap:anywhere]">
      <h4 className="font-medium text-ink">
        {t(k + "title")} · {t("assistant.videoCut.version", { number })}
      </h4>
      <p>{t(k + "scope")}</p>
      <p className="text-note text-ink-muted">{t(k + "mixed")}</p>
      {result && (
        <div role={missing ? "alert" : "status"}>
          <p>
            {t(k + "summary", {
              folder: result.folder,
              written: result.written,
              reused: result.reused,
            })}
          </p>
          {missing && (
            <p>{t(k + "errors", { files: result.failed.join(" · ") })}</p>
          )}
        </div>
      )}
      <Button variant="secondary" disabled={disabled} onClick={onExport}>
        {t(k + (missing ? "retry" : "export"))}
      </Button>
    </section>
  );
}
