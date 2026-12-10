import type { TFunction } from "i18next";
import { toast } from "sonner";
import { settingsApi } from "@/lib/api";

export async function downloadDesktopUpdate(
  version: string,
  t: TFunction,
): Promise<boolean> {
  const progress = toast.loading(t("shell.update.verifyingDownload"));
  try {
    const saved = await settingsApi.downloadUpdate(version);
    if (saved) toast.success(t("shell.update.saved"), { id: progress });
    else toast.dismiss(progress);
    return saved;
  } catch {
    toast.error(t("shell.update.downloadFailed"), { id: progress });
    return false;
  }
}
