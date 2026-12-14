// M16b 最終レビュー 2 回目（F-A〜F-C）と 1 回目（F-1〜F-7）の回帰テスト。
//
// 凍結済みの `tests/m16b_layout.rs` は変更せず、差し戻しで直した不具合の
// 再現ケースだけをここに置く（M16a の `m16a_fix*.rs` と同じ流儀）。
//
// 期待値は手書きせず、`tests/m16b_layout.rs` と同じく gcc (`-std=gnu11`) の
// オラクル（同じ入力 + 各クエリを printf する main）から作る。
// 失敗すべきケースは、終了コードが非ゼロ、標準出力が空、stderr に
// `kaze-cparse: <file>:<line>:` が付くことを確かめる。
// 無限ループだった F-B の入力には `timeout` で時間の上限を付ける。
//
// `cargo` は `tests/*.rs` を自動発見するため、ビルド設定への登録は不要。

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::OnceLock;

static COUNTER: AtomicUsize = AtomicUsize::new(0);
static STAGE1: OnceLock<PathBuf> = OnceLock::new();

// 失敗を期待する入力の時間上限（秒）。修正前の F-B は無限ループだった。
const FAIL_TIME_LIMIT_SECS: u64 = 10;

struct TempDir {
    path: PathBuf,
}

impl TempDir {
    fn new(prefix: &str) -> Self {
        let id = COUNTER.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "kaze_m16b_fix_{}_{}_{}",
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

fn build_stage1() -> &'static PathBuf {
    STAGE1.get_or_init(|| {
        let entry = selfhost_main();
        let stage1 = std::env::temp_dir().join(format!("kaze_m16b_fix_stage1_{}", std::process::id()));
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
        stage1
    })
}

// ---- 実行ヘルパー ----

fn layout_command(stage1: &Path, input: &Path, include_dirs: &[&str], queries_path: &Path) -> Command {
    let mut cmd = Command::new(stage1);
    cmd.env("KAZE_RUNTIME_C", runtime_c_path())
        .arg("--layout")
        .arg(input);
    for d in include_dirs {
        cmd.arg("-I").arg(d);
    }
    cmd.arg("--queries").arg(queries_path);
    cmd
}

fn run_stage1_layout(
    stage1: &Path,
    input: &Path,
    include_dirs: &[&str],
    queries_path: &Path,
) -> Output {
    layout_command(stage1, input, include_dirs, queries_path)
        .output()
        .expect("failed to run stage1 --layout")
}

// 時間の上限付き。`timeout` が SIGTERM で止めた場合は終了コード 124 になり、
// stderr に kaze-cparse の接頭辞が無いので失敗テストがハングを検出する。
fn run_stage1_layout_limited(
    stage1: &Path,
    input: &Path,
    include_dirs: &[&str],
    queries_path: &Path,
    limit_secs: u64,
) -> Output {
    let mut wrapped = Command::new("timeout");
    wrapped.arg(limit_secs.to_string());
    wrapped.arg(stage1);
    wrapped.arg("--layout").arg(input);
    for d in include_dirs {
        wrapped.arg("-I").arg(d);
    }
    wrapped.arg("--queries").arg(queries_path);
    wrapped.env("KAZE_RUNTIME_C", runtime_c_path());
    wrapped.output().expect("failed to run timeout stage1 --layout")
}

fn parse_values(stdout: &[u8]) -> Vec<i64> {
    let text = String::from_utf8_lossy(stdout);
    text.lines()
        .filter(|l| !l.trim().is_empty())
        .map(|l| {
            l.trim()
                .parse::<i64>()
                .unwrap_or_else(|_| panic!("non-numeric value line from layout tool: {:?}", l))
        })
        .collect()
}

fn run_gcc_layout_oracle(
    dir: &Path,
    input_content: &str,
    include_dirs: &[&str],
    queries: &[&str],
) -> Vec<i64> {
    let mut body = String::new();
    for q in queries {
        body.push_str(&format!("    printf(\"%lld\\n\", (long long)({}));\n", q));
    }
    let oracle_src = format!(
        "{}\n#include <stdio.h>\n#include <stddef.h>\nint main(void) {{\n{}    return 0;\n}}\n",
        input_content, body
    );
    let src_path = dir.join("oracle.c");
    let bin_path = dir.join("oracle_bin");
    fs::write(&src_path, &oracle_src).expect("write oracle source");

    let mut cmd = Command::new("gcc");
    cmd.arg("-std=gnu11");
    for d in include_dirs {
        cmd.arg("-I").arg(d);
    }
    cmd.arg(&src_path).arg("-o").arg(&bin_path);
    let out = cmd.output().expect("failed to run gcc oracle compile");
    assert!(
        out.status.success(),
        "gcc oracle compile failed\nsrc:\n{}\nstderr:\n{}",
        oracle_src,
        String::from_utf8_lossy(&out.stderr),
    );

    let run = Command::new(&bin_path).output().expect("failed to run oracle binary");
    assert!(
        run.status.success(),
        "oracle binary failed\nstderr:\n{}",
        String::from_utf8_lossy(&run.stderr),
    );
    let values = parse_values(&run.stdout);
    assert_eq!(
        values.len(),
        queries.len(),
        "oracle printed {} values for {} queries",
        values.len(),
        queries.len()
    );
    values
}

fn write_tree(root: &Path, files: &[(&str, &str)]) {
    for (rel, content) in files {
        let full = root.join(rel);
        if let Some(parent) = full.parent() {
            fs::create_dir_all(parent).expect("mkdir parent");
        }
        fs::write(&full, content).expect("write file");
    }
}

// 小さな入力で「Kaze の値 == gcc の値」を全クエリ分だけ確かめる。
fn assert_layout_matches(
    files: &[(&str, &str)],
    main_file: &str,
    include_dirs: &[&str],
    queries: &[&str],
) {
    let effective: Vec<&str> = queries
        .iter()
        .filter(|q| !q.trim().is_empty() && !q.trim().starts_with("//"))
        .cloned()
        .collect();
    let dir = TempDir::new("layout");
    write_tree(dir.path(), files);
    let input = dir.path().join(main_file);
    let queries_path = dir.path().join("queries.txt");
    fs::write(&queries_path, queries.join("\n") + "\n").expect("write queries");

    let stage1 = build_stage1();
    let out = run_stage1_layout(stage1, &input, include_dirs, &queries_path);
    assert!(
        out.status.success(),
        "stage1 --layout failed (input {})\nstdout:\n{}\nstderr:\n{}",
        main_file,
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr),
    );
    let ours = parse_values(&out.stdout);
    assert_eq!(
        ours.len(),
        effective.len(),
        "layout tool printed {} values for {} queries (input {})",
        ours.len(),
        effective.len(),
        main_file,
    );

    let input_content = fs::read_to_string(&input).expect("read input back");
    let reference = run_gcc_layout_oracle(dir.path(), &input_content, include_dirs, &effective);
    for (i, (a, b)) in ours.iter().zip(reference.iter()).enumerate() {
        assert_eq!(
            a, b,
            "query {} ('{}') mismatch: Kaze {} vs gcc {} (input {})",
            i + 1, effective[i], a, b, main_file
        );
    }
}

// 失敗すべき入力: 非ゼロ終了、標準出力は空、stderr に
// `kaze-cparse: <file>:<line>:` が付く。時間の上限付きで実行する。
fn assert_layout_fails_at(
    files: &[(&str, &str)],
    main_file: &str,
    include_dirs: &[&str],
    queries: &[&str],
    expect_line: i64,
) {
    let dir = TempDir::new("layout_err");
    write_tree(dir.path(), files);
    let input = dir.path().join(main_file);
    let queries_path = dir.path().join("queries.txt");
    fs::write(&queries_path, queries.join("\n") + "\n").expect("write queries");

    let stage1 = build_stage1();
    let out = run_stage1_layout_limited(
        stage1,
        &input,
        include_dirs,
        &queries_path,
        FAIL_TIME_LIMIT_SECS,
    );
    assert!(
        !out.status.success(),
        "stage1 --layout must fail (input {}, queries: {:?})",
        main_file,
        queries
    );
    let stderr = String::from_utf8_lossy(&out.stderr);
    let full_loc = format!("kaze-cparse: {}:{}:", input.display(), expect_line);
    assert!(
        stderr.contains(&full_loc),
        "stderr must contain {:?}, got:\n{}",
        full_loc,
        stderr
    );
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(
        stdout.trim().is_empty(),
        "no values must be printed on failure, got:\n{}",
        stdout
    );
}

// ---- F-A: struct/union の参照位置の __attribute__ ----

// gcc は参照位置では struct キーワードとタグの間の属性（aligned / packed）を
// 無視し、タグの後の aligned(N) を宣言したメンバー・typedef の整列へ、
// タグの後の packed をメンバーへ適用する。
#[test]
fn m16b_fix_fa_struct_reference_attributes() {
    let input = r#"union UU { int a; };
struct S { char c; int i; };
struct T1 { char c; struct S __attribute__((aligned(16))) x; int z; };
struct T2 { char c; struct __attribute__((packed)) S x; int z; };
struct T3 { char c; struct S __attribute__((packed)) x; int z; };
struct T4 { char c; struct __attribute__((aligned(16))) S x; int z; };
typedef struct S __attribute__((aligned(16))) TT;
typedef struct __attribute__((aligned(16))) S TT2;
struct U { char c; union UU __attribute__((aligned(16))) *p; };
struct W1 { char c; TT t; };
struct W2 { char c; TT2 t; };
struct W3 { char c; union UU __attribute__((aligned(16))) *p; };
"#;
    let queries = [
        "sizeof(struct T1)",
        "__alignof__(struct T1)",
        "offsetof(struct T1, x)",
        "sizeof(struct T2)",
        "__alignof__(struct T2)",
        "offsetof(struct T2, x)",
        "sizeof(struct T3)",
        "__alignof__(struct T3)",
        "offsetof(struct T3, x)",
        "sizeof(struct T4)",
        "__alignof__(struct T4)",
        "offsetof(struct T4, x)",
        "sizeof(TT)",
        "__alignof__(TT)",
        "sizeof(TT2)",
        "__alignof__(TT2)",
        "sizeof(struct U)",
        "__alignof__(struct U)",
        "offsetof(struct U, p)",
        "sizeof(struct W1)",
        "__alignof__(struct W1)",
        "offsetof(struct W1, t)",
        "sizeof(struct W2)",
        "__alignof__(struct W2)",
        "offsetof(struct W2, t)",
        "sizeof(struct W3)",
        "__alignof__(struct W3)",
        "offsetof(struct W3, p)",
    ];
    assert_layout_matches(&[("fa.c", input)], "fa.c", &[], &queries);
}

// ---- F-B: 解析できないメンバー宣言で止まる ----

// 修正前は cparse_declarator が 1 トークンも消費せず、メンバーを無限に積んだ。
// 位置付きのエラーで止まり、時間の上限（10 秒）を超えないことを確かめる。
#[test]
fn m16b_fix_fb_unsupported_member_declaration_stops() {
    let input = "struct S { int = 3; };\n";
    assert_layout_fails_at(
        &[("fb.c", input)],
        "fb.c",
        &[],
        &["sizeof(struct S)"],
        1,
    );
}

#[test]
fn m16b_fix_fb_unsupported_member_number_stops() {
    let input = "struct S { char c; int 3; };\n";
    assert_layout_fails_at(
        &[("fb2.c", input)],
        "fb2.c",
        &[],
        &["sizeof(struct S)"],
        1,
    );
}

// ---- F-C: パラメータ名だけが違う同一型の関数 typedef の反復 ----

#[test]
fn m16b_fix_fc_function_typedef_param_names() {
    let input = r#"typedef void (*F)(int);
typedef void (*F)(int x);
typedef void (*K)(int, char);
typedef void (*K)(int a, char b);
typedef int (*L)(const char *);
typedef int (*L)(const char *s);
typedef void (*M)(void);
typedef void (*M)(void);
typedef void (*N)(int, ...);
typedef void (*N)(int a, ...);
typedef int (*P)(void (*)(int));
typedef int (*P)(void (*cb)(int));
"#;
    let queries = [
        "sizeof(F)",
        "sizeof(K)",
        "sizeof(L)",
        "sizeof(M)",
        "sizeof(N)",
        "sizeof(P)",
    ];
    assert_layout_matches(&[("fc.c", input)], "fc.c", &[], &queries);
}

// ---- F-1: #pragma pack(pop, n) はエラー ----

#[test]
fn m16b_fix_f1_pack_pop_with_argument_fails() {
    let input = r#"#pragma pack(push, 2)
#pragma pack(pop, 4)
struct C { char c; long long ll; };
"#;
    assert_layout_fails_at(
        &[("f1.c", input)],
        "f1.c",
        &[],
        &["sizeof(struct C)"],
        2,
    );
}

// ---- F-2: メンバー単位の packed ----

#[test]
fn m16b_fix_f2_member_packed() {
    let input = r#"struct S2 { char c; int i __attribute__((packed)); short s; };
struct S2b { char c; __attribute__((packed)) int i; short s; };
struct S2c { char c; int i __attribute__((__packed__)); short s; };
"#;
    let queries = [
        "sizeof(struct S2)",
        "__alignof__(struct S2)",
        "offsetof(struct S2, i)",
        "offsetof(struct S2, s)",
        "sizeof(struct S2b)",
        "__alignof__(struct S2b)",
        "offsetof(struct S2b, i)",
        "offsetof(struct S2b, s)",
        "sizeof(struct S2c)",
        "__alignof__(struct S2c)",
        "offsetof(struct S2c, i)",
        "offsetof(struct S2c, s)",
    ];
    assert_layout_matches(&[("f2.c", input)], "f2.c", &[], &queries);
}

// ---- F-3: union の名前付きビットフィールドのサイズ ----

#[test]
fn m16b_fix_f3_union_named_bitfields() {
    let input = r#"#pragma pack(1)
union A { long a:32; };
union B { int a:3; };
#pragma pack(2)
union C { long a:33; };
union D { int a:3; };
#pragma pack(4)
union E { long a:32; };
struct PKD { char c; union A a; } __attribute__((packed));
union F { long a:32; } __attribute__((packed));
"#;
    let queries = [
        "sizeof(union A)",
        "sizeof(union B)",
        "sizeof(union C)",
        "sizeof(union D)",
        "sizeof(union E)",
        "sizeof(union F)",
        "sizeof(struct PKD)",
    ];
    assert_layout_matches(&[("f3.c", input)], "f3.c", &[], &queries);
}

// ---- F-4: 同一型の typedef 反復と、異なる型の再定義 ----

#[test]
fn m16b_fix_f4_typedef_array_dims_by_value() {
    let input = r#"typedef int A[2+1];
typedef int A[3];
typedef int B[4 * 2 - 1];
typedef int B[7];
"#;
    let queries = ["sizeof(A)", "sizeof(B)"];
    assert_layout_matches(&[("f4.c", input)], "f4.c", &[], &queries);
}

#[test]
fn m16b_fix_f4_typedef_different_function_params_fails() {
    let input = r#"typedef int (*F)(int);
typedef int (*F)(char);
"#;
    assert_layout_fails_at(
        &[("f4b.c", input)],
        "f4b.c",
        &[],
        &["sizeof(F)"],
        2,
    );
}

// ---- F-5: トップレベルの不完全配列 ----

#[test]
fn m16b_fix_f5_incomplete_arrays() {
    let input = r#"extern int foo[];
typedef int ArrT[];
struct S5 { int a; char b; };
"#;
    let queries = ["sizeof(struct S5)", "offsetof(struct S5, b)"];
    assert_layout_matches(&[("f5.c", input)], "f5.c", &[], &queries);
}

// ---- F-6: pack 以外の #pragma を読み飛ばす ----

#[test]
fn m16b_fix_f6_pragma_packed_is_skipped() {
    let input = r#"#pragma packed
struct PKX { char c; double d; };
"#;
    let queries = [
        "sizeof(struct PKX)",
        "__alignof__(struct PKX)",
        "offsetof(struct PKX, d)",
    ];
    assert_layout_matches(&[("f6.c", input)], "f6.c", &[], &queries);
}

// ---- F-7: aligned 付きポインタ typedef の __alignof__ ----

#[test]
fn m16b_fix_f7_pointer_typedef_aligned_alignof() {
    let input = r#"typedef int *P __attribute__((aligned(16)));
struct WP { char c; P p; };
"#;
    let queries = [
        "sizeof(P)",
        "__alignof__(P)",
        "sizeof(struct WP)",
        "__alignof__(struct WP)",
        "offsetof(struct WP, p)",
    ];
    assert_layout_matches(&[("f7.c", input)], "f7.c", &[], &queries);
}
