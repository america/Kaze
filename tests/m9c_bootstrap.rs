use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::OnceLock;

static COUNTER: AtomicUsize = AtomicUsize::new(0);
static BOOTSTRAP_BINS: OnceLock<(PathBuf, PathBuf)> = OnceLock::new();

struct TempDir {
    path: PathBuf,
}

impl TempDir {
    fn new(prefix: &str) -> Self {
        let id = COUNTER.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "kaze_m9c_test_{}_{}_{}",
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

fn runtime_c_path() -> PathBuf {
    manifest_dir().join("src").join("runtime.c")
}

fn build_stage1_and_stage2() -> &'static (PathBuf, PathBuf) {
    BOOTSTRAP_BINS.get_or_init(|| {
        let entry = selfhost_main();
        let pid = std::process::id();
        let stage1 = std::env::temp_dir().join(format!("kaze_m9c_stage1_{}", pid));
        let stage2 = std::env::temp_dir().join(format!("kaze_m9c_stage2_{}", pid));

        let c1 = Command::new(kaze_stage0())
            .arg(&entry)
            .arg("-o")
            .arg(&stage1)
            .output()
            .expect("failed to execute stage0");
        assert!(
            c1.status.success(),
            "stage0 failed to build stage1\nstdout:\n{}\nstderr:\n{}",
            String::from_utf8_lossy(&c1.stdout),
            String::from_utf8_lossy(&c1.stderr),
        );

        let c2 = Command::new(&stage1)
            .env("KAZE_RUNTIME_C", runtime_c_path())
            .arg(&entry)
            .arg("-o")
            .arg(&stage2)
            .output()
            .expect("failed to execute stage1");
        assert!(
            c2.status.success(),
            "stage1 failed to self-compile stage2\nstdout:\n{}\nstderr:\n{}",
            String::from_utf8_lossy(&c2.stdout),
            String::from_utf8_lossy(&c2.stderr),
        );

        (stage1, stage2)
    })
}

#[test]
fn m9c_stage1_compiles_selfhost_to_stage2() {
    let (stage1, stage2) = build_stage1_and_stage2();
    assert!(stage1.exists(), "stage1 binary missing");
    assert!(stage2.exists(), "stage2 binary missing");
}

#[test]
fn m9c_fixed_point_stage1_equals_stage2_asm() {
    let (stage1, stage2) = build_stage1_and_stage2();
    let entry = selfhost_main();

    let asm1 = Command::new(stage1)
        .env("KAZE_RUNTIME_C", runtime_c_path())
        .arg(&entry)
        .arg("--emit-asm")
        .output()
        .expect("stage1 --emit-asm failed");
    assert!(
        asm1.status.success(),
        "stage1 --emit-asm error:\n{}",
        String::from_utf8_lossy(&asm1.stderr)
    );

    let asm2 = Command::new(stage2)
        .env("KAZE_RUNTIME_C", runtime_c_path())
        .arg(&entry)
        .arg("--emit-asm")
        .output()
        .expect("stage2 --emit-asm failed");
    assert!(
        asm2.status.success(),
        "stage2 --emit-asm error:\n{}",
        String::from_utf8_lossy(&asm2.stderr)
    );

    assert!(!asm1.stdout.is_empty(), "stage1 emitted empty assembly");
    assert_eq!(
        asm1.stdout, asm2.stdout,
        "bootstrap fixed-point mismatch: stage1 and stage2 emitted different assembly"
    );
}

#[test]
fn m9c_stage2_compiles_and_runs_programs() {
    let (_, stage2) = build_stage1_and_stage2();
    let dir = TempDir::new("stage2_run");
    fs::write(
        dir.path().join("util.kz"),
        r#"
pack Entry {
    key: str
    val: int
}

fib(n: int) int {
    if n <= 1 {
        return n
    }
    return fib(n - 1) + fib(n - 2)
}
"#,
    )
    .expect("write util.kz");
    let main_kz = dir.path().join("main.kz");
    fs::write(
        &main_kz,
        r#"
use "util.kz"

main() {
    e = Entry { key: "fib10", val: fib(10) }
    m: map[str, str] = {}
    m[e.key] = to_str(e.val)
    j = json_encode_map(m)
    print(json_get(j, "fib10"))
    print(args()[1])
}
"#,
    )
    .expect("write main.kz");

    let out_bin = dir.path().join("app");
    let comp = Command::new(stage2)
        .env("KAZE_RUNTIME_C", runtime_c_path())
        .arg(&main_kz)
        .arg("-o")
        .arg(&out_bin)
        .output()
        .expect("stage2 compile failed");
    assert!(
        comp.status.success(),
        "stage2 failed to compile app\nstderr:\n{}",
        String::from_utf8_lossy(&comp.stderr)
    );

    let run = Command::new(&out_bin)
        .arg("bootstrap-ok")
        .output()
        .expect("run stage2-compiled app");
    assert_eq!(run.status.code(), Some(0));
    assert_eq!(String::from_utf8_lossy(&run.stdout), "55\nbootstrap-ok\n");
}
