// M16a（設計書 §23.4）: selfhost/ の C プリプロセッサの受け入れテスト。
//
// 前処理器は `selfhost/cpp.kz` / `selfhost/cpp_predef.kz` に Kaze で書かれ、
// `selfhost/main.kz` の `--preprocess` モードから呼ばれる（本テストでは
// Stage 0 で `selfhost/main.kz` をビルドした Stage 1 を実行する）。
//
// 受け入れ: `hibiki/wlr_glue.c` の `#include` 一式（`wlr_glue.c:4-44` をテスト側に写したもの）
// を前処理した結果が `gcc -std=gnu11 -E -P` の出力とトークン列で一致する。
// 期待値は手書きせず、同じ入力への gcc の出力を参照（オラクル）として使う。
//
// 比較は「空白・改行を捨てたトークン列」で行う（`tokenize`）。文字列・文字リテラルは
// 接頭辞（u8/L 等）付きで 1 トークン、数値は指数部まで 1 トークン、区切り子は最長一致。
// この正規化は gcc の空白・改行の置き方を再現しない（設計書「実機で確かめる点 5」）。
// 行の境界や `-P` の改行数は比較しない。

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::OnceLock;
use std::time::Instant;

static COUNTER: AtomicUsize = AtomicUsize::new(0);
static STAGE1: OnceLock<PathBuf> = OnceLock::new();

// 時間上限（暫定）。gcc は 0.04 秒、selfhost 自己コンパイルは 0.10 秒。
// 実装後に実測して縮める（設計書「実機で確かめる点 6」）。
const TIME_LIMIT_SECS: f64 = 30.0;

// 仮想メモリの上限(KB)。Kaze ランタイムは文字列を解放しないため、
// 前処理が 2 GB 以内で終わることを確かめる。
const MEMORY_LIMIT_KB: u64 = 2 * 1024 * 1024;

struct TempDir {
    path: PathBuf,
}

impl TempDir {
    fn new(prefix: &str) -> Self {
        let id = COUNTER.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "kaze_m16a_test_{}_{}_{}",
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
        let stage1 = std::env::temp_dir().join(format!("kaze_m16a_stage1_{}", std::process::id()));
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

fn gcc_include_dir() -> String {
    let out = Command::new("gcc")
        .arg("-print-file-name=include")
        .output()
        .expect("failed to run gcc -print-file-name=include");
    assert!(out.status.success(), "gcc -print-file-name=include failed");
    String::from_utf8(out.stdout).expect("non-utf8 gcc include dir").trim().to_string()
}

// ---- C トークン化（gcc -E -P と前処理器の出力をトークン列で比較するため）----

fn is_ws(b: u8) -> bool {
    matches!(b, b' ' | b'\t' | b'\n' | b'\r' | 0x0b | 0x0c)
}

fn is_ident_start(b: u8) -> bool {
    b.is_ascii_alphabetic() || b == b'_' || b == b'$'
}

fn is_ident_cont(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_' || b == b'$'
}

fn is_digit(b: u8) -> bool {
    b.is_ascii_digit()
}

fn scan_string(text: &[u8], start: usize) -> usize {
    // text[start] == '"'
    let mut j = start + 1;
    while j < text.len() {
        if text[j] == b'\\' {
            j += 2;
            continue;
        }
        if text[j] == b'"' {
            return j + 1;
        }
        j += 1;
    }
    text.len()
}

fn scan_char(text: &[u8], start: usize) -> usize {
    // text[start] == '\''
    let mut j = start + 1;
    while j < text.len() {
        if text[j] == b'\\' {
            j += 2;
            continue;
        }
        if text[j] == b'\'' {
            return j + 1;
        }
        j += 1;
    }
    text.len()
}

fn scan_raw_string(text: &[u8], quote: usize) -> usize {
    // text[quote] == '"'（R"delim( ... )delim" の開き側）
    let mut j = quote + 1;
    while j < text.len() && text[j] != b'(' && text[j] != b'"' {
        j += 1;
    }
    if j >= text.len() {
        return text.len();
    }
    if text[j] == b'"' {
        return j + 1;
    }
    // text[j] == '('、デリミタは text[quote+1..j]
    let delim = &text[quote + 1..j];
    let mut k = j + 1;
    while k < text.len() {
        if text[k] == b')'
            && k + delim.len() + 1 < text.len()
            && &text[k + 1..k + 1 + delim.len()] == delim
            && text[k + 1 + delim.len()] == b'"'
        {
            return k + 1 + delim.len() + 1;
        }
        k += 1;
    }
    text.len()
}

fn tokenize(text: &[u8]) -> Vec<Vec<u8>> {
    let mut out: Vec<Vec<u8>> = Vec::new();
    let n = text.len();
    let mut i = 0;
    while i < n {
        let b = text[i];
        if is_ws(b) {
            i += 1;
            continue;
        }
        if is_ident_start(b) {
            let start = i;
            while i < n && is_ident_cont(text[i]) {
                i += 1;
            }
            // 文字列・文字リテラルの接頭辞 (L/u/U/u8) は同じトークンとして扱う。
            let ident = &text[start..i];
            if ident == b"L" || ident == b"u" || ident == b"U" || ident == b"u8" {
                if i < n && text[i] == b'"' {
                    out.push(text[start..scan_string(text, i)].to_vec());
                    i = scan_string(text, i);
                    continue;
                }
                if i < n && text[i] == b'\'' {
                    out.push(text[start..scan_char(text, i)].to_vec());
                    i = scan_char(text, i);
                    continue;
                }
                if i + 1 < n && text[i] == b'R' && text[i + 1] == b'"' {
                    let end = scan_raw_string(text, i + 1);
                    out.push(text[start..end].to_vec());
                    i = end;
                    continue;
                }
            }
            out.push(text[start..i].to_vec());
            continue;
        }
        if is_digit(b) || (b == b'.' && i + 1 < n && is_digit(text[i + 1])) {
            let start = i;
            while i < n && (text[i].is_ascii_alphanumeric() || text[i] == b'.' || text[i] == b'_') {
                i += 1;
            }
            // 指数部 (1e+3, 0x1p-3 等)
            if i < n && matches!(text[i], b'e' | b'E' | b'p' | b'P') {
                let mut j = i + 1;
                if j < n && (text[j] == b'+' || text[j] == b'-') {
                    j += 1;
                }
                if j < n && is_digit(text[j]) {
                    while j < n && is_digit(text[j]) {
                        j += 1;
                    }
                    i = j;
                }
            }
            out.push(text[start..i].to_vec());
            continue;
        }
        if b == b'"' {
            let end = scan_string(text, i);
            out.push(text[i..end].to_vec());
            i = end;
            continue;
        }
        if b == b'\'' {
            let end = scan_char(text, i);
            out.push(text[i..end].to_vec());
            i = end;
            continue;
        }
        // 区切り子（長いもの優先）
        const PUNCTS: &[&[u8]] = &[
            b"<<=".as_slice(),
            b">>=".as_slice(),
            b"...".as_slice(),
            b"->".as_slice(),
            b"++".as_slice(),
            b"--".as_slice(),
            b"<<".as_slice(),
            b">>".as_slice(),
            b"<=".as_slice(),
            b">=".as_slice(),
            b"==".as_slice(),
            b"!=".as_slice(),
            b"&&".as_slice(),
            b"||".as_slice(),
            b"+=".as_slice(),
            b"-=".as_slice(),
            b"*=".as_slice(),
            b"/=".as_slice(),
            b"%=".as_slice(),
            b"&=".as_slice(),
            b"|=".as_slice(),
            b"^=".as_slice(),
            b"##".as_slice(),
        ];
        let mut matched = false;
        for p in PUNCTS {
            if i + p.len() <= n && &text[i..i + p.len()] == *p {
                out.push(p.to_vec());
                i += p.len();
                matched = true;
                break;
            }
        }
        if matched {
            continue;
        }
        out.push(vec![text[i]]);
        i += 1;
    }
    out
}

// ---- 実行ヘルパー ----

fn run_stage1_preprocess(
    stage1: &Path,
    input: &Path,
    include_dirs: &[&str],
    defines: &[&str],
    out_path: &Path,
) {
    let mut cmd = Command::new(stage1);
    cmd.env("KAZE_RUNTIME_C", runtime_c_path())
        .arg("--preprocess")
        .arg(input);
    for d in include_dirs {
        cmd.arg("-I").arg(d);
    }
    for def in defines {
        cmd.arg("-D").arg(def);
    }
    cmd.arg("-o").arg(out_path);
    let out = cmd.output().expect("failed to run stage1 --preprocess");
    assert!(
        out.status.success(),
        "stage1 --preprocess failed (status={:?})\nstdout:\n{}\nstderr:\n{}",
        out.status.code(),
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr),
    );
}

fn run_gcc_reference(input: &Path, include_dirs: &[&str], defines: &[&str]) -> Vec<u8> {
    let mut cmd = Command::new("gcc");
    cmd.arg("-std=gnu11").arg("-E").arg("-P");
    for d in include_dirs {
        cmd.arg("-I").arg(d);
    }
    for def in defines {
        cmd.arg("-D").arg(def);
    }
    cmd.arg(input);
    let out = cmd.output().expect("failed to run gcc -E -P");
    assert!(
        out.status.success(),
        "gcc -E -P failed\nstderr:\n{}",
        String::from_utf8_lossy(&out.stderr),
    );
    out.stdout
}

// 同一入力・同一検索パス・同一 -D を前処理器と gcc の両方に与え、トークン列で一致することを確認する。
fn assert_preprocess_matches(
    files: &[(&str, &str)],
    main_file: &str,
    include_dirs: &[&str],
    defines: &[&str],
) {
    let dir = TempDir::new("pp");
    for (rel, content) in files {
        let full = dir.path().join(rel);
        if let Some(parent) = full.parent() {
            fs::create_dir_all(parent).expect("mkdir parent");
        }
        fs::write(&full, content).expect("write file");
    }
    let input = dir.path().join(main_file);
    let out_path = dir.path().join("out.i");

    let stage1 = build_stage1();
    run_stage1_preprocess(stage1, &input, include_dirs, defines, &out_path);
    let ours = fs::read(&out_path).expect("read preprocessor output");
    let reference = run_gcc_reference(&input, include_dirs, defines);

    let our_tokens = tokenize(&ours);
    let ref_tokens = tokenize(&reference);
    assert_eq!(
        our_tokens, ref_tokens,
        "token mismatch for {}\n== ours ==\n{}\n== gcc ==\n{}",
        main_file,
        String::from_utf8_lossy(&ours),
        String::from_utf8_lossy(&reference),
    );
}

// ---- テスト対象の入力: hibiki/wlr_glue.c の #include 一式（`wlr_glue.c:4-44` を写す）----

const HIBIKI_INCLUDE_SET: &str = r#"#define _GNU_SOURCE
#define WLR_USE_UNSTABLE

#include <errno.h>
#include <signal.h>
#include <stdbool.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <time.h>
#include <unistd.h>
#include <linux/input-event-codes.h>
#include <sys/types.h>
#include <sys/wait.h>

#include <wayland-server-core.h>
#include <wayland-server-protocol.h>

#include <wlr/backend.h>
#include <wlr/backend/headless.h>
#include <wlr/backend/multi.h>
#include <wlr/render/allocator.h>
#include <wlr/render/wlr_renderer.h>
#include <wlr/types/wlr_compositor.h>
#include <wlr/types/wlr_cursor.h>
#include <wlr/types/wlr_data_device.h>
#include <wlr/types/wlr_input_device.h>
#include <wlr/types/wlr_keyboard.h>
#include <wlr/types/wlr_output.h>
#include <wlr/types/wlr_output_layout.h>
#include <wlr/types/wlr_pointer.h>
#include <wlr/types/wlr_scene.h>
#include <wlr/types/wlr_seat.h>
#include <wlr/types/wlr_shm.h>
#include <wlr/types/wlr_subcompositor.h>
#include <wlr/types/wlr_xcursor_manager.h>
#include <wlr/types/wlr_xdg_shell.h>
#include <wlr/util/box.h>

#include <xkbcommon/xkbcommon.h>
"#;

// hibiki のビルド（`hibiki/build.sh`）と gcc の既定検索順に合わせた検索パス。
// 前処理器は -I で渡されたパスだけを使う（既定検索パスを持たない）ため、
// gcc 同梱ディレクトリと既定のシステム 2 ディレクトリもテスト側で -I として渡す。
// 参照側の gcc にも同じ 7 本の -I を渡す（C_INCLUDE_PATH や gcc の既定検索には頼らない）。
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

// xdg-shell-protocol.h は .gitignore 対象で、ビルド時に wayland-scanner が作る。
// テスト内で一時ディレクトリに生成し、リポジトリに置かない。
fn generate_xdg_shell_header(dir: &Path) -> PathBuf {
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
    proto_hdr
}

// ---- 受け入れテスト ----

#[test]
fn m16a_preprocess_matches_gcc_for_hibiki_include_set() {
    let dir = TempDir::new("hibiki_set");
    let inc_dir = dir.path().join("inc");
    fs::create_dir_all(&inc_dir).expect("mkdir inc");
    generate_xdg_shell_header(&inc_dir);

    let input = dir.path().join("wlr_glue_inc.c");
    fs::write(&input, HIBIKI_INCLUDE_SET).expect("write input");

    let include_dirs = hibiki_include_dirs(&inc_dir);
    let include_dirs_ref: Vec<&str> = include_dirs.iter().map(|s| s.as_str()).collect();

    let out_path = dir.path().join("out.i");
    let stage1 = build_stage1();
    run_stage1_preprocess(stage1, &input, &include_dirs_ref, &[], &out_path);
    let ours = fs::read(&out_path).expect("read preprocessor output");

    // 参照側も前処理器と同じ 7 本の -I を渡す（C_INCLUDE_PATH や gcc の既定検索には頼らない）。
    let reference = run_gcc_reference(&input, &include_dirs_ref, &[]);

    let our_tokens = tokenize(&ours);
    let ref_tokens = tokenize(&reference);
    assert_eq!(
        our_tokens, ref_tokens,
        "token mismatch for hibiki include set"
    );
}

#[test]
fn m16a_preprocess_fits_in_2gb_and_time_limit() {
    let dir = TempDir::new("hibiki_mem");
    let inc_dir = dir.path().join("inc");
    fs::create_dir_all(&inc_dir).expect("mkdir inc");
    generate_xdg_shell_header(&inc_dir);

    let input = dir.path().join("wlr_glue_inc.c");
    fs::write(&input, HIBIKI_INCLUDE_SET).expect("write input");

    let include_dirs = hibiki_include_dirs(&inc_dir);
    let out_path = dir.path().join("out.i");
    let stage1 = build_stage1();

    // sh の ulimit で仮想メモリを制限して Stage 1 に前処理させる。
    let mut cmd = Command::new("sh");
    cmd.arg("-c")
        .arg(format!("ulimit -v {}; exec \"$0\" \"$@\"", MEMORY_LIMIT_KB))
        .arg(stage1)
        .env("KAZE_RUNTIME_C", runtime_c_path())
        .arg("--preprocess")
        .arg(&input);
    for d in &include_dirs {
        cmd.arg("-I").arg(d);
    }
    cmd.arg("-o").arg(&out_path);

    let start = Instant::now();
    let out = cmd.output().expect("failed to run stage1 under ulimit");
    let elapsed = start.elapsed();

    assert!(
        out.status.success(),
        "stage1 did not finish within {} KB of virtual memory (exit: {:?})\nstderr:\n{}",
        MEMORY_LIMIT_KB,
        out.status.code(),
        String::from_utf8_lossy(&out.stderr),
    );
    assert!(
        elapsed.as_secs_f64() < TIME_LIMIT_SECS,
        "preprocessing took {:.2}s, over the {}s limit",
        elapsed.as_secs_f64(),
        TIME_LIMIT_SECS,
    );
}

#[test]
fn m16a_features_macros() {
    let input = r#"#define A B
#define B 42
#define AB 7
#define P(a,b) a##b
#define C(a,b) a##b
#define H(x) #x
#define LP (
#define F LP a RP )
#define RP )
#define V(fmt, ...) fmt ":" ##__VA_ARGS__
#define G(x, ...) g(x, ##__VA_ARGS__)
#define E(...) f(__VA_ARGS__)
#define INT64(x) x ## L
#undef UNDEFED
#define UNDEFED 1
UNDEFED
P(A,B)
P(A,)
P(,)
C(_,A)
P(AB,)
H(  a  +  b )
H("x")
INT64(1000)
V("x")
G(1)
G(1, 2)
E()
E(1, 2)
#undef UNDEFED
UNDEFED
"#;
    assert_preprocess_matches(&[("t.c", input)], "t.c", &[], &[]);
}

#[test]
fn m16a_features_conditionals() {
    let input = r#"#if (1 << 31) > 0
WRONG_32_SHIFT
#else
OK_32_SHIFT
#endif
#if (1U << 31) > 0
OK_32U_SHIFT
#endif
#if -1 > 0U
OK_UNSIGNED_CMP
#endif
#if 0xFFFFFFFFFFFFFFFF >> 1 > 0
OK_U64_LSR
#endif
#if (-1 >> 1) == -1
OK_ARITH_SHIFT
#endif
#if 0x7fffffffffffffff + 1 > 0
WRONG_OVERFLOW
#else
OK_OVERFLOW_WRAP
#endif
#if 18446744073709551615 > 0
OK_U64_MAX
#endif
#if ((((1 + 2) * 3) - 4) / 5 == 1)
OK_DEEP_PARENS
#endif
#if 10 / 3 == 3
OK_DIV
#endif
#if 7 % 3 == 1
OK_MOD
#endif
#if 0xFFFFFFFFFFFFFFFFU / 3 > 0
OK_UNSIGNED_DIV
#endif
#if (-7 / 2) == -3 && (-7 % 2) == -1
OK_NEG_DIV_MOD
#endif
#if 1 ? 2 : 3 == 2
OK_TERNARY_TRUE
#endif
#if 0 ? 1 : 2 == 2
OK_TERNARY_FALSE
#endif
#if !defined(FOO) && (1 || 0) && !0
OK_BANG_AND_OR
#endif
#if defined(__GNUC__) && defined(FOO)
WRONG
#elif defined(FOO)
WRONG2
#else
OK_DEFINED
#endif
#ifdef UNDEFINED_MACRO
WRONG
#endif
#ifndef __GNUC__
WRONG
#else
OK_IFNDEF
#endif
"#;
    assert_preprocess_matches(&[("t.c", input)], "t.c", &[], &[]);
}

#[test]
fn m16a_features_include_and_include_next() {
    let files = [
        (
            "t.c",
            "#include \"rel.h\"\n#include \"sub/a.h\"\n#include <next.h>\n#include <guard.h>\n#include <guard.h>\n#include <once1.h>\n#include <g1.h>\n#include <g1.h>\n",
        ),
        ("rel.h", "REL_H\n"),
        ("sub/a.h", "#include \"b.h\"\nA_H\n"),
        ("sub/b.h", "B_H\n"),
        ("d1/next.h", "#include_next <next.h>\nFIRST_ONLY\n"),
        ("d2/next.h", "SECOND_HIT\n"),
        ("d1/guard.h", "#pragma once\nGUARD_BODY\n"),
        ("d1/once1.h", "#pragma once\nONCE_BODY\n"),
        ("d1/g1.h", "#ifndef G1_H\n#define G1_H\nG1_BODY\n#endif\n"),
    ];
    // 検索パスは d1 → d2 の順。`#include <next.h>` は d1/next.h に当たり、その中の
    // `#include_next <next.h>` が d2/next.h を探す。`#pragma once` は 2 回目の include を止める。
    // `once1.h`（#pragma once のみ）を 1 回だけ include し、出力に pragma が残らないことを
    // gcc との一致で確かめる。`g1.h` は多重 include ガードで 2 回目が空になる。
    let dir = TempDir::new("inc_next");
    for (rel, content) in &files {
        let full = dir.path().join(rel);
        if let Some(parent) = full.parent() {
            fs::create_dir_all(parent).expect("mkdir");
        }
        fs::write(&full, content).expect("write");
    }
    let input = dir.path().join("t.c");
    let d1 = dir.path().join("d1");
    let d2 = dir.path().join("d2");
    let d1_s = d1.to_string_lossy().into_owned();
    let d2_s = d2.to_string_lossy().into_owned();
    let dirs: Vec<&str> = vec![&d1_s, &d2_s];

    let out_path = dir.path().join("out.i");
    let stage1 = build_stage1();
    run_stage1_preprocess(stage1, &input, &dirs, &[], &out_path);
    let ours = fs::read(&out_path).expect("read output");
    let reference = run_gcc_reference(&input, &dirs, &[]);
    assert_eq!(
        tokenize(&ours),
        tokenize(&reference),
        "token mismatch\n== ours ==\n{}\n== gcc ==\n{}",
        String::from_utf8_lossy(&ours),
        String::from_utf8_lossy(&reference),
    );
}

#[test]
fn m16a_include_next_with_no_next_stops() {
    // `#include_next` の「次」が無い場合（最後の -I の先に何も無い）は、gcc はエラーで止まる。
    // 前処理器も非ゼロで止まること。
    let dir = TempDir::new("incnext_end");
    let d1 = dir.path().join("d1");
    fs::create_dir_all(&d1).expect("mkdir d1");
    fs::write(d1.join("n.h"), "#include_next <n.h>\n").expect("write n.h");
    let input = dir.path().join("t.c");
    fs::write(&input, "#include <n.h>\n").expect("write t.c");

    let stage1 = build_stage1();
    let out = Command::new(stage1)
        .env("KAZE_RUNTIME_C", runtime_c_path())
        .arg("--preprocess")
        .arg(&input)
        .arg("-I")
        .arg(&d1)
        .output()
        .expect("run stage1");
    assert!(
        !out.status.success(),
        "#include_next with no next must stop the preprocessor"
    );
}

#[test]
fn m16a_features_has_operators() {
    let input = r#"#if __has_include(<stdio.h>)
OK_HAS_INCLUDE
#endif
#if __has_include("does_not_exist_xyz.h")
WRONG
#else
OK_NO_INCLUDE
#endif
#if defined(__has_include)
OK_HAS_INCLUDE_DEFINED
#endif
#if defined(__has_attribute)
OK_HAS_ATTR_DEFINED
#endif
#if defined(__has_builtin)
OK_HAS_BUILTIN_DEFINED
#endif
#if defined(__has_c_attribute)
OK_HAS_C_ATTR_DEFINED
#endif
#if defined(__has_feature)
OK_HAS_FEATURE_DEFINED
#endif
#if defined(__has_extension)
OK_HAS_EXTENSION_DEFINED
#endif
#if defined(__has_cpp_attribute)
OK_HAS_CPP_ATTR_DEFINED
#endif
#if __has_attribute(unused)
OK_ATTR_UNUSED
#endif
#if __has_attribute(no_such_attribute_zzz)
WRONG
#else
OK_ATTR_UNKNOWN
#endif
#if __has_builtin(__builtin_expect)
OK_BUILTIN_EXPECT
#endif
#if __has_builtin(__builtin_launder)
WRONG
#else
OK_BUILTIN_LAUNDER
#endif
#if __has_c_attribute(deprecated)
OK_C_ATTR_DEPRECATED
#endif
#if __has_feature(c_alignas)
OK_FEATURE_ALIGNAS
#endif
#if __has_feature(modules)
WRONG
#else
OK_FEATURE_MODULES
#endif
#if __has_extension(c_alignas)
OK_EXTENSION_ALIGNAS
#endif
#if __has_cpp_attribute(nodiscard)
OK_CPP_ATTR_NODISCARD
#endif
"#;
    // 前処理器は -I で渡されたパスだけを見る（kaze.md §24.4）ので、<stdio.h> の場所を渡す。
    assert_preprocess_matches(&[("t.c", input)], "t.c", &["/usr/include"], &[]);
}

#[test]
fn m16a_features_splice_and_comments() {
    let input = r#"#define TWO_LINES a \
b
TWO_LINES
a/**/b
a // c
/* block */ d
const char *u = "http://x";
const char *v = "a/*b*/c";
X=__LINE__
#define N a \
 b \
 c
Y=__LINE__
N
Z=__LINE__
"#;
    assert_preprocess_matches(&[("t.c", input)], "t.c", &[], &[]);
}

#[test]
fn m16a_features_pragma_passthrough() {
    let input = r#"#pragma GCC diagnostic push
int x;
#pragma GCC diagnostic ignored "-Wpedantic"
#pragma GCC diagnostic pop
#pragma pack(push, 1)
#pragma message "hello"
#pragma foo bar
int y;
"#;
    // gcc -E -P は `#pragma` 行を（`#pragma once` / `system_header` を除き）行として残す。
    // 未知の pragma も残るため、対象の 3 行だけでなく一般の pragma も行として出力することを
    // gcc との一致で確かめる。
    assert_preprocess_matches(&[("t.c", input)], "t.c", &[], &[]);
}

#[test]
fn m16a_features_predefined_and_file_line() {
    let input = r#"__GNUC__
__STDC_VERSION__
__STDC_HOSTED__
FILENAME=__FILE__
LINE=__LINE__
#define LOG(fmt, ...) log(fmt, __FILE__, __LINE__, ##__VA_ARGS__)
LOG("x")
"#;
    assert_preprocess_matches(&[("t.c", input)], "t.c", &[], &[]);
}

#[test]
fn m16a_features_file_line_in_include() {
    // #include で開いたヘッダ内の __FILE__/__LINE__ が、入力ファイル内のそれと区別され、
    // gcc と同じ表記（開いたパス）になること。
    let files = [
        ("t.c", "MFILE=__FILE__\n#include \"h.h\"\n"),
        ("h.h", "HFILE=__FILE__\nHLINE=__LINE__\n"),
    ];
    assert_preprocess_matches(&files, "t.c", &[], &[]);
}

#[test]
fn m16a_features_defines_d() {
    // -D の CLI 形（NAME → 1、NAME=value → value）を gcc と同じように扱う。
    let files = [("t.c", "X\nY\n")];
    assert_preprocess_matches(&files, "t.c", &[], &["X=42", "Y"]);
}

#[test]
fn m16a_features_error() {
    // 通過側: WLR_USE_UNSTABLE を定義すると #error に到達せず、gcc -E -P と一致。
    let pass_input = r#"#define WLR_USE_UNSTABLE
#ifndef WLR_USE_UNSTABLE
#error "wlroots unstable"
#endif
OK_UNSTABLE
"#;
    assert_preprocess_matches(&[("t.c", pass_input)], "t.c", &[], &[]);

    // 停止側: 未定義なら #error に到達して非ゼロで止まる（gcc も失敗する）。
    let dir = TempDir::new("error");
    let input = dir.path().join("t.c");
    fs::write(
        &input,
        "#ifndef WLR_USE_UNSTABLE\n#error \"wlroots unstable\"\n#endif\n",
    )
    .expect("write input");
    let stage1 = build_stage1();
    let out = Command::new(stage1)
        .env("KAZE_RUNTIME_C", runtime_c_path())
        .arg("--preprocess")
        .arg(&input)
        .output()
        .expect("run stage1");
    assert!(
        !out.status.success(),
        "reached #error must stop the preprocessor"
    );
}

#[test]
fn m16a_preprocess_stdout_when_no_output_flag() {
    // -o を付けないと標準出力に print で 1 回出力する（設計書「変える動作 1」）。
    let files = [("t.c", "#define A 42\nA\n")];
    let dir = TempDir::new("stdout");
    for (rel, content) in &files {
        let full = dir.path().join(rel);
        fs::write(&full, content).expect("write");
    }
    let input = dir.path().join("t.c");
    let stage1 = build_stage1();
    let out = Command::new(stage1)
        .env("KAZE_RUNTIME_C", runtime_c_path())
        .arg("--preprocess")
        .arg(&input)
        .output()
        .expect("run stage1");
    assert!(
        out.status.success(),
        "stage1 --preprocess (no -o) failed\nstderr:\n{}",
        String::from_utf8_lossy(&out.stderr),
    );
    let reference = run_gcc_reference(&input, &[], &[]);
    assert_eq!(
        tokenize(&out.stdout),
        tokenize(&reference),
        "stdout token mismatch\n== ours ==\n{}\n== gcc ==\n{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&reference),
    );
}

#[test]
fn m16a_cli_missing_argument_errors() {
    // -I / -D / -o の直後に引数が無いときはエラー（非ゼロ終了）で止まる。
    // （既存の -o/-l/--c-file と同じ解析。設計書 D1。）
    let dir = TempDir::new("cli_err");
    let input = dir.path().join("t.c");
    fs::write(&input, "int x;\n").expect("write");
    let stage1 = build_stage1();
    for opt in ["-I", "-D", "-o"] {
        let out = Command::new(stage1)
            .env("KAZE_RUNTIME_C", runtime_c_path())
            .arg("--preprocess")
            .arg(&input)
            .arg(opt)
            .output()
            .expect("run stage1");
        assert!(
            !out.status.success(),
            "expected missing-argument error for '{}'",
            opt
        );
    }
}

#[test]
fn m16a_predefined_macros_match_gcc_dm() {
    // gcc -std=gnu11 -dM -E - の 411 個の名前をそのまま並べた入力を作り、前処理器の展開結果が
    // gcc -E -P とトークン列で一致することを確かめる。これにより事前定義マクロ表が
    // 「名前の抜け」「値の誤り」の両方を含まないことを全数で担保する。
    // __DATE__ / __TIME__ / __TIMESTAMP__ / __FILE__ / __LINE__ 等の動的なマクロは -dM に出ないため、
    // ここでは対象外（設計書「変える動作 8」の既知の制限）。
    let names = predefined_macro_names();
    assert!(!names.is_empty(), "gcc -dM returned no macros");

    let input = names.join("\n") + "\n";
    let dir = TempDir::new("predef");
    let input_path = dir.path().join("t.c");
    fs::write(&input_path, &input).expect("write input");

    let out_path = dir.path().join("out.i");
    let stage1 = build_stage1();
    run_stage1_preprocess(stage1, &input_path, &[], &[], &out_path);
    let ours = fs::read(&out_path).expect("read output");
    let reference = run_gcc_reference(&input_path, &[], &[]);
    assert_eq!(
        tokenize(&ours),
        tokenize(&reference),
        "predefined macro table mismatch vs gcc -dM"
    );
}

fn predefined_macro_names() -> Vec<String> {
    let out = Command::new("gcc")
        .args(["-std=gnu11", "-dM", "-E", "-"])
        .stdin(Stdio::null())
        .output()
        .expect("failed to run gcc -dM");
    assert!(out.status.success(), "gcc -dM failed");
    let text = String::from_utf8(out.stdout).expect("non-utf8 gcc -dM output");
    let mut names = Vec::new();
    for line in text.lines() {
        let rest = line
            .strip_prefix("#define ")
            .expect("gcc -dM line must start with '#define '");
        // 名前は '('（関数形式）または空白まで。関数形式の `__INT64_C(c) c ## L` は
        // 裸の名前（`__INT64_C`）として並べる（関数マクロは呼び出されないので展開されない）。
        let name = rest
            .split(|c: char| c == '(' || c == ' ' || c == '\t')
            .next()
            .expect("macro name");
        names.push(name.to_string());
    }
    names
}
