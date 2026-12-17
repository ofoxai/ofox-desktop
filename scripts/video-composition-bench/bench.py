"""Isolated render benchmark. See docs/assistant-video-composition.md."""

import hashlib
import json
import os
from pathlib import Path
import shutil
from statistics import median
import subprocess
import sys
import time

import psutil

import fixture
import render
import signals


def tree_mib(directory):
    files = (p for p in directory.rglob("*")
             if ".cache" not in p.parts and not p.is_symlink() and p.is_file())
    return round(sum(p.stat().st_size for p in files) / 2**20, 2)


def native_mib(*names):
    """Measure the installed macOS tools plus referenced Homebrew dylibs once."""
    files = set()
    pending = [Path(shutil.which(name)).resolve() for name in names]
    while pending:
        path = pending.pop()
        if path in files:
            continue
        files.add(path)
        if sys.platform == "darwin":
            lines = subprocess.check_output(["otool", "-L", path], text=True).splitlines()
            for line in lines[1:]:
                lib = line.strip().split(" (compatibility")[0]
                if lib.startswith(("/opt/homebrew/", "/usr/local/")):
                    pending.append(Path(lib).resolve())
    return round(sum(p.stat().st_size for p in files) / 2**20, 2)


def run(cwd, cmd, movie):
    peak = 0
    samples = 0
    skipped = 0
    with movie.with_suffix(".log").open("x") as log:
        start = time.monotonic()
        with subprocess.Popen([*cmd, movie], cwd=cwd, stdout=log, stderr=log) as proc:
            parent = psutil.Process(proc.pid)
            while proc.poll() is None:
                try:
                    children = parent.children(recursive=True)
                    rss = sum(p.memory_info().rss for p in [parent, *children])
                    peak = max(peak, rss)
                    samples += 1
                except (psutil.NoSuchProcess, psutil.AccessDenied):
                    # A media helper can exit between enumeration and sampling.
                    skipped += 1
                time.sleep(.02)
            if proc.wait() != 0:
                raise RuntimeError(f"Render failed, see {log.name}")
        elapsed = time.monotonic() - start
    if samples == 0:
        raise RuntimeError("No complete RSS samples")
    return dict(seconds=round(elapsed, 3), peakTreeRSSMiB=round(peak / 2**20, 2),
                samples=samples, skipped=skipped, mp4Bytes=movie.stat().st_size)


def summarize(result):
    rows = [json.loads(line) for line in (result / "measurements.jsonl").read_text().splitlines()]
    summary = {}
    for name in ["ffmpeg", "hyperframes", "remotion"]:
        runs = [row for row in rows if row["engine"] == name]
        if [row["trial"] for row in runs] != [0, 1, 2, 3]:
            raise ValueError(f"Incomplete trials for {name}")
        measured = runs[1:]
        sample = result / f"{name}-1.mp4"
        summary[name] = dict(
            passed=all(row["passed"] for row in runs),
            medianSeconds=median(row["seconds"] for row in measured),
            maxTreeRSSMiB=max(row["peakTreeRSSMiB"] for row in measured),
            sampleSHA256=hashlib.sha256(sample.read_bytes()).hexdigest(),
        )
    (result / "summary.json").write_text(json.dumps(summary, indent=2), encoding="utf-8")


def main():
    root = Path(os.environ["D"]).resolve()
    browser = Path(os.environ["CHROME_BIN"]).resolve(strict=True)
    os.environ.update(HYPERFRAMES_BROWSER_PATH=str(browser),
                      HYPERFRAMES_NO_TELEMETRY="1", HYPERFRAMES_NO_UPDATE_CHECK="1")
    os.chdir(root)
    result = root / "results"
    result.mkdir()
    assets = root / "assets"
    fixture.build(assets)
    facts = {
        "node": subprocess.check_output(["node", "-v"], text=True).strip(),
        "ffmpeg": subprocess.check_output(["ffmpeg", "-version"], text=True).splitlines()[0],
        "nodeMiB": native_mib("node"),
        "ffmpegPlusProbeMiB": native_mib("ffmpeg", "ffprobe"),
        "hyperframesNpmMiB": tree_mib(root / "hf/node_modules"),
        "remotionNpmMiB": tree_mib(root / "rmtn/node_modules"),
        "assetsSHA256": {p.name: hashlib.sha256(p.read_bytes()).hexdigest()
                         for p in sorted(assets.iterdir())},
    }
    (result / "inputs.json").write_text(json.dumps(facts, indent=2), encoding="utf-8")
    jobs = [
        ("ffmpeg", root, render.ffmpeg(assets)),
        ("hyperframes", root / "hf", render.hyperframes(root, assets)),
        ("remotion", root / "rmtn", render.remotion(root, assets, browser)),
    ]
    subprocess.run(["node", "node_modules/hyperframes/bin/hyperframes.mjs", "lint", "project"],
                   cwd=root / "hf", check=True)
    for folder in [root / "hf/project/assets", root / "rmtn/public"]:
        for name, digest in facts["assetsSHA256"].items():
            if hashlib.sha256((folder / name).read_bytes()).hexdigest() != digest:
                raise RuntimeError(f"Mismatched fixture {name}")
    passed = True
    with (result / "measurements.jsonl").open("x") as report:
        # A warm-up followed by a three-round rotation of the starting engine.
        for n in range(4):
            for name, cwd, cmd in jobs:
                movie = result / f"{name}-{n}.mp4"
                metric = run(cwd, cmd, movie)
                validation = signals.analyze(assets, movie)
                passed &= validation["passed"]
                row = dict(engine=name, trial=n, **metric, **validation)
                print(json.dumps(row), file=report, flush=True)
                print(name, n, metric, "PASS" if validation["passed"] else "FAIL", flush=True)
            jobs = jobs[1:] + jobs[:1]
    summarize(result)
    return 0 if passed else 1


if __name__ == "__main__":
    sys.exit(main())
