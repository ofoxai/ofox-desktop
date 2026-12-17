"""Synthetic failures for the acceptance oracle. Run from this directory."""

from pathlib import Path
import os
import subprocess
import tempfile
import unittest

import numpy as np
from PIL import Image

from signals import analyze, audio_offsets, masks, mismatches


class Measurements(unittest.TestCase):
    def test_missing_and_one_frame_early_cuts(self):
        expected = [0, 0, 1, 1, 2, 2]
        self.assertEqual(mismatches(expected, expected), [])
        self.assertEqual(mismatches(expected, [0, 1, 1, 1, 2]), [1, 5])
        self.assertEqual(mismatches(expected, expected + [2]), [6])

    def test_aac_offset_and_dropped_cue(self):
        # Measure against decoded time, including the container's audio start.
        rate = 48000
        expected = np.zeros(6 * rate, dtype=np.float32)
        for second in (2, 4):
            expected[second * rate:second * rate + 3] = [0.5, -1, 0.25]
        delayed = np.pad(expected, (1200, 0))
        self.assertEqual(audio_offsets(expected, delayed, 0.005), [30.0, 30.0])
        self.assertEqual(audio_offsets(expected, delayed[:rate * 3], 0), [25.0, None])

    def test_blown_out_frame_does_not_count_as_a_logo(self):
        with tempfile.TemporaryDirectory() as tmp:
            template = np.zeros((10, 10, 4), np.uint8)
            template[2:5, 2:5] = 255
            Image.fromarray(template).save(Path(tmp) / "logo.png")
            detect = masks(Path(tmp), ["logo"], (0, 0))
            self.assertEqual(detect(template[:, :, :3]), 1)
            self.assertEqual(detect(np.full((10, 10, 3), 255)), 0)

    @unittest.skipUnless(os.getenv("D") and
                         (Path(os.getenv("D", ".")) / "results/ffmpeg-0.mp4").exists(),
                         "run the full benchmark first to test encoded defects")
    def test_detect_encoded_defects(self):
        root = Path(os.environ["D"])
        with tempfile.TemporaryDirectory() as tmp:
            control = Path(tmp) / "control.mp4"
            subprocess.run([
                "ffmpeg", "-v", "error", "-i", root / "results/ffmpeg-0.mp4", "-vf",
                "drawbox=x=48:y=38:w=168:h=48:c=black:t=fill:enable='eq(n,75)',"
                "drawbox=x=280:y=432:w=400:h=66:c=black:t=fill:enable='eq(n,7)'",
                "-af", "adelay=80:all=1,atrim=end=6", "-c:v", "libx264", "-crf", "18",
                "-c:a", "aac", control,
            ], check=True)
            report = analyze(root / "assets", control)
            self.assertFalse(report["passed"])
            self.assertEqual(report["incorrectCaption"], [7])
            self.assertEqual(report["missingLogo"], [75])
            for offset in report["audioOffsetMs"]:
                self.assertAlmostEqual(offset, 80, delta=.1)


if __name__ == "__main__":
    unittest.main()
