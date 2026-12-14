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
            "kaze_m11_test_{}_{}_{}",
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

struct RunResult {
    exit_code: i32,
    stdout: String,
    stderr: String,
}

fn compile_and_run_opts(
    name: &str,
    files: &[(&str, &str)],
    main_file: &str,
    extra_args: &[&str],
) -> RunResult {
    let dir = TempDir::new(name);
    for (rel, content) in files {
        let full = dir.path().join(rel);
        if let Some(parent) = full.parent() {
            fs::create_dir_all(parent).expect("mkdir parent");
        }
        fs::write(&full, content).expect("write file");
    }
    let src_path = dir.path().join(main_file);
    let bin_path = dir.path().join("test_bin");

    let mut cmd = Command::new(kaze_bin());
    cmd.current_dir(dir.path())
        .arg(&src_path)
        .arg("-o")
        .arg(&bin_path);
    for a in extra_args {
        cmd.arg(a);
    }
    let compile = cmd.output().expect("failed to execute kaze");
    assert!(
        compile.status.success(),
        "compile failed (status={:?})\nstdout:\n{}\nstderr:\n{}",
        compile.status.code(),
        String::from_utf8_lossy(&compile.stdout),
        String::from_utf8_lossy(&compile.stderr),
    );

    let run = Command::new(&bin_path)
        .output()
        .expect("failed to execute compiled binary");
    RunResult {
        exit_code: run
            .status
            .code()
            .expect("compiled binary terminated by signal"),
        stdout: String::from_utf8_lossy(&run.stdout).into_owned(),
        stderr: String::from_utf8_lossy(&run.stderr).into_owned(),
    }
}

fn compile_and_run(name: &str, src: &str) -> RunResult {
    compile_and_run_opts(name, &[("test.kz", src)], "test.kz", &[])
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
        .output()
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

fn has_location_prefix(stderr: &str, filename: &str) -> bool {
    let Some(pos) = stderr.find(filename) else {
        return false;
    };
    let rest = &stderr[pos + filename.len()..];
    let mut parts = rest.splitn(4, ':');
    let empty = parts.next();
    let line = parts.next();
    let col = parts.next();
    let msg = parts.next();
    matches!(
        (empty, line, col, msg),
        (Some(""), Some(l), Some(c), Some(m))
            if !l.is_empty()
                && l.chars().all(|ch| ch.is_ascii_digit())
                && !c.is_empty()
                && c.chars().all(|ch| ch.is_ascii_digit())
                && !m.trim().is_empty()
    )
}

#[test]
fn m11_float_arithmetic_and_comparisons() {
    let res = compile_and_run(
        "float_arith",
        r#"
main() {
    a = 1.5
    b: float = 2.5
    print(a + b)
    print(b - a)
    print(a * 2.0)
    print(7.0 / 2.0)
    print(-a)
    print(+b)
    print(1.5 < 2.0)
    print(2.0 <= 2.0)
    print(3.5 > 2.0)
    print(3.5 >= 4.0)
    print(1.5 == 1.5)
    print(1.5 != 2.5)
    eprint(0.25)
}
"#,
    );
    assert_eq!(
        res.stdout,
        "4\n1\n3\n3.5\n-1.5\n2.5\ntrue\ntrue\ntrue\nfalse\ntrue\ntrue\n"
    );
    assert_eq!(res.stderr, "0.25\n");
    assert_eq!(res.exit_code, 0);
}

#[test]
fn m11_float_conversions() {
    let res = compile_and_run(
        "float_conv",
        r#"
main() {
    print(to_float(5) + 0.5)
    print(to_float(-3))
    print(to_float("2.25") * 2.0)
    print(to_int(3.9))
    print(to_int(-3.9))
    print("v=" + to_str(1.25))
}
"#,
    );
    assert_eq!(res.stdout, "5.5\n-3\n4.5\n3\n-3\nv=1.25\n");
    assert_eq!(res.exit_code, 0);
}

#[test]
fn m11_float_collections_and_pack() {
    let res = compile_and_run(
        "float_coll",
        r#"
pack Vec2 {
    x: float,
    y: float
}

default_float() float {
    n = 1
}

main() {
    xs = [1.5, 2.5]
    push(xs, 3.5)
    xs[0] = 0.5
    print(xs[0] + xs[1] + xs[2])

    m = {"scale": 1.25}
    m["dpi"] = 96.5
    print(m["scale"] + m["dpi"])

    v = Vec2 { x: 10.5, y: 20.25 }
    v.x = v.x + 1.5
    print(v.x + v.y)

    print(default_float())
}
"#,
    );
    assert_eq!(res.stdout, "6.5\n97.75\n32.25\n0\n");
    assert_eq!(res.exit_code, 0);
}

#[test]
fn m11_float_functions_and_extern_abi() {
    let res = compile_and_run_opts(
        "float_abi",
        &[
            (
                "glue.c",
                r#"
#include <stdint.h>

double c_mix(int64_t a, double x, int64_t b, double y, int64_t c, double z) {
    return (double)a * x + (double)b * y + (double)c * z;
}
"#,
            ),
            (
                "main.kz",
                r#"
extern sqrt(x: float) float
extern hypot(x: float, y: float) float
extern c_mix(a: int, x: float, b: int, y: float, c: int, z: float) float

kaze_mix(a: int, x: float, b: int, y: float) float {
    return to_float(a + b) + x * y
}

main() {
    print(kaze_mix(2, 1.5, 3, 2.0))
    print(sqrt(9.0))
    print(hypot(3.0, 4.0))
    print(c_mix(2, 1.5, 4, 0.5, 10, 0.25))
}
"#,
            ),
        ],
        "main.kz",
        &["--c-file", "glue.c", "-l", "m"],
    );
    assert_eq!(res.stdout, "8\n3\n5\n7.5\n");
    assert_eq!(res.exit_code, 0);
}

#[test]
fn m11_callback_from_c_int_and_float() {
    let res = compile_and_run_opts(
        "cb_c",
        &[
            (
                "cb_mod.kz",
                r#"
mod_double(x: int) int {
    return x * 2
}
"#,
            ),
            (
                "glue.c",
                r#"
#include <stdint.h>

int64_t call_int_cb(void *cb, int64_t a, int64_t b) {
    int64_t (*fn)(int64_t, int64_t) = (int64_t (*)(int64_t, int64_t))cb;
    return fn(a, b);
}

void call_void_cb(void *cb, int64_t x) {
    void (*fn)(int64_t) = (void (*)(int64_t))cb;
    fn(x);
}

double call_float_cb(void *cb, int64_t a, double x) {
    double (*fn)(int64_t, double) = (double (*)(int64_t, double))cb;
    return fn(a, x);
}

int64_t call_unary_cb(void *cb, int64_t x) {
    int64_t (*fn)(int64_t) = (int64_t (*)(int64_t))cb;
    return fn(x);
}
"#,
            ),
            (
                "main.kz",
                r#"
use "cb_mod.kz"

extern call_int_cb(cb: ptr, a: int, b: int) int
extern call_void_cb(cb: ptr, x: int)
extern call_float_cb(cb: ptr, a: int, x: float) float
extern call_unary_cb(cb: ptr, x: int) int

on_add(a: int, b: int) int {
    return a * 10 + b
}

on_notify(x: int) {
    print(x + 100)
}

on_scale(a: int, x: float) float {
    return to_float(a) * x
}

main() {
    print(call_int_cb(fn_ptr(on_add), 3, 7))
    call_void_cb(fn_ptr(on_notify), 23)
    print(call_float_cb(fn_ptr(on_scale), 4, 1.25))
    print(call_unary_cb(fn_ptr(mod_double), 21))
}
"#,
            ),
        ],
        "main.kz",
        &["--c-file", "glue.c"],
    );
    assert_eq!(res.stdout, "37\n123\n5\n42\n");
    assert_eq!(res.exit_code, 0);
}

#[test]
fn m11_callback_wayland_wl_listener() {
    let res = compile_and_run_opts(
        "cb_wayland",
        &[
            (
                "wl_glue.c",
                r#"
#include <wayland-server-core.h>

static struct wl_listener destroy_listener;

void register_destroy_cb(struct wl_display *dpy, void *cb) {
    destroy_listener.notify = (wl_notify_func_t)cb;
    wl_display_add_destroy_listener(dpy, &destroy_listener);
}
"#,
            ),
            (
                "main.kz",
                r#"
extern wl_display_create() ptr
extern wl_display_destroy(display: ptr)
extern register_destroy_cb(display: ptr, cb: ptr)

on_display_destroy(listener: ptr, data: ptr) {
    print(listener != null)
    print(data != null)
    print("wl_destroy_callback_ok")
}

main() {
    dpy = wl_display_create()
    print(dpy != null)
    register_destroy_cb(dpy, fn_ptr(on_display_destroy))
    wl_display_destroy(dpy)
    print("after_destroy")
}
"#,
            ),
        ],
        "main.kz",
        &["--pkg-config", "wayland-server", "--c-file", "wl_glue.c"],
    );
    assert_eq!(
        res.stdout,
        "true\ntrue\ntrue\nwl_destroy_callback_ok\nafter_destroy\n"
    );
    assert_eq!(res.exit_code, 0);
}

#[test]
fn m11_free_list_map_pack() {
    let res = compile_and_run(
        "free_mem",
        r#"
pack Point {
    x: float,
    y: float
}

main() {
    i = 0
    while i < 2000 {
        xs = [i, i + 1, i + 2]
        free_list(xs)

        m = {"k": i}
        free_map(m)

        p = Point { x: 1.0, y: 2.0 }
        free_pack(p)

        i = i + 1
    }

    ss = ["a", "b"]
    free_list(ss)

    fs = [1.5, 2.5]
    free_list(fs)

    print("freed_ok")
}
"#,
    );
    assert_eq!(res.stdout, "freed_ok\n");
    assert_eq!(res.exit_code, 0);
}

#[test]
fn m11_emit_asm_float_and_fn_ptr() {
    let dir = TempDir::new("emit_m11");
    let src = dir.path().join("main.kz");
    fs::write(
        &src,
        r#"
handler(x: int) int {
    return x + 1
}

main() {
    p = fn_ptr(handler)
    a = 1.5 + 2.5
    print(a < 5.0)
    print(p != null)
}
"#,
    )
    .expect("write src");

    let out = Command::new(kaze_bin())
        .current_dir(dir.path())
        .arg(&src)
        .arg("--emit-asm")
        .output()
        .expect("run --emit-asm");
    assert!(
        out.status.success(),
        "--emit-asm failed\nstderr:\n{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let asm = String::from_utf8_lossy(&out.stdout);
    assert!(
        asm.contains("lea rax, [rip + kaze_fn_handler]"),
        "expected RIP-relative function address load in asm:\n{}",
        asm
    );
    assert!(
        asm.contains("addsd"),
        "expected addsd instruction in asm:\n{}",
        asm
    );
    assert!(
        asm.contains("ucomisd"),
        "expected ucomisd instruction in asm:\n{}",
        asm
    );
}

#[test]
fn m11_float_str_to_float_runtime_error() {
    let res = compile_and_run(
        "bad_to_float",
        r#"
main() {
    x = to_float("abc")
    print(x)
}
"#,
    );
    assert_ne!(res.exit_code, 0, "expected runtime failure");
    assert!(
        res.stderr.contains("kaze:"),
        "expected 'kaze:' error message in stderr, got:\n{}",
        res.stderr
    );
}

#[test]
fn m11_err_float_type_mismatch() {
    assert_compile_error("err_f_add_int", "main() {\n    x = 1 + 1.5\n}\n");
    assert_compile_error("err_f_eq_int", "main() {\n    b = 1 == 1.0\n}\n");
    assert_compile_error("err_f_mod", "main() {\n    x = 1.5 % 1.0\n}\n");
    assert_compile_error("err_f_bit", "main() {\n    x = 1.5 & 1.0\n}\n");
    assert_compile_error(
        "err_f_cond",
        "main() {\n    if 1.0 {\n        print(1)\n    }\n}\n",
    );
}

#[test]
fn m11_err_fn_ptr_invalid() {
    assert_compile_error(
        "err_fn_ptr_undef",
        "main() {\n    p = fn_ptr(no_such)\n}\n",
    );
    assert_compile_error(
        "err_fn_ptr_extern",
        "extern \"strlen\" c_strlen(s: str) int\nmain() {\n    p = fn_ptr(c_strlen)\n}\n",
    );
    assert_compile_error(
        "err_fn_ptr_builtin",
        "main() {\n    p = fn_ptr(print)\n}\n",
    );
    assert_compile_error(
        "err_fn_ptr_var",
        "main() {\n    x = 1\n    p = fn_ptr(x)\n}\n",
    );
    assert_compile_error("err_fn_ptr_empty", "main() {\n    p = fn_ptr()\n}\n");
}

#[test]
fn m11_err_free_invalid_types() {
    assert_compile_error("err_free_list_int", "main() {\n    free_list(1)\n}\n");
    assert_compile_error("err_free_map_list", "main() {\n    free_map([1])\n}\n");
    assert_compile_error("err_free_pack_str", "main() {\n    free_pack(\"a\")\n}\n");
    assert_compile_error(
        "err_free_void_val",
        "main() {\n    xs = [1, 2]\n    x = free_list(xs)\n}\n",
    );
}

#[test]
fn m11_err_reserved_keywords() {
    assert_compile_error("err_kw_float", "main() {\n    float = 1\n}\n");
    assert_compile_error("err_kw_fn_ptr", "main() {\n    fn_ptr = 1\n}\n");
    assert_compile_error("err_kw_to_float", "main() {\n    to_float = 1\n}\n");
    assert_compile_error("err_kw_free_list", "main() {\n    free_list = 1\n}\n");
    assert_compile_error("err_kw_free_map", "main() {\n    free_map = 1\n}\n");
    assert_compile_error("err_kw_free_pack", "main() {\n    free_pack = 1\n}\n");
}

#[test]
fn m11_err_float_conversion_types() {
    assert_compile_error("err_to_float_bool", "main() {\n    x = to_float(true)\n}\n");
    assert_compile_error("err_to_int_bool", "main() {\n    x = to_int(true)\n}\n");
    assert_compile_error("err_to_str_null", "main() {\n    s = to_str(null)\n}\n");
}
