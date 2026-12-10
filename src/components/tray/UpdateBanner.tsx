import { ArrowUpCircle, X } from "lucide-react";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { useTranslation } from "react-i18next";
import { downloadDesktopUpdate } from "@/lib/desktopUpdateDownload";
import { useUpdate } from "@/contexts/UpdateContext";

/**
 * 托盘弹窗顶部的"发现新版本"横幅。
 *
 * 显示条件由父组件 `TrayPopoverApp` 控制（`hasUpdate && !isDismissed`），
 * 这里只负责渲染与两个动作：
 * - 下载：保存经过校验的安装包，保存后隐藏弹窗。
 * - 跳过：调 `useUpdate().dismissUpdate()`，写 localStorage 并广播事件，主窗口
 *   顶栏徽标会同步消失。
 *
 */
export default function UpdateBanner() {
  const { t } = useTranslation();
  const { updateInfo, dismissUpdate } = useUpdate();
  const version = updateInfo?.availableVersion ?? "";
  const target = updateInfo?.downloadUrl;

  const handleDownload = async () => {
    if (!target || !version || !(await downloadDesktopUpdate(version, t)))
      return;
    try {
      await getCurrentWindow().hide();
    } catch (e) {
      console.error("[UpdateBanner] hide popover failed", e);
    }
  };

  return (
    <div className="mx-3.5 flex items-center gap-2.5 rounded-lg border border-ok/30 bg-ok-soft px-2.5 py-2 ">
      <div className="flex h-6 w-6 shrink-0 items-center justify-center rounded-full bg-ok text-white">
        <ArrowUpCircle className="h-4 w-4" />
      </div>
      <div className="min-w-0 flex-1">
        <div className="text-[11px] font-semibold text-ok ">
          {t("update.bannerTitle", {})}
          {version ? ` v${version}` : ""}
        </div>
        <div className="text-[10px] leading-tight text-ok ">
          {t("update.bannerHint", {})}
        </div>
      </div>
      <button
        onClick={() => void handleDownload()}
        disabled={!target || !version}
        className="shrink-0 rounded-md bg-ok px-2.5 py-0.5 text-[11px] font-medium text-white hover:bg-ok"
      >
        {t("settings.goDownload", {})}
      </button>
      <button
        onClick={() => dismissUpdate()}
        title={t("update.skipThisVersion", {})}
        aria-label={t("update.skipThisVersion", {})}
        className="shrink-0 rounded p-0.5 text-ok hover:bg-ok-soft hover:text-ok "
      >
        <X className="h-3.5 w-3.5" />
      </button>
    </div>
  );
}
