use std::fs;
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{mpsc, OnceLock};
use std::thread;
use std::time::{Duration, Instant};

static COUNTER: AtomicUsize = AtomicUsize::new(0);
static BOOTSTRAP_BINS: OnceLock<(PathBuf, PathBuf)> = OnceLock::new();

struct TempDir {
    path: PathBuf,
}

impl TempDir {
    fn new(prefix: &str) -> Self {
        let id = COUNTER.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "kaze_m13_test_{}_{}_{}",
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
        let stage1 = std::env::temp_dir().join(format!("kaze_m13_stage1_{}", pid));
        let stage2 = std::env::temp_dir().join(format!("kaze_m13_stage2_{}", pid));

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

struct RunResult {
    exit_code: i32,
    stdout: String,
    stderr: String,
}

fn stage2_compile_and_run_opts(
    name: &str,
    files: &[(&str, &str)],
    main_file: &str,
    extra_args: &[&str],
) -> RunResult {
    let (_, stage2) = build_stage1_and_stage2();
    let dir = TempDir::new(name);
    for (rel, content) in files {
        let full = dir.path().join(rel);
        if let Some(parent) = full.parent() {
            fs::create_dir_all(parent).expect("mkdir parent");
        }
        fs::write(&full, content).expect("write file");
    }
    let src_path = dir.path().join(main_file);
    let bin_path = dir.path().join("app");

    let mut cmd = Command::new(stage2);
    cmd.current_dir(dir.path())
        .env("KAZE_RUNTIME_C", runtime_c_path())
        .arg(&src_path)
        .arg("-o")
        .arg(&bin_path);
    for a in extra_args {
        cmd.arg(a);
    }
    let comp = cmd.output().expect("failed to execute stage2");
    assert!(
        comp.status.success(),
        "stage2 compile failed (status={:?})\nstdout:\n{}\nstderr:\n{}",
        comp.status.code(),
        String::from_utf8_lossy(&comp.stdout),
        String::from_utf8_lossy(&comp.stderr),
    );

    let run = Command::new(&bin_path).output().expect("failed to run app");
    RunResult {
        exit_code: run.status.code().expect("terminated by signal"),
        stdout: String::from_utf8_lossy(&run.stdout).into_owned(),
        stderr: String::from_utf8_lossy(&run.stderr).into_owned(),
    }
}

fn send_sigterm(child: &Child) {
    let _ = Command::new("kill")
        .arg("-TERM")
        .arg(child.id().to_string())
        .status();
}

fn wait_with_timeout(child: &mut Child, timeout: Duration) -> std::process::ExitStatus {
    let start = Instant::now();
    loop {
        if let Some(status) = child.try_wait().expect("try_wait failed") {
            return status;
        }
        if start.elapsed() >= timeout {
            let _ = child.kill();
            let _ = child.wait();
            panic!("process did not exit within {:?}", timeout);
        }
        thread::sleep(Duration::from_millis(25));
    }
}

fn spawn_line_reader<R: std::io::Read + Send + 'static>(reader: R) -> mpsc::Receiver<String> {
    let (tx, rx) = mpsc::channel();
    thread::spawn(move || {
        let buf = BufReader::new(reader);
        for line in buf.lines() {
            match line {
                Ok(l) => {
                    if tx.send(l).is_err() {
                        break;
                    }
                }
                Err(_) => break,
            }
        }
    });
    rx
}

fn wait_for_line<F>(rx: &mpsc::Receiver<String>, timeout: Duration, mut pred: F) -> String
where
    F: FnMut(&str) -> bool,
{
    let deadline = Instant::now() + timeout;
    let mut seen = Vec::new();
    loop {
        let now = Instant::now();
        if now >= deadline {
            panic!("timed out waiting for line; seen:\n{}", seen.join("\n"));
        }
        match rx.recv_timeout(deadline - now) {
            Ok(line) => {
                if pred(&line) {
                    return line;
                }
                seen.push(line);
            }
            Err(_) => {
                panic!("stream ended before expected line; seen:\n{}", seen.join("\n"));
            }
        }
    }
}

#[test]
fn m13_stage1_stage2_fixed_point() {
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

    assert!(!asm1.stdout.is_empty(), "empty asm");
    assert_eq!(
        asm1.stdout, asm2.stdout,
        "fixed-point mismatch between stage1 and stage2"
    );
}

#[test]
fn m13_stage2_compiles_m10_ffi_and_bitwise() {
    let res = stage2_compile_and_run_opts(
        "s2_m10",
        &[
            (
                "glue.c",
                r#"
#include <stdint.h>
int64_t c_combine(int64_t a, int64_t b, int64_t c) {
    return a * 100 + b * 10 + c;
}
"#,
            ),
            (
                "main.kz",
                r#"
extern "strlen" c_strlen(s: str) int
extern "malloc" c_malloc(n: int) ptr
extern "free" c_free(p: ptr)
extern c_combine(a: int, b: int, c: int) int
extern wl_display_create() ptr
extern wl_display_destroy(dpy: ptr)

main() {
    print(c_strlen("selfhost"))
    buf = c_malloc(32)
    print(buf != null)
    c_free(buf)

    flags = 1 | 4 | 8
    print(flags & 4 == 4)
    print(1 << 4)
    print(32 >> 2)
    print(12 ^ 10)
    print(c_combine(2, 5, 9))

    dpy = wl_display_create()
    print(dpy != null)
    wl_display_destroy(dpy)
}
"#,
            ),
        ],
        "main.kz",
        &["--c-file", "glue.c", "-l", "wayland-server"],
    );
    assert_eq!(res.stdout, "8\ntrue\ntrue\n16\n8\n6\n259\ntrue\n");
    assert_eq!(res.exit_code, 0);
}

#[test]
fn m13_stage2_compiles_m11_float_and_abi() {
    let res = stage2_compile_and_run_opts(
        "s2_m11_float",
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

pack Vec2 {
    x: float
    y: float
}

kaze_mix(a: int, x: float, b: int, y: float) float {
    return to_float(a + b) + x * y
}

main() {
    a = 1.5
    b: float = 2.5
    print(a + b)
    print(7.0 / 2.0)
    print(-a)
    print(a < b)
    print(to_int(3.9))
    print(to_float("2.25") * 2.0)
    print("v=" + to_str(1.25))

    xs = [1.5, 2.5]
    push(xs, 3.5)
    print(xs[0] + xs[1] + xs[2])

    v = Vec2 { x: 10.5, y: 20.25 }
    print(v.x + v.y)

    print(kaze_mix(2, 1.5, 3, 2.0))
    print(sqrt(9.0))
    print(hypot(3.0, 4.0))
    print(c_mix(2, 1.5, 4, 0.5, 10, 0.25))
    eprint(0.5)
}
"#,
            ),
        ],
        "main.kz",
        &["--c-file", "glue.c", "-l", "m"],
    );
    assert_eq!(
        res.stdout,
        "4\n3.5\n-1.5\ntrue\n3\n4.5\nv=1.25\n7.5\n30.75\n8\n3\n5\n7.5\n"
    );
    assert_eq!(res.stderr, "0.5\n");
    assert_eq!(res.exit_code, 0);
}

#[test]
fn m13_stage2_compiles_m11_callbacks_and_free() {
    let res = stage2_compile_and_run_opts(
        "s2_m11_cb",
        &[
            (
                "wl_glue.c",
                r#"
#include <stdint.h>
#include <wayland-server-core.h>

static struct wl_listener destroy_listener;

void register_destroy_cb(struct wl_display *dpy, void *cb) {
    destroy_listener.notify = (wl_notify_func_t)cb;
    wl_display_add_destroy_listener(dpy, &destroy_listener);
}

int64_t call_int_cb(void *cb, int64_t a, int64_t b) {
    int64_t (*fn)(int64_t, int64_t) = (int64_t (*)(int64_t, int64_t))cb;
    return fn(a, b);
}

double call_float_cb(void *cb, int64_t a, double x) {
    double (*fn)(int64_t, double) = (double (*)(int64_t, double))cb;
    return fn(a, x);
}
"#,
            ),
            (
                "main.kz",
                r#"
extern wl_display_create() ptr
extern wl_display_destroy(dpy: ptr)
extern register_destroy_cb(dpy: ptr, cb: ptr)
extern call_int_cb(cb: ptr, a: int, b: int) int
extern call_float_cb(cb: ptr, a: int, x: float) float

pack Item {
    n: int
}

on_add(a: int, b: int) int {
    return a * 10 + b
}

on_scale(a: int, x: float) float {
    return to_float(a) * x
}

on_destroy(listener: ptr, data: ptr) {
    print(listener != null and data != null)
    print("stage2_wl_cb_ok")
}

main() {
    print(call_int_cb(fn_ptr(on_add), 4, 2))
    print(call_float_cb(fn_ptr(on_scale), 4, 1.5))

    dpy = wl_display_create()
    register_destroy_cb(dpy, fn_ptr(on_destroy))
    wl_display_destroy(dpy)

    xs = [1, 2, 3]
    free_list(xs)
    m = {"a": 1}
    free_map(m)
    it = Item { n: 7 }
    free_pack(it)
    print("free_ok")
}
"#,
            ),
        ],
        "main.kz",
        &["--pkg-config", "wayland-server", "--c-file", "wl_glue.c"],
    );
    assert_eq!(res.stdout, "42\n6\ntrue\nstage2_wl_cb_ok\nfree_ok\n");
    assert_eq!(res.exit_code, 0);
}

fn gcc_include_dir_m13() -> String {
    let out = Command::new("gcc")
        .arg("-print-file-name=include")
        .output()
        .expect("failed to run gcc -print-file-name=include");
    assert!(out.status.success(), "gcc -print-file-name=include failed");
    String::from_utf8(out.stdout)
        .expect("non-utf8 gcc include dir")
        .trim()
        .to_string()
}

#[test]
fn m13_stage2_rejects_m10_m11_errors() {
    let (_, stage2) = build_stage1_and_stage2();
    let cases = [
        ("err_f_add", "main() {\n    x = 1 + 1.5\n}\n"),
        ("err_ptr_int", "main() {\n    b = null == 0\n}\n"),
        ("err_fn_undef", "main() {\n    p = fn_ptr(no_such)\n}\n"),
        (
            "err_fn_ext",
            "extern \"strlen\" c_strlen(s: str) int\nmain() {\n    p = fn_ptr(c_strlen)\n}\n",
        ),
        ("err_fn_var", "main() {\n    x = 1\n    p = fn_ptr(x)\n}\n"),
        ("err_free", "main() {\n    free_list(1)\n}\n"),
    ];

    for (name, src) in cases {
        let dir = TempDir::new(name);
        let src_path = dir.path().join("bad.kz");
        let bin_path = dir.path().join("bad_bin");
        fs::write(&src_path, src).expect("write bad.kz");
        let out = Command::new(stage2)
            .env("KAZE_RUNTIME_C", runtime_c_path())
            .arg(&src_path)
            .arg("-o")
            .arg(&bin_path)
            .output()
            .expect("run stage2");
        assert!(
            !out.status.success(),
            "expected stage2 compile failure for {}",
            name
        );
    }

    // Bad --pkg-config
    let dir = TempDir::new("err_pkg");
    let src_path = dir.path().join("ok.kz");
    fs::write(&src_path, "main() {\n    return 0\n}\n").expect("write ok.kz");
    let bad_pkg = Command::new(stage2)
        .env("KAZE_RUNTIME_C", runtime_c_path())
        .arg(&src_path)
        .arg("--pkg-config")
        .arg("definitely_nonexistent_pkg_99999")
        .arg("-o")
        .arg(dir.path().join("out"))
        .output()
        .expect("run stage2 bad pkg-config");
    assert!(!bad_pkg.status.success());
}
