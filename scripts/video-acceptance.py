"""Prepare and verify offline timeline replays. No model or network access."""

import array
import hashlib
import json
import math
import os
from pathlib import Path
import shutil
import subprocess
import sys


ROOT = Path(os.environ["OFOX_VIDEO_ACCEPTANCE_DIR"])
if not ROOT.is_absolute():
    raise ValueError("Use a new absolute test directory")
if not __debug__:
    raise ValueError("Run this verification with assertions enabled")


def sha(path):
    return hashlib.sha256(path.read_bytes()).hexdigest()


def record(path, data):
    """An interrupted check can be repeated without replacing user edits."""
    try:
        with path.open("xb") as out:
            out.write(data)
    except FileExistsError:
        if path.is_symlink() or path.read_bytes() != data:
            raise ValueError("A different report already exists")


def ffmpeg(path, *args):
    return subprocess.run([
        "ffmpeg", "-nostdin", "-v", "error", "-xerror", "-protocol_whitelist",
        "file", "-f", "mov", "-enable_drefs", "0", "-i", str(path), *args
    ], check=True, stdout=subprocess.PIPE).stdout


def prepare():
    from PIL import Image, ImageDraw, ImageFont

    assets = Path(os.environ["OFOX_VIDEO_ACCEPTANCE_INPUTS"])
    if not assets.is_absolute() or any(ROOT.iterdir()):
        raise ValueError("Use approved local fixtures and a new empty output directory")
    trial = assets / "bakeoff"
    inputs = assets / "inputs"
    for n, source in enumerate((0, 3, 1, 5, 4, 2), 1):
        shutil.copyfile(trial / f"clip{source}.mp4", ROOT / f"shot{n}.mp4")
    # The scripted response is a slow local replay of an authorized droplet shot.
    ffmpeg(trial / "clip4.mp4", "-an", "-map_metadata", "-1", "-vf",
           "setpts=2*(PTS-STARTPTS),fps=24", "-frames:v", "120", "-pix_fmt",
           "yuv420p", "-c:v", "libx264", "-crf", "16", str(ROOT / "take3.mp4"))
    shutil.copyfile(trial / "input0.png", ROOT / "photo.png")
    shutil.copyfile(trial / "input1.png", ROOT / "frame.png")
    shutil.copyfile(inputs / "logo.png", ROOT / "logo.png")
    shutil.copyfile(inputs / "mix.wav", ROOT / "music.wav")
    atlas = Image.new("RGBA", (576, 240))
    draw = ImageDraw.Draw(atlas)
    for i, title in enumerate(["IN LIGHT", "ON GLASS", "ONDE"]):
        y = 80 * i
        draw.rounded_rectangle((150, y + 8, 426, y + 72), 8, fill=(0, 0, 0, 156))
        draw.text((288, y + 40), title, fill="white", font=ImageFont.load_default(32), anchor="mm")
    atlas.save(ROOT / "labels.png")
    files = {path.name: sha(path) for path in sorted(ROOT.iterdir())}
    (ROOT / "fixture.json").write_text(json.dumps(files, indent=2), encoding="utf-8")


def inspect(path):
    probe = subprocess.run([
        "ffprobe", "-v", "error", "-protocol_whitelist", "file", "-f", "mov",
        "-enable_drefs", "0", "-show_entries",
        "stream=codec_name,width,height,r_frame_rate,nb_frames,start_time,duration",
        "-of", "json", str(path)
    ], check=True, stdout=subprocess.PIPE)
    video, audio = json.loads(probe.stdout)["streams"]
    assert (video["codec_name"], video["width"], video["height"], video["r_frame_rate"],
            video["nb_frames"]) == ("h264", 720, 1280, "24/1", "720")
    assert audio["codec_name"] == "aac"
    for stream in [video, audio]:
        assert abs(float(stream["start_time"])) <= 1 / 24
        assert abs(float(stream["duration"]) - 30) <= 1 / 24
    ffmpeg(path, "-map", "0:v", "-map", "0:a", "-f", "null", "-")
    raw = ffmpeg(path, "-vn", "-ac", "1", "-ar", "8000", "-f", "s16le", "-")
    samples = array.array("h", raw)
    if sys.byteorder != "little":
        samples.byteswap()
    assert len(samples) >= 30 * 8000
    rms = math.sqrt(sum(v * v for v in samples) / len(samples))
    # Check the logo itself and the clear margin underneath it. These
    # thresholds are specific to the approved ONDE mark on this fixture.
    def edge_scores(y, height):
        crop = f"fps=1/5,crop=144:{height}:504:{y},format=gray"
        strip = ffmpeg(path, "-an", "-vf", crop, "-f", "rawvideo", "-")
        width = 144 * height
        assert len(strip) == 6 * width
        scores = []
        for i in range(6):
            pixels = strip[i * width:(i + 1) * width]
            delta = [abs(x - y) for j, (x, y) in enumerate(zip(pixels, pixels[1:])) if j % 144 < 143]
            scores.append(round(sum(delta) / len(delta), 4))
        return scores

    letters = edge_scores(128, 40)
    edges = edge_scores(176, 32)
    assert min(letters) > 5, f"Missing upper-right logo in {path.name}, edge scores {letters}"
    assert max(edges) < 1.5, f"Review product and logo overlap in {path.name}, edge scores {edges}"
    # Compare full frames as an editing aid, keeping the render checks independent.
    strips = ffmpeg(path, "-an", "-vf", "fps=1/5,scale=180:320,tile=6x1",
                    "-frames:v", "1", "-f", "image2pipe", "-c:v", "png", "-")
    record(path.with_suffix(".png"), strips)
    return {"video": video, "audio": audio, "rms": rms, "sha256": sha(path),
            "logoEdges": letters, "logoMarginEdges": edges}


def check():
    folder = Path(os.environ["OFOX_VIDEO_ACCEPTANCE_RUN"])
    if not folder.is_absolute() or folder.parent.resolve() != ROOT.resolve():
        raise ValueError("Choose a completed replay in the fixture directory")
    hashes = json.loads((ROOT / "fixture.json").read_text("utf-8"))
    expected_files = {"frame.png", "photo.png", "logo.png", "labels.png", "music.wav", "take3.mp4"}
    expected_files.update(f"shot{i}.mp4" for i in range(1, 7))
    assert hashes.keys() == expected_files
    for name in expected_files:
        assert not (ROOT / name).is_symlink() and hashes[name] == sha(ROOT / name)
    for apex in ("ofox.ai", "ofox.io"):
        dest = folder / apex
        report = json.loads((dest / "replay.json").read_text("utf-8"))
        assert report["mode"] == "local-gateway-replay" and report["apex"] == apex
        assert report["initialVideoPosts"] == 6 and report["additionalVideoPosts"] == 1
        assert report["remixPosts"] == 0 and report["musicGain"] == [100, 75]
        assert report["originalSources"] == [hashes[f"shot{i}.mp4"] for i in range(1, 7)]
        assert report["musicSha256"] == hashes["music.wav"]
        expected_sources = report["originalSources"].copy()
        assert expected_sources[2] != hashes["take3.mp4"]
        expected_sources[2] = hashes["take3.mp4"]
        assert report["revisedSources"] == expected_sources
        original = inspect(dest / "original.mp4")
        revised = inspect(dest / "revised.mp4")
        assert original["sha256"] == report["originalMp4"] == report["restoredMp4"]
        assert revised["sha256"] == report["revisedMp4"]
        gain = revised["rms"] / original["rms"]
        assert abs(gain - .75) < .04
        srt = (dest / "original.srt").read_text("utf-8")
        assert srt == (dest / "revised.srt").read_text("utf-8")
        expected = []
        for i, line in enumerate(("IN LIGHT", "ON GLASS", "ONDE")):
            expected.append(f"{i+1}\n00:00:{i*10+1:02},000 --> 00:00:{i*10+8:02},000\n{line}\n\n")
        assert srt == "".join(expected)
        measurement = {"original": original, "revised": revised, "gain": gain}
        record(dest / "measurement.json", json.dumps(measurement, indent=2).encode())
        print(apex, "720 frames, 3 cues, RMS ratio", round(gain, 5))


if __name__ == "__main__":
    if sys.argv[1:] == ["prepare"]:
        prepare()
    elif sys.argv[1:] == ["check"]:
        check()
    else:
        raise SystemExit("Expected prepare or check")
