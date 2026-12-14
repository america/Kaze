//! M14: C 出力バックエンド（Kaze → C → gcc -O3）の受け入れテスト。
//! 設計書 §21 に対応する。

use std::fs;
use std::os::unix::process::ExitStatusExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::RwLock;
use std::time::Instant;

static COUNTER: AtomicUsize = AtomicUsize::new(0);
/// 速度の計測中は、ほかのテストの gcc や実行ファイルと同時に走らせない。
/// ほかのテストは子プロセスを動かす間だけ読み取り側を取り、速度の計測は書き込み側を取る。
static GATE: RwLock<()> = RwLock::new(());

trait GatedOutput {
    /// 速度の計測が終わるまで待ってから、子プロセスを実行して出力を集める。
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
            "kaze_m14_{}_{}_{}",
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

/// `files` を書き出し、`main.kz` を `args` 付きでビルドして実行ファイルのパスを返す。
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
    // --c-file が無ければ、成功したコンパイルは何も出さない。
    if !args.contains(&"--c-file") {
        assert_eq!(String::from_utf8_lossy(&out.stderr), "", "with {:?}", args);
    }
    (bin, out)
}

fn run(bin: &Path) -> Output {
    Command::new(bin).gated_output().expect("run program")
}

/// 既定（C 出力）と `-O0`（アセンブリ出力）の両方で、出力が期待値と一致することを確かめる。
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

#[test]
fn m14_emit_c_prints_standalone_c() {
    let dir = TempDir::new("emit_c");
    let src = r#"
extern strlen(s: str) int
extern "abs" c_abs(x: int) int

add(a: int, b: int) int {
    return a + b
}

main() {
    print(add(strlen("ab"), c_abs(-1)))
}
"#;
    fs::write(dir.path().join("main.kz"), src).expect("write");
    // gcc も pkg-config も呼ばないので、存在しないパッケージ名でも成功する。
    let out = Command::new(kaze_bin())
        .current_dir(dir.path())
        .args(["main.kz", "--emit-c", "--pkg-config", "kaze-no-such-package"])
        .gated_output()
        .expect("run --emit-c");
    assert!(
        out.status.success(),
        "--emit-c failed:\n{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let c = String::from_utf8_lossy(&out.stdout).into_owned();
    assert!(c.contains("kaze_fn_add"), "missing kaze_fn_add:\n{}", c);
    assert!(c.contains("kaze_fn_main"), "missing kaze_fn_main:\n{}", c);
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

    // runtime.c と合わせると、同じプログラムになる。
    let bin = dir.path().join("emitted");
    let link = Command::new("gcc")
        .arg("-std=gnu11")
        .arg(&c_path)
        .arg(Path::new(env!("CARGO_MANIFEST_DIR")).join("src/runtime.c"))
        .arg("-o")
        .arg(&bin)
        .gated_output()
        .expect("run gcc");
    assert!(
        link.status.success(),
        "generated C does not link with runtime.c:\n{}",
        String::from_utf8_lossy(&link.stderr)
    );
    assert_eq!(String::from_utf8_lossy(&run(&bin).stdout), "3\n");
}

#[test]
fn m14_cli_options() {
    let dir = TempDir::new("cli");
    fs::write(dir.path().join("main.kz"), "main() {\n    print(1)\n}\n").expect("write");
    let both = Command::new(kaze_bin())
        .current_dir(dir.path())
        .args(["main.kz", "--emit-c", "--emit-asm"])
        .gated_output()
        .expect("run kaze");
    assert!(!both.status.success(), "--emit-c with --emit-asm must fail");

    // --emit-asm は -O の指定で変わらない。
    let asm = |args: &[&str]| {
        let out = Command::new(kaze_bin())
            .current_dir(dir.path())
            .arg("main.kz")
            .args(args)
            .gated_output()
            .expect("run kaze");
        assert!(out.status.success(), "{:?} failed", args);
        out.stdout
    };
    let plain = asm(&["--emit-asm"]);
    assert_eq!(plain, asm(&["--emit-asm", "-O2"]));
    assert_eq!(plain, asm(&["--emit-asm", "-O0"]));
}

const DEEP_TAIL: &str = r#"
sum_tco(n: int, acc: int) int {
    if n <= 0 {
        return acc
    }
    return sum_tco(n - 1, acc + n)
}

main() {
    print(sum_tco(10000000, 0))
}
"#;

#[test]
fn m14_self_tail_call_does_not_grow_the_stack() {
    // 既定と、後から指定した -O2 が勝つ場合の両方。
    for args in [&[][..], &["-O0", "-O2"][..]] {
        let dir = TempDir::new("tail");
        let (bin, _) = build(&dir, &[("main.kz", DEEP_TAIL)], args);
        let out = run(&bin);
        assert_eq!(out.status.code(), Some(0), "{:?}: {:?}", args, out.status);
        assert_eq!(String::from_utf8_lossy(&out.stdout), "50000005000000\n");
    }
}

#[test]
fn m14_evaluation_order_is_unchanged() {
    let src = r#"
pack P {
    x: int
    y: int
}

t(s: str, v: int) int {
    print(s)
    return v
}

sum3(a: int, b: int, c: int) int {
    return a * 100 + b * 10 + c
}

bump(xs: [int]) int {
    xs[0] = 1000
    return 1
}

main() {
    print(t("a", 1) + t("b", 2) * t("c", 3))
    print(sum3(t("d", 1), t("e", 2), t("f", 3)))
    xs = [t("g", 10), t("h", 20)]
    m: map[str, int] = {"k": t("i", 1), "l": t("j", 2)}
    p = P { y: t("y", 2), x: t("x", 1) }
    print(p.x * 10 + p.y + m["l"])
    xs[t("idx", 0)] = t("val", 99)
    print(xs[0] + bump(xs))
    print(xs[0])
    print(true and t("yes", 1) > 0)
    print(false or t("yes2", 1) > 0)
    print(false and t("no", 1) > 0)
    print(true or t("no", 1) > 0)
    n = 0
    while t("w", 3) > n {
        n = n + 1
        continue
    }
    if n == 0 {
        print("zero")
    } else if t("elif", 1) == 1 {
        print("ok")
    }
}
"#;
    let expected = "a\nb\nc\n7\nd\ne\nf\n123\ng\nh\ni\nj\nx\ny\n14\nidx\nval\n100\n1000\nyes\ntrue\nyes2\ntrue\n\
                    false\ntrue\nw\nw\nw\nw\nelif\nok\n";
    assert_both("order", &[("main.kz", src)], &[], expected);
}

#[test]
fn m14_lists_maps_and_packs_are_shared_references() {
    let src = r#"
pack Box {
    v: int
}

set_all(xs: [int], m: map[str, int], b: Box) int {
    xs[0] = 9
    m["k"] = 8
    b.v = 7
    return 0
}

main() {
    a = [1]
    m: map[str, int] = {"k": 1}
    b = Box { v: 1 }
    z = set_all(a, m, b)
    print(a[0] + m["k"] * 10 + b.v * 100)
    a2 = a
    a2[0] = 2
    print(a[0])
}
"#;
    assert_both("refs", &[("main.kz", src)], &[], "789\n2\n");
}

#[test]
fn m14_integer_semantics_are_unchanged() {
    let src = r#"
wraps(x: int) bool {
    return x + 1 < x
}

main() {
    big = 9223372036854775807
    print(big + 1)
    print(-big - 1)
    print(big * 3)
    print(wraps(big))
    print(-7 / 2)
    print(-7 % 2)
    print(7 / -2)
    n = 64
    print(1 << n)
    print(1 << 65)
    print(-16 >> 2)
    print(1 << -1)
    print(-1 >> 64)
    m = -9223372036854775807 - 1
    print(-m)
}
"#;
    let expected = "-9223372036854775808\n-9223372036854775808\n9223372036854775805\ntrue\n\
                    -3\n-1\n-3\n1\n2\n-4\n-9223372036854775808\n-1\n\
                    -9223372036854775808\n";
    assert_both("int", &[("main.kz", src)], &[], expected);
}

#[test]
fn m14_division_traps_even_if_result_is_unused() {
    let cases = [
        "main() {\n    a = 0\n    x = 1 / a\n    print(2)\n}\n",
        "main() {\n    a = 0\n    print(1 % a)\n}\n",
        "main() {\n    x = 1 / 0\n    print(2)\n}\n",
        "main() {\n    a = -9223372036854775807 - 1\n    b = -1\n    x = a / b\n    print(2)\n}\n",
        "main() {\n    a = -9223372036854775807 - 1\n    b = -1\n    x = a % b\n    print(2)\n}\n",
    ];
    for src in cases {
        for opt in [&[][..], &["-O0"][..]] {
            let dir = TempDir::new("trap");
            let (bin, _) = build(&dir, &[("main.kz", src)], opt);
            let out = run(&bin);
            assert_eq!(
                out.status.signal(),
                Some(8),
                "expected SIGFPE with {:?} for:\n{}\ngot {:?}",
                opt,
                src,
                out.status
            );
        }
    }
}

#[test]
fn m14_float_semantics_are_unchanged() {
    let src = r#"
main() {
    x = 0.0 / 0.0
    print(x == x)
    print(x != x)
    print(x < 1.0)
    print(x >= 1.0)
    print(-0.0)
    print(1.0 / 0.0)
    print(0.1 + 0.2 == 0.3)
    a = 1.0 / 3.0
    print(to_str(a * 3.0))
    print(to_int(7.9))
    print(to_float(3) / 2.0)
    print(to_int(-7.9))
    print(to_int(0.0 / 0.0))
    print(to_int(100000000000000000000.0))
}
"#;
    let expected = "false\ntrue\nfalse\nfalse\n-0\ninf\nfalse\n1\n7\n1.5\n-7\n\
                    -9223372036854775808\n-9223372036854775808\n";
    assert_both("float", &[("main.kz", src)], &[], expected);
}

#[test]
fn m14_c_reserved_names_and_string_literals() {
    let src = r#"
pack Reg {
    auto: int
    linux: str
    NULL: int
}

register(unix: int, signed: int) int {
    return unix - signed
}

main() {
    linux = 5
    unix = 2
    auto = register(linux, unix)
    int64_t = 7
    errno = 1
    stdin = "s"
    NULL = 4
    kaze_list_new = [1, 2]
    printf = len(kaze_list_new)
    asm = Reg { auto: auto, linux: "L", NULL: NULL }
    print(auto + int64_t + errno + NULL + printf)
    print(stdin + asm.linux)
    print(asm.auto + asm.NULL)
    print("日本語123 \" \\ \t| ??= %d %s")
    print("a\r\nb")
    stdout = 1
    size_t = 2
    print(stdout + size_t)
    print(len("日本語"))
}
"#;
    let expected = "17\nsL\n7\n日本語123 \" \\ \t| ??= %d %s\na\r\nb\n3\n9\n";
    assert_both("names", &[("main.kz", src)], &[], expected);
}

#[test]
fn m14_shadowing_and_loops_are_unchanged() {
    let src = r#"
main() {
    x = 1
    if true {
        x: int = x + 100
        print(x)
        x = x + 1
        print(x)
    }
    print(x)
    if true {
        x = x + 10
    }
    print(x)
    for x in range(3) {
        print(x)
        x = 50
    }
    print(x)
    ys = [1]
    for y in ys {
        if len(ys) < 4 {
            push(ys, y + 1)
        }
    }
    print(len(ys))
    acc = 0
    i = 0
    while i < 20 {
        i = i + 1
        if i % 2 == 0 {
            continue
        }
        if i > 11 {
            break
        }
        for j in range(i) {
            if j == 2 {
                break
            }
            acc = acc + 1
        }
    }
    print(acc)
    total = 0
    for k in range(5) {
        if k == 1 {
            continue
        }
        total = total + k
    }
    print(total)
}
"#;
    let expected = "101\n102\n1\n11\n0\n1\n2\n11\n4\n11\n9\n";
    assert_both("loops", &[("main.kz", src)], &[], expected);
}

#[test]
fn m14_falling_off_a_function_returns_the_empty_value() {
    let src = r#"
pack Inner {
    name: str
    tags: [str]
}

pack Outer {
    n: int
    inner: Inner
    f: float
    p: ptr
    ok: bool
    m: map[str, int]
}

s(n: int) str {
    if n > 0 {
        return "a"
    }
}

l(n: int) [int] {
    if n > 0 {
        return [1]
    }
}

d(n: int) map[str, int] {
    if n > 0 {
        return {"a": 1}
    }
}

o(n: int) Outer {
    if n > 0 {
        return o(0)
    }
}

f(n: int) float {
    if n > 0 {
        return 1.5
    }
}

b(n: int) bool {
    if n > 0 {
        return true
    }
}

i(n: int) int {
    if n > 0 {
        return 1
    }
}

p(n: int) ptr {
    if n > 0 {
        return null
    }
}

main() {
    print("[" + s(0) + "]")
    print(len(l(0)))
    print(len(d(0)))
    x = o(0)
    print(x.n)
    print("[" + x.inner.name + "]")
    print(len(x.inner.tags))
    print(x.f)
    print(x.p == null)
    print(x.ok)
    print(len(x.m))
    print(f(0))
    print(b(0))
    print(i(0))
    print(p(0) == null)
}
"#;
    let expected = "[]\n0\n0\n0\n[]\n0\n0\ntrue\nfalse\n0\n0\nfalse\n0\ntrue\n";
    assert_both("empty", &[("main.kz", src)], &[], expected);
}

#[test]
fn m14_exit_codes_and_runtime_errors() {
    let cases: [(&str, i32, &str); 4] = [
        ("main() {\n    return 300\n}\n", 44, ""),
        ("main() {\n    return\n}\n", 0, ""),
        ("main() {\n    exit(3)\n}\n", 3, ""),
        (
            "main() {\n    xs = [1]\n    x = xs[5]\n}\n",
            1,
            "kaze: list index out of range\n",
        ),
    ];
    for (src, code, stderr) in cases {
        for opt in [&[][..], &["-O0"][..]] {
            let dir = TempDir::new("exit");
            let (bin, _) = build(&dir, &[("main.kz", src)], opt);
            let out = run(&bin);
            assert_eq!(out.status.code(), Some(code), "{:?}\n{}", opt, src);
            assert_eq!(String::from_utf8_lossy(&out.stderr), stderr);
        }
    }
}

#[test]
fn m14_extern_declarations_do_not_clash_with_c() {
    let src = r#"
extern "abs" register(x: int) int
extern strlen(s: str) int
extern "strlen" strlen_extra(s: str, unused: int) int
extern puts(s: str)
extern "malloc" c_malloc(n: int) ptr
extern "free" c_free(p: ptr)

main() {
    print(register(-3))
    print(strlen("abcd"))
    print(strlen_extra("ab", 9))
    puts("from puts")
    mem = c_malloc(16)
    print(mem != null)
    c_free(mem)
}
"#;
    assert_both("extern", &[("main.kz", src)], &[], "3\n4\n2\nfrom puts\ntrue\n");

    // 生成した C への警告は、利用者に見せない。
    let dir = TempDir::new("quiet");
    let (_, out) = build(&dir, &[("main.kz", src)], &[]);
    assert_eq!(String::from_utf8_lossy(&out.stderr), "");
}

#[test]
fn m14_c_files_can_call_kaze_functions() {
    let glue = r#"
#include <stdint.h>
int64_t kaze_fn_triple(int64_t x);
double kaze_fn_half(double x);
int64_t glue_triple(void) { return kaze_fn_triple(14); }
double glue_half(void) { return kaze_fn_half(5.0); }
int64_t glue_callback(void *cb, int64_t x) {
    return ((int64_t (*)(int64_t))cb)(x);
}
"#;
    // triple と half は、Kaze 側からは呼ばない（最適化で消えてはいけない）。
    let src = r#"
extern glue_triple() int
extern glue_half() float
extern glue_callback(cb: ptr, x: int) int

triple(x: int) int {
    return x * 3
}

half(x: float) float {
    return x / 2.0
}

twice(x: int) int {
    return x * 2
}

main() {
    print(glue_triple())
    print(glue_half())
    print(glue_callback(fn_ptr(twice), 21))
}
"#;
    assert_both(
        "cfile",
        &[("glue.c", glue), ("main.kz", src)],
        &["--c-file", "glue.c"],
        "42\n2.5\n42\n",
    );
}

/// 5 回実行して最短の秒数と出力を返す。
fn best_of_5(bin: &Path) -> (f64, Vec<u8>) {
    let mut best = f64::MAX;
    let mut stdout = Vec::new();
    for _ in 0..5 {
        let start = Instant::now();
        // 呼び出し側が書き込み側を持っているので、ここでは読み取り側を取らない。
        let out = Command::new(bin).output().expect("run program");
        best = best.min(start.elapsed().as_secs_f64());
        assert_eq!(out.status.code(), Some(0), "{:?}", out.status);
        stdout = out.stdout;
    }
    (best, stdout)
}

/// 同じ処理を書いた Kaze と C を比べ、Kaze が C の `limit` 倍以内であることを確かめる。
fn assert_speed(name: &str, kz: &str, c: &str, limit: f64) {
    let dir = TempDir::new(name);
    let (kz_bin, _) = build(&dir, &[("main.kz", kz)], &[]);
    let c_path = dir.path().join("ref.c");
    let c_bin = dir.path().join("ref");
    fs::write(&c_path, c).expect("write c");
    assert!(Command::new("gcc")
        .arg("-O2")
        .arg(&c_path)
        .arg("-o")
        .arg(&c_bin)
        .gated_output()
        .expect("compile c")
        .status
        .success());

    let _guard = GATE.write().unwrap_or_else(|e| e.into_inner());
    let (kz_time, kz_out) = best_of_5(&kz_bin);
    let (c_time, c_out) = best_of_5(&c_bin);
    assert_eq!(kz_out, c_out);
    assert!(
        kz_time <= c_time * limit,
        "Kaze {:.3}s is more than {}x of C {:.3}s",
        kz_time,
        limit,
        c_time
    );
}

#[test]
fn m14_speed_of_calls_and_arithmetic_is_close_to_c() {
    let kz = r#"
fib(n: int) int {
    if n <= 1 {
        return n
    }
    return fib(n - 1) + fib(n - 2)
}

sum_loop(n: int) int {
    s = 0
    i = 0
    while i < n {
        s = s + (i * 3 + 1) % 97
        i = i + 1
    }
    return s
}

main() {
    print(fib(38))
    print(sum_loop(100000000))
}
"#;
    let c = r#"
#include <stdint.h>
#include <stdio.h>
__attribute__((noinline)) int64_t fib(int64_t n) {
    if (n <= 1) return n;
    return fib(n - 1) + fib(n - 2);
}
__attribute__((noinline)) int64_t sum_loop(int64_t n) {
    int64_t s = 0;
    for (int64_t i = 0; i < n; i++) s += (i * 3 + 1) % 97;
    return s;
}
int main(void) {
    printf("%ld\n", fib(38));
    printf("%ld\n", sum_loop(100000000));
    return 0;
}
"#;
    assert_speed("speed_calc", kz, c, 1.2);
}

#[test]
fn m14_speed_of_list_reads_is_close_to_c() {
    let kz = r#"
main() {
    xs = range(1000000)
    s = 0
    i = 0
    while i < 200 {
        j = 0
        n = len(xs)
        while j < n {
            s = s + xs[j]
            j = j + 1
        }
        i = i + 1
    }
    print(s)
}
"#;
    let c = r#"
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
int main(void) {
    int64_t n = 1000000, *xs = malloc(n * sizeof *xs);
    for (int64_t k = 0; k < n; k++) xs[k] = k;
    int64_t s = 0;
    for (int64_t i = 0; i < 200; i++) {
        for (int64_t j = 0; j < n; j++) s += xs[j];
        __asm__ volatile("" : "+r"(s) : : "memory");
    }
    printf("%ld\n", s);
    return 0;
}
"#;
    assert_speed("speed_list", kz, c, 1.5);
}
