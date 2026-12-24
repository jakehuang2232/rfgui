#!/usr/bin/env python3
"""Run the benchmark matrix and write the raw reports and a summary table.

    python3 run.py                      # every suite, every framework, four runs a case
    python3 run.py --quick              # one run a case
    python3 run.py --suite frames --frameworks rfgui,gpui
    python3 run.py --suite fixed --compact   # RFGUI only, build with --features fixed-cost
    python3 run.py --suite frames --compact  # RFGUI only, same build, small inactive window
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
FRAMEWORKS = ["rfgui", "slint", "iced", "gpui", "rune"]

# (scenario, n, variant); n 0 is the scenario's default.
STARTUP = [("min", 0, ""), ("medium", 0, ""), ("text-layout", 2000, "")]
IDLE = [("idle", 0, "")]
FRAMES = (
    [("list", n, v) for v in ("full", "virtual") for n in (1000, 10000)]
    + [("partial", 5000, ""), ("partial", 5000, "rows"), ("text-recolor", 500, "")]
    + [("anim", n, v) for v in ("", "opaque") for n in (1000, 10000)]
    + [("pages", 60, ""), ("table", 500, ""), ("feed", 200, ""), ("split", 60, "")]
)
# Variants only some frameworks have; elsewhere they are skipped, not failed.
ONLY = {("partial", "rows"): {"rfgui"}, ("anim", "opaque"): {"rfgui"}}
# Cases left out on purpose, with the reason the summary shows.
SKIP = {}

SUITES = {
    # name: (cases, seconds, warmup frames)
    "startup": (STARTUP, 0.3, 5),
    "idle": (IDLE, 30.0, 0),
    "frames": (FRAMES, 5.0, 120),
}
# Runs of each case.
REPEATS = 4

FIXED = [("empty", 0), ("redraw", 1), ("move", 1), ("redraw", 100), ("move", 100)]


def binary(framework):
    return HERE / f"{framework}-bench" / "target" / "release" / f"bench-{framework}"


def run_once(framework, scenario, n, variant, seconds, warmup, *, timed=None):
    with tempfile.NamedTemporaryFile(suffix=".json", delete=False) as out:
        out_path = out.name
    args = [str(binary(framework)), scenario]
    if n:
        args += ["--n", str(n)]
    if variant:
        args += ["--variant", variant]
    env = dict(os.environ, BENCH_OUT=out_path, BENCH_SECONDS=str(seconds), BENCH_WARMUP=str(warmup))
    if timed is not None:
        env["BENCH_PHASES"] = "1" if timed else "0"
        env.pop("BENCH_RA_REPORT", None)
        env.pop("RFGUI_PROFILE_PAINT", None)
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


def validate_fixed(record, timed):
    if record["status"] != "ok":
        return
    profile = record.get("profile")
    if not profile or profile["timed"] != timed:
        record.update(status="error", reason="rebuild rfgui-bench with --features fixed-cost")
        return
    if not record["frames"] or profile["frames"] != record["frames"] or profile["invalid_frames"]:
        record.update(status="invalid", reason="unexpected frame, build, submit or present count")
        return
    if timed:
        phases = profile["phases"]
        cpu = sum(p["cpu_mean_ms"] for p in phases.values())
        wall = sum(p["wall_mean_ms"] for p in phases.values())
        if (abs(cpu - record["cpu_ms_mean"]) > 0.001
                or abs(wall - record["wall_s"] * 1000 / record["frames"]) > 0.001 + 0.05 / record["frames"]):
            record.update(status="invalid", reason="phase totals disagree with tick intervals")


def run_fixed(out_dir, repeats):
    if (out_dir / "raw.jsonl").exists():
        sys.exit("use a fresh directory for each fixed suite")
    with open(out_dir / "raw.jsonl", "a") as raw:
        for variant, n in FIXED:
            for attempt in range(repeats):
                # Reverse the order on alternating pairs to reduce drift.
                for timed in ((False, True) if attempt % 2 == 0 else (True, False)):
                    record = run_once("rfgui", "fixed", n, variant, 5.0, 120, timed=timed)
                    record.update(suite="fixed", attempt=attempt, timed=timed)
                    validate_fixed(record, timed)
                    raw.write(json.dumps(record) + "\n")
                    raw.flush()
                    print(f"fixed {variant} n={n} timed={timed} #{attempt} {record['status']} "
                          f"{record.get('cpu_ms_p50', '')}", flush=True)
                    if record["status"] != "ok":
                        summarize(out_dir)
                        sys.exit(record.get("reason", record["status"]))
                    time.sleep(1.0)
    summarize(out_dir)


def run(args):
    out_dir = Path(args.out or HERE / "results" / time.strftime("%Y%m%d-%H%M%S"))
    out_dir.mkdir(parents=True, exist_ok=True)
    frameworks = [f for f in args.frameworks.split(",") if f]
    if args.compact:
        # Only RFGUI has a compact window.
        frameworks = [f for f in frameworks if f == "rfgui"]
        if not frameworks:
            sys.exit("--compact requires rfgui")
        os.environ["BENCH_FIXED_COMPACT"] = "1"
    if args.suite == "fixed":
        if "rfgui" not in frameworks or not binary("rfgui").exists():
            sys.exit("fixed requires rfgui-bench built with --features fixed-cost")
        return run_fixed(out_dir, args.repeat)
    missing = [f for f in frameworks if not binary(f).exists()]
    if missing:
        sys.exit(f"not built: {', '.join(missing)}")
    suites = list(SUITES) if args.suite == "all" else [args.suite]
    with open(out_dir / "raw.jsonl", "a") as raw:
        for suite in suites:
            cases, seconds, warmup = SUITES[suite]
            for scenario, n, variant in cases:
                for framework in frameworks:
                    if framework not in ONLY.get((scenario, variant), FRAMEWORKS):
                        continue
                    for attempt in range(args.repeat):
                        skipped = SKIP.get((framework, scenario, n, variant))
                        if skipped:
                            record = {"framework": framework, "scenario": scenario, "n": n,
                                      "variant": variant, "status": skipped}
                        else:
                            record = run_once(framework, scenario, n, variant, seconds, warmup)
                        record.update(suite=suite, attempt=attempt)
                        if args.compact:
                            record["compact"] = True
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


def fixed_summary(out, records):
    windows = {(p.get("compact", False), tuple(p.get("surface_px", ())))
               for r in records if r["status"] == "ok" for p in [r["profile"]]}
    if len(windows) > 1:
        out.append("**Fixed suite contains different window configurations. See raw.jsonl.**\n")
        return
    if windows:
        compact, size = windows.pop()
        if size:
            mode = "Compact, inactive" if compact else "Standard"
            out.append(f"{mode} window, {size[0]} × {size[1]} physical pixel surface.\n")
    totals, details = [], []
    for variant, n in FIXED:
        runs = [r for r in records if (r["variant"], r["n"]) == (variant, n)]
        if not runs:
            continue
        case = f"{variant} {n}"
        control = [r for r in runs if not r["timed"]]
        timed = [r for r in runs if r["timed"]]
        if any(r["status"] != "ok" for r in runs) or len(control) != len(timed):
            out.append(f"**{case}** has invalid or incomplete pairs. See raw.jsonl.\n")
            continue
        delta = statistics.median(t["cpu_ms_mean"] - c["cpu_ms_mean"] for c, t in zip(control, timed))
        totals.append([case, fmt(median(control, "cpu_ms_p50"), 3), fmt(median(control, "cpu_ms_mean"), 3),
                       fmt(median(timed, "cpu_ms_mean"), 3), fmt(delta, 3), fmt(median(control, "fps"), 1),
                       str(sum(r["profile"]["builds"] for r in runs)), str(sum(r["profile"]["presents"] for r in runs))])
        profiles = [r["profile"]["phases"] for r in timed]
        rows = []
        for phase in set().union(*profiles):
            values = [statistics.median(p.get(phase, {}).get(key, 0) for p in profiles)
                      for key in ("cpu_mean_ms", "cpu_p50_ms", "cpu_p95_ms", "wall_mean_ms")]
            thread = [p.get(phase, {}).get("thread_mean_ms", 0) for p in profiles]
            values.append(None if None in thread else statistics.median(thread))
            rows.append((phase, values))
        for phase, values in sorted(rows, key=lambda item: (-item[1][0], item[0])):
            details.append([case, phase] + [fmt(value, 4) for value in values])
    out.append("## P6.1 fixed costs (ms per tick)\n\n"
               "Control counts calls only. Delta is the median paired difference in mean CPU. "
               "Builds and presents are totals across both modes.\n\n" +
               table(["Case", "Control CPU p50", "Control CPU mean", "Timed CPU mean", "Delta",
                      "Control fps", "Builds", "Presents"], totals))
    out.append("## Exclusive intervals (ms per tick, timed runs)\n\n"
               "Process CPU includes the render thread. Wall includes waits. Only means within one run add up.\n\n" +
               table(["Case", "Phase", "CPU mean", "CPU p50", "CPU p95", "Wall mean", "Render thread CPU mean"], details))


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
        if any(r.get("compact") for r in records):
            out.append("Compact, inactive window showing the standard surface.\n")
        for title, key, digits in (
            ("CPU time per frame, p50 (ms)", "cpu_ms_p50", 2),
            ("CPU time per frame, p95 (ms)", "cpu_ms_p95", 2),
            ("Instructions per frame (millions)", "instructions_per_frame", 2),
            ("CPU time on performance cores (%)", "performance_core_percent", 0),
            ("Frame rate (fps)", "fps", 1),
            ("Late frames (%)", None, 1),
            ("Memory footprint (MB)", "footprint_mb", 1),
        ):
            def render(runs, key=key, digits=digits):
                if key is None:
                    late = [100.0 * r["late_frames"] / max(r["frames"], 1) for r in runs]
                    return fmt(statistics.median(late), digits)
                if key == "instructions_per_frame":
                    # Reports written before the harness counted them have none.
                    counted = [r[key] / 1e6 for r in runs if key in r]
                    return fmt(statistics.median(counted), digits) if counted else "–"
                if not all(key in r for r in runs):
                    return "–"
                return fmt(median(runs, key), digits)

            rows = [[label(c)] + [cell(c, f, render) for f in frameworks] for c in frames]
            out.append(f"## {title}\n\n" + table(["Case"] + frameworks, rows))

    fixed = [r for r in records if r["suite"] == "fixed"]
    if fixed:
        fixed_summary(out, fixed)

    noisy = [r for r in records if r.get("load_before", 0) > 4]
    if noisy:
        out.append(f"\n{len(noisy)} of {len(records)} runs started with a 1-minute load average above 4.\n")
    (out_dir / "summary.md").write_text("\n".join(out))
    print(f"wrote {out_dir / 'summary.md'}")


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("--suite", default="all", choices=["all", "fixed", *SUITES])
    parser.add_argument("--compact", action="store_true",
                        help="small, non-activating RFGUI window (fixed and frames suites)")
    parser.add_argument("--frameworks", default=",".join(FRAMEWORKS))
    runs = parser.add_mutually_exclusive_group()
    runs.add_argument("--repeat", type=int, default=REPEATS, help="runs of each case (default %(default)s)")
    runs.add_argument("--quick", dest="repeat", action="store_const", const=1, help="one run of each case")
    parser.add_argument("--out", help="result directory (default results/<timestamp>)")
    parser.add_argument("--summarize", metavar="DIR", help="only rebuild summary.md for an earlier run")
    args = parser.parse_args()
    if args.compact and args.suite not in ("fixed", "frames"):
        parser.error("--compact requires --suite fixed or frames")
    if args.summarize:
        summarize(args.summarize)
    else:
        run(args)


if __name__ == "__main__":
    main()
