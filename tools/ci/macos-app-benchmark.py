#!/usr/bin/env python3
"""Temporary hosted CI benchmark of the stock macOS native app-test step."""

import argparse
import importlib.util
import json
import os
from pathlib import Path
import platform
import subprocess
import threading
import time


ROOT = Path(__file__).resolve().parents[2]


def native_app_plan(jobs):
    spec = importlib.util.spec_from_file_location("check_plan", ROOT / "tools/ci/check-plan.py")
    checks = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(checks)
    checks.MACOS_APP_TEST_THREADS = jobs
    plan = checks.plan(tier="native", host="macos", app_tests=True)
    index = next(i for i, step in enumerate(plan) if step["name"] == "macos-app-tests")
    app = plan[index]
    if list(app["argv"][-2:]) != ["--test-threads", str(jobs)]:
        raise ValueError("Mac app step has an unexpected libtest thread argument")
    return checks, plan[:index], app


def capture(*argv):
    return subprocess.check_output(argv, cwd=ROOT, text=True, timeout=5).strip()


def sample_descendant_rss(root_pid):
    children = {}
    for line in capture("/bin/ps", "-axo", "pid=,ppid=,rss=").splitlines():
        pid, parent, kib = map(int, line.split())
        children.setdefault(parent, []).append((pid, kib))
    pending = [root_pid]
    total = 0
    while pending:
        for pid, kib in children.get(pending.pop(), ()):
            total += kib
            pending.append(pid)
    return total


def measure(checks, app, output, machine):
    timings = output / "scenario-timings"
    timings.mkdir()
    os.environ["IPTV_RS_TEST_TIMINGS"] = str(timings)
    finished = threading.Event()
    samples = []

    def poll_memory():
        while not finished.is_set():
            try:
                samples.append(sample_descendant_rss(os.getpid()))
            except (OSError, ValueError, subprocess.SubprocessError) as error:
                print(f"RSS sample unavailable: {type(error).__name__}", flush=True)
            finished.wait(1)

    sampler = threading.Thread(target=poll_memory, daemon=True)
    started = time.perf_counter()
    sampler.start()
    try:
        status = checks.run([app], failure_summary=output / "failures.json")
    finally:
        elapsed = time.perf_counter() - started
        finished.set()
        sampler.join(timeout=6)
    scenario_times = [
        (int(file.read_text(encoding="utf-8").strip()), file.stem)
        for file in timings.glob("*.txt")
    ]
    result = {
        **machine,
        "argv": list(app["argv"]),
        "app_step_wall_seconds": round(elapsed, 3),
        "exit_code": status,
        "automation_retries": 0,
        "scenario_timings": len(scenario_times),
        "longest_scenario": dict(zip(("milliseconds", "name"), max(scenario_times))) if scenario_times else None,
        "peak_summed_descendant_rss_kib": max(samples, default=None),
        "rss_samples": len(samples),
    }
    (output / "result.json").write_text(json.dumps(result, indent=2) + "\n", encoding="utf-8")
    print("Benchmark result:", json.dumps(result), flush=True)
    return status


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("phase", choices=("prepare", "measure", "list"))
    args = parser.parse_args()
    jobs = int(os.environ["IPTV_RS_TEST_JOBS"])
    if jobs not in (6, 9, 12):
        parser.error("Benchmark settings are 6, 9, and 12 jobs")
    checks, prepare, app = native_app_plan(jobs)
    if args.phase == "list":
        print(json.dumps([*prepare, app], indent=2))
        return 0

    base = os.environ["BENCHMARK_BASE"]
    subprocess.run(
        ("git", "diff", "--exit-code", base, "HEAD", "--", ".",
         ":(exclude).github/workflows/ci.yml", ":(exclude)tools/ci/macos-app-benchmark.py"),
        cwd=ROOT, check=True,
    )
    output = Path(os.environ["RUNNER_TEMP"]) / "patina-app-benchmark"
    output.mkdir(exist_ok=True)
    machine = {
        "base": base,
        "benchmark_head": capture("git", "rev-parse", "HEAD"),
        "jobs": jobs,
        "repeat": int(os.environ["BENCHMARK_REPEAT"]),
        "run_attempt": int(os.environ["GITHUB_RUN_ATTEMPT"]),
        "architecture": platform.machine(),
        "os_version": platform.mac_ver()[0],
        "image_version": os.environ.get("ImageVersion"),
        "logical_cpus": int(capture("/usr/sbin/sysctl", "-n", "hw.logicalcpu")),
        "memory_bytes": int(capture("/usr/sbin/sysctl", "-n", "hw.memsize")),
    }
    (output / "machine.json").write_text(json.dumps(machine, indent=2) + "\n", encoding="utf-8")
    if args.phase == "prepare":
        return checks.run(prepare, failure_summary=output / "failures.json")
    return measure(checks, app, output, machine)


if __name__ == "__main__":
    raise SystemExit(main())
