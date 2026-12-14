// M15 追加修正（設計書 §22）: selfhost/ のコンパイラが出力を溜める間のメモリ。
// 修正前は、1 行出力するたびに出力全体をコピーして解放しないため、
// selfhost/main.kz 自身を処理するだけで約 26 GB を使った。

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
            "kaze_m15a_test_{}_{}_{}",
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

fn selfhost_main() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("selfhost")
        .join("main.kz")
}

// 仮想メモリの上限(KB)。修正前に必要な約 26 GB と、修正後に必要な量(数百 MB の見込み)の間。
const MEMORY_LIMIT_KB: u64 = 2 * 1024 * 1024;

#[test]
fn m15a_stage1_self_compile_fits_in_2gb() {
    let dir = TempDir::new("stage1");
    let entry = selfhost_main();
    let stage1 = dir.path().join("stage1");

    let build = Command::new(kaze_stage0())
        .arg(&entry)
        .arg("-o")
        .arg(&stage1)
        .output()
        .expect("failed to execute stage0");
    assert!(
        build.status.success(),
        "stage0 failed to build stage1\nstderr:\n{}",
        String::from_utf8_lossy(&build.stderr),
    );

    // sh の ulimit で仮想メモリを制限して、Stage 1 に selfhost 自身を処理させる。
    let run = Command::new("sh")
        .arg("-c")
        .arg(format!("ulimit -v {}; exec \"$0\" \"$@\"", MEMORY_LIMIT_KB))
        .arg(&stage1)
        .arg(&entry)
        .arg("--emit-asm")
        .output()
        .expect("failed to execute stage1 under ulimit");
    assert!(
        run.status.success(),
        "stage1 did not finish within {} KB of virtual memory (exit: {:?})\nstderr:\n{}",
        MEMORY_LIMIT_KB,
        run.status.code(),
        String::from_utf8_lossy(&run.stderr),
    );
    let asm = String::from_utf8_lossy(&run.stdout);
    assert!(
        asm.starts_with(".intel_syntax noprefix"),
        "unexpected output start: {:?}",
        asm.chars().take(60).collect::<String>(),
    );
}
