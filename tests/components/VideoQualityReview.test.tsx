import { render, screen } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { expect, it, vi } from "vitest";
import i18n from "i18next";
import en from "@/i18n/locales/en.json";
import { VideoQualityReview } from "@/components/assistant/VideoQualityReview";

it("shows per-frame evidence and opens the correct output position before a local rebuild", async () => {
  i18n.addResourceBundle("en", "translation", en, true, true);
  await i18n.changeLanguage("en");
  const user = userEvent.setup();
  const onSeek = vi.fn(),
    onRepair = vi.fn();
  const { rerender } = render(
    <VideoQualityReview
      review={{
        audio: "aligned",
        captions: "mismatch",
        issues: [
          { kind: "subtitle", frame: 48, shot: 2, value: 1 },
          { kind: "light", frame: 24, shot: 2, value: 71 },
        ],
      }}
      onSeek={onSeek}
      onRepair={onRepair}
    />,
  );
  await user.click(screen.getByRole("button", { name: /2.00/ }));
  expect(onSeek).toHaveBeenCalledWith(48);
  expect(onRepair).not.toHaveBeenCalled();
  await user.click(
    screen.getByRole("button", { name: "Rebuild locally as a new version" }),
  );
  expect(onRepair).toHaveBeenCalledOnce();
  expect(screen.getByText(/71/)).toBeVisible();
  rerender(
    <VideoQualityReview
      review={{ audio: "manual", captions: "none", issues: [] }}
      onSeek={onSeek}
      onRepair={onRepair}
    />,
  );
  expect(screen.queryByText(/No clear discrepancy/)).toBeNull();
  rerender(<VideoQualityReview onSeek={onSeek} onRepair={onRepair} />);
  expect(screen.getByText(/manual review/i)).toBeVisible();
  expect(screen.queryByRole("button", { name: /Rebuild/ })).toBeNull();
});
