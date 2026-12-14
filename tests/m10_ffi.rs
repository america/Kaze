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
            "kaze_m10_test_{}_{}_{}",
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
fn m10_bitwise_operators_and_precedence() {
    let res = compile_and_run(
        "bitwise",
        r#"
main() {
    print(12 & 10)
    print(12 | 10)
    print(12 ^ 10)
    print(1 << 4)
    print(32 >> 2)
    print(-8 >> 1)
    flags = 1 | 4 | 8
    print(flags & 4 == 4)
    print(flags & 2 == 0)
    print(1 + 2 << 3)
}
"#,
    );
    assert_eq!(res.stdout, "8\n14\n6\n16\n8\n-4\ntrue\ntrue\n24\n");
    assert_eq!(res.exit_code, 0);
}

#[test]
fn m10_ptr_and_null_semantics() {
    let res = compile_and_run(
        "ptr_null",
        r#"
id_ptr(p: ptr) ptr {
    return p
}

default_ptr() ptr {
    x = 1
}

main() {
    p = null
    q: ptr = id_ptr(p)
    r = default_ptr()
    print(p == null)
    print(p != null)
    print(q == r)
    print(p)
}
"#,
    );
    let lines: Vec<&str> = res.stdout.lines().collect();
    assert_eq!(lines.len(), 4, "stdout:\n{}", res.stdout);
    assert_eq!(lines[0], "true");
    assert_eq!(lines[1], "false");
    assert_eq!(lines[2], "true");
    assert!(lines[3].starts_with("0x"), "expected hex ptr, got {}", lines[3]);
    assert_eq!(res.exit_code, 0);
}

#[test]
fn m10_extern_libc_strlen_malloc_free() {
    let res = compile_and_run(
        "extern_libc",
        r#"
extern "strlen" c_strlen(s: str) int
extern "malloc" c_malloc(n: int) ptr
extern "free" c_free(p: ptr)

main() {
    print(c_strlen("hello kaze"))
    buf = c_malloc(64)
    print(buf != null)
    c_free(buf)
}
"#,
    );
    assert_eq!(res.stdout, "10\ntrue\n");
    assert_eq!(res.exit_code, 0);
}

#[test]
fn m10_extern_with_c_file_six_args() {
    let res = compile_and_run_opts(
        "c_file",
        &[
            (
                "glue.c",
                r#"
#include <stdint.h>
#include <string.h>

int64_t glue_sum6(int64_t a, int64_t b, int64_t c, int64_t d, int64_t e, int64_t f) {
    return a * 1 + b * 2 + c * 3 + d * 4 + e * 5 + f * 6;
}

int64_t glue_str_and_flag(const char *s, int64_t flag) {
    return (int64_t)strlen(s) + (flag ? 100 : 0);
}
"#,
            ),
            (
                "main.kz",
                r#"
extern glue_sum6(a: int, b: int, c: int, d: int, e: int, f: int) int
extern glue_str_and_flag(s: str, flag: bool) int

main() {
    print(glue_sum6(1, 2, 3, 4, 5, 6))
    print(glue_str_and_flag("kaze", true))
    print(glue_str_and_flag("kaze", false))
}
"#,
            ),
        ],
        "main.kz",
        &["--c-file", "glue.c"],
    );
    assert_eq!(res.stdout, "91\n104\n4\n");
    assert_eq!(res.exit_code, 0);
}

#[test]
fn m10_extern_via_use_file() {
    let res = compile_and_run_opts(
        "extern_use",
        &[
            ("ffi.kz", "extern \"strlen\" c_strlen(s: str) int\n"),
            (
                "main.kz",
                "use \"ffi.kz\"\nmain() {\n    print(c_strlen(\"wayland\"))\n}\n",
            ),
        ],
        "main.kz",
        &[],
    );
    assert_eq!(res.stdout, "7\n");
    assert_eq!(res.exit_code, 0);
}

#[test]
fn m10_pkg_config_wayland_server_display() {
    let res = compile_and_run_opts(
        "wayland_pkg",
        &[(
            "main.kz",
            r#"
extern wl_display_create() ptr
extern wl_display_destroy(display: ptr)

main() {
    dpy = wl_display_create()
    print(dpy != null)
    if dpy != null {
        wl_display_destroy(dpy)
    }
    print("wayland_ok")
}
"#,
        )],
        "main.kz",
        &["--pkg-config", "wayland-server"],
    );
    assert_eq!(res.stdout, "true\nwayland_ok\n");
    assert_eq!(res.exit_code, 0);
}

#[test]
fn m10_link_library_flag_wayland() {
    let res = compile_and_run_opts(
        "link_l",
        &[(
            "main.kz",
            r#"
extern wl_display_create() ptr
extern wl_display_destroy(display: ptr)

main() {
    dpy = wl_display_create()
    print(dpy != null)
    wl_display_destroy(dpy)
}
"#,
        )],
        "main.kz",
        &["-l", "wayland-server"],
    );
    assert_eq!(res.stdout, "true\n");
    assert_eq!(res.exit_code, 0);
}

#[test]
fn m10_emit_asm_uses_raw_extern_symbol() {
    let dir = TempDir::new("emit_extern");
    let src = dir.path().join("main.kz");
    fs::write(
        &src,
        "extern \"strlen\" c_strlen(s: str) int\nmain() {\n    print(c_strlen(\"abc\"))\n}\n",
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
        asm.contains("call strlen@PLT"),
        "expected raw C symbol call strlen@PLT in asm:\n{}",
        asm
    );
    assert!(
        !asm.contains("kaze_fn_c_strlen"),
        "extern function must not be mangled as kaze_fn_:\n{}",
        asm
    );
}

#[test]
fn m10_err_bitwise_and_ptr_types() {
    assert_compile_error("err_bit_str", "main() {\n    x = \"a\" & 1\n}\n");
    assert_compile_error("err_bit_bool", "main() {\n    x = true | false\n}\n");
    assert_compile_error("err_ptr_int_eq", "main() {\n    b = null == 0\n}\n");
    assert_compile_error("err_ptr_add", "main() {\n    p = null + 1\n}\n");
}

#[test]
fn m10_err_extern_sema() {
    assert_compile_error(
        "err_ext_arity",
        "extern \"strlen\" c_strlen(s: str) int\nmain() {\n    print(c_strlen())\n}\n",
    );
    assert_compile_error(
        "err_ext_type",
        "extern \"strlen\" c_strlen(s: str) int\nmain() {\n    print(c_strlen(123))\n}\n",
    );
    assert_compile_error(
        "err_ext_dup",
        "extern foo() int\nfoo() int {\n    return 1\n}\nmain() {\n    print(foo())\n}\n",
    );
    assert_compile_error(
        "err_ext_void_val",
        "extern \"free\" c_free(p: ptr)\nmain() {\n    x = c_free(null)\n}\n",
    );
    assert_compile_error(
        "err_ext_7_params",
        "extern f(a: int, b: int, c: int, d: int, e: int, f: int, g: int) int\nmain() {\n    return 0\n}\n",
    );
}

#[test]
fn m10_err_cli_ffi_options() {
    let dir = TempDir::new("err_cli_ffi");
    let src = dir.path().join("main.kz");
    fs::write(&src, "main() {\n    return 0\n}\n").expect("write src");

    for flag in ["-l", "--c-file", "--pkg-config"] {
        let out = Command::new(kaze_bin())
            .arg(&src)
            .arg(flag)
            .output()
            .expect("run missing flag val");
        assert!(!out.status.success(), "expected error for missing {}", flag);
        assert!(!String::from_utf8_lossy(&out.stderr).trim().is_empty());
    }

    let bad_pkg = Command::new(kaze_bin())
        .arg(&src)
        .arg("--pkg-config")
        .arg("definitely_nonexistent_pkg_99999")
        .arg("-o")
        .arg(dir.path().join("out"))
        .output()
        .expect("run bad pkg-config");
    assert!(!bad_pkg.status.success());
    assert!(!String::from_utf8_lossy(&bad_pkg.stderr).trim().is_empty());
}

#[test]
fn m10_err_reserved_keywords() {
    assert_compile_error("err_kw_extern", "main() {\n    extern = 1\n}\n");
    assert_compile_error("err_kw_ptr", "main() {\n    ptr = 1\n}\n");
    assert_compile_error("err_kw_null", "main() {\n    null = 1\n}\n");
}
