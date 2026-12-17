// M22 受け入れテスト（設計書: 22_設計書/kaze-complete-selfhost-and-gc.md §5.4）
// Stage 1 以降の Kaze コンパイラが as / gcc / cc / clang および src/runtime.c を一切使わず、
// Kaze 製 x86_64 アセンブラ＋ELF64 .o ライタ＋ld のみで:
// 1. 整数・ビット演算・分岐・SSE2 浮動小数点・文字列・コレクション・JSON・I/O を動作させること
// 2. --emit-obj の出力が正当な ELF64 REL x86-64 オブジェクトであり、20 万回 GC 負荷で RSS 増加 < 16 MB であること
// 3. Stage 1 -> Stage 2 -> Stage 3 ブートストラップで Stage 2 == Stage 3 の .o 出力がバイト完全一致すること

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
            "kaze_m22_test_{}_{}_{}",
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

/// as / gcc / cc / clang を一切含まない隔離 PATH（ld および最小限のコアユーティリティのみ）を作成する。
fn make_no_as_gcc_bin_dir(dir: &Path) -> PathBuf {
    let bin_dir = dir.join("no_as_gcc_bin");
    fs::create_dir_all(&bin_dir).expect("mkdir no_as_gcc_bin");
    let allowed = [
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
    assert!(!bin_dir.join("as").exists(), "as must not exist in isolated PATH");
    assert!(!bin_dir.join("gcc").exists(), "gcc must not exist in isolated PATH");
    assert!(!bin_dir.join("cc").exists(), "cc must not exist in isolated PATH");
    assert!(!bin_dir.join("clang").exists(), "clang must not exist in isolated PATH");
    bin_dir
}

fn run_compiler_isolated(
    compiler: &Path,
    work_dir: &Path,
    no_as_bin: &Path,
    args: &[&str],
) -> std::process::Output {
    assert!(
        !work_dir.join("src").join("runtime.c").exists(),
        "work_dir must not contain src/runtime.c"
    );
    Command::new(compiler)
        .current_dir(work_dir)
        .env("PATH", no_as_bin)
        .env("KAZE_RUNTIME_KZ", runtime_kz_path())
        .env_remove("KAZE_RUNTIME_C")
        .args(args)
        .output()
        .expect("failed to execute compiler in isolated no-as/no-gcc environment")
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

const ASM_SMOKE_SRC: &str = r#"
g_counter: int = 0

add_mul(a: int, b: int) int {
    return (a + b) * 3 - (a / 2) + (b % 3)
}

bit_ops(x: int) int {
    a = (x & 255) | 16
    b = a ^ 5
    c = (b << 2) >> 1
    return -c
}

float_ops(x: float, y: float) float {
    z = (x + y) * 2.5 - (y / 2.0)
    if z > 10.0 and z >= 10.0 and not (z < 5.0) and not (z <= 5.0) {
        return z
    }
    return 0.0
}

main() {
    g_counter = add_mul(10, 7)
    if g_counter != 47 {
        eprint("add_mul failed: " + to_str(g_counter))
        exit(1)
    }
    b = bit_ops(42)
    if b != -126 {
        eprint("bit_ops failed: " + to_str(b))
        exit(1)
    }
    f = float_ops(3.5, 2.0)
    if to_int(f) != 12 {
        eprint("float_ops failed: " + to_str(to_int(f)))
        exit(1)
    }

    // 文字列・コレクション・JSON・I/O
    s = replace(trim("  hello-asm  "), "asm", "m22")
    if s != "hello-m22" or char_at(s, 6) != "m" or substr(s, 0, 5) != "hello" {
        eprint("str failed: " + s)
        exit(1)
    }
    xs: [int] = []
    for i in range(0, 5) {
        push(xs, i * i)
    }
    if len(xs) != 5 or xs[4] != 16 {
        eprint("list failed")
        exit(1)
    }
    m: map[str, str] = {}
    m["stage"] = "m22"
    enc = json_encode_map(m)
    if json_get(enc, "stage") != "m22" {
        eprint("json failed: " + enc)
        exit(1)
    }
    print("M22_ASM_OK")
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
fn m22_stage1_assembles_and_runs_without_as_and_gcc() {
    let dir = TempDir::new("smoke_no_as");
    let stage1 = build_stage1(dir.path());
    let no_as_bin = make_no_as_gcc_bin_dir(dir.path());
    let work_dir = dir.path().join("work");
    fs::create_dir_all(&work_dir).unwrap();

    let src = work_dir.join("smoke.kz");
    let bin = work_dir.join("smoke_bin");
    fs::write(&src, ASM_SMOKE_SRC).unwrap();

    let build = run_compiler_isolated(
        &stage1,
        &work_dir,
        &no_as_bin,
        &[src.to_str().unwrap(), "-o", bin.to_str().unwrap()],
    );
    assert!(
        build.status.success(),
        "stage1 failed without as/gcc/runtime.c:\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&build.stdout),
        String::from_utf8_lossy(&build.stderr)
    );

    let run = Command::new(&bin).output().expect("run smoke_bin");
    let stdout = String::from_utf8_lossy(&run.stdout);
    let stderr = String::from_utf8_lossy(&run.stderr);
    assert!(
        run.status.success(),
        "smoke_bin failed (exit {:?}):\nstdout:\n{}\nstderr:\n{}",
        run.status.code(),
        stdout,
        stderr
    );
    assert_eq!(stdout.trim(), "M22_ASM_OK");
}

#[test]
fn m22_emitted_obj_valid_elf64_and_gc_rss_bounded() {
    let dir = TempDir::new("obj_and_gc");
    let stage1 = build_stage1(dir.path());
    let no_as_bin = make_no_as_gcc_bin_dir(dir.path());
    let work_dir = dir.path().join("work");
    fs::create_dir_all(&work_dir).unwrap();

    // 1. --emit-obj で ELF64 .o を直接生成し、readelf で検証
    let smoke_src = work_dir.join("smoke.kz");
    let obj_path = work_dir.join("smoke.o");
    fs::write(&smoke_src, ASM_SMOKE_SRC).unwrap();

    let emit = run_compiler_isolated(
        &stage1,
        &work_dir,
        &no_as_bin,
        &[
            smoke_src.to_str().unwrap(),
            "--emit-obj",
            obj_path.to_str().unwrap(),
        ],
    );
    assert!(
        emit.status.success(),
        "stage1 --emit-obj failed:\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&emit.stdout),
        String::from_utf8_lossy(&emit.stderr)
    );
    let bytes = fs::read(&obj_path).expect("read emitted .o");
    assert!(
        bytes.len() >= 64 && &bytes[0..4] == b"\x7fELF" && bytes[4] == 2,
        "emitted .o is not valid ELF64"
    );

    let re = Command::new("readelf")
        .args(["-h", "-S", "-r", obj_path.to_str().unwrap()])
        .output()
        .expect("run readelf");
    let re_out = String::from_utf8_lossy(&re.stdout);
    assert!(
        re.status.success(),
        "readelf failed:\n{}",
        String::from_utf8_lossy(&re.stderr)
    );
    assert!(re_out.contains("ELF64"), "readelf missing ELF64:\n{}", re_out);
    assert!(re_out.contains("REL"), "readelf missing REL:\n{}", re_out);
    assert!(
        re_out.contains("X86-64") || re_out.contains("x86-64"),
        "readelf missing X86-64:\n{}",
        re_out
    );

    // 2. 200,000 回反復 GC 負荷テスト（as/gcc 不在ビルド）
    let gc_src = work_dir.join("gc_loop.kz");
    let gc_bin = work_dir.join("gc_loop_bin");
    fs::write(&gc_src, GC_LOOP_SRC).unwrap();

    let build = run_compiler_isolated(
        &stage1,
        &work_dir,
        &no_as_bin,
        &[gc_src.to_str().unwrap(), "-o", gc_bin.to_str().unwrap()],
    );
    assert!(
        build.status.success(),
        "stage1 failed to build gc_loop without as/gcc:\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&build.stdout),
        String::from_utf8_lossy(&build.stderr)
    );

    let vmem_limit_kb: u64 = 512 * 1024;
    let max_rss_growth_kb: i64 = 16 * 1024;
    let run = Command::new("sh")
        .arg("-c")
        .arg(format!("ulimit -v {}; exec \"$0\"", vmem_limit_kb))
        .arg(&gc_bin)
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
        "M22 GC RSS grew too much: warmup={} kB, final={} kB, growth={} kB (limit < {} kB)",
        warmup_kb,
        final_kb,
        growth_kb,
        max_rss_growth_kb
    );
}

#[test]
fn m22_bootstrap_fixed_point_without_as_and_gcc() {
    let dir = TempDir::new("bootstrap_no_as");
    let stage1 = build_stage1(dir.path());
    let no_as_bin = make_no_as_gcc_bin_dir(dir.path());
    let work_dir = dir.path().join("work");
    fs::create_dir_all(&work_dir).unwrap();

    let entry = selfhost_main();
    let stage2 = work_dir.join("kaze_stage2");
    let stage3 = work_dir.join("kaze_stage3");

    // Stage 1 -> Stage 2（as・gcc・runtime.c 不在）
    let b2 = run_compiler_isolated(
        &stage1,
        &work_dir,
        &no_as_bin,
        &[entry.to_str().unwrap(), "-o", stage2.to_str().unwrap()],
    );
    assert!(
        b2.status.success(),
        "stage1 -> stage2 failed without as/gcc/runtime.c:\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&b2.stdout),
        String::from_utf8_lossy(&b2.stderr)
    );

    // Stage 2 -> Stage 3（as・gcc・runtime.c 不在）
    let b3 = run_compiler_isolated(
        &stage2,
        &work_dir,
        &no_as_bin,
        &[entry.to_str().unwrap(), "-o", stage3.to_str().unwrap()],
    );
    assert!(
        b3.status.success(),
        "stage2 -> stage3 failed without as/gcc/runtime.c:\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&b3.stdout),
        String::from_utf8_lossy(&b3.stderr)
    );

    // Stage 2 と Stage 3 が --emit-obj で生成する .o がバイト完全一致すること（バイナリ固定点）
    let obj2_path = work_dir.join("stage2_main.o");
    let obj3_path = work_dir.join("stage3_main.o");
    let o2 = run_compiler_isolated(
        &stage2,
        &work_dir,
        &no_as_bin,
        &[
            entry.to_str().unwrap(),
            "--emit-obj",
            obj2_path.to_str().unwrap(),
        ],
    );
    assert!(
        o2.status.success(),
        "stage2 --emit-obj failed:\n{}",
        String::from_utf8_lossy(&o2.stderr)
    );
    let o3 = run_compiler_isolated(
        &stage3,
        &work_dir,
        &no_as_bin,
        &[
            entry.to_str().unwrap(),
            "--emit-obj",
            obj3_path.to_str().unwrap(),
        ],
    );
    assert!(
        o3.status.success(),
        "stage3 --emit-obj failed:\n{}",
        String::from_utf8_lossy(&o3.stderr)
    );
    let bytes2 = fs::read(&obj2_path).expect("read stage2_main.o");
    let bytes3 = fs::read(&obj3_path).expect("read stage3_main.o");
    assert_eq!(
        bytes2, bytes3,
        "binary fixed point mismatch between stage2 and stage3 --emit-obj output"
    );
}
