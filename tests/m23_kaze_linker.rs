// M23 受け入れテスト（設計書: 22_設計書/kaze-complete-selfhost-and-gc.md §6.4）
// Stage 1 以降の Kaze コンパイラが gcc / cc / clang / as / ld / lld および src/runtime.c を
// 一切使わず、完全独立（Kaze 製コンパイラ + ランタイム + アセンブラ + ELF64 リンカ）のみで:
// 1. 整数・浮動小数点・文字列・コレクション・JSON・I/O・args・env・exec・-lm FFI を動作させ、
//    出力バイナリが readelf -h -l -d で正当な ELF64 EXEC x86-64 であること
// 2. 200,000 回反復 GC 負荷を 512 MB 制限下で完走し RSS 増加 < 16 MB であること
// 3. Stage 1 -> Stage 2 -> Stage 3 ブートストラップで Stage 2 == Stage 3 の ELF 実行ファイル自体がバイト完全一致すること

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
            "kaze_m23_test_{}_{}_{}",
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

/// gcc / cc / clang / as / ld / lld を一切含まない完全隔離 PATH を作成する。
fn make_no_toolchain_bin_dir(dir: &Path) -> PathBuf {
    let bin_dir = dir.join("no_toolchain_bin");
    fs::create_dir_all(&bin_dir).expect("mkdir no_toolchain_bin");
    let allowed = [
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
    for forbidden in ["gcc", "cc", "clang", "as", "ld", "lld", "ld.lld", "ld.bfd", "ld.gold"] {
        assert!(
            !bin_dir.join(forbidden).exists(),
            "{} must not exist in isolated PATH",
            forbidden
        );
    }
    bin_dir
}

fn run_compiler_isolated(
    compiler: &Path,
    work_dir: &Path,
    no_tc_bin: &Path,
    args: &[&str],
) -> std::process::Output {
    assert!(
        !work_dir.join("src").join("runtime.c").exists(),
        "work_dir must not contain src/runtime.c"
    );
    Command::new(compiler)
        .current_dir(work_dir)
        .env("PATH", no_tc_bin)
        .env("KAZE_RUNTIME_KZ", runtime_kz_path())
        .env_remove("KAZE_RUNTIME_C")
        .args(args)
        .output()
        .expect("failed to execute compiler in isolated toolchain-free environment")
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

const LINK_SMOKE_SRC: &str = r#"
extern "sin" c_sin(x: float) float

g_val: int = 0

main() {
    g_val = (10 + 7) * 3 - 4
    if g_val != 47 {
        eprint("global/arith failed: " + to_str(g_val))
        exit(1)
    }

    // -lm 経由の FFI 動的リンク検証
    sv = c_sin(0.0)
    if to_int(sv * 1000.0) != 0 {
        eprint("sin(0) failed")
        exit(1)
    }

    // 文字列・コレクション・JSON
    s = replace(trim("  hello-link  "), "link", "m23")
    if s != "hello-m23" or char_at(s, 6) != "m" or substr(s, 0, 5) != "hello" {
        eprint("str failed: " + s)
        exit(1)
    }
    xs: [int] = []
    for i in range(1, 5) {
        push(xs, i * 10)
    }
    if len(xs) != 4 or xs[3] != 40 {
        eprint("list failed")
        exit(1)
    }
    m: map[str, str] = {}
    m["stage"] = "m23"
    enc = json_encode_map(m)
    if json_get(enc, "stage") != "m23" {
        eprint("json failed: " + enc)
        exit(1)
    }

    // args・env・ファイル I/O・exec（__libc_start_main 初期化検証）
    a = args()
    if len(a) < 2 {
        eprint("args failed")
        exit(1)
    }
    fpath = a[1]
    write_file(fpath, "m23-io\n")
    if read_file(fpath) != "m23-io\n" {
        eprint("file io failed")
        exit(1)
    }
    if env("M23_TEST_ENV") != "complete-selfhost" {
        eprint("env failed")
        exit(1)
    }
    ex = trim(exec("echo m23-exec"))
    if ex != "m23-exec" {
        eprint("exec failed: " + ex)
        exit(1)
    }
    print("M23_LINK_OK")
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
fn m23_stage1_links_and_runs_without_ld_as_gcc() {
    let dir = TempDir::new("smoke_no_tc");
    let stage1 = build_stage1(dir.path());
    let no_tc_bin = make_no_toolchain_bin_dir(dir.path());
    let work_dir = dir.path().join("work");
    fs::create_dir_all(&work_dir).unwrap();

    let src = work_dir.join("smoke.kz");
    let bin = work_dir.join("smoke_bin");
    let io_file = work_dir.join("io.txt");
    fs::write(&src, LINK_SMOKE_SRC).unwrap();

    let build = run_compiler_isolated(
        &stage1,
        &work_dir,
        &no_tc_bin,
        &[src.to_str().unwrap(), "-l", "m", "-o", bin.to_str().unwrap()],
    );
    assert!(
        build.status.success(),
        "stage1 failed without ld/as/gcc/runtime.c:\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&build.stdout),
        String::from_utf8_lossy(&build.stderr)
    );

    // readelf で ELF64 EXEC X86-64 の妥当性を検証
    let re = Command::new("readelf")
        .args(["-h", "-l", "-d", bin.to_str().unwrap()])
        .output()
        .expect("run readelf");
    let re_out = String::from_utf8_lossy(&re.stdout);
    assert!(
        re.status.success(),
        "readelf failed:\n{}",
        String::from_utf8_lossy(&re.stderr)
    );
    assert!(re_out.contains("ELF64"), "readelf missing ELF64:\n{}", re_out);
    assert!(re_out.contains("EXEC"), "readelf missing EXEC:\n{}", re_out);
    assert!(
        re_out.contains("X86-64") || re_out.contains("x86-64"),
        "readelf missing X86-64:\n{}",
        re_out
    );

    let run = Command::new(&bin)
        .env("PATH", &no_tc_bin)
        .env("M23_TEST_ENV", "complete-selfhost")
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
    assert_eq!(stdout.trim(), "M23_LINK_OK");
}

#[test]
fn m23_kaze_linked_binary_gc_rss_bounded() {
    let dir = TempDir::new("gc_no_tc");
    let stage1 = build_stage1(dir.path());
    let no_tc_bin = make_no_toolchain_bin_dir(dir.path());
    let work_dir = dir.path().join("work");
    fs::create_dir_all(&work_dir).unwrap();

    let src = work_dir.join("gc_loop.kz");
    let bin = work_dir.join("gc_loop_bin");
    fs::write(&src, GC_LOOP_SRC).unwrap();

    let build = run_compiler_isolated(
        &stage1,
        &work_dir,
        &no_tc_bin,
        &[src.to_str().unwrap(), "-o", bin.to_str().unwrap()],
    );
    assert!(
        build.status.success(),
        "stage1 failed to build gc_loop without toolchain:\nstdout:\n{}\nstderr:\n{}",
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
        "M23 GC RSS grew too much: warmup={} kB, final={} kB, growth={} kB (limit < {} kB)",
        warmup_kb,
        final_kb,
        growth_kb,
        max_rss_growth_kb
    );
}

#[test]
fn m23_complete_selfhost_fixed_point_without_toolchain() {
    let dir = TempDir::new("bootstrap_no_tc");
    let stage1 = build_stage1(dir.path());
    let no_tc_bin = make_no_toolchain_bin_dir(dir.path());
    let work_dir = dir.path().join("work");
    fs::create_dir_all(&work_dir).unwrap();

    let entry = selfhost_main();
    let stage2 = work_dir.join("kaze_stage2");
    let stage3 = work_dir.join("kaze_stage3");

    // Stage 1 -> Stage 2（gcc・cc・clang・as・ld・lld・runtime.c すべて不在）
    let b2 = run_compiler_isolated(
        &stage1,
        &work_dir,
        &no_tc_bin,
        &[entry.to_str().unwrap(), "-o", stage2.to_str().unwrap()],
    );
    assert!(
        b2.status.success(),
        "stage1 -> stage2 failed without toolchain:\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&b2.stdout),
        String::from_utf8_lossy(&b2.stderr)
    );

    // Stage 2 -> Stage 3（完全ツールチェーン不在環境で自己コンパイル）
    let b3 = run_compiler_isolated(
        &stage2,
        &work_dir,
        &no_tc_bin,
        &[entry.to_str().unwrap(), "-o", stage3.to_str().unwrap()],
    );
    assert!(
        b3.status.success(),
        "stage2 -> stage3 failed without toolchain:\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&b3.stdout),
        String::from_utf8_lossy(&b3.stderr)
    );

    // Stage 2 と Stage 3 の ELF 実行ファイル自体がバイト完全一致すること（完全セルフホスト固定点）
    let elf2 = fs::read(&stage2).expect("read kaze_stage2 ELF");
    let elf3 = fs::read(&stage3).expect("read kaze_stage3 ELF");
    assert!(
        elf2.len() >= 64 && &elf2[0..4] == b"\x7fELF",
        "stage2 is not valid ELF"
    );
    assert_eq!(
        elf2, elf3,
        "complete selfhost fixed point mismatch: stage2 ELF != stage3 ELF"
    );
}
