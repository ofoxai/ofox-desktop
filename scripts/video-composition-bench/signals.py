"""Measure *decoded* frame order, overlays and A/V timing on one fixed edit."""

import itertools
import json
import subprocess

import numpy as np
from PIL import Image


W, H, FPS, RATE = 960, 540, 24, 48000
CLIP = 2 * FPS
CAPTION_IN, CAPTION_OUT = 6, 42
LOGO = (48, 38)
TITLE = (280, 432)


def mismatches(expected, received):
    return [i for i, (x, y) in enumerate(itertools.zip_longest(expected, received)) if x != y]


def audio_offsets(reference, sound, start):
    """Find the signed lag of each 40 ms transient within ±120 ms of each cut."""
    offsets = []
    radius, size = int(RATE * .12), int(RATE * .04)
    for i in (2 * RATE, 4 * RATE):
        cue = reference[i:i + size]
        area = sound[i - radius:i + radius + size]
        if len(area) < size:
            offsets.append(None)
            continue
        scores = np.correlate(area, cue, "valid")
        lag = int(scores.argmax())
        norm = np.linalg.norm(cue) * np.linalg.norm(area[lag:lag + size])
        if norm == 0 or scores[lag] < 0.7 * norm:
            offsets.append(None)
        else:
            offsets.append(round(1000 * (start + (lag - radius) / RATE), 3))
    return offsets


def decode(path, image):
    opts = (["-an", "-pix_fmt", "rgb24", "-fps_mode", "passthrough", "-f", "rawvideo"]
            if image else ["-vn", "-ar", str(RATE), "-ac", "1", "-f", "f32le"])
    raw = subprocess.check_output(["ffmpeg", "-loglevel", "error", "-i", path, *opts, "-"])
    return (np.frombuffer(raw, np.uint8).reshape(-1, H, W, 3)
            if image else np.frombuffer(raw, "<f4"))


def masks(folder, names, xy):
    """Match the white glyphs, not a timestamp from the composition input."""
    x, y = xy
    arrays = [np.asarray(Image.open(folder / f"{name}.png")) for name in names]
    h, w = arrays[0].shape[:2]
    patterns = np.stack([(a[:, :, 3] > 215) & (a[:, :, 0] > 225) for a in arrays])
    if not patterns.any(axis=(1, 2)).all():
        raise ValueError("Logo or caption template has no white pixels")

    def identify(frame):
        bright = frame[y:y+h, x:x+w].mean(axis=2) > 165
        # Reject white flashes that incidentally cover all of the glyphs.
        if bright.mean() > .45:
            return 0
        scores = (bright & patterns).sum(axis=(1, 2)) / patterns.sum(axis=(1, 2))
        return 1 + int(scores.argmax()) if scores.max() >= 0.75 else 0

    return identify


def analyze(folder, movie):
    probe = json.loads(subprocess.check_output([
        "ffprobe", "-v", "error", "-show_entries",
        "stream=codec_type,width,height,start_time,duration,codec_name:frame=best_effort_timestamp_time,media_type",
        "-of", "json", movie]))
    video, = [s for s in probe["streams"] if s["codec_type"] == "video"]
    audio, = [s for s in probe["streams"] if s["codec_type"] == "audio"]
    if (video["width"], video["height"]) != (W, H):
        raise ValueError("Unexpected output dimensions")
    pts = [float(f["best_effort_timestamp_time"]) for f in probe["frames"] if f["media_type"] == "video"]
    frames = decode(movie, True)
    length = 3 * CLIP
    logo = masks(folder, ["logo"], LOGO)
    title = masks(folder, ["line0", "line1", "line2"], TITLE)
    # Compare the unobstructed middle of each frame with all three source clips.
    def patch(frame):
        return frame[120:420:10, 50:910:10].astype(np.float32)

    refs = np.stack([np.stack([patch(f) for f in decode(folder / f"shot{i}.mp4", True)])
                     for i in range(3)])
    shots = []
    errors = []
    for i, frame in enumerate(frames):
        mae = np.abs(refs[:, i % CLIP] - patch(frame)).mean(axis=(1, 2, 3))
        shots.append(int(mae.argmin()))
        errors.append(float(mae.min()))
    expected = [i // CLIP for i in range(length)]
    captions = [1 + i // CLIP if CAPTION_IN <= i % CLIP < CAPTION_OUT else 0 for i in range(length)]
    pts_drift = max(abs(t - i / FPS) for i, t in enumerate(pts))
    offsets = audio_offsets(decode(folder / "mix.wav", False), decode(movie, False),
                            float(audio["start_time"]))
    defects = {
        "incorrectShot": mismatches(expected, shots),
        "incorrectCaption": mismatches(captions, map(title, frames)),
        "missingLogo": mismatches([1] * length, map(logo, frames)),
        "unmatchedVideo": [i for i, e in enumerate(errors) if e > 15],
    }
    passed = (not any(defects.values()) and len(pts) == length and pts_drift <= .001
              and all(x is not None and abs(x) <= 1000 / FPS for x in offsets)
              and all(abs(float(s["duration"]) - 6) <= 1 / FPS for s in [audio, video])
              and (video["codec_name"], audio["codec_name"]) == ("h264", "aac"))
    return dict(passed=passed, frames=len(frames), duration=float(video["duration"]),
                audioDuration=float(audio["duration"]), audioOffsetMs=offsets,
                maxPtsErrorMs=round(1000 * pts_drift, 5), **defects)
