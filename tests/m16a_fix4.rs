// M16a 追加修正 4（設計書 kaze.md §24.9）の受け入れテスト。
//
// 定義済みマクロ、行番号の指定、条件式、マクロ展開。
// 期待値は手書きせず、同じ入力に対する `gcc -std=gnu11 -E -P` の出力と比べる。

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::OnceLock;

static STAGE1: OnceLock<PathBuf> = OnceLock::new();

fn build_stage1() -> &'static PathBuf {
    STAGE1.get_or_init(|| {
        let entry = Path::new(env!("CARGO_MANIFEST_DIR")).join("selfhost/main.kz");
        let stage1 = std::env::temp_dir().join(format!("kaze_m16a_fix4_stage1_{}", std::process::id()));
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


// 1 単位は、`#` で始まる 1 行か、`#` で始まらない行の並び。改行の位置は後者では問わない。
fn units(text: &[u8]) -> Vec<(bool, Vec<Vec<u8>>)> {
    let mut list: Vec<(bool, Vec<Vec<u8>>)> = Vec::new();
    for line in text.split(|&b| b == b'\n') {
        let line = line.trim_ascii();
        if line.is_empty() {
            continue;
        }
        let tokens = tokenize(line);
        if line.starts_with(b"#") {
            list.push((true, tokens));
        } else if let Some((false, last)) = list.last_mut() {
            last.extend(tokens);
        } else {
            list.push((false, tokens));
        }
    }
    list
}

fn show(unit: Option<&(bool, Vec<Vec<u8>>)>, from: usize) -> String {
    match unit {
        None => "(なし)".to_string(),
        Some((_, tokens)) => tokens
            .iter()
            .skip(from)
            .take(20)
            .map(|t| String::from_utf8_lossy(t).into_owned())
            .collect::<Vec<_>>()
            .join(" "),
    }
}

// files の先頭を入力にして、前処理した結果を gcc と比べる。
fn check(name: &str, files: &[(&str, &str)], include_dirs: &[&str]) -> Result<(), String> {
    let dir = std::env::temp_dir().join(format!("kaze_m16a_fix4_{}_{}", name, std::process::id()));
    fs::create_dir_all(&dir).expect("mkdir temp");
    for (file, content) in files {
        let path = dir.join(file);
        fs::create_dir_all(path.parent().expect("parent")).expect("mkdir input");
        fs::write(path, content).expect("write input");
    }
    let input = dir.join(files[0].0);

    let mut command = Command::new(build_stage1());
    command.arg("--preprocess").arg(&input);
    for d in include_dirs {
        command.arg("-I").arg(dir.join(d));
    }
    let ours = command.output().expect("run stage1 --preprocess");
    if !ours.status.success() {
        return Err(format!(
            "preprocessor failed: {}{}",
            String::from_utf8_lossy(&ours.stdout),
            String::from_utf8_lossy(&ours.stderr)
        ));
    }
    let mut reference = Command::new("gcc");
    reference.args(["-std=gnu11", "-E", "-P"]).arg(&input);
    for d in include_dirs {
        reference.arg("-I").arg(dir.join(d));
    }
    let gcc = reference.output().expect("run gcc -E -P");
    assert!(
        gcc.status.success(),
        "gcc failed: {}",
        String::from_utf8_lossy(&gcc.stderr)
    );
    let _ = fs::remove_dir_all(&dir);

    let a = units(&ours.stdout);
    let b = units(&gcc.stdout);
    for i in 0..a.len().max(b.len()) {
        if a.get(i) == b.get(i) {
            continue;
        }
        let same = match (a.get(i), b.get(i)) {
            (Some(x), Some(y)) => x.1.iter().zip(&y.1).take_while(|(p, q)| p == q).count(),
            _ => 0,
        };
        let from = same.saturating_sub(5);
        return Err(format!(
            "unit {i} differs from gcc (token {same})\n  kaze: {}\n  gcc : {}",
            show(a.get(i), from),
            show(b.get(i), from)
        ));
    }
    Ok(())
}

const PREDEFINED: &str = r##"#define C __COUNTER__
C C
#define U(a) a a
U(__COUNTER__)
#define P2(a,b) a##b
#define P(a,b) P2(a,b)
P(v,__COUNTER__) P(v,__COUNTER__)
#if __COUNTER__ > 3
y
#else
n
#endif
__INCLUDE_LEVEL__ __BASE_FILE__ __FILE_NAME__
#include "lv.h"
__INCLUDE_LEVEL__ __FILE_NAME__
"##;

const LV: &str = r##"__INCLUDE_LEVEL__ __BASE_FILE__ __FILE__ __FILE_NAME__ __LINE__
#include "lv2.h"
"##;

const LV2: &str = r##"__INCLUDE_LEVEL__ __FILE_NAME__
"##;

#[test]
fn m16a_fix4_predefined_macros() {
    check("m16a_fix4_predefined_macros", &[("t.c", PREDEFINED), ("lv.h", LV), ("lv2.h", LV2)], &[]).unwrap();
}

const LINE_CONTROL: &str = r##"__LINE__
#line 100
__LINE__
x
__LINE__
#line 7 "q.c"
__LINE__ __FILE__ __FILE_NAME__
#define L 55
#line L
__LINE__
#define M 70 "m.c"
#line M
__LINE__ __FILE__
# 33 "z.c"
__LINE__ __FILE__
#include "ln.h"
__LINE__ __FILE__
"##;

const LN: &str = r##"__LINE__
#line 500
__LINE__
"##;

#[test]
fn m16a_fix4_line_control() {
    check("m16a_fix4_line_control", &[("t.c", LINE_CONTROL), ("ln.h", LN)], &[]).unwrap();
}

const CONDITIONS: &str = r##"#define A 1
#if 0
x
#elifdef A
y1
#else
z1
#endif
#if 0
#elifndef UNDEF
y2
#else
z2
#endif
#if 1
y3
#elifdef A
z3
#endif
#if 0
#elifndef A
z4
#else
y4
#endif
#define D defined(B)
#if D
y5
#else
n5
#endif
#define B
#if D
y6
#else
n6
#endif
#define E(x) defined(x)
#if E(Z)
y7
#else
n7
#endif
#define H <lv.h>
#if __has_include(H)
y8
#else
n8
#endif
#define Q "lv.h"
#if __has_include(Q)
y9
#else
n9
#endif
#define ATTR unused
#if __has_attribute(ATTR)
y10
#else
n10
#endif
#define BI __builtin_expect
#if __has_builtin(BI)
y11
#else
n11
#endif
#define HA __has_attribute
#if HA(ATTR)
y12
#else
n12
#endif
#define HI __has_include
#if HI(H)
y13
#else
n13
#endif
#if 'ab' == 24930
cT0
#else
cF0
#endif
#if 'ab' > 0
cT1
#else
cF1
#endif
#if L'a' == 97
cT2
#else
cF2
#endif
#if u'a' == 97
cT3
#else
cF3
#endif
#if U'a' == 97
cT4
#else
cF4
#endif
#if '\x41' == 65
cT5
#else
cF5
#endif
#if '\101' == 65
cT6
#else
cF6
#endif
#if '\n' == 10
cT7
#else
cF7
#endif
#if '\0' == 0
cT8
#else
cF8
#endif
#if '\xff' < 0
cT9
#else
cF9
#endif
#if '\377' == -1
cT10
#else
cF10
#endif
#if L'\xffffffff' < 0
cT11
#else
cF11
#endif
#if '\e' == 27
cT12
#else
cF12
#endif
#if '\'' == 39
cT13
#else
cF13
#endif
#if u'\xffff' > 0
cT14
#else
cF14
#endif
#if 0b101 == 5
cT15
#else
cF15
#endif
#if 0B1U == 1
cT16
#else
cF16
#endif
#if 0b11LL == 3
cT17
#else
cF17
#endif
#if (1 ? 2 : 3) == 2 && (0, 1)
cT18
#else
cF18
#endif
#if (1, 0)
cT19
#else
cF19
#endif
"##;

#[test]
fn m16a_fix4_conditions() {
    check("m16a_fix4_conditions", &[("t.c", CONDITIONS), ("lv.h", "int lv;\n")], &["."]).unwrap();
}

const MACROS: &str = r##"#define F(a, ...) a __VA_OPT__(,) __VA_ARGS__
F(1) F(1,2) F(1,) F(1,2,3)
#define G(...) f(0 __VA_OPT__(,) __VA_ARGS__)
G() G(x) G(x,y)
#define H(x, ...) __VA_OPT__(x ## _ ## x) #__VA_ARGS__
H(a) H(a, b c)
#define EMPTY
H(a, EMPTY)
#define S(...) #__VA_OPT__(__VA_ARGS__)
S() S(p, q)
#define G2(f, ...) f(0, ## __VA_ARGS__)
G2(q) G2(q,) G2(q,1,2)
#define G3(...) g(0, ## __VA_ARGS__)
G3() G3(1)
#define named(a, rest...) a , ## rest
named(1) named(1,) named(1,2,3)
#define fa(a) a*ga
#define ga(a) fa(a)
fa(2)(9)
#define h(x) x
#define k h
k(k)(3)
#define foo (4 + foo)
#define x y
#define y x
#define r(a) r(a) a
foo x y r(r(1))
#define t(a) a
#define u t
u(u)(1) t(t)(2) t(t(t)(3))
#define W(a) [a]
W(
#ifdef QQ
1
#else
2
#endif
)
W(
#define R 5
R
)
#define Z 1
#define IGNORE(a) 0
IGNORE(_Pragma("push_macro(\"Z\")"))
#undef Z
#define Z 2
#pragma pop_macro("Z")
s3a Z
#define STR(a) #a
STR(_Pragma("push_macro(\"Z\")"))
#undef Z
#define Z 3
#pragma pop_macro("Z")
s3b Z
"##;

#[test]
fn m16a_fix4_macro_expansion() {
    check("m16a_fix4_macro_expansion", &[("t.c", MACROS)], &[]).unwrap();
}
