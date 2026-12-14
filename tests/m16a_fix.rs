// M16a 追加修正（設計書 kaze.md §24）の受け入れテスト。
//
// selfhost/ の C プリプロセッサが gcc と食い違っていた 4 件を固定する。
// 期待値は手書きせず、同じ入力に対する `gcc -std=gnu11 -E -P` の出力と比べる。

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::OnceLock;

static STAGE1: OnceLock<PathBuf> = OnceLock::new();

fn build_stage1() -> &'static PathBuf {
    STAGE1.get_or_init(|| {
        let entry = Path::new(env!("CARGO_MANIFEST_DIR")).join("selfhost/main.kz");
        let stage1 = std::env::temp_dir().join(format!("kaze_m16a_fix_stage1_{}", std::process::id()));
        let out = Command::new(env!("CARGO_BIN_EXE_kaze"))
            .arg(&entry)
            .arg("-o")
            .arg(&stage1)
            .output()
            .expect("failed to execute stage0");
        assert!(
            out.status.success(),
            "stage0 failed to build stage1\n{}",
            String::from_utf8_lossy(&out.stderr)
        );
        stage1
    })
}

fn temp_dir(name: &str, files: &[(&str, &str)]) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("kaze_m16a_fix_{}_{}", name, std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).expect("mkdir temp");
    for (rel, content) in files {
        let full = dir.join(rel);
        fs::create_dir_all(full.parent().expect("parent")).expect("mkdir parent");
        fs::write(&full, content).expect("write file");
    }
    dir
}

// 出力の語を空白で区切って比べる（このテストの入力は、識別子と数だけを出力する）。
fn words(bytes: &[u8]) -> Vec<String> {
    String::from_utf8_lossy(bytes)
        .split_whitespace()
        .map(str::to_string)
        .collect()
}

// `dir` をカレントディレクトリにして、前処理器と gcc に同じ入力を与える。
fn assert_same_as_gcc(dir: &Path, input: &str, args: &[&str], gcc_extra: &[&str]) {
    let ours = Command::new(build_stage1())
        .current_dir(dir)
        .arg("--preprocess")
        .arg(input)
        .args(args)
        .output()
        .expect("run stage1 --preprocess");
    assert!(
        ours.status.success(),
        "preprocessor failed: {}{}",
        String::from_utf8_lossy(&ours.stdout),
        String::from_utf8_lossy(&ours.stderr)
    );
    let gcc = Command::new("gcc")
        .current_dir(dir)
        .args(["-std=gnu11", "-E", "-P"])
        .args(gcc_extra)
        .args(args)
        .arg(input)
        .output()
        .expect("run gcc -E -P");
    assert!(
        gcc.status.success(),
        "gcc failed: {}",
        String::from_utf8_lossy(&gcc.stderr)
    );
    assert_eq!(words(&ours.stdout), words(&gcc.stdout), "differs from gcc for {input}");
}

#[test]
fn m16a_fix_ternary_has_common_type() {
    let src = r#"#if (1 ? -1 : 0U) > 0
A_UNSIGNED
#else
A_SIGNED
#endif
#if (0 ? 0U : -1) > 0
B_UNSIGNED
#else
B_SIGNED
#endif
#if (1 ? -1 : 0) < 0
C_SIGNED
#else
C_UNSIGNED
#endif
#if (1 ? 2 : 1 / 0) == 2
D_NOT_EVALUATED
#endif
#if (0 ? 1 % 0 : 3) == 3
E_NOT_EVALUATED
#endif
"#;
    let dir = temp_dir("ternary", &[("t.c", src)]);
    assert_same_as_gcc(&dir, "t.c", &[], &[]);
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn m16a_fix_unsigned_div_mod_with_large_divisor() {
    let src = r#"#if 10U / 0xFFFFFFFFFFFFFFFFU == 0
A_OK
#else
A_NG
#endif
#if 10U % 0xFFFFFFFFFFFFFFFFU == 10
B_OK
#else
B_NG
#endif
#if 0xFFFFFFFFFFFFFFFFU / 0x8000000000000000U == 1
C_OK
#else
C_NG
#endif
#if 0xFFFFFFFFFFFFFFFFU % 0x8000000000000000U == 0x7FFFFFFFFFFFFFFF
D_OK
#else
D_NG
#endif
#if 0xFFFFFFFFFFFFFFFFU / 0xFFFFFFFFFFFFFFFFU == 1
E_OK
#else
E_NG
#endif
#if 0xFFFFFFFFFFFFFFFFU / 3 == 0x5555555555555555
F_OK
#else
F_NG
#endif
"#;
    let dir = temp_dir("udiv", &[("t.c", src)]);
    assert_same_as_gcc(&dir, "t.c", &[], &[]);
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn m16a_fix_quoted_include_next_skips_current_directory() {
    // src/rel.h は「今のファイルのディレクトリ」で見つかる。その中の #include_next "next.h" は、
    // カレントディレクトリの next.h ではなく、-I inc の next.h を読む。
    let dir = temp_dir(
        "incnext",
        &[
            ("src/t.c", "#include \"rel.h\"\n"),
            ("src/rel.h", "#include_next \"next.h\"\n"),
            ("inc/next.h", "FROM_INCLUDE_DIR\n"),
            ("next.h", "FROM_CURRENT_DIR\n"),
        ],
    );
    assert_same_as_gcc(&dir, "src/t.c", &["-I", "inc"], &[]);
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn m16a_fix_has_include_uses_only_include_dirs() {
    let src = r#"#if __has_include(<stdio.h>)
FOUND
#else
NOT_FOUND
#endif
"#;
    let dir = temp_dir("hasinc", &[("t.c", src)]);
    // -I なし: 前処理器は既定の検索パスを持たない。gcc は -nostdinc で同じ条件にする。
    assert_same_as_gcc(&dir, "t.c", &[], &["-nostdinc"]);
    // -I /usr/include を渡すと見つかる。
    assert_same_as_gcc(&dir, "t.c", &["-I", "/usr/include"], &[]);
    let _ = fs::remove_dir_all(&dir);
}
