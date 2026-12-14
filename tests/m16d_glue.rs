// M16d 受け入れテスト（設計書 kaze-20261213-194641.md）
// hibiki/wlr_glue.c を Kaze（hibiki/wlr_glue.kz）へ移し、hibiki/ の .c ファイルをゼロにする。

use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::OnceLock;
use std::time::Instant;

static COUNTER: AtomicUsize = AtomicUsize::new(0);
static STAGE1_BIN: OnceLock<PathBuf> = OnceLock::new();

const MEMORY_LIMIT_KB: u64 = 2_097_152;
const TIME_LIMIT_SECS: f64 = 30.0;

struct TempDir {
    path: PathBuf,
}

impl TempDir {
    fn new(prefix: &str) -> Self {
        let id = COUNTER.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "kaze_m16d_test_{}_{}_{}",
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
                std::env::temp_dir().join(format!("kaze_m16d_stage1_{}", std::process::id()));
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

fn gcc_include_dir() -> String {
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

fn hibiki_include_dirs(inc_dir: &Path) -> Vec<String> {
    vec![
        "/usr/include/wlroots-0.19".to_string(),
        "/usr/include/pixman-1".to_string(),
        "/usr/include/libdrm".to_string(),
        inc_dir.to_string_lossy().into_owned(),
        gcc_include_dir(),
        "/usr/local/include".to_string(),
        "/usr/include".to_string(),
    ]
}

fn generate_xdg_shell_header(dir: &Path) {
    let proto_hdr = dir.join("xdg-shell-protocol.h");
    let s = Command::new("wayland-scanner")
        .args([
            "server-header",
            "/usr/share/wayland-protocols/stable/xdg-shell/xdg-shell.xml",
        ])
        .arg(&proto_hdr)
        .status()
        .expect("wayland-scanner failed");
    assert!(s.success(), "wayland-scanner server-header failed");
}

fn run_gcc_oracle(
    dir: &Path,
    c_src: &str,
    include_dirs: &[String],
    defines: &[&str],
    extra_c_files: &[&Path],
) -> String {
    let c_path = dir.join("oracle.c");
    let bin_path = dir.join("oracle_bin");
    fs::write(&c_path, c_src).expect("write oracle.c");

    let mut cmd = Command::new("gcc");
    cmd.arg("-std=gnu11").arg(&c_path);
    for f in extra_c_files {
        cmd.arg(f);
    }
    for d in include_dirs {
        cmd.arg("-I").arg(d);
    }
    for def in defines {
        cmd.arg("-D").arg(def);
    }
    cmd.arg("-o").arg(&bin_path);
    let comp = cmd.output().expect("failed to run gcc oracle");
    assert!(
        comp.status.success(),
        "gcc oracle compile failed\nstderr:\n{}",
        String::from_utf8_lossy(&comp.stderr)
    );

    let run = Command::new(&bin_path).output().expect("run oracle_bin");
    assert!(
        run.status.success(),
        "oracle_bin failed: {:?}\nstderr:\n{}",
        run.status.code(),
        String::from_utf8_lossy(&run.stderr)
    );
    String::from_utf8(run.stdout).expect("non-utf8 oracle stdout")
}

fn strip_line_comments(src: &str) -> String {
    let mut out = String::with_capacity(src.len());
    for line in src.lines() {
        let mut in_str = false;
        let mut escaped = false;
        let bytes = line.as_bytes();
        let mut i = 0;
        while i < bytes.len() {
            let b = bytes[i];
            if in_str {
                out.push(b as char);
                if escaped {
                    escaped = false;
                } else if b == b'\\' {
                    escaped = true;
                } else if b == b'"' {
                    in_str = false;
                }
                i += 1;
            } else if b == b'"' {
                in_str = true;
                out.push('"');
                i += 1;
            } else if b == b'/' && i + 1 < bytes.len() && bytes[i + 1] == b'/' {
                break;
            } else {
                out.push(b as char);
                i += 1;
            }
        }
        out.push('\n');
    }
    out
}

fn parse_quoted_str(s: &str) -> Option<(String, &str)> {
    let s = s.trim_start();
    if !s.starts_with('"') {
        return None;
    }
    let rest = &s[1..];
    let mut val = String::new();
    let mut chars = rest.char_indices();
    while let Some((idx, ch)) = chars.next() {
        if ch == '\\' {
            let (_, next_ch) = chars.next()?;
            val.push(next_ch);
        } else if ch == '"' {
            return Some((val, &rest[idx + 1..]));
        } else {
            val.push(ch);
        }
    }
    None
}

fn collect_cincludes(src: &str) -> Vec<String> {
    let mut res = Vec::new();
    let mut seen = HashSet::new();
    for line in src.lines() {
        let trimmed = line.trim();
        if let Some(rest) = trimmed.strip_prefix("cinclude") {
            if rest.starts_with(char::is_whitespace) {
                if let Some((hdr, _)) = parse_quoted_str(rest) {
                    if seen.insert(hdr.clone()) {
                        res.push(hdr);
                    }
                }
            }
        }
    }
    res
}

fn collect_c_queries(src: &str) -> Vec<(String, String)> {
    let names = [
        ("c_const", 1),
        ("c_sizeof", 1),
        ("c_alignof", 1),
        ("c_offsetof", 2),
        ("c_member_size", 2),
    ];
    let mut res = Vec::new();
    let mut seen = HashSet::new();
    let bytes = src.as_bytes();
    let mut i = 0;
    let mut in_str = false;
    let mut escaped = false;

    while i < bytes.len() {
        if in_str {
            if escaped {
                escaped = false;
            } else if bytes[i] == b'\\' {
                escaped = true;
            } else if bytes[i] == b'"' {
                in_str = false;
            }
            i += 1;
            continue;
        }
        if bytes[i] == b'"' {
            in_str = true;
            i += 1;
            continue;
        }
        let prev_is_ident =
            i > 0 && (bytes[i - 1].is_ascii_alphanumeric() || bytes[i - 1] == b'_');
        if !prev_is_ident {
            let slice = &src[i..];
            let mut matched = false;
            for (name, arity) in names {
                if let Some(after_name) = slice.strip_prefix(name) {
                    let after_ws = after_name.trim_start();
                    if let Some(after_lp) = after_ws.strip_prefix('(') {
                        if arity == 1 {
                            if let Some((a1, after_a1)) = parse_quoted_str(after_lp) {
                                if after_a1.trim_start().starts_with(')') {
                                    let kz = format!("{}(\"{}\")", name, a1);
                                    let c_expr = match name {
                                        "c_const" => format!("(long long)({})", a1),
                                        "c_sizeof" => format!("(long long)sizeof({})", a1),
                                        "c_alignof" => format!("(long long)__alignof__({})", a1),
                                        _ => unreachable!(),
                                    };
                                    if seen.insert(kz.clone()) {
                                        res.push((kz, c_expr));
                                    }
                                    i += name.len();
                                    matched = true;
                                    break;
                                }
                            }
                        } else if let Some((a1, after_a1)) = parse_quoted_str(after_lp) {
                            if let Some(after_comma) = after_a1.trim_start().strip_prefix(',') {
                                if let Some((a2, after_a2)) = parse_quoted_str(after_comma) {
                                    if after_a2.trim_start().starts_with(')') {
                                        let kz = format!("{}(\"{}\", \"{}\")", name, a1, a2);
                                        let c_expr = match name {
                                            "c_offsetof" => {
                                                format!("(long long)offsetof({}, {})", a1, a2)
                                            }
                                            "c_member_size" => {
                                                format!("(long long)sizeof((({} *)0)->{})", a1, a2)
                                            }
                                            _ => unreachable!(),
                                        };
                                        if seen.insert(kz.clone()) {
                                            res.push((kz, c_expr));
                                        }
                                        i += name.len();
                                        matched = true;
                                        break;
                                    }
                                }
                            }
                        }
                    }
                }
            }
            if matched {
                continue;
            }
        }
        i += 1;
    }
    res
}

fn collect_c_files_recursive(dir: &Path, out: &mut Vec<PathBuf>) {
    let entries = fs::read_dir(dir).expect("read_dir hibiki");
    for entry in entries {
        let entry = entry.expect("dir entry");
        let path = entry.path();
        if path.is_dir() {
            collect_c_files_recursive(&path, out);
        } else if path.extension().and_then(|e| e.to_str()) == Some("c") {
            out.push(path);
        }
    }
}

#[test]
fn m16d_hibiki_has_no_c_files() {
    let hibiki_dir = manifest_dir().join("hibiki");
    let mut c_files = Vec::new();
    collect_c_files_recursive(&hibiki_dir, &mut c_files);
    assert!(
        c_files.is_empty(),
        "hibiki/ must contain zero .c files, found: {:?}",
        c_files
    );
    let glue_kz = hibiki_dir.join("wlr_glue.kz");
    assert!(
        glue_kz.exists(),
        "hibiki/wlr_glue.kz must exist at {:?}",
        glue_kz
    );
}

#[test]
fn m16d_glue_header_queries_match_gcc() {
    let glue_kz = manifest_dir().join("hibiki").join("wlr_glue.kz");
    let raw = fs::read_to_string(&glue_kz)
        .unwrap_or_else(|e| panic!("failed to read {:?}: {}", glue_kz, e));
    let cleaned = strip_line_comments(&raw);
    let headers = collect_cincludes(&cleaned);
    let queries = collect_c_queries(&cleaned);

    assert!(
        !headers.is_empty(),
        "no cinclude directives found in hibiki/wlr_glue.kz"
    );
    assert!(
        !queries.is_empty(),
        "no c_* queries found in hibiki/wlr_glue.kz"
    );

    let dir = TempDir::new("glue_queries");
    let inc_dir = dir.path().join("inc");
    fs::create_dir_all(&inc_dir).expect("mkdir inc");
    generate_xdg_shell_header(&inc_dir);
    let include_dirs = hibiki_include_dirs(&inc_dir);
    let defines = ["WLR_USE_UNSTABLE", "_GNU_SOURCE"];

    let mut kz_src = String::new();
    for h in &headers {
        kz_src.push_str(&format!("cinclude \"{}\"\n", h));
    }
    kz_src.push_str("\nmain() {\n");
    for (kz_expr, _) in &queries {
        kz_src.push_str(&format!("    print({})\n", kz_expr));
    }
    kz_src.push_str("}\n");

    let kz_path = dir.path().join("queries.kz");
    let kz_bin = dir.path().join("queries_bin");
    fs::write(&kz_path, &kz_src).expect("write queries.kz");

    let mut cmd = Command::new("sh");
    cmd.arg("-c")
        .arg(format!(
            "ulimit -v {}; exec timeout {} \"$0\" \"$@\"",
            MEMORY_LIMIT_KB, TIME_LIMIT_SECS as u64
        ))
        .arg(build_stage1())
        .env("KAZE_RUNTIME_C", runtime_c_path())
        .arg(&kz_path)
        .arg("-o")
        .arg(&kz_bin);
    for d in &include_dirs {
        cmd.arg("-I").arg(d);
    }
    for def in &defines {
        cmd.arg("-D").arg(def);
    }

    let start = Instant::now();
    let comp = cmd.output().expect("run stage1 under ulimit/timeout");
    let elapsed = start.elapsed();
    assert!(
        comp.status.success(),
        "stage1 failed to compile collected queries (exit={:?}, {:.2}s)\nstderr:\n{}",
        comp.status.code(),
        elapsed.as_secs_f64(),
        String::from_utf8_lossy(&comp.stderr)
    );
    assert!(
        elapsed.as_secs_f64() < TIME_LIMIT_SECS,
        "query compile took {:.2}s (>= {}s)",
        elapsed.as_secs_f64(),
        TIME_LIMIT_SECS
    );

    let run = Command::new(&kz_bin).output().expect("run queries_bin");
    assert!(
        run.status.success(),
        "queries_bin failed: {:?}",
        run.status.code()
    );
    let kaze_out = String::from_utf8(run.stdout).expect("utf8 stdout");

    let mut c_src = String::from("#include <stddef.h>\n#include <stdio.h>\n");
    for h in &headers {
        c_src.push_str(&format!("#include <{}>\n", h));
    }
    c_src.push_str("\nint main(void) {\n");
    for (_, c_expr) in &queries {
        c_src.push_str(&format!("    printf(\"%lld\\n\", {});\n", c_expr));
    }
    c_src.push_str("    return 0;\n}\n");

    let gcc_out = run_gcc_oracle(dir.path(), &c_src, &include_dirs, &defines, &[]);

    let k_lines: Vec<&str> = kaze_out.lines().collect();
    let g_lines: Vec<&str> = gcc_out.lines().collect();
    assert_eq!(k_lines.len(), queries.len());
    assert_eq!(g_lines.len(), queries.len());
    for (idx, ((kz_expr, _), (kl, gl))) in queries
        .iter()
        .zip(k_lines.iter().zip(g_lines.iter()))
        .enumerate()
    {
        assert_eq!(
            kl, gl,
            "query #{} ({}) mismatch: kaze={} vs gcc={}",
            idx, kz_expr, kl, gl
        );
    }
}

#[test]
fn m16d_seven_arg_register_call_matches_c() {
    let dir = TempDir::new("seven_arg");
    let probe_c = dir.path().join("probe.c");
    fs::write(
        &probe_c,
        r#"
#include <stdint.h>

int64_t m16d_probe_axis(int64_t seat, uint32_t time, int orient, double value,
                        int32_t discrete, int source, int dir) {
    return seat * 1000000
         + (int64_t)time * 10000
         + (int64_t)orient * 1000
         + (int64_t)(value * 10.0) * 100
         + (int64_t)discrete * 10
         + (int64_t)source * 3
         + (int64_t)dir;
}
"#,
    )
    .expect("write probe.c");

    let kz_path = dir.path().join("main.kz");
    let kz_bin = dir.path().join("main_bin");
    fs::write(
        &kz_path,
        r#"
extern m16d_probe_axis(seat: int, time: int, orient: int, value: float, discrete: int, source: int, dir: int) int

main() {
    print(m16d_probe_axis(7, 42, 1, 2.5, -3, 2, 1))
    print(m16d_probe_axis(11, 99, 0, -1.5, 4, 1, 2))
}
"#,
    )
    .expect("write main.kz");

    let comp = Command::new(build_stage1())
        .env("KAZE_RUNTIME_C", runtime_c_path())
        .arg(&kz_path)
        .arg("--c-file")
        .arg(&probe_c)
        .arg("-o")
        .arg(&kz_bin)
        .output()
        .expect("run stage1");
    assert!(
        comp.status.success(),
        "stage1 failed to compile 7-arg extern:\n{}",
        String::from_utf8_lossy(&comp.stderr)
    );
    let run = Command::new(&kz_bin).output().expect("run main_bin");
    assert!(run.status.success());
    let kaze_out = String::from_utf8(run.stdout).expect("utf8");

    let oracle_c = r#"
#include <stdint.h>
#include <stdio.h>
int64_t m16d_probe_axis(int64_t seat, uint32_t time, int orient, double value,
                        int32_t discrete, int source, int dir);
int main(void) {
    printf("%lld\n", (long long)m16d_probe_axis(7, 42, 1, 2.5, -3, 2, 1));
    printf("%lld\n", (long long)m16d_probe_axis(11, 99, 0, -1.5, 4, 1, 2));
    return 0;
}
"#;
    let gcc_out = run_gcc_oracle(dir.path(), oracle_c, &[], &[], &[&probe_c]);
    assert_eq!(kaze_out, gcc_out);
}

#[test]
fn m16d_param_limits_are_class_based() {
    let dir = TempDir::new("param_limits");
    let stage1 = build_stage1();

    // (a) 7 integer params extern -> error
    let cases = [
        (
            "ext_7int.kz",
            "extern p(a: int, b: int, c: int, d: int, e: int, f: int, g: int) int\nmain() {\n    print(0)\n}\n",
            "extern function 'p' has too many integer parameters (at most 6)",
        ),
        (
            "ext_9flt.kz",
            "extern p(a: float, b: float, c: float, d: float, e: float, f: float, g: float, h: float, i: float) float\nmain() {\n    print(0)\n}\n",
            "extern function 'p' has too many float parameters (at most 8)",
        ),
        (
            "fn_7int.kz",
            "f(a: int, b: int, c: int, d: int, e: int, f: int, g: int) int {\n    return a\n}\nmain() {\n    print(0)\n}\n",
            "function 'f' has too many integer parameters (at most 6)",
        ),
    ];

    for (fname, src, expected_msg) in cases {
        let p = dir.path().join(fname);
        let b = dir.path().join(format!("{}.bin", fname));
        fs::write(&p, src).expect("write case");
        let out = Command::new(stage1)
            .env("KAZE_RUNTIME_C", runtime_c_path())
            .arg(&p)
            .arg("-o")
            .arg(&b)
            .output()
            .expect("run stage1");
        assert_eq!(
            out.status.code(),
            Some(1),
            "expected exit 1 for {}, got {:?}",
            fname,
            out.status.code()
        );
        assert!(
            out.stdout.is_empty(),
            "expected empty stdout for {}, got:\n{}",
            fname,
            String::from_utf8_lossy(&out.stdout)
        );
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert!(
            stderr.contains(expected_msg),
            "expected '{}' in stderr for {}, got:\n{}",
            expected_msg,
            fname,
            stderr
        );
    }

    // (d) 6 integer + 2 float (8 params total) extern succeeds
    let probe_c = dir.path().join("probe8.c");
    fs::write(
        &probe_c,
        r#"
#include <stdint.h>
int64_t m16d_probe8(int64_t a, int64_t b, int64_t c, int64_t d, int64_t e, int64_t f, double x, double y) {
    return a + b + c + d + e + f + (int64_t)(x * 10.0) + (int64_t)(y * 10.0);
}
"#,
    )
    .expect("write probe8.c");

    let ok_kz = dir.path().join("ok8.kz");
    let ok_bin = dir.path().join("ok8_bin");
    fs::write(
        &ok_kz,
        r#"
extern m16d_probe8(a: int, b: int, c: int, d: int, e: int, f: int, x: float, y: float) int
main() {
    print(m16d_probe8(1, 2, 3, 4, 5, 6, 1.5, 2.5))
}
"#,
    )
    .expect("write ok8.kz");

    let comp = Command::new(stage1)
        .env("KAZE_RUNTIME_C", runtime_c_path())
        .arg(&ok_kz)
        .arg("--c-file")
        .arg(&probe_c)
        .arg("-o")
        .arg(&ok_bin)
        .output()
        .expect("run stage1 ok8");
    assert!(
        comp.status.success(),
        "6 int + 2 float extern failed:\n{}",
        String::from_utf8_lossy(&comp.stderr)
    );
    let run = Command::new(&ok_bin).output().expect("run ok8_bin");
    assert!(run.status.success());
    let kaze_out = String::from_utf8(run.stdout).expect("utf8");

    let oracle_c = r#"
#include <stdint.h>
#include <stdio.h>
int64_t m16d_probe8(int64_t a, int64_t b, int64_t c, int64_t d, int64_t e, int64_t f, double x, double y);
int main(void) {
    printf("%lld\n", (long long)m16d_probe8(1, 2, 3, 4, 5, 6, 1.5, 2.5));
    return 0;
}
"#;
    let gcc_out = run_gcc_oracle(dir.path(), oracle_c, &[], &[], &[&probe_c]);
    assert_eq!(kaze_out, gcc_out);
}

#[test]
fn m16d_c_float_argument_bits_pass_through() {
    let dir = TempDir::new("f32_bits");
    let probe_c = dir.path().join("f32_probe.c");
    fs::write(
        &probe_c,
        r#"
#include <stdint.h>
int64_t m16d_check_f32(float x) {
    if (x == 1.0f) return 7;
    if (x == 2.0f) return 19;
    return 0;
}
"#,
    )
    .expect("write f32_probe.c");

    let kz_path = dir.path().join("main.kz");
    let kz_bin = dir.path().join("main_bin");
    fs::write(
        &kz_path,
        r#"
extern "calloc" c_calloc(n: int, sz: int) ptr
extern "free" c_free(p: ptr)
extern m16d_check_f32(x: float) int

main() {
    p = c_calloc(1, 8)
    store_i64(p, 1065353216)
    print(m16d_check_f32(load_f64(p)))
    store_i64(p, 1073741824)
    print(m16d_check_f32(load_f64(p)))
    c_free(p)
}
"#,
    )
    .expect("write main.kz");

    let comp = Command::new(build_stage1())
        .env("KAZE_RUNTIME_C", runtime_c_path())
        .arg(&kz_path)
        .arg("--c-file")
        .arg(&probe_c)
        .arg("-o")
        .arg(&kz_bin)
        .output()
        .expect("run stage1 f32");
    assert!(
        comp.status.success(),
        "stage1 f32 compile failed:\n{}",
        String::from_utf8_lossy(&comp.stderr)
    );
    let run = Command::new(&kz_bin).output().expect("run main_bin");
    assert!(run.status.success());
    let kaze_out = String::from_utf8(run.stdout).expect("utf8");

    let oracle_c = r#"
#include <stdint.h>
#include <stdio.h>
int64_t m16d_check_f32(float x);
int main(void) {
    printf("%lld\n", (long long)m16d_check_f32(1.0f));
    printf("%lld\n", (long long)m16d_check_f32(2.0f));
    return 0;
}
"#;
    let gcc_out = run_gcc_oracle(dir.path(), oracle_c, &[], &[], &[&probe_c]);
    assert_eq!(kaze_out, gcc_out);
}
