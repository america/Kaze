// M21 受け入れテスト（設計書: 22_設計書/kaze-complete-selfhost-and-gc.md §4.4）
// Stage 1 以降の Kaze コンパイラが src/runtime.c と gcc/cc/clang を一切使わず、
// Kaze 製ランタイム (selfhost/runtime/runtime.kz) + as + ld のみで:
// 1. 全主要ランタイム機能（文字列・リスト・マップ・JSON・ファイルI/O・float・exec・args・env）を動作させること
// 2. 200,000 回反復 GC 負荷を 512 MB 制限下で完走し RSS 増加 < 16 MB であること
// 3. Stage 1 -> Stage 2 -> Stage 3 ブートストラップで Stage 2 == Stage 3 アセンブリ完全一致すること

use std::fs;
use std::os::unix::fs::symlink;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};

static COUNTER: AtomicUsize = AtomicUsize::new(0);

struct TempDir {
    path: PathBuf,
}

impl TempDir {
    fn new(prefix: &str) -> Self {
        let id = COUNTER.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "kaze_m21_test_{}_{}_{}",
            prefix,
            std::process::id(),
            id
        ));
        fs::create_dir_all(&dir).expect("failed to create temp dir");
        Self { path: dir }
    }

    fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

fn kaze_stage0() -> &'static str {
    env!("CARGO_BIN_EXE_kaze")
}

fn manifest_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

fn selfhost_main() -> PathBuf {
    manifest_dir().join("selfhost").join("main.kz")
}

fn runtime_kz_path() -> PathBuf {
    manifest_dir().join("selfhost").join("runtime").join("runtime.kz")
}

fn build_stage1(dir: &Path) -> PathBuf {
    let stage1 = dir.join("kaze_stage1");
    let out = Command::new(kaze_stage0())
        .arg(selfhost_main())
        .arg("-o")
        .arg(&stage1)
        .output()
        .expect("failed to run stage0 for stage1 build");
    assert!(
        out.status.success(),
        "stage0 failed to build stage1:\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    stage1
}

/// gcc / cc / clang を一切含まない隔離 PATH（as, ld および最小限のコアユーティリティのみ）を作成する。
fn make_no_gcc_bin_dir(dir: &Path) -> PathBuf {
    let bin_dir = dir.join("no_gcc_bin");
    fs::create_dir_all(&bin_dir).expect("mkdir no_gcc_bin");
    let allowed = [
        "as",
        "ld",
        "sh",
        "mktemp",
        "rm",
        "realpath",
        "test",
        "od",
        "cat",
        "echo",
        "true",
        "false",
        "pkg-config",
    ];
    for tool in allowed {
        for base in ["/usr/bin", "/bin"] {
            let candidate = Path::new(base).join(tool);
            if candidate.exists() {
                let dst = bin_dir.join(tool);
                if !dst.exists() {
                    symlink(&candidate, &dst).expect("symlink tool");
                }
                break;
            }
        }
    }
    assert!(!bin_dir.join("gcc").exists(), "gcc must not exist in isolated PATH");
    assert!(!bin_dir.join("cc").exists(), "cc must not exist in isolated PATH");
    assert!(!bin_dir.join("clang").exists(), "clang must not exist in isolated PATH");
    bin_dir
}

fn run_compiler_isolated(
    compiler: &Path,
    work_dir: &Path,
    no_gcc_bin: &Path,
    args: &[&str],
) -> std::process::Output {
    // work_dir には src/runtime.c が存在しないことを保証する。
    assert!(
        !work_dir.join("src").join("runtime.c").exists(),
        "work_dir must not contain src/runtime.c"
    );
    Command::new(compiler)
        .current_dir(work_dir)
        .env("PATH", no_gcc_bin)
        .env("KAZE_RUNTIME_KZ", runtime_kz_path())
        .env_remove("KAZE_RUNTIME_C")
        .args(args)
        .output()
        .expect("failed to execute compiler in isolated no-gcc environment")
}

fn parse_rss_line(stdout: &str, prefix: &str) -> i64 {
    for line in stdout.lines() {
        if let Some(rest) = line.strip_prefix(prefix) {
            for tok in rest.split_whitespace() {
                if let Ok(v) = tok.parse::<i64>() {
                    return v;
                }
            }
        }
    }
    panic!("missing '{}' in stdout:\n{}", prefix, stdout);
}

const RUNTIME_SMOKE_SRC: &str = r#"
main() {
    // 文字列操作・変換
    s = trim("  hello-kaze  ")
    if len(s) != 10 or not starts_with(s, "hello") or not ends_with(s, "kaze") {
        eprint("str check failed")
        exit(1)
    }
    s2 = replace(s, "kaze", "m21")
    if s2 != "hello-m21" or char_at(s2, 6) != "m" or substr(s2, 6, 3) != "m21" {
        eprint("str ops failed: " + s2)
        exit(1)
    }
    parts = split("a,b,c", ",")
    if len(parts) != 3 or parts[1] != "b" {
        eprint("split failed")
        exit(1)
    }

    // リスト・マップ・range
    nums: [int] = []
    for i in range(1, 5) {
        push(nums, i * 10)
    }
    last = pop(nums)
    if last != 40 or len(nums) != 3 or nums[2] != 30 {
        eprint("list failed")
        exit(1)
    }
    m: map[str, str] = {}
    m["lang"] = "kaze"
    m["stage"] = to_str(21)
    if not has(m, "lang") or m["lang"] != "kaze" or len(m) != 2 {
        eprint("map failed")
        exit(1)
    }
    ks = keys(m)
    if len(ks) != 2 {
        eprint("map keys failed")
        exit(1)
    }

    // JSON
    enc = json_encode_map(m)
    if not json_has(enc, "lang") or json_get(enc, "lang") != "kaze" or json_get(enc, "stage") != "21" {
        eprint("json failed: " + enc)
        exit(1)
    }
    jarr = json_array("[10, 20, 30]")
    if len(jarr) != 3 or jarr[1] != "20" {
        eprint("json_array failed")
        exit(1)
    }

    // float・int 変換
    f = to_float("3.5") + to_float(2)
    if to_int(f) != 5 or to_int("42") != 42 {
        eprint("float/int conv failed")
        exit(1)
    }

    // ファイル I/O・env・args・exec
    a = args()
    if len(a) < 2 {
        eprint("args failed")
        exit(1)
    }
    fpath = a[1]
    write_file(fpath, "line1\nline2\n")
    if not file_exists(fpath) or read_file(fpath) != "line1\nline2\n" {
        eprint("file io failed")
        exit(1)
    }
    ls = read_lines(fpath)
    if len(ls) != 2 or ls[1] != "line2" {
        eprint("read_lines failed")
        exit(1)
    }
    if env("M21_TEST_ENV") != "ok-env" {
        eprint("env failed")
        exit(1)
    }
    ex = trim(exec("echo m21-exec"))
    if ex != "m21-exec" or exec_code("true") != 0 {
        eprint("exec failed: " + ex)
        exit(1)
    }
    print("M21_SMOKE_OK")
}
"#;

const GC_LOOP_SRC: &str = r#"
read_vm_rss() str {
    txt = read_file("/proc/self/status")
    lines = split(txt, "\n")
    for line in lines {
        if starts_with(line, "VmRSS:") {
            return trim(line)
        }
    }
    return "VmRSS: 0 kB"
}

main() {
    pad = "abcdefghijklmnopqrstuvwxyz0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789"
    pad2 = pad + pad + pad + pad
    i = 0
    acc = 0
    while i < 200000 {
        s1 = pad2 + ":" + to_str(i)
        s2 = replace(s1, "abc", "XYZ")
        ch = char_at(s2, 3)
        sub = substr(s2, 0, 128)
        xs: [str] = []
        push(xs, s1)
        push(xs, sub)
        m: map[str, str] = {}
        m["a"] = s2
        m["b"] = ch
        acc = acc + len(m["a"]) + len(xs)
        if i == 19999 {
            print("WARMUP " + read_vm_rss())
        }
        i = i + 1
    }
    print("FINAL " + read_vm_rss())
    print("ACC " + to_str(acc))
}
"#;

#[test]
fn m21_stage1_builds_and_runs_without_gcc_and_runtime_c() {
    let dir = TempDir::new("smoke_no_gcc");
    let stage1 = build_stage1(dir.path());
    let no_gcc_bin = make_no_gcc_bin_dir(dir.path());
    let work_dir = dir.path().join("work");
    fs::create_dir_all(&work_dir).unwrap();

    let src = work_dir.join("smoke.kz");
    let bin = work_dir.join("smoke_bin");
    let io_file = work_dir.join("io_test.txt");
    fs::write(&src, RUNTIME_SMOKE_SRC).unwrap();

    let build = run_compiler_isolated(
        &stage1,
        &work_dir,
        &no_gcc_bin,
        &[src.to_str().unwrap(), "-o", bin.to_str().unwrap()],
    );
    assert!(
        build.status.success(),
        "stage1 failed without gcc/runtime.c:\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&build.stdout),
        String::from_utf8_lossy(&build.stderr)
    );

    let run = Command::new(&bin)
        .env("PATH", &no_gcc_bin)
        .env("M21_TEST_ENV", "ok-env")
        .arg(&io_file)
        .output()
        .expect("run smoke_bin");
    let stdout = String::from_utf8_lossy(&run.stdout);
    let stderr = String::from_utf8_lossy(&run.stderr);
    assert!(
        run.status.success(),
        "smoke_bin failed (exit {:?}):\nstdout:\n{}\nstderr:\n{}",
        run.status.code(),
        stdout,
        stderr
    );
    assert_eq!(stdout.trim(), "M21_SMOKE_OK");
}

#[test]
fn m21_kaze_runtime_gc_rss_bounded_without_gcc() {
    let dir = TempDir::new("gc_no_gcc");
    let stage1 = build_stage1(dir.path());
    let no_gcc_bin = make_no_gcc_bin_dir(dir.path());
    let work_dir = dir.path().join("work");
    fs::create_dir_all(&work_dir).unwrap();

    let src = work_dir.join("gc_loop.kz");
    let bin = work_dir.join("gc_loop_bin");
    fs::write(&src, GC_LOOP_SRC).unwrap();

    let build = run_compiler_isolated(
        &stage1,
        &work_dir,
        &no_gcc_bin,
        &[src.to_str().unwrap(), "-o", bin.to_str().unwrap()],
    );
    assert!(
        build.status.success(),
        "stage1 failed to build gc_loop without gcc/runtime.c:\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&build.stdout),
        String::from_utf8_lossy(&build.stderr)
    );

    let vmem_limit_kb: u64 = 512 * 1024;
    let max_rss_growth_kb: i64 = 16 * 1024;
    let run = Command::new("sh")
        .arg("-c")
        .arg(format!("ulimit -v {}; exec \"$0\"", vmem_limit_kb))
        .arg(&bin)
        .output()
        .expect("run gc_loop_bin");
    let stdout = String::from_utf8_lossy(&run.stdout);
    let stderr = String::from_utf8_lossy(&run.stderr);
    assert!(
        run.status.success(),
        "gc_loop_bin failed under 512MB vmem limit (exit {:?})\nstdout:\n{}\nstderr:\n{}",
        run.status.code(),
        stdout,
        stderr
    );
    let warmup_kb = parse_rss_line(&stdout, "WARMUP VmRSS:");
    let final_kb = parse_rss_line(&stdout, "FINAL VmRSS:");
    let growth_kb = final_kb - warmup_kb;
    assert!(
        growth_kb < max_rss_growth_kb,
        "Kaze runtime GC RSS grew too much: warmup={} kB, final={} kB, growth={} kB (limit < {} kB)",
        warmup_kb,
        final_kb,
        growth_kb,
        max_rss_growth_kb
    );
}

#[test]
fn m21_bootstrap_fixed_point_without_gcc_and_runtime_c() {
    let dir = TempDir::new("bootstrap_no_gcc");
    let stage1 = build_stage1(dir.path());
    let no_gcc_bin = make_no_gcc_bin_dir(dir.path());
    let work_dir = dir.path().join("work");
    fs::create_dir_all(&work_dir).unwrap();

    let entry = selfhost_main();
    let stage2 = work_dir.join("kaze_stage2");
    let stage3 = work_dir.join("kaze_stage3");

    // Stage 1 -> Stage 2（gcc・runtime.c 不在）
    let b2 = run_compiler_isolated(
        &stage1,
        &work_dir,
        &no_gcc_bin,
        &[entry.to_str().unwrap(), "-o", stage2.to_str().unwrap()],
    );
    assert!(
        b2.status.success(),
        "stage1 -> stage2 failed without gcc/runtime.c:\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&b2.stdout),
        String::from_utf8_lossy(&b2.stderr)
    );

    // Stage 2 -> Stage 3（gcc・runtime.c 不在）
    let b3 = run_compiler_isolated(
        &stage2,
        &work_dir,
        &no_gcc_bin,
        &[entry.to_str().unwrap(), "-o", stage3.to_str().unwrap()],
    );
    assert!(
        b3.status.success(),
        "stage2 -> stage3 failed without gcc/runtime.c:\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&b3.stdout),
        String::from_utf8_lossy(&b3.stderr)
    );

    // Stage 2 と Stage 3 の --emit-asm 出力がバイト完全一致すること（固定点）
    let asm2 = run_compiler_isolated(
        &stage2,
        &work_dir,
        &no_gcc_bin,
        &[entry.to_str().unwrap(), "--emit-asm"],
    );
    assert!(
        asm2.status.success(),
        "stage2 --emit-asm failed:\n{}",
        String::from_utf8_lossy(&asm2.stderr)
    );
    let asm3 = run_compiler_isolated(
        &stage3,
        &work_dir,
        &no_gcc_bin,
        &[entry.to_str().unwrap(), "--emit-asm"],
    );
    assert!(
        asm3.status.success(),
        "stage3 --emit-asm failed:\n{}",
        String::from_utf8_lossy(&asm3.stderr)
    );
    assert_eq!(
        asm2.stdout, asm3.stdout,
        "fixed point mismatch between stage2 and stage3 --emit-asm output"
    );
}
