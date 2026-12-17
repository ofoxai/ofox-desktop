"""Prepare a local masked review and summarize exported independent ballots."""

import argparse
import collections
from decimal import Decimal
import hashlib
import json
from pathlib import Path
import secrets
import subprocess
import tempfile

ARMS = ("baseline", "enhanced", "professional")
FIELDS = ("fidelity", "adherence", "composition", "motion", "continuity", "publish")


def require(condition, reason):
    if not condition:
        raise ValueError(reason)


def money(value):
    result = Decimal(str(value))
    require(result.is_finite() and result >= 0, "Invalid cost")
    return result


def conditions(runs):
    groups = collections.defaultdict(dict)
    for row in runs:
        group, arm = row["group"], row["arm"]
        require(group and arm in ARMS and arm not in groups[group], "Duplicate or unknown arm")
        require(type(row["seconds"]) is int and row["seconds"] > 0, "Invalid duration")
        require(row["brief"].strip() and row["shots"], "Missing brief or planned shots")
        require(type(row["interventions"]) is int and row["interventions"] >= 0, "Invalid intervention count")
        require(money(row["elapsed"]) >= 0, "Invalid elapsed time")
        groups[group][arm] = (row["brief"], row["reference"], row["seconds"], money(row["capUsd"]))
    require(groups and all(set(g) == set(ARMS) and len(set(g.values())) == 1
                           for g in groups.values()), "Unmatched comparison")


def validate_votes(key, ballots):
    voters = set()
    results = collections.defaultdict(list)
    if not key["ids"]:
        require(not ballots and not any(
            row.get("film") or any(a["state"] == "ok" for s in row["shots"] for a in s)
            for row in key["runs"]), "Unaccounted output or votes")
        return results
    require(ballots, "No independent ballots")
    for ballot in ballots:
        name = ballot["reviewer"].strip().casefold()
        require(ballot["batch"] == key["batch"] and ballot["independent"] is True,
                "Wrong review or independence not confirmed")
        require(1 <= len(name) <= 40 and name not in voters, "Invalid or duplicate reviewer")
        voters.add(name)
        ids = [r["id"] for r in ballot["ratings"]]
        require(len(ids) == len(set(ids)) and set(ids) == set(key["ids"]), "Incomplete or duplicate ballot")
        for vote in ballot["ratings"]:
            require(all(type(vote[f]) is int and 1 <= vote[f] <= 5 for f in FIELDS), "Invalid rating")
            require(len(vote.get("note", "")) <= 1000, "Note too long")
            results[vote["id"]].append(vote)
    return results


def passes(ballots):
    # Each judge must accept the whole set of criteria; an evenly split vote fails.
    return sum(all(v[f] >= (4 if f in ("publish", "adherence", "fidelity") else 3)
                   for f in FIELDS) for v in ballots) * 2 > len(ballots)


def rate(count, total):
    return round(count / total, 5) if total else None


def total_or_unknown(values):
    return None if None in values else sum(map(money, values), Decimal(0))


def amount(value):
    return format(value, "f") if value is not None else None


def summarize(runs, ballots):
    def accepted(code):
        return bool(code) and passes(ballots[code])

    def qualified(attempt):
        return attempt["state"] == "ok" and accepted(attempt.get("id"))

    shots = [s for row in runs for s in row["shots"]]
    submitted = [[a for a in shot if a["state"] != "missing"] for shot in shots]
    submitted_shots = sum(bool(s) for s in submitted)
    started_films = sum(any(a["state"] != "missing" for s in row["shots"] for a in s)
                        for row in runs)
    attempts = [a for group in submitted for a in group]
    good = [qualified(a) for a in attempts]
    first_pass = [bool(s) and qualified(s[0]) for s in submitted]
    final_pass = [any(a.get("selected") and qualified(a) for a in s) for s in submitted]
    films = [row for row in runs if row.get("film") and all(
        any(a["state"] == "ok" and a.get("selected") and a.get("id") for a in s)
        for s in row["shots"])]
    usable = [row for row in films if accepted(row["film"])]
    seconds = sum(row["seconds"] for row in usable)
    fees = [a.get("usd") for a in attempts]
    estimates = [a.get("estimate") for a in attempts]
    cost, estimate = total_or_unknown(fees), total_or_unknown(estimates)
    deltas = [money(f) - money(e) for f, e in zip(fees, estimates) if f is not None and e is not None]
    film_scores = [v for row in films for v in ballots[row["film"]]]
    return {
        "plannedFilms": len(runs), "missingFilms": len(runs) - len(films),
        "qualifiedFilms": len(usable), "qualifiedSeconds": seconds,
        "startedFilms": started_films, "filmPassRate": rate(len(usable), started_films),
        "filmScoreMeans": {f: rate(sum(v[f] for v in film_scores), len(film_scores)) for f in FIELDS},
        "shots": len(shots), "missingShots": submitted.count([]),
        "submittedShots": submitted_shots,
        "firstPassed": sum(first_pass), "firstPassRate": rate(sum(first_pass), submitted_shots),
        "finalPassed": sum(final_pass), "attempts": len(attempts),
        "failedRequests": sum(a["state"] == "failed" for a in attempts),
        "discardRate": rate(len(good) - sum(good), len(good)),
        "repairAttempts": sum(max(len(s) - 1, 0) for s in submitted),
        "recovered": sum(b and not a for a, b in zip(first_pass, final_pass)),
        "elapsedSeconds": amount(total_or_unknown([row["elapsed"] for row in runs])),
        "interventions": sum(row["interventions"] for row in runs),
        "usd": amount(cost), "estimatedUsd": amount(estimate),
        "missingReceipts": fees.count(None),
        "knownUsd": amount(total_or_unknown([v for v in fees if v is not None])),
        "priceErrorUsd": amount(cost - estimate if cost is not None and estimate is not None else None),
        "pairedPrices": len(deltas),
        "absolutePriceErrorUsd": amount(sum(map(abs, deltas)) if deltas else None),
        "overEstimateUsd": amount(sum(d for d in deltas if d > 0) if deltas else None),
        "underEstimateUsd": amount(sum(-d for d in deltas if d < 0) if deltas else None),
        "usdPerQualifiedSecond": amount(cost / seconds if seconds and cost is not None else None),
    }


def score(key, ballots):
    conditions(key["runs"])
    votes = validate_votes(key, ballots)
    return {
        "batch": key["batch"], "simulated": key["simulated"], "reviewers": len(ballots),
        "arms": {arm: summarize([row for row in key["runs"] if row["arm"] == arm], votes)
                 for arm in ARMS},
        "products": {row["group"] + "/" + row["arm"]: summarize([row], votes)
                     for row in key["runs"]},
    }


def local_file(root, name):
    path = (root / name).resolve()
    require(path.is_relative_to(root.resolve()) and path.is_file(), "Media must be inside the trial folder")
    return path


def digest(path):
    return hashlib.sha256(path.read_bytes()).hexdigest()


def render(source, target, seconds):
    # Keep local MP4 and PNG inputs out of playlist demuxers. Reject short
    # deliveries rather than silently filling them with duplicated frames.
    video = seconds is not None
    require(source.suffix.lower() == target.suffix, "Expected a PNG reference or MP4 sample")
    demux = ["-f", "mov", "-enable_drefs", "0"] if video else ["-f", "png_pipe"]
    common = ["-v", "error", "-protocol_whitelist", "file", *demux, "-i", str(source)]
    if video:
        probe = subprocess.check_output(["ffprobe", *common, "-select_streams", "v:0",
                                         "-show_entries", "stream=duration", "-of", "csv=p=0"],
                                        timeout=20)
        require(abs(float(probe.strip()) - seconds) < .1, "Wrong film length")
    filters = "scale=540:960:force_original_aspect_ratio=decrease,pad=540:960:(ow-iw)/2:(oh-ih)/2,setsar=1"
    encoding = (["-vf", filters + ",fps=24", "-frames:v", str(24 * seconds),
                 "-pix_fmt", "yuv420p", "-c:v", "libx264", "-crf", "14", "-threads", "2"]
                if video else ["-frames:v", "1", "-c:v", "png"])
    subprocess.run(["ffmpeg", "-nostdin", "-n", "-xerror", *common, "-map", "0:v:0",
                    "-map_metadata", "-1", "-map_chapters", "-1", "-an", *encoding, str(target)],
                   timeout=120, check=True)
    if video:
        frames = subprocess.check_output(
            ["ffprobe", "-v", "error", "-select_streams", "v:0", "-count_frames",
             "-show_entries", "stream=nb_read_frames", "-of", "csv=p=0", str(target)], timeout=60)
        require(int(frames) == 24 * seconds, "Incomplete normalized sample")


def prepare(manifest, output, template):
    require(not output.exists() and not output.is_symlink(), "Use a new output directory")
    require(template.count("__OFOX_REVIEW_DATA__") == 1, "Invalid review template")
    key = json.loads(manifest.read_text(encoding="utf-8"))
    require(type(key["simulated"]) is bool, "Declare whether this is a rehearsal")
    conditions(key["runs"])
    key["batch"] = secrets.token_hex(16)
    pending = []
    for row in key["runs"]:
        ref = local_file(manifest.parent, row["reference"])
        row["referenceSha256"] = digest(ref)
        film = row.get("film")
        if film:
            require(all(sum(bool(a.get("selected")) for a in s) == 1 for s in row["shots"]),
                    "Every delivered shot must have one selected take")
        for shot in row["shots"]:
            require(shot and sum(bool(a.get("selected")) for a in shot) <= 1, "Invalid shot")
            for attempt in shot:
                require(type(attempt.get("selected", False)) is bool, "Selection must be a boolean")
                require("id" not in attempt and attempt["state"] in ("missing", "failed", "ok"),
                        "Invalid trial attempt")
                if attempt["state"] == "missing":
                    require(len(shot) == 1 and not attempt.get("selected") and not attempt.get("path"),
                            "Missing shots cannot have submissions")
                    continue
                require(all(attempt.get(k) for k in ("model", "version", "prompt", "parameters")),
                        "Missing generation evidence")
                if attempt["state"] == "failed":
                    require(not attempt.get("selected"), "A failed attempt cannot be selected")
                    if attempt.get("path"):
                        attempt["sha256"] = digest(local_file(manifest.parent, attempt["path"]))
                    continue
                source = local_file(manifest.parent, attempt["path"])
                attempt["sha256"] = digest(source)
                # A single take which is also the delivery gets just one vote.
                if film and attempt["path"] == film and attempt.get("selected") and len(row["shots"]) == 1:
                    continue
                attempt["id"] = secrets.token_hex(6)
                pending.append((attempt["id"], row, source, "shot", attempt["goal"], attempt["seconds"]))
        if film:
            source = local_file(manifest.parent, film)
            row["filmPath"] = film
            row["filmSha256"] = digest(source)
            row["film"] = secrets.token_hex(6)
            pending.append((row["film"], row, source, "film", row["brief"], row["seconds"]))
            for attempt in row["shots"][0]:
                if (len(row["shots"]) == 1 and attempt.get("selected") and attempt["path"] == film):
                    attempt["id"] = row["film"]

    secrets.SystemRandom().shuffle(pending)
    samples = []
    with tempfile.TemporaryDirectory(dir=output.parent) as tmp:
        folder = Path(tmp) / "review"
        public = folder / "public"
        folder.mkdir(mode=0o700)
        if pending:
            public.mkdir()
        for code, row, source, kind, goal, seconds in pending:
            require(type(seconds) is int and seconds > 0 and goal.strip(), "Invalid shot brief")
            ref = local_file(manifest.parent, row["reference"])
            render(ref, public / (code + ".png"), None)
            render(source, public / (code + ".mp4"), seconds)
            samples.append({"id": code, "reference": code + ".png", "video": code + ".mp4",
                            "brief": row["brief"], "kind": kind, "goal": goal})
        key["ids"] = [sample["id"] for sample in samples]
        payload = json.dumps({"batch": key["batch"], "samples": samples}, ensure_ascii=True)
        html = template.replace("__OFOX_REVIEW_DATA__", payload.replace("<", r"\u003c"))
        if pending:
            (public / "index.html").write_text(html, encoding="utf-8")
        private=folder / "private.json"
        private.write_text(json.dumps(key, indent=2, ensure_ascii=False), encoding="utf-8")
        private.chmod(0o600)
        folder.rename(output)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    actions = parser.add_subparsers(dest="command", required=True)
    pack = actions.add_parser("prepare")
    pack.add_argument("manifest", type=Path)
    pack.add_argument("destination", type=Path)
    count = actions.add_parser("score")
    count.add_argument("key", type=Path)
    count.add_argument("ballots", type=Path, nargs="*")
    args = parser.parse_args()
    if args.command == "prepare":
        prepare(args.manifest, args.destination, Path(__file__).with_name("review.html").read_text(encoding="utf-8"))
    else:
        report = score(json.loads(args.key.read_text(encoding="utf-8")),
                       [json.loads(p.read_text(encoding="utf-8")) for p in args.ballots])
        print(json.dumps(report, ensure_ascii=False, indent=2))
