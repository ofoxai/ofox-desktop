"""Measure local storyboard proxies against an original moving product shot.

All frames are generated from the procedural studio fixture by FFmpeg.
The experiment makes no estimate of a generative model's visual quality.
"""
import hashlib
import json
from pathlib import Path
import subprocess
import sys
from time import perf_counter

import numpy as np

import fixture
from signals import CLIP, H, W, decode

MARK = ("[1:v]scale=96:28[mark];[scene][mark]"
        "overlay=x='462-30*t/2':y=254:eof_action=repeat")
FRONT = "select='eq(n,0)',tpad=stop_mode=clone:stop=47"
CUTS = "select='not(mod(n,12))',setpts=N/(2*TB),tpad=stop_mode=clone:stop_duration=1,fps=24"
# Repeat the two outer anchors to give the motion estimator handles.
EDGES = ("select='eq(n,0)+eq(n,47)',tpad=start_mode=clone:start=1:stop_mode=clone:stop=2,"
         "setpts=N*47/(24*TB),minterpolate=fps=24:mi_mode=mci:scd=none,"
         "trim=start_frame=47:end_frame=95,setpts=PTS-STARTPTS")
# One clean original with the planned linear translation and crop, then
# overlay the original wordmark at its known trajectory without resampling it.
COMPOSITE = ("[0:v]select='eq(n,0)',zoompan=z='1+on/480':"
             "x='510-(510-30*on/48)/zoom':y='230-230/zoom':"
             "d=48:s=960x540:fps=24[scene];" + MARK)


def render(inputs, graph, output):
    args = ["ffmpeg", "-nostdin", "-n", "-loglevel", "error"]
    for path in inputs:
        args.extend(["-i", path])
    args.extend(["-filter_complex", graph, "-frames:v", str(CLIP), "-an",
                 "-pix_fmt", "yuv420p", "-c:v", "libx264", "-crf", "15", output])
    start = perf_counter()
    subprocess.run(args, check=True)
    return round(perf_counter() - start, 3)


def measure(target, actual, mask=None):
    """Mean absolute 8-bit channel error on the product and wordmark areas."""
    if target.shape != (CLIP, H, W, 3) or target.shape != actual.shape:
        raise ValueError("Expected 48 complete 960x540 RGB frames")
    brand, body, movement = [], [], []
    for i, (a, b) in enumerate(zip(target, actual)):
        x = int(510 - 30 * i / CLIP)
        y = round(150 * (1 + i / 480))
        err = np.abs(a.astype(np.int16) - b)
        # 4:2:0 overlay placement rounds down to even coordinates. Restrict
        # the mark score to opaque glyphs so light changes do not dominate it.
        start = int(462 - 30 * i / CLIP) // 2 * 2
        area = err[254:282, start:start+96]
        brand.append((area if mask is None else area[mask]).mean())
        body.append(err[230-y:230+y, x-96:x+96].mean())
        if i:
            prev = actual[i-1, 60:400, 365:615].astype(np.int16)
            movement.append(np.abs(prev - b[60:400, 365:615]).mean())
    return {"brand_mae": round(float(np.mean(brand)), 3),
            "body_mae": round(float(np.mean(body)), 3),
            "worst_brand_frame": int(np.argmax(brand)),
            "peak_motion": round(float(max(movement)), 3),
            "moving_transitions": int(np.count_nonzero(np.array(movement) > 1))}


def run(folder):
    folder.mkdir(exist_ok=False)
    raw, logo, truth = (folder / name for name in ("studio.mp4", "logo.png", "target.mp4"))
    fixture.shot(raw, 0)
    fixture.artwork(folder)
    render([raw, logo], "[0:v]null[scene];" + MARK, truth)
    target = decode(truth, True)
    alpha = subprocess.check_output(["ffmpeg", "-loglevel", "error", "-i", logo,
                                     "-vf", "scale=96:28,format=rgba,alphaextract",
                                     "-pix_fmt", "gray", "-f", "rawvideo", "-"])
    mask = np.frombuffer(alpha, np.uint8).reshape(28, 96) >= 192
    if not mask.any():
        raise ValueError("No opaque lettering in reference")
    report = {"target_sha256": hashlib.sha256(truth.read_bytes()).hexdigest(),
              "opaque_pixels": int(mask.sum()), "target": measure(target, target, mask)}
    for key, inputs, graph in [
            ("single", [truth], FRONT), ("four", [truth], CUTS),
            ("edges", [truth], EDGES), ("original", [raw, logo], COMPOSITE)]:
        output = folder / (key + ".mp4")
        seconds = render(inputs, graph, output)
        report[key] = dict(measure(target, decode(output, True), mask), seconds=seconds,
                           sha256=hashlib.sha256(output.read_bytes()).hexdigest())
    result = json.dumps(report, indent=2)
    (folder / "results.json").write_text(result + "\n")
    print(result)


if __name__ == "__main__":
    run(Path(sys.argv[1]))
