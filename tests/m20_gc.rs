// M20 受け入れテスト（設計書: 22_設計書/kaze-complete-selfhost-and-gc.md §3.5）
// 外部 GC ライブラリを使わない自前保守的マーク＆スイープ GC の検証:
// 1. 200,000 回反復の文字列・リスト・マップ確保で 512 MB 制限下を完走し、RSS 増加が 16 MB 未満であること
// 2. 複数回の GC 回収を跨いでも生存中のグローバル・ローカル・リスト・マップが破壊されないこと
// 3. Stage 0 / Stage 1 が生成するアセンブリに `call malloc@PLT` が 0 件であること

use std::fs;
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
            "kaze_m20_test_{}_{}_{}",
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

fn compile_with_stage0(src: &Path, bin: &Path) {
    let out = Command::new(kaze_stage0())
        .arg(src)
        .arg("-o")
        .arg(bin)
        .output()
        .expect("failed to run stage0");
    assert!(
        out.status.success(),
        "stage0 failed to compile {}:\nstdout:\n{}\nstderr:\n{}",
        src.display(),
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
}

fn compile_with_stage1(stage1: &Path, src: &Path, bin: &Path) {
    let out = Command::new(stage1)
        .current_dir(manifest_dir())
        .arg(src)
        .arg("-o")
        .arg(bin)
        .output()
        .expect("failed to run stage1");
    assert!(
        out.status.success(),
        "stage1 failed to compile {}:\nstdout:\n{}\nstderr:\n{}",
        src.display(),
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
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

const ALLOC_LOOP_SRC: &str = r#"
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

const LIVE_PRESERVE_SRC: &str = r#"
g_tag: str = ""
g_tag2: str = ""

churn(n: int) int {
    pad = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef"
    pad4 = pad + pad + pad + pad
    i = 0
    acc = 0
    while i < n {
        s = pad4 + "_" + to_str(i) + "_" + pad4
        xs: [str] = []
        push(xs, s)
        m: map[str, str] = {}
        m["tmp"] = s
        acc = acc + len(m["tmp"])
        i = i + 1
    }
    return acc
}

main() {
    g_tag = "global-live-" + to_str(12345)
    g_tag2 = "global-second-" + to_str(67890)

    local_s = "local-live-" + to_str(99999)
    local_list: [str] = []
    push(local_list, "l0-" + to_str(100))
    push(local_list, "l1-" + to_str(200))
    local_map: map[str, str] = {}
    local_map["k1"] = "v1-" + to_str(7)
    local_map["k2"] = "v2-" + to_str(8)

    c1 = churn(50000)
    c2 = churn(50000)

    if g_tag != "global-live-12345" {
        eprint("g_tag corrupted: " + g_tag)
        exit(1)
    }
    if g_tag2 != "global-second-67890" {
        eprint("g_tag2 corrupted: " + g_tag2)
        exit(1)
    }
    if local_s != "local-live-99999" {
        eprint("local_s corrupted: " + local_s)
        exit(1)
    }
    if len(local_list) != 2 or local_list[0] != "l0-100" or local_list[1] != "l1-200" {
        eprint("local_list corrupted")
        exit(1)
    }
    if local_map["k1"] != "v1-7" or local_map["k2"] != "v2-8" {
        eprint("local_map corrupted")
        exit(1)
    }
    print("OK " + to_str(c1 + c2))
}
"#;

const EMIT_ASM_CHECK_SRC: &str = r#"
main() {
    a = "hello-" + to_str(42)
    b = a + "-world"
    print(b)
}
"#;

#[test]
fn m20_gc_alloc_loop_rss_bounded() {
    let dir = TempDir::new("rss_loop");
    let src = dir.path().join("alloc_loop.kz");
    fs::write(&src, ALLOC_LOOP_SRC).expect("write alloc_loop.kz");

    let stage1 = build_stage1(dir.path());
    let bin0 = dir.path().join("alloc_loop_s0");
    let bin1 = dir.path().join("alloc_loop_s1");
    compile_with_stage0(&src, &bin0);
    compile_with_stage1(&stage1, &src, &bin1);

    // 512 MB 仮想メモリ上限。200,000 回反復で GC なしだと数百 MB〜1 GB 超になり OOM で失敗する。
    let vmem_limit_kb: u64 = 512 * 1024;
    let max_rss_growth_kb: i64 = 16 * 1024;

    for (label, bin) in [("stage0", &bin0), ("stage1", &bin1)] {
        let run = Command::new("sh")
            .arg("-c")
            .arg(format!("ulimit -v {}; exec \"$0\"", vmem_limit_kb))
            .arg(bin)
            .output()
            .expect("failed to execute alloc_loop binary");
        let stdout = String::from_utf8_lossy(&run.stdout);
        let stderr = String::from_utf8_lossy(&run.stderr);
        assert!(
            run.status.success(),
            "{}: alloc_loop failed under 512MB vmem limit (exit {:?})\nstdout:\n{}\nstderr:\n{}",
            label,
            run.status.code(),
            stdout,
            stderr
        );
        let warmup_kb = parse_rss_line(&stdout, "WARMUP VmRSS:");
        let final_kb = parse_rss_line(&stdout, "FINAL VmRSS:");
        let growth_kb = final_kb - warmup_kb;
        assert!(
            growth_kb < max_rss_growth_kb,
            "{}: RSS grew too much: warmup={} kB, final={} kB, growth={} kB (limit < {} kB)",
            label,
            warmup_kb,
            final_kb,
            growth_kb,
            max_rss_growth_kb
        );
    }
}

#[test]
fn m20_gc_preserves_live_globals_and_locals() {
    let dir = TempDir::new("live_preserve");
    let src = dir.path().join("live_preserve.kz");
    fs::write(&src, LIVE_PRESERVE_SRC).expect("write live_preserve.kz");

    let stage1 = build_stage1(dir.path());
    let bin0 = dir.path().join("live_preserve_s0");
    let bin1 = dir.path().join("live_preserve_s1");
    compile_with_stage0(&src, &bin0);
    compile_with_stage1(&stage1, &src, &bin1);

    for (label, bin) in [("stage0", &bin0), ("stage1", &bin1)] {
        let run = Command::new(bin).output().expect("failed to execute live_preserve");
        let stdout = String::from_utf8_lossy(&run.stdout);
        let stderr = String::from_utf8_lossy(&run.stderr);
        assert!(
            run.status.success(),
            "{}: live_preserve failed (exit {:?})\nstdout:\n{}\nstderr:\n{}",
            label,
            run.status.code(),
            stdout,
            stderr
        );
        assert!(
            stdout.trim().starts_with("OK "),
            "{}: unexpected stdout: {}",
            label,
            stdout
        );
    }
}

#[test]
fn m20_no_raw_malloc_in_emitted_asm() {
    let dir = TempDir::new("no_raw_malloc");
    let src = dir.path().join("emit_check.kz");
    fs::write(&src, EMIT_ASM_CHECK_SRC).expect("write emit_check.kz");

    let stage1 = build_stage1(dir.path());

    let out0 = Command::new(kaze_stage0())
        .arg(&src)
        .arg("--emit-asm")
        .output()
        .expect("failed to run stage0 --emit-asm");
    assert!(
        out0.status.success(),
        "stage0 --emit-asm failed:\n{}",
        String::from_utf8_lossy(&out0.stderr)
    );
    let asm0 = String::from_utf8_lossy(&out0.stdout);
    assert!(
        !asm0.contains("call malloc@PLT"),
        "stage0 emitted raw `call malloc@PLT` in assembly"
    );

    let out1 = Command::new(&stage1)
        .current_dir(manifest_dir())
        .arg(&src)
        .arg("--emit-asm")
        .output()
        .expect("failed to run stage1 --emit-asm");
    assert!(
        out1.status.success(),
        "stage1 --emit-asm failed:\n{}",
        String::from_utf8_lossy(&out1.stderr)
    );
    let asm1 = String::from_utf8_lossy(&out1.stdout);
    assert!(
        !asm1.contains("call malloc@PLT"),
        "stage1 emitted raw `call malloc@PLT` in assembly"
    );
}
