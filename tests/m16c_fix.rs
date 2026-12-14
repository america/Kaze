// M16c 回帰テストおよび M16d 設計 §5 の宿題テスト（計 5 件）

use std::fs;
use std::os::unix::fs::symlink;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::OnceLock;

static COUNTER: AtomicUsize = AtomicUsize::new(0);
static STAGE1_BIN: OnceLock<PathBuf> = OnceLock::new();

struct TempDir {
    path: PathBuf,
}

impl TempDir {
    fn new(prefix: &str) -> Self {
        let id = COUNTER.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "kaze_m16c_fix_test_{}_{}_{}",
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

fn runtime_c_path() -> PathBuf {
    manifest_dir().join("src").join("runtime.c")
}

fn build_stage1() -> &'static Path {
    STAGE1_BIN
        .get_or_init(|| {
            let entry = manifest_dir().join("selfhost").join("main.kz");
            let stage1 =
                std::env::temp_dir().join(format!("kaze_m16c_fix_stage1_{}", std::process::id()));
            let out = Command::new(kaze_stage0())
                .arg(&entry)
                .arg("-o")
                .arg(&stage1)
                .output()
                .expect("failed to run stage0");
            assert!(
                out.status.success(),
                "stage0 failed to build stage1\nstderr:\n{}",
                String::from_utf8_lossy(&out.stderr)
            );
            stage1
        })
        .as_path()
}

fn run_gcc_oracle(dir: &Path, c_src: &str, include_dirs: &[String]) -> String {
    let c_path = dir.join("oracle.c");
    let bin_path = dir.join("oracle_bin");
    fs::write(&c_path, c_src).expect("write oracle.c");

    let mut cmd = Command::new("gcc");
    cmd.arg("-std=gnu11").arg(&c_path);
    for d in include_dirs {
        cmd.arg("-I").arg(d);
    }
    cmd.arg("-o").arg(&bin_path);
    let comp = cmd.output().expect("run gcc oracle");
    assert!(
        comp.status.success(),
        "gcc oracle failed:\n{}",
        String::from_utf8_lossy(&comp.stderr)
    );
    let run = Command::new(&bin_path).output().expect("run oracle_bin");
    assert!(run.status.success());
    String::from_utf8(run.stdout).expect("utf8")
}

#[test]
fn m16c_fix_member_size_empty_type_name() {
    let stage1 = build_stage1();
    let cases = [
        (
            "spaces",
            "cinclude \"wlr/util/box.h\"\n\nmain() {\n    print(c_member_size(\"   \", \"x\"))\n}\n",
        ),
        (
            "comment",
            "cinclude \"wlr/util/box.h\"\n\nmain() {\n    print(c_member_size(\"/*x*/\", \"x\"))\n}\n",
        ),
    ];

    for (name, src) in cases {
        let dir = TempDir::new(name);
        let kz = dir.path().join("main.kz");
        let bin = dir.path().join("out");
        fs::write(&kz, src).expect("write main.kz");

        let out = Command::new(stage1)
            .env("KAZE_RUNTIME_C", runtime_c_path())
            .arg(&kz)
            .arg("-o")
            .arg(&bin)
            .arg("-I")
            .arg("/usr/include/wlroots-0.19")
            .arg("-I")
            .arg("/usr/include")
            .arg("-D")
            .arg("WLR_USE_UNSTABLE")
            .output()
            .expect("run stage1");
        assert_eq!(out.status.code(), Some(1), "case {}", name);
        assert!(out.stdout.is_empty(), "case {} non-empty stdout", name);
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert!(
            stderr.contains("kaze-cparse: ")
                && stderr.contains("main.kz:4: ")
                && stderr.contains("expected type specifier"),
            "case {} unexpected stderr:\n{}",
            name,
            stderr
        );
    }
}

#[test]
fn m16c_fix_empty_cinclude_path() {
    let dir = TempDir::new("empty_cinc");
    let kz = dir.path().join("main.kz");
    let bin = dir.path().join("out");
    fs::write(&kz, "cinclude \"\"\n\nmain() {\n    print(0)\n}\n").expect("write main.kz");

    let out = Command::new(build_stage1())
        .env("KAZE_RUNTIME_C", runtime_c_path())
        .arg(&kz)
        .arg("-o")
        .arg(&bin)
        .arg("-I")
        .arg("/usr/include")
        .output()
        .expect("run stage1");
    assert_eq!(out.status.code(), Some(1));
    assert!(out.stdout.is_empty());
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        stderr.contains("main.kz:1:1: cannot find C header ''"),
        "unexpected stderr:\n{}",
        stderr
    );
}

#[test]
fn m16c_fix_symlink_dotdot_resolution() {
    let dir = TempDir::new("sym_dotdot");
    let real_sub = dir.path().join("real").join("sub");
    let sym_dir = dir.path().join("symtest");
    fs::create_dir_all(&real_sub).expect("mkdir real/sub");
    fs::create_dir_all(&sym_dir).expect("mkdir symtest");
    fs::write(real_sub.join("header.h"), "struct sym_s { int a; };\n").expect("write header.h");
    symlink(&real_sub, sym_dir.join("link")).expect("create symlink");

    let inc_arg = sym_dir.join("link").join("..").to_string_lossy().into_owned();
    let kz = dir.path().join("main.kz");
    let bin = dir.path().join("out");
    fs::write(
        &kz,
        "cinclude \"sub/header.h\"\n\nmain() {\n    print(c_sizeof(\"struct sym_s\"))\n}\n",
    )
    .expect("write main.kz");

    let comp = Command::new(build_stage1())
        .env("KAZE_RUNTIME_C", runtime_c_path())
        .arg(&kz)
        .arg("-o")
        .arg(&bin)
        .arg("-I")
        .arg(&inc_arg)
        .output()
        .expect("run stage1");
    assert!(
        comp.status.success(),
        "symlink+dotdot compile failed:\n{}",
        String::from_utf8_lossy(&comp.stderr)
    );
    let run = Command::new(&bin).output().expect("run out");
    assert!(run.status.success());
    let kaze_out = String::from_utf8(run.stdout).expect("utf8");

    let c_src = "#include <stdio.h>\n#include <sub/header.h>\nint main(void) { printf(\"%zu\\n\", sizeof(struct sym_s)); return 0; }\n";
    let gcc_out = run_gcc_oracle(dir.path(), c_src, &[inc_arg]);
    assert_eq!(kaze_out, gcc_out);
}

#[test]
fn m16c_fix_duplicate_cinclude_matches_c() {
    let dir = TempDir::new("dup_cinc");
    let inc = dir.path().join("inc");
    fs::create_dir_all(&inc).expect("mkdir inc");
    fs::write(
        inc.join("stateful.h"),
        "#ifndef N\n#define N 1\n#else\n#undef N\n#define N 2\n#endif\n",
    )
    .expect("write stateful.h");

    let inc_str = inc.to_string_lossy().into_owned();
    let kz = dir.path().join("main.kz");
    let bin = dir.path().join("out");
    fs::write(
        &kz,
        "cinclude \"stateful.h\"\ncinclude \"stateful.h\"\n\nmain() {\n    print(c_const(\"N\"))\n}\n",
    )
    .expect("write main.kz");

    let comp = Command::new(build_stage1())
        .env("KAZE_RUNTIME_C", runtime_c_path())
        .arg(&kz)
        .arg("-o")
        .arg(&bin)
        .arg("-I")
        .arg(&inc_str)
        .output()
        .expect("run stage1");
    assert!(
        comp.status.success(),
        "duplicate cinclude compile failed:\n{}",
        String::from_utf8_lossy(&comp.stderr)
    );
    let run = Command::new(&bin).output().expect("run out");
    assert!(run.status.success());
    let kaze_out = String::from_utf8(run.stdout).expect("utf8");

    let c_src = "#include <stdio.h>\n#include <stateful.h>\n#include <stateful.h>\nint main(void) { printf(\"%d\\n\", N); return 0; }\n";
    let gcc_out = run_gcc_oracle(dir.path(), c_src, &[inc_str]);
    assert_eq!(kaze_out, gcc_out);

    // Also verify #pragma once real header duplicate (graphite2/Types.h with ./ prefix)
    if Path::new("/usr/include/graphite2/Types.h").exists() {
        let kz2 = dir.path().join("once.kz");
        let bin2 = dir.path().join("once_bin");
        fs::write(
            &kz2,
            "cinclude \"graphite2/Types.h\"\ncinclude \"./graphite2/Types.h\"\n\nmain() {\n    print(c_sizeof(\"gr_uint32\"))\n}\n",
        )
        .expect("write once.kz");
        let comp2 = Command::new(build_stage1())
            .env("KAZE_RUNTIME_C", runtime_c_path())
            .arg(&kz2)
            .arg("-o")
            .arg(&bin2)
            .arg("-I")
            .arg("/usr/include")
            .output()
            .expect("run stage1 once");
        assert!(
            comp2.status.success(),
            "#pragma once duplicate failed:\n{}",
            String::from_utf8_lossy(&comp2.stderr)
        );
    }
}

#[test]
fn m16c_fix_include_next_starts_after_resolved_index() {
    let dir = TempDir::new("inc_next");
    let one = dir.path().join("one");
    let two = dir.path().join("two");
    fs::create_dir_all(&one).expect("mkdir one");
    fs::create_dir_all(&two).expect("mkdir two");

    fs::write(
        one.join("h.h"),
        "#ifndef ONE_H\n#define ONE_H\n#include_next <h.h>\nstruct probe3 { int x; };\n#endif\n",
    )
    .expect("write one/h.h");
    fs::write(two.join("h.h"), "struct fallback3 { long y; };\n").expect("write two/h.h");

    let one_s = one.to_string_lossy().into_owned();
    let two_s = two.to_string_lossy().into_owned();
    let kz = dir.path().join("main.kz");
    let bin = dir.path().join("out");
    fs::write(
        &kz,
        "cinclude \"h.h\"\n\nmain() {\n    print(c_sizeof(\"struct probe3\"))\n    print(c_sizeof(\"struct fallback3\"))\n}\n",
    )
    .expect("write main.kz");

    let comp = Command::new(build_stage1())
        .env("KAZE_RUNTIME_C", runtime_c_path())
        .arg(&kz)
        .arg("-o")
        .arg(&bin)
        .arg("-I")
        .arg(&one_s)
        .arg("-I")
        .arg(&two_s)
        .output()
        .expect("run stage1");
    assert!(
        comp.status.success(),
        "include_next compile failed:\n{}",
        String::from_utf8_lossy(&comp.stderr)
    );
    let run = Command::new(&bin).output().expect("run out");
    assert!(run.status.success());
    let kaze_out = String::from_utf8(run.stdout).expect("utf8");

    let c_src = "#include <stdio.h>\n#include <h.h>\nint main(void) { printf(\"%zu\\n%zu\\n\", sizeof(struct probe3), sizeof(struct fallback3)); return 0; }\n";
    let gcc_out = run_gcc_oracle(dir.path(), c_src, &[one_s, two_s]);
    assert_eq!(kaze_out, gcc_out);
}
