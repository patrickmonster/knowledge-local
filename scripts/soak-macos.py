#!/usr/bin/env python3
"""합성 엔진 부하의 자원 사용량과 완료 상태를 기록한다."""

import argparse
import csv
import json
import math
import os
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile
import time


ROOT = Path(__file__).resolve().parents[1]
MIB = 1024 * 1024
DISK_CEILING = 1792 * MIB


def parse_args():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--files", type=int, default=10_000)
    parser.add_argument("--duration", type=int, default=600)
    parser.add_argument("--incremental-seconds", type=int, default=30)
    parser.add_argument("--pause-ms", type=int, default=25)
    parser.add_argument("--sample-seconds", type=float, default=2)
    parser.add_argument("--output", type=Path)
    parser.add_argument("--binary", type=Path)
    args = parser.parse_args()
    if (
        not (4 <= args.files <= 10_000 and 1 <= args.duration <= 3_600)
        or not (1 <= args.incremental_seconds <= 600 and 0 <= args.pause_ms <= 1_000)
        or not math.isfinite(args.sample_seconds)
        or not (0.25 <= args.sample_seconds <= 15)
    ):
        parser.error("부하 설정이 허용 범위를 벗어났습니다")
    return args


def release_binary(override):
    if override:
        return override.resolve(strict=True)
    cargo = shutil.which("cargo") or str(Path.home() / ".cargo" / "bin" / "cargo")
    command = [
        cargo, "build", "--locked", "--release", "-p", "knowledge-engine",
        "--example", "soak", "--message-format=json-render-diagnostics",
    ]
    binary = None
    with subprocess.Popen(command, cwd=ROOT, stdout=subprocess.PIPE, text=True) as build:
        for line in build.stdout:
            message = json.loads(line)
            if message.get("reason") == "compiler-message":
                print(message["message"].get("rendered") or "", file=sys.stderr, end="")
            if message.get("reason") == "compiler-artifact" and message["target"]["name"] == "soak":
                binary = message["executable"]
        status = build.wait()
    if status or binary is None:
        raise RuntimeError("Rust 릴리스 부하 프로그램을 빌드하지 못했습니다")
    return Path(binary)


def command(*args):
    return subprocess.check_output(args, text=True).strip()


def filesizes(workspace):
    files = [workspace / "db" / ("engine.sqlite3" + suffix) for suffix in ("", "-wal", "-shm")]
    sizes = []
    for path in files:
        try:
            sizes.append(path.stat().st_size)
        except FileNotFoundError:
            sizes.append(0)
    return sizes


def disk_allocated(workspace):
    return int(command("/usr/bin/du", "-sk", str(workspace)).split()[0]) * 1024


def cpu_seconds(field):
    clock = field.replace("-", ":").split(":")
    return sum(float(value) * 60**power for power, value in enumerate(reversed(clock)))


def sample_process(pid):
    ps = subprocess.run(
        ["/bin/ps", "-p", str(pid), "-o", "rss=", "-o", "time="],
        capture_output=True, text=True, check=False,
    )
    parts = ps.stdout.split()
    return (int(parts[0]) * 1024, cpu_seconds(parts[1])) if len(parts) == 2 else None


def measure(args, binary, output, workspace):
    fieldnames = [
        "elapsed_seconds", "rss_bytes", "cpu_seconds", "database_bytes",
        "wal_bytes", "shared_memory_bytes", "workspace_allocated_bytes",
    ]
    with (
        (output / "events.jsonl").open("w", encoding="utf-8") as events,
        (output / "errors.log").open("w", encoding="utf-8") as errors,
        (output / "resources.csv").open("w", encoding="utf-8", newline="") as samples,
    ):
        writer = csv.writer(samples)
        writer.writerow(fieldnames)
        launch = time.monotonic()
        process = subprocess.Popen([
            str(binary), str(workspace), str(args.files), str(args.duration),
            str(args.incremental_seconds), str(args.pause_ms),
        ], stdout=events, stderr=errors)
        rss_samples = []
        disk_peak = 0
        allocated_peak = 0
        next_disk = 0
        try:
            while True:
                waited, status, usage = os.wait4(process.pid, os.WNOHANG)
                if waited:
                    process.returncode = os.waitstatus_to_exitcode(status)
                    wall = time.monotonic() - launch
                    break
                elapsed = time.monotonic() - launch
                sizes = filesizes(workspace)
                disk_peak = max(disk_peak, sum(sizes))
                allocated = 0
                if elapsed >= next_disk and workspace.is_dir():
                    allocated = disk_allocated(workspace)
                    allocated_peak = max(allocated_peak, allocated)
                    next_disk = elapsed + 30
                if max(disk_peak, allocated_peak) > DISK_CEILING:
                    raise RuntimeError("임시 디스크 사용량이 제한을 초과했습니다")
                sample = sample_process(process.pid)
                if sample:
                    rss, cpu = sample
                    rss_samples.append(rss)
                    writer.writerow([f"{elapsed:.3f}", rss, f"{cpu:.3f}", *sizes, allocated or ""])
                    samples.flush()
                if elapsed > args.duration + 900:
                    raise RuntimeError("전체 실측 제한 시간을 초과했습니다")
                time.sleep(args.sample_seconds)
        finally:
            if process.returncode is None:
                process.kill()
                if process.returncode is None:
                    _, status, _ = os.wait4(process.pid, 0)
                    process.returncode = os.waitstatus_to_exitcode(status)

    if process.returncode != 0:
        raise RuntimeError(f"엔진 부하가 종료 코드 {process.returncode}로 실패했습니다 ({output / 'errors.log'})")
    final_allocated = disk_allocated(workspace)
    allocated_peak = max(allocated_peak, final_allocated)
    if allocated_peak > DISK_CEILING:
        raise RuntimeError("최종 임시 디스크 사용량이 제한을 초과했습니다")
    events = [
        json.loads(line)
        for line in (output / "events.jsonl").read_text(encoding="utf-8").splitlines()
    ]
    baseline = next(event for event in events if event["event"] == "baseline")
    complete = next(event for event in events if event["event"] == "complete")
    if complete["steady_wall_ms"] < 1000 * args.duration:
        raise RuntimeError("지속 부하가 목표 시간에 도달하지 못했습니다")
    cpu = usage.ru_utime + usage.ru_stime
    sorted_rss = sorted(rss_samples)
    return {
        "host": {
            "os": command("/usr/bin/sw_vers", "-productVersion"),
            "model": command("/usr/sbin/sysctl", "-n", "hw.model"),
            "architecture": command("/usr/bin/uname", "-m"),
            "memory_bytes": int(command("/usr/sbin/sysctl", "-n", "hw.memsize")),
            "logical_cpus": int(command("/usr/sbin/sysctl", "-n", "hw.ncpu")),
        },
        "parameters": {
            "files": args.files, "duration_seconds": args.duration,
            "incremental_seconds": args.incremental_seconds, "pause_ms": args.pause_ms,
            "sample_seconds": args.sample_seconds,
        },
        "resources": {
            "wall_seconds": round(wall, 3),
            "user_cpu_seconds": round(usage.ru_utime, 3),
            "system_cpu_seconds": round(usage.ru_stime, 3),
            "mean_single_core_percent": round(100 * cpu / wall, 2),
            "max_rss_bytes": usage.ru_maxrss,
            "rss_samples": len(rss_samples),
            "median_sampled_rss_bytes": sorted_rss[len(sorted_rss) // 2] if sorted_rss else 0,
            "final_database_bytes": filesizes(workspace)[0],
            "max_sampled_sqlite_bytes": disk_peak,
            "max_sampled_workspace_allocated_bytes": allocated_peak,
        },
        "baseline": baseline,
        "results": complete,
    }


def main():
    if sys.platform != "darwin":
        raise SystemExit("이 자원 샘플러는 macOS에서 실행합니다")
    args = parse_args()
    output = args.output.resolve() if args.output else Path(tempfile.mkdtemp(prefix="knowledge-soak-results-"))
    if args.output:
        output.mkdir(parents=True)
    print(f"측정 결과 폴더 {output}", flush=True)
    binary = release_binary(args.binary)
    with tempfile.TemporaryDirectory(prefix="knowledge-soak-work-") as scratch:
        report = measure(args, binary, output, Path(scratch) / "work")
    report_text = json.dumps(report, indent=2, ensure_ascii=False)
    (output / "summary.json").write_text(report_text + "\n", encoding="utf-8")
    print(report_text)


if __name__ == "__main__":
    main()
