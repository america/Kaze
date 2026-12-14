//! M15: グローバル変数・ポインタ読み書き(`load_*`/`store_*`/`ptr_add`)・
//! 型変換(`to_int(ptr)`/`to_ptr`)・辞書(`map`)のハッシュ表化の受け入れテスト。
//! 設計書 spec-draft.md(M15) に対応する。既定(C 出力)と `-O0`(アセンブリ)の
//! 両方で同じ意味になることを確かめる。

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{OnceLock, RwLock};
use std::time::Instant;

static COUNTER: AtomicUsize = AtomicUsize::new(0);
/// 速度の計測中は、ほかのテストの gcc や実行ファイルと同時に走らせない。
static GATE: RwLock<()> = RwLock::new(());

trait GatedOutput {
    fn gated_output(&mut self) -> std::io::Result<Output>;
}

impl GatedOutput for Command {
    fn gated_output(&mut self) -> std::io::Result<Output> {
        let _gate = GATE.read().unwrap_or_else(|e| e.into_inner());
        self.output()
    }
}

struct TempDir {
    path: PathBuf,
}

impl TempDir {
    fn new(prefix: &str) -> Self {
        let id = COUNTER.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "kaze_m15_{}_{}_{}",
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

fn kaze_bin() -> &'static str {
    env!("CARGO_BIN_EXE_kaze")
}

fn manifest_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

fn runtime_c_path() -> PathBuf {
    manifest_dir().join("src").join("runtime.c")
}

fn build(dir: &TempDir, files: &[(&str, &str)], args: &[&str]) -> (PathBuf, Output) {
    for (rel, content) in files {
        fs::write(dir.path().join(rel), content).expect("write source");
    }
    let bin = dir.path().join("app");
    let out = Command::new(kaze_bin())
        .current_dir(dir.path())
        .arg("main.kz")
        .arg("-o")
        .arg(&bin)
        .args(args)
        .gated_output()
        .expect("run kaze");
    assert!(
        out.status.success(),
        "compile failed with {:?}:\n{}",
        args,
        String::from_utf8_lossy(&out.stderr)
    );
    if !args.contains(&"--c-file") {
        assert_eq!(String::from_utf8_lossy(&out.stderr), "", "with {:?}", args);
    }
    (bin, out)
}

fn run(bin: &Path) -> Output {
    Command::new(bin).gated_output().expect("run program")
}

/// 既定(C 出力)と `-O0`(アセンブリ出力)の両方で、出力が期待値と一致することを確かめる。
fn assert_both(name: &str, files: &[(&str, &str)], extra: &[&str], expected: &str) {
    for opt in [&[][..], &["-O0"][..]] {
        let dir = TempDir::new(name);
        let mut args: Vec<&str> = extra.to_vec();
        args.extend_from_slice(opt);
        let (bin, _) = build(&dir, files, &args);
        let out = run(&bin);
        assert_eq!(
            out.status.code(),
            Some(0),
            "[{}] {:?} exited with {:?}\n{}",
            name,
            opt,
            out.status,
            String::from_utf8_lossy(&out.stderr)
        );
        assert_eq!(
            String::from_utf8_lossy(&out.stdout),
            expected,
            "[{}] unexpected output with {:?}",
            name,
            opt
        );
    }
}

/// 既定(C 出力)と `-O0`(アセンブリ出力)の両方で、実行時エラーになることを確かめる。
/// 実行時エラーは `stderr` に `kaze: <needle>` を出して終了コード 1 で終わる。
fn assert_runtime_error(name: &str, src: &str, needle: &str) {
    for opt in [&[][..], &["-O0"][..]] {
        let dir = TempDir::new(name);
        let mut args: Vec<&str> = Vec::new();
        args.extend_from_slice(opt);
        let (bin, _) = build(&dir, &[("main.kz", src)], &args);
        let out = run(&bin);
        assert_eq!(
            out.status.code(),
            Some(1),
            "[{}] {:?} exited with {:?}\n{}",
            name,
            opt,
            out.status,
            String::from_utf8_lossy(&out.stderr)
        );
        assert!(
            String::from_utf8_lossy(&out.stderr).contains(needle),
            "[{}] {:?} stderr missing {:?}: {}",
            name,
            opt,
            needle,
            String::from_utf8_lossy(&out.stderr)
        );
    }
}

fn has_location_prefix(stderr: &str, filename: &str) -> bool {
    let prefix = format!("{}:", filename);
    stderr.contains(&prefix)
}

fn assert_compile_error(name: &str, src: &str) {
    let dir = TempDir::new(name);
    let src_path = dir.path().join("test.kz");
    let bin_path = dir.path().join("test_bin");
    fs::write(&src_path, src).expect("write source");
    let compile = Command::new(kaze_bin())
        .arg(&src_path)
        .arg("-o")
        .arg(&bin_path)
        .gated_output()
        .expect("execute kaze");
    assert!(
        !compile.status.success(),
        "expected compile failure, but succeeded for:\n{}",
        src
    );
    let stderr = String::from_utf8_lossy(&compile.stderr);
    assert!(
        has_location_prefix(&stderr, "test.kz"),
        "expected 'test.kz:line:col:' format in stderr, got:\n{}",
        stderr
    );
}

#[test]
fn m15_globals_read_write_across_functions() {
    let src = r#"
counter: int = 10
greeting: str = "hi"
flag: bool = true
ratio: float = 1.5
slot: ptr = null

bump() {
    counter = counter + 1
}

main() {
    print(counter)
    bump()
    print(counter)
    counter = counter + 5
    print(counter)
    print(greeting)
    print(flag)
    print(ratio)
    print(slot == null)
    print(slot)
}
"#;
    assert_both(
        "globals",
        &[("main.kz", src)],
        &[],
        "10\n11\n16\nhi\ntrue\n1.5\ntrue\n0x0\n",
    );
}

#[test]
fn m15_globals_use_integration() {
    let main_src = r#"
use "lib.kz"

main() {
    print(counter)
    bump()
    print(counter)
    counter = counter + 100
    print(counter)
}
"#;
    let lib_src = r#"
counter: int = 5

bump() {
    counter = counter + 1
}
"#;
    assert_both(
        "useglobals",
        &[("main.kz", main_src), ("lib.kz", lib_src)],
        &[],
        "5\n6\n106\n",
    );
}

#[test]
fn m15_globals_default_and_shadowing() {
    let src = r#"
g: int = 42

shadow(g: int) int {
    return g + 1
}

main() {
    print(g)
    if true {
        g: int = 100
        print(g)
    }
    print(g)
    print(shadow(g))
    for g in [200, 300] {
        print(g)
    }
    print(g)
    g = 7
    print(g)
}
"#;
    assert_both(
        "shadow",
        &[("main.kz", src)],
        &[],
        "42\n100\n42\n43\n200\n300\n42\n7\n",
    );
}

#[test]
fn m15_ptr_load_store_add() {
    let src = r#"
extern "malloc" c_malloc(n: int) ptr
extern "free" c_free(p: ptr)

main() {
    p = c_malloc(32)
    store_i32(p, 12345)
    store_i32(ptr_add(p, 4), -7)
    store_i64(ptr_add(p, 8), 999999999999)
    store_ptr(ptr_add(p, 16), p)
    print(load_i32(p))
    print(load_i32(ptr_add(p, 4)))
    print(load_i64(ptr_add(p, 8)))
    print(load_ptr(ptr_add(p, 16)) == p)
    store_ptr(ptr_add(p, 16), null)
    print(load_ptr(ptr_add(p, 16)) == null)
    c_free(p)
}
"#;
    assert_both(
        "ptr",
        &[("main.kz", src)],
        &[],
        "12345\n-7\n999999999999\ntrue\ntrue\n",
    );
}

#[test]
fn m15_ptr_width_and_endianness() {
    // 幅(8/4/1 バイト固定)・符号拡張(i32)/0 拡張(u8)・下位ビット切り捨て・
    // リトルエンディアン・double(f64)の直接確認。
    let src = r#"
extern "malloc" c_malloc(n: int) ptr
extern "free" c_free(p: ptr)

main() {
    p = c_malloc(16)

    store_i32(p, 4294967297)
    print(load_i32(p))

    store_i32(p, -2147483648)
    print(load_i32(p))
    store_i32(p, 2147483647)
    print(load_i32(p))

    store_i32(p, 1)
    store_i32(ptr_add(p, 2), 2)
    print(load_i32(p))

    store_u8(p, 255)
    print(load_u8(p))
    store_u8(p, -1)
    print(load_u8(p))
    store_u8(p, 256)
    print(load_u8(p))
    store_f64(ptr_add(p, 8), 2.25)
    print(load_f64(ptr_add(p, 8)))
    store_f64(ptr_add(p, 8), -1.5)
    print(load_f64(ptr_add(p, 8)))

    c_free(p)
}
"#;
    assert_both(
        "width",
        &[("main.kz", src)],
        &[],
        "1\n-2147483648\n2147483647\n131073\n255\n255\n0\n2.25\n-1.5\n",
    );
}

#[test]
fn m15_ptr_evaluation_order() {
    // store_* 5 種 / ptr_add / to_ptr の引数は左から右へ評価される。
    let src = r#"
extern "malloc" c_malloc(n: int) ptr
extern "free" c_free(p: ptr)

mk() ptr {
    print("mk")
    return c_malloc(16)
}

val() int {
    print("val")
    return 7
}

pval() ptr {
    print("pval")
    return null
}

fval() float {
    print("fval")
    return 1.5
}

off() int {
    print("off")
    return 4
}

num() int {
    print("num")
    return 0
}

main() {
    p = c_malloc(16)
    store_i32(mk(), val())
    store_i64(mk(), val())
    store_ptr(mk(), pval())
    store_u8(mk(), val())
    store_f64(mk(), fval())
    q = ptr_add(mk(), off())
    r = to_ptr(num())
    c_free(p)
}
"#;
    assert_both(
        "evalorder",
        &[("main.kz", src)],
        &[],
        "mk\nval\nmk\nval\nmk\npval\nmk\nval\nmk\nfval\nmk\noff\nnum\n",
    );
}

#[test]
fn m15_ptr_type_conversions() {
    let src = r#"
extern "malloc" c_malloc(n: int) ptr
extern "free" c_free(p: ptr)

main() {
    p = c_malloc(8)
    n = to_int(p)
    q = to_ptr(n)
    print(q == p)
    print(to_int(null))
    z = to_ptr(0)
    print(z == null)
    store_i64(p, 424242)
    print(load_i64(p))
    print(to_int(to_ptr(-1)))
    c_free(p)
}
"#;
    assert_both(
        "convert",
        &[("main.kz", src)],
        &[],
        "true\n0\ntrue\n424242\n-1\n",
    );
}

#[test]
fn m15_map_hash_keeps_order_and_semantics() {
    let src = r#"
main() {
    m: map[str, int] = {}
    m["b"] = 2
    m["a"] = 1
    m["c"] = 3
    m["a"] = 10
    ks = keys(m)
    print(ks[0] + ks[1] + ks[2])
    print(has(m, "a"))
    print(has(m, "z"))
    print(m["a"])
    print(len(m))

    j: map[str, str] = {}
    j["z"] = "Z"
    j["a"] = "A"
    print(json_encode_map(j))

    e: map[str, int] = {}
    print(len(e))
    print(len(keys(e)))
    print(has(e, "x"))

    je: map[str, str] = {}
    print(json_encode_map(je))

    free_map(m)
    free_map(j)
    free_map(e)
    free_map(je)
}
"#;
    assert_both(
        "maporder",
        &[("main.kz", src)],
        &[],
        "bac\ntrue\nfalse\n10\n3\n{\"z\":\"Z\",\"a\":\"A\"}\n0\n0\nfalse\n{}\n",
    );
}

#[test]
fn m15_map_keys_survive_free_map() {
    // keys(m) はキーを複製して返す(runtime.c:159-161 の意味)。free_map 後も
    // 結果の要素が有効で、解放済みメモリを指さないことを確かめる。
    let src = r#"
main() {
    m: map[str, int] = {}
    m["b"] = 2
    m["a"] = 1
    ks = keys(m)
    free_map(m)
    print(ks[0])
    print(ks[1])
}
"#;
    assert_both("keysurvive", &[("main.kz", src)], &[], "b\na\n");
}

#[test]
fn m15_map_missing_key_is_runtime_error() {
    let src = r#"
main() {
    m: map[str, int] = {}
    m["a"] = 1
    print(m["nope"])
}
"#;
    assert_runtime_error("miss", src, "key not found");
}

#[test]
fn m15_map_many_keys_are_not_quadratic() {
    // 線形探索なら件数の 2 乗で遅くなるが、ハッシュ表ならほぼ線形で済む。
    let src = r#"
main() {
    m: map[str, int] = {}
    n = 50000
    i = 0
    while i < n {
        m["k" + to_str(i)] = i
        i = i + 1
    }
    print(len(m))
    total = 0
    i = 0
    while i < n {
        total = total + m["k" + to_str(i)]
        i = i + 1
    }
    print(total)
    ks = keys(m)
    print(ks[0])
    print(ks[25000])
    print(ks[49999])
}
"#;
    let dir = TempDir::new("mapspeed");
    let (bin, _) = build(&dir, &[("main.kz", src)], &[]);

    let _guard = GATE.write().unwrap_or_else(|e| e.into_inner());
    let start = Instant::now();
    let out = Command::new(&bin).output().expect("run program");
    let elapsed = start.elapsed();
    assert_eq!(out.status.code(), Some(0), "{:?}", out.status);
    assert_eq!(
        String::from_utf8_lossy(&out.stdout),
        "50000\n1249975000\nk0\nk25000\nk49999\n"
    );
    // 線形探索では 50000 件の挿入・参照に約 7.1 秒かかる(200000 件では約 132 秒)。
    // ハッシュ表なら 1 秒未満で済むため、上限 2 秒で線形探索への後退を必ず検出する。
    assert!(
        elapsed.as_secs_f64() < 2.0,
        "map with 50000 keys took {:.2}s; hash table may have regressed to linear search",
        elapsed.as_secs_f64()
    );
}

#[test]
fn m15_globals_and_ptr_emit_c_and_asm() {
    let dir = TempDir::new("emit");
    let src = r#"
extern "malloc" c_malloc(n: int) ptr
extern "free" c_free(p: ptr)

g: int = 5
greeting: str = "hi"
ratio: float = 1.5

main() {
    print(g)
    g = g + 1
    print(g)
    print(greeting)
    print(ratio)
    p = c_malloc(8)
    store_i32(p, g)
    print(load_i32(p))
    print(load_i32(ptr_add(p, 0)))
    c_free(p)
}
"#;
    fs::write(dir.path().join("main.kz"), src).expect("write");
    let expected = "5\n6\nhi\n1.5\n6\n6\n";

    // --emit-c: 単独で文法チェックが通る。
    let emit_c = Command::new(kaze_bin())
        .current_dir(dir.path())
        .args(["main.kz", "--emit-c"])
        .gated_output()
        .expect("run --emit-c");
    assert!(
        emit_c.status.success(),
        "--emit-c failed:\n{}",
        String::from_utf8_lossy(&emit_c.stderr)
    );
    let c = String::from_utf8_lossy(&emit_c.stdout).into_owned();
    assert!(!c.contains(".intel_syntax"), "got assembly:\n{}", c);

    let c_path = dir.path().join("out.c");
    fs::write(&c_path, &c).expect("write c");
    let check = Command::new("gcc")
        .args(["-std=gnu11", "-fsyntax-only"])
        .arg(&c_path)
        .gated_output()
        .expect("run gcc");
    assert!(
        check.status.success(),
        "generated C does not compile on its own:\n{}",
        String::from_utf8_lossy(&check.stderr)
    );

    // 実際のビルド(src/main.rs の link_c)と同じ gcc オプション(§21.2)で
    // runtime.c とリンクして動くことを確かめる。生アクセス(D6)は
    // -fno-strict-aliasing 前提のため、このフラグを付けて検証する。
    let bin = dir.path().join("emitted");
    let link = Command::new("gcc")
        .arg("-std=gnu11")
        .arg("-O3")
        .arg("-fwrapv")
        .arg("-fno-strict-aliasing")
        .arg("-ffp-contract=off")
        .arg("-flto")
        .arg(&c_path)
        .arg(runtime_c_path())
        .arg("-o")
        .arg(&bin)
        .gated_output()
        .expect("run gcc");
    assert!(
        link.status.success(),
        "generated C does not link with runtime.c:\n{}",
        String::from_utf8_lossy(&link.stderr)
    );
    assert_eq!(String::from_utf8_lossy(&run(&bin).stdout), expected);

    // --emit-asm: グローバルの .data と load_i32 の movsxd などが出る。
    let emit_asm = Command::new(kaze_bin())
        .current_dir(dir.path())
        .args(["main.kz", "--emit-asm"])
        .gated_output()
        .expect("run --emit-asm");
    assert!(
        emit_asm.status.success(),
        "--emit-asm failed:\n{}",
        String::from_utf8_lossy(&emit_asm.stderr)
    );
    let asm = String::from_utf8_lossy(&emit_asm.stdout).into_owned();
    assert!(asm.contains(".data"), "missing .data:\n{}", asm);
    // グローバルは連番 kaze_g_0 / kaze_g_1 / kaze_g_2(g, greeting, ratio)
    assert!(asm.contains("kaze_g_0"), "missing kaze_g_0:\n{}", asm);
    assert!(asm.contains("kaze_g_1"), "missing kaze_g_1:\n{}", asm);
    assert!(asm.contains("kaze_g_2"), "missing kaze_g_2:\n{}", asm);
    // str グローバルは .rodata の .Lgstr_<index> を指す
    assert!(asm.contains(".Lgstr_"), "missing .Lgstr_:\n{}", asm);
    // load_i32 の符号拡張・ptr_add の加算・グローバル参照/代入
    assert!(asm.contains("movsxd"), "missing load_i32 movsxd:\n{}", asm);
    assert!(asm.contains("add rax,"), "missing ptr_add add:\n{}", asm);
    assert!(
        asm.contains("[rip + kaze_g_"),
        "missing global rip-relative reference:\n{}",
        asm
    );
    // 出力順: .text(関数)→ main ラッパー → グローバル .data → ランタイム → .rodata
    let text_pos = asm.find(".text").expect(".text");
    let main_pos = asm.find(".globl main").expect(".globl main");
    let data_pos = asm.find(".data").expect(".data");
    let rodata_pos = asm.find(".section .rodata").expect(".rodata");
    assert!(
        text_pos < data_pos,
        "expected .data after .text:\n{}",
        asm
    );
    assert!(
        main_pos < data_pos,
        "expected .data after the main wrapper:\n{}",
        asm
    );
    assert!(
        data_pos < rodata_pos,
        "expected .data before .rodata:\n{}",
        asm
    );
}

#[test]
fn m15_no_globals_emit_asm_has_no_data() {
    // グローバルが無い入力では .data / kz_g / kaze_g_ を一切出さない(固定点互換)。
    let dir = TempDir::new("noglobals");
    let src = r#"
main() {
    print(1)
}
"#;
    fs::write(dir.path().join("main.kz"), src).expect("write");

    let emit_asm = Command::new(kaze_bin())
        .current_dir(dir.path())
        .args(["main.kz", "--emit-asm"])
        .gated_output()
        .expect("run --emit-asm");
    assert!(emit_asm.status.success(), "{:?}", emit_asm.status);
    let asm = String::from_utf8_lossy(&emit_asm.stdout).into_owned();
    assert!(!asm.contains(".data"), "unexpected .data:\n{}", asm);
    assert!(!asm.contains("kaze_g_"), "unexpected kaze_g_:\n{}", asm);

    let emit_c = Command::new(kaze_bin())
        .current_dir(dir.path())
        .args(["main.kz", "--emit-c"])
        .gated_output()
        .expect("run --emit-c");
    assert!(emit_c.status.success(), "{:?}", emit_c.status);
    let c = String::from_utf8_lossy(&emit_c.stdout).into_owned();
    assert!(!c.contains("kz_g"), "unexpected kz_g:\n{}", c);
}

#[test]
fn m15_global_names_do_not_clash_with_c() {
    // グローバル名をそのまま C の名前にしない(§21.3)。register / auto は C の
    // 予約語、linux は glibc の定義済みマクロ、kz_g0 / kaze_map_new は生成名・
    // ランタイム名と衝突しうる。両バックエンドでコンパイル・実行できること。
    let src = r#"
register: int = 1
auto: int = 2
linux: int = 3
kz_g0: int = 4
kaze_map_new: int = 5

main() {
    print(register)
    print(auto)
    print(linux)
    print(kz_g0)
    print(kaze_map_new)
    register = register + 10
    print(register)
}
"#;
    assert_both(
        "clash",
        &[("main.kz", src)],
        &[],
        "1\n2\n3\n4\n5\n11\n",
    );

    // --emit-c は連番 kz_g<index> に変換される。
    let dir = TempDir::new("clash_emit_c");
    fs::write(dir.path().join("main.kz"), src).expect("write");
    let emit_c = Command::new(kaze_bin())
        .current_dir(dir.path())
        .args(["main.kz", "--emit-c"])
        .gated_output()
        .expect("run --emit-c");
    assert!(emit_c.status.success(), "{:?}", emit_c.status);
    let c = String::from_utf8_lossy(&emit_c.stdout).into_owned();
    assert!(c.contains("kz_g0"), "expected mangled kz_g0:\n{}", c);
    assert!(c.contains("kz_g4"), "expected mangled kz_g4:\n{}", c);
}

#[test]
fn m15_c_struct_field_access_via_ptr_add() {
    // 最小の C 構造体と突き合わせ、ptr_add でフィールドオフセットを計算して
    // load_* / store_* で読み書きできることを確かめる(設計書「実機で確かめる点 8」)。
    let c_src = r#"
#include <stdbool.h>
#include <stdint.h>
#include <stdlib.h>

typedef struct {
    int32_t x;               /* offset 0 */
    int32_t y;               /* offset 4 */
    int64_t id;              /* offset 8 */
    void *next;              /* offset 16 */
    double scale;            /* offset 24 (8 バイト double) */
    bool mapped;             /* offset 32 (1 バイト bool) */
    bool initial_configured; /* offset 33 (1 バイト bool) */
} hibiki_view;

hibiki_view *hibiki_view_new(void) {
    hibiki_view *v = (hibiki_view *)malloc(sizeof(hibiki_view));
    v->x = 0;
    v->y = 0;
    v->id = 0;
    v->next = NULL;
    v->scale = 0.0;
    v->mapped = false;
    v->initial_configured = false;
    return v;
}

void hibiki_view_free(hibiki_view *v) {
    free(v);
}
"#;
    let kz_src = r#"
extern "hibiki_view_new" v_new() ptr
extern "hibiki_view_free" v_free(p: ptr)

main() {
    v = v_new()
    store_i32(v, 10)
    store_i32(ptr_add(v, 4), 20)
    store_i64(ptr_add(v, 8), 42)
    store_ptr(ptr_add(v, 16), v)
    store_f64(ptr_add(v, 24), 2.5)
    store_u8(ptr_add(v, 32), 1)
    store_u8(ptr_add(v, 33), 0)
    print(load_i32(v))
    print(load_i32(ptr_add(v, 4)))
    print(load_i64(ptr_add(v, 8)))
    print(load_ptr(ptr_add(v, 16)) == v)
    print(load_f64(ptr_add(v, 24)))
    print(load_u8(ptr_add(v, 32)))
    print(load_u8(ptr_add(v, 33)))
    v_free(v)
}
"#;
    assert_both(
        "struct",
        &[("main.kz", kz_src), ("struct.c", c_src)],
        &["--c-file", "struct.c"],
        "10\n20\n42\ntrue\n2.5\n1\n0\n",
    );
}

#[test]
fn m15_globals_and_ptr_compile_errors() {
    let cases = [
        // グローバルに list/map/pack は不許可
        "xs: [int] = []\nmain() {\n    print(1)\n}\n",
        "m: map[str, int] = {}\nmain() {\n    print(1)\n}\n",
        "pack Point {\n    x: int\n}\ng: Point = Point{ x: 1 }\nmain() {\n    print(1)\n}\n",
        // グローバルの重複
        "g: int = 1\ng: int = 2\nmain() {\n    print(g)\n}\n",
        // 関数名との衝突
        "g() int {\n    return 1\n}\ng: int = 1\nmain() {\n    print(g)\n}\n",
        // extern 名との衝突
        "extern \"foo\" g() int\ng: int = 1\nmain() {\n    print(g)\n}\n",
        // 初期化子の欠落
        "g: int\nmain() {\n    print(g)\n}\n",
        // 初期化子はリテラルと null のみ(定数式でない・変数参照・関数呼び出しはエラー)
        "g: int = 1 + 1\nmain() {\n    print(g)\n}\n",
        "g: int = x\nmain() {\n    print(g)\n}\n",
        "g: int = f()\nmain() {\n    print(g)\n}\n",
        // 型不一致(ptr グローバルは null のみ)
        "g: ptr = 1\nmain() {\n    print(g)\n}\n",
        // load_* の引数は ptr
        "main() {\n    print(load_i32(5))\n}\n",
        "main() {\n    print(load_i64(5))\n}\n",
        "main() {\n    print(load_ptr(5))\n}\n",
        "main() {\n    print(load_u8(5))\n}\n",
        "main() {\n    print(load_f64(5))\n}\n",
        // store_i32 の個数不足
        "main() {\n    p = null\n    store_i32(p)\n}\n",
        // store_i32 の第 2 引数は int
        "main() {\n    p = null\n    store_i32(p, p)\n}\n",
        // store_u8 の第 2 引数は int / store_f64 の第 2 引数は float
        "main() {\n    p = null\n    store_u8(p, 1.5)\n}\n",
        "main() {\n    p = null\n    store_f64(p, 1)\n}\n",
        // store_ptr の第 2 引数は ptr(int を渡すと型エラー)
        "main() {\n    p = null\n    store_ptr(p, 1)\n}\n",
        // ptr_add のオフセットは int
        "main() {\n    p = null\n    q = ptr_add(p, 1.0)\n}\n",
        // to_ptr の引数は int
        "main() {\n    q = to_ptr(\"x\")\n}\n",
        // ptr と int の混在比較・算術は型エラー(既存規則の維持。+/-/== に加え
        // * / & / < も代表で確認)
        "main() {\n    p = null\n    print(p == 1)\n}\n",
        "main() {\n    p = null\n    q = p + 1\n}\n",
        "main() {\n    p = null\n    q = p - 1\n}\n",
        "main() {\n    p = null\n    q = p * 1\n}\n",
        "main() {\n    p = null\n    q = p & 1\n}\n",
        "main() {\n    p = null\n    q = p < 1\n}\n",
        // 新予約語は変数名に使えない(12 語すべて)
        "main() {\n    load_i32 = 1\n}\n",
        "main() {\n    load_i64 = 1\n}\n",
        "main() {\n    load_ptr = 1\n}\n",
        "main() {\n    load_u8 = 1\n}\n",
        "main() {\n    load_f64 = 1\n}\n",
        "main() {\n    store_i32 = 1\n}\n",
        "main() {\n    store_i64 = 1\n}\n",
        "main() {\n    store_ptr = 1\n}\n",
        "main() {\n    store_u8 = 1\n}\n",
        "main() {\n    store_f64 = 1\n}\n",
        "main() {\n    ptr_add = 1\n}\n",
        "main() {\n    to_ptr = 1\n}\n",
    ];
    for (i, src) in cases.iter().enumerate() {
        assert_compile_error(&format!("err{}", i), src);
    }
}

// ---- selfhost(Stage 1)が M15 の機能をコンパイル・実行できること ----

static STAGE1: OnceLock<PathBuf> = OnceLock::new();

fn build_stage1() -> &'static PathBuf {
    STAGE1.get_or_init(|| {
        let entry = manifest_dir().join("selfhost").join("main.kz");
        let stage1 = std::env::temp_dir().join(format!("kaze_m15_stage1_{}", std::process::id()));
        let c1 = Command::new(kaze_bin())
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

#[test]
fn m15_selfhost_compiles_globals_and_ptr() {
    let stage1 = build_stage1();
    let dir = TempDir::new("selfhost");
    let src = r#"
extern "malloc" c_malloc(n: int) ptr
extern "free" c_free(p: ptr)

counter: int = 10
greeting: str = "hi"
ratio: float = 2.5

bump() {
    counter = counter + 1
}

main() {
    print(counter)
    bump()
    print(counter)
    print(greeting)
    print(ratio)
    p = c_malloc(8)
    store_i32(p, 42)
    print(load_i32(p))
    store_u8(p, 255)
    print(load_u8(p))
    store_f64(p, 2.5)
    print(load_f64(p))
    c_free(p)
}
"#;
    fs::write(dir.path().join("main.kz"), src).expect("write");
    let bin = dir.path().join("app");
    let comp = Command::new(stage1)
        .current_dir(dir.path())
        .env("KAZE_RUNTIME_C", runtime_c_path())
        .arg("main.kz")
        .arg("-o")
        .arg(&bin)
        .gated_output()
        .expect("run stage1");
    assert!(
        comp.status.success(),
        "stage1 compile failed:\n{}",
        String::from_utf8_lossy(&comp.stderr)
    );
    let out = run(&bin);
    assert_eq!(out.status.code(), Some(0), "{:?}", out.status);
    assert_eq!(
        String::from_utf8_lossy(&out.stdout),
        "10\n11\nhi\n2.5\n42\n255\n2.5\n"
    );

    // selfhost の codegen がグローバルを .data に出し、str グローバルを .rodata に
    // 置く経路も通ることを --emit-asm で確かめる。
    let emit_asm = Command::new(stage1)
        .current_dir(dir.path())
        .env("KAZE_RUNTIME_C", runtime_c_path())
        .args(["main.kz", "--emit-asm"])
        .gated_output()
        .expect("run stage1 --emit-asm");
    assert!(
        emit_asm.status.success(),
        "stage1 --emit-asm failed:\n{}",
        String::from_utf8_lossy(&emit_asm.stderr)
    );
    let asm = String::from_utf8_lossy(&emit_asm.stdout).into_owned();
    assert!(asm.contains(".data"), "stage1 missing .data:\n{}", asm);
    assert!(asm.contains("kaze_g_"), "stage1 missing kaze_g_:\n{}", asm);
    assert!(asm.contains(".rodata"), "stage1 missing .rodata:\n{}", asm);
}

#[test]
fn m15_selfhost_rejects_globals_errors() {
    // Stage 1 も M15 の型検査・エラー定位を追従していること。成功系だけでなく
    // コンパイルエラー(非 0 終了 + 'file:line:col:' 形式)を確認する。
    let stage1 = build_stage1();
    let cases = [
        // グローバルの重複
        "g: int = 1\ng: int = 2\nmain() {\n    print(g)\n}\n",
        // グローバルに list/map は不許可
        "xs: [int] = []\nmain() {\n    print(1)\n}\n",
        "m: map[str, int] = {}\nmain() {\n    print(1)\n}\n",
        // 初期化子はリテラルと null のみ(定数式でも不可)
        "g: int = 1 + 1\nmain() {\n    print(g)\n}\n",
        // 新予約語は変数名に使えない
        "main() {\n    load_i32 = 1\n}\n",
    ];
    for (i, src) in cases.iter().enumerate() {
        let dir = TempDir::new(&format!("selfhost_err{}", i));
        let src_path = dir.path().join("bad.kz");
        let bin_path = dir.path().join("bad_bin");
        fs::write(&src_path, src).expect("write bad.kz");
        let comp = Command::new(stage1)
            .env("KAZE_RUNTIME_C", runtime_c_path())
            .arg(&src_path)
            .arg("-o")
            .arg(&bin_path)
            .gated_output()
            .expect("run stage1");
        assert!(
            !comp.status.success(),
            "expected stage1 compile failure for case {}:\n{}",
            i,
            src
        );
        let stderr = String::from_utf8_lossy(&comp.stderr);
        assert!(
            has_location_prefix(&stderr, "bad.kz"),
            "expected 'bad.kz:line:col:' in stage1 stderr for case {}:\n{}",
            i,
            stderr
        );
    }
}
