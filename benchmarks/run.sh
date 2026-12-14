#!/usr/bin/env bash
set -euo pipefail

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
cd "$ROOT"

KAZE_BIN="${KAZE_BIN:-$ROOT/target/debug/kaze}"
if [ ! -x "$KAZE_BIN" ]; then
    cargo build --offline
fi

TMP="$(mktemp -d /tmp/kaze_bench_XXXXXX)"
trap 'rm -rf "$TMP"' EXIT

python3 - "$ROOT" "$KAZE_BIN" "$TMP" <<'EOF'
import os, statistics, subprocess, sys, time

root, kaze_bin, tmp = sys.argv[1], sys.argv[2], sys.argv[3]

def run_cmd(cmd, cwd=root):
    t0 = time.perf_counter()
    r = subprocess.run(cmd, cwd=cwd, capture_output=True, text=True)
    dt = time.perf_counter() - t0
    if r.returncode != 0:
        raise RuntimeError(f"Command failed: {cmd}\nstdout:\n{r.stdout}\nstderr:\n{r.stderr}")
    return dt, r.stdout.strip()

def measure(cmd, expected=None, runs=3):
    times = []
    out = None
    for _ in range(runs):
        dt, stdout = run_cmd(cmd)
        if expected is not None and stdout != expected:
            raise AssertionError(f"Output mismatch for {cmd}: got {stdout!r}, expected {expected!r}")
        out = stdout
        times.append(dt)
    return statistics.median(times), out

# Print environment info
cpu = "unknown"
try:
    with open("/proc/cpuinfo") as f:
        for line in f:
            if line.startswith("model name"):
                cpu = line.split(":", 1)[1].strip()
                break
except OSError:
    pass
gcc_ver = subprocess.check_output(["gcc", "--version"], text=True).splitlines()[0]
py_ver = subprocess.check_output(["python3", "--version"], text=True).strip()
print(f"CPU: {cpu}")
print(f"GCC: {gcc_ver}")
print(f"Python: {py_ver}")
print()

cases = [
    ("fib", "fib(38) 再帰"),
    ("lcg", "50M 回整数ループ (LCG)"),
    ("sieve", "素数篩 (N=1,000,000)"),
]

print("| ベンチマーク | Kaze (C出力 -O2) | Kaze (asm -O0) | C (gcc -O3) | Python 3 | 出力一致 |")
print("|---|---:|---:|---:|---:|---|")

for name, label in cases:
    kz = os.path.join(root, "benchmarks", f"{name}.kz")
    c_src = os.path.join(root, "benchmarks", f"{name}.c")
    py_src = os.path.join(root, "benchmarks", f"{name}.py")

    bin_kz_o2 = os.path.join(tmp, f"{name}_kz_o2")
    bin_kz_o0 = os.path.join(tmp, f"{name}_kz_o0")
    bin_c = os.path.join(tmp, f"{name}_c")

    run_cmd([kaze_bin, kz, "-o", bin_kz_o2])
    run_cmd([kaze_bin, kz, "-O0", "-o", bin_kz_o0])
    run_cmd(["gcc", "-O3", c_src, "-o", bin_c])

    t_c, expected = measure([bin_c])
    t_kz_o2, _ = measure([bin_kz_o2], expected=expected)
    t_kz_o0, _ = measure([bin_kz_o0], expected=expected)
    t_py, _ = measure(["python3", py_src], expected=expected)

    print(f"| {label} | {t_kz_o2*1000:.1f} ms | {t_kz_o0*1000:.1f} ms | {t_c*1000:.1f} ms | {t_py*1000:.1f} ms | `{expected}` |")

print()
print("### セルフホスト・hibiki ビルド時間（単発計測）")
stage1 = os.path.join(tmp, "kaze1")
stage2 = os.path.join(tmp, "kaze2")
t_s1, _ = run_cmd([kaze_bin, "selfhost/main.kz", "-o", stage1])
t_s2, _ = run_cmd([stage1, "selfhost/main.kz", "-o", stage2])
t_hibiki, _ = run_cmd(["sh", "hibiki/build.sh"])
print(f"- Stage 0 (Rust) → Stage 1 (`selfhost/main.kz`): {t_s1:.2f} s")
print(f"- Stage 1 (Kaze) → Stage 2 (`selfhost/main.kz`): {t_s2:.2f} s")
print(f"- `hibiki/build.sh`（Stage 1 生成 + `hibiki` 全ビルド）: {t_hibiki:.2f} s")
EOF
