#!/usr/bin/env python3
"""Run the benchmark matrix and write the raw reports and a summary table.

    python3 run.py                      # every suite, every framework
    python3 run.py --suite frames --frameworks rfgui,gpui
    python3 run.py --summarize results/<run>

Build every app first (`cargo build --release` in each `*-bench` directory).
Keep the machine otherwise idle and the display awake: every run opens a
real window, and a hidden window is not rendered.
"""

import argparse
import json
import os
import statistics
import subprocess
import sys
import tempfile
import time
from pathlib import Path

HERE = Path(__file__).resolve().parent
FRAMEWORKS = ["rfgui", "slint", "iced", "gpui"]

# (scenario, n, variant); n 0 is the scenario's default.
STARTUP = [("min", 0, ""), ("medium", 0, ""), ("text-layout", 2000, "")]
IDLE = [("idle", 0, "")]
FRAMES = (
    [("list", n, v) for v in ("full", "virtual") for n in (1000, 5000, 10000)]
    + [("partial", 5000, ""), ("partial", 5000, "rows"), ("text-recolor", 500, "")]
    + [("anim", n, v) for v in ("", "opaque") for n in (100, 500, 1000, 2000, 5000, 10000)]
)
# Variants only some frameworks have; elsewhere they are skipped, not failed.
ONLY = {("partial", "rows"): {"rfgui"}, ("anim", "opaque"): {"rfgui"}}
# Cases left out on purpose, with the reason the summary shows.
SKIP = {}

SUITES = {
    # name: (cases, repeats, seconds, warmup frames)
    "startup": (STARTUP, 10, 0.3, 5),
    "idle": (IDLE, 1, 30.0, 0),
    "frames": (FRAMES, 3, 5.0, 120),
}


def binary(framework):
    return HERE / f"{framework}-bench" / "target" / "release" / f"bench-{framework}"


def run_once(framework, scenario, n, variant, seconds, warmup):
    with tempfile.NamedTemporaryFile(suffix=".json", delete=False) as out:
        out_path = out.name
    args = [str(binary(framework)), scenario]
    if n:
        args += ["--n", str(n)]
    if variant:
        args += ["--variant", variant]
    env = dict(os.environ, BENCH_OUT=out_path, BENCH_SECONDS=str(seconds), BENCH_WARMUP=str(warmup))
    record = {
        "framework": framework,
        "scenario": scenario,
        "n": n,
        "variant": variant,
        "load_before": os.getloadavg()[0],
    }
    env["BENCH_SPAWN_NS"] = str(time.time_ns())
    try:
        done = subprocess.run(args, env=env, capture_output=True, text=True, timeout=seconds + 180)
    except subprocess.TimeoutExpired:
        record["status"] = "timeout"
        return record
    finally:
        text = Path(out_path).read_text() if os.path.exists(out_path) else ""
        os.unlink(out_path)
    if done.returncode == 3:
        record["status"] = "unsupported"
        record["reason"] = done.stderr.strip().splitlines()[-1] if done.stderr.strip() else ""
    elif done.returncode != 0 or not text:
        record["status"] = "error"
        record["reason"] = (done.stderr.strip().splitlines() or [f"exit {done.returncode}"])[-1]
    else:
        record["status"] = "ok"
        record.update(json.loads(text))
    return record


def run(args):
    out_dir = Path(args.out or HERE / "results" / time.strftime("%Y%m%d-%H%M%S"))
    out_dir.mkdir(parents=True, exist_ok=True)
    frameworks = [f for f in args.frameworks.split(",") if f]
    missing = [f for f in frameworks if not binary(f).exists()]
    if missing:
        sys.exit(f"not built: {', '.join(missing)}")
    suites = list(SUITES) if args.suite == "all" else [args.suite]
    with open(out_dir / "raw.jsonl", "a") as raw:
        for suite in suites:
            cases, repeats, seconds, warmup = SUITES[suite]
            repeats = args.repeat or repeats
            for scenario, n, variant in cases:
                for framework in frameworks:
                    if framework not in ONLY.get((scenario, variant), FRAMEWORKS):
                        continue
                    for attempt in range(repeats):
                        skipped = SKIP.get((framework, scenario, n, variant))
                        if skipped:
                            record = {"framework": framework, "scenario": scenario, "n": n,
                                      "variant": variant, "status": skipped}
                        else:
                            record = run_once(framework, scenario, n, variant, seconds, warmup)
                        record.update(suite=suite, attempt=attempt)
                        raw.write(json.dumps(record) + "\n")
                        raw.flush()
                        shown = record.get("cpu_ms_p50", record.get("second_tick_ms", ""))
                        print(f"{suite:8} {framework:6} {scenario:13} n={n:<6} {variant:8} "
                              f"#{attempt} {record['status']} {shown}", flush=True)
                        if record["status"] != "ok":
                            break
                        time.sleep(1.0)
    summarize(out_dir)


def median(records, key):
    values = [r[key] for r in records if key in r]
    return statistics.median(values) if values else None


def fmt(value, digits=2):
    return "–" if value is None else f"{value:.{digits}f}"


def table(header, rows):
    lines = ["| " + " | ".join(header) + " |", "|" + "---|" * len(header)]
    lines += ["| " + " | ".join(row) + " |" for row in rows]
    return "\n".join(lines) + "\n"


def summarize(out_dir):
    out_dir = Path(out_dir)
    records = [json.loads(line) for line in (out_dir / "raw.jsonl").read_text().splitlines()]
    groups = {}
    for r in records:
        groups.setdefault((r["suite"], r["scenario"], r["n"], r["variant"], r["framework"]), []).append(r)
    frameworks = [f for f in FRAMEWORKS if any(k[4] == f for k in groups)]
    cases = []
    for key in groups:
        if key[:4] not in cases:
            cases.append(key[:4])

    def cell(case, framework, render):
        runs = groups.get((*case, framework))
        if not runs:
            return "–"
        bad = [r for r in runs if r["status"] != "ok"]
        if bad:
            return bad[0]["status"]
        return render(runs)

    def label(case):
        _, scenario, n, variant = case
        return " ".join(str(p) for p in (scenario, n or "", variant) if p != "")

    out = [f"# Results\n\nRun `{out_dir.name}`. Medians over the repeats of each case.\n"]

    sizes = [[f, fmt(binary(f).stat().st_size / 1e6, 1)] for f in frameworks if binary(f).exists()]
    out.append("## Binary size (MB, release, not stripped)\n\n" + table(["Framework", "Size"], sizes))

    startup = [c for c in cases if c[0] == "startup"]
    if startup:
        # The first run of a case pays for a cold file cache; report it apart.
        def warm(runs, key):
            rest = [r for r in runs if r["attempt"] > 0] or runs
            return fmt(median(rest, key), 1)

        for title, key in (
            ("Spawn to second frame (ms, warm runs)", "second_tick_ms"),
            ("CPU time up to the second frame (ms, warm runs)", "cpu_to_second_tick_ms"),
            ("Memory footprint at the second frame (MB)", "footprint_second_tick_mb"),
        ):
            rows = [[label(c)] + [cell(c, f, lambda runs: warm(runs, key)) for f in frameworks] for c in startup]
            out.append(f"## {title}\n\n" + table(["Case"] + frameworks, rows))
        rows = [[label(c)] + [cell(c, f, lambda runs: fmt(runs[0].get("second_tick_ms"), 1)) for f in frameworks]
                for c in startup]
        out.append("## Spawn to second frame, first run of the case (ms)\n\n" + table(["Case"] + frameworks, rows))

    idle = [c for c in cases if c[0] == "idle"]
    if idle:
        rows = []
        for title, key, digits in (
            ("CPU %", "cpu_percent", 3),
            ("Wakeups per second", "wakeups_per_s", 1),
            ("Frames produced", "idle_frames", 0),
            ("Footprint (MB)", "footprint_mb", 1),
        ):
            rows.append([title] + [cell(idle[0], f, lambda runs: fmt(median(runs, key), digits)) for f in frameworks])
        out.append("## Idle\n\n" + table(["Metric"] + frameworks, rows))

    frames = [c for c in cases if c[0] == "frames"]
    if frames:
        for title, key, digits in (
            ("CPU time per frame, p50 (ms)", "cpu_ms_p50", 2),
            ("CPU time per frame, p95 (ms)", "cpu_ms_p95", 2),
            ("Frame rate (fps)", "fps", 1),
            ("Late frames (%)", None, 1),
            ("Memory footprint (MB)", "footprint_mb", 1),
        ):
            def render(runs, key=key, digits=digits):
                if key is None:
                    late = [100.0 * r["late_frames"] / max(r["frames"], 1) for r in runs]
                    return fmt(statistics.median(late), digits)
                return fmt(median(runs, key), digits)

            rows = [[label(c)] + [cell(c, f, render) for f in frameworks] for c in frames]
            out.append(f"## {title}\n\n" + table(["Case"] + frameworks, rows))

    noisy = [r for r in records if r.get("load_before", 0) > 4]
    if noisy:
        out.append(f"\n{len(noisy)} of {len(records)} runs started with a 1-minute load average above 4.\n")
    (out_dir / "summary.md").write_text("\n".join(out))
    print(f"wrote {out_dir / 'summary.md'}")


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("--suite", default="all", choices=["all", *SUITES])
    parser.add_argument("--frameworks", default=",".join(FRAMEWORKS))
    parser.add_argument("--repeat", type=int, default=0, help="override the suite's repeat count")
    parser.add_argument("--out", help="result directory (default results/<timestamp>)")
    parser.add_argument("--summarize", metavar="DIR", help="only rebuild summary.md for an earlier run")
    args = parser.parse_args()
    if args.summarize:
        summarize(args.summarize)
    else:
        run(args)


if __name__ == "__main__":
    main()
