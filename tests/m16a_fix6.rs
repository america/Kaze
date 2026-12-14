// M16a 追加修正 6（設計書 kaze.md §24.11）の受け入れテスト。
//
// 追加修正 4・5 の最終レビューが記録した、gcc との残りの不一致。
// 期待値は手書きせず、同じ入力に対する `gcc -std=gnu11 -E -P` の出力と比べる。

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::OnceLock;

static STAGE1: OnceLock<PathBuf> = OnceLock::new();

fn build_stage1() -> &'static PathBuf {
    STAGE1.get_or_init(|| {
        let entry = Path::new(env!("CARGO_MANIFEST_DIR")).join("selfhost/main.kz");
        let stage1 =
            std::env::temp_dir().join(format!("kaze_m16a_fix6_stage1_{}", std::process::id()));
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
    let dir = std::env::temp_dir().join(format!("kaze_m16a_fix6_{}_{}", name, std::process::id()));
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

type Case = (&'static str, &'static [(&'static str, &'static str)]);

fn check_all(cases: &[Case]) {
    let failures: Vec<String> = cases
        .iter()
        .filter_map(|(name, files)| {
            check(name, files, &[])
                .err()
                .map(|e| format!("{name}: {e}"))
        })
        .collect();
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

const MACROS: &[Case] = &[
    (
        "object_paste",
        &[(
            "m.c",
            r####"#define ab 5
#define X a ## b
X
#define Y a %:%: b
Y
#define Z 1 ## 2
Z
#define H # x
H
#define P x ## __LINE__
P
#define J a ## b ## c
J
#define abc 7
J
#define AR - ## >
p AR q
#define INC + ## +
i INC
#define hash_hash # ## #
#define mkstr(a) # a
#define in_between(a) mkstr(a)
#define join(c, d) in_between(c hash_hash d)
char s[] = join(x, y);
"####,
        )],
    ),
    (
        "arg_order",
        &[(
            "m.c",
            r####"#define F(a, ...) a __VA_ARGS__
F(__COUNTER__, __COUNTER__)
#define G(a, b, ...) a b __VA_ARGS__
G(__COUNTER__, __COUNTER__, __COUNTER__)
#define K(a, ...) a __VA_OPT__(ok) __VA_ARGS__
K(__COUNTER__, __COUNTER__) __COUNTER__
"####,
        )],
    ),
    (
        "va_opt_pragma",
        &[(
            "m.c",
            r####"#define C(...) __VA_OPT__(ok)
#define Z 1
C(_Pragma("push_macro(\"Z\")"))
#undef Z
#define Z 2
#pragma pop_macro("Z")
val Z
"####,
        )],
    ),
    (
        "open_paren",
        &[(
            "m.c",
            r####"#define h g(~
#define g(x) [x]
h 5)
#define opening two(
#define two(a, b) a - b
opening 1, 2)
"####,
        )],
    ),
    (
        "paste_va_opt",
        &[(
            "m.c",
            r####"#define A(x, ...) x ## __VA_OPT__(y)
A(1)
A(1, 2)
#define P(...) x ## __VA_OPT__(y) ## z
P()
P(1)
#define Q(...) x __VA_OPT__(y) ## z
Q()
Q(1)
#define R(...) __VA_OPT__(y) ## z
R()
R(1)
#define S(...) x ## __VA_OPT__(y w) z
S()
S(1)
"####,
        )],
    ),
];

#[test]
fn m16a_fix6_macros() {
    check_all(MACROS);
}

const CONDITIONS: &[Case] = &[
    (
        "defined_alias",
        &[(
            "c.c",
            r####"#define D defined
#define B 1
#if D(B)
a1
#else
a0
#endif
#if D B
b1
#endif
#if !D(NOPE)
c1
#endif
"####,
        )],
    ),
    (
        "multichar",
        &[(
            "c.c",
            r####"#if '\xff\xff\xff\xff' == -1
p1
#else
p0
#endif
#if 'abcde' == 0x62636465
q1
#else
q0
#endif
"####,
        )],
    ),
    (
        "comma_in_conditional",
        &[(
            "c.c",
            r####"#if 1 ? 1, 2 : 3
r1
#endif
#if (0 ? 1, 0 : 5) == 5
r2
#endif
#if 1 ? 0, 7 == 7 : 0
r3
#endif
"####,
        )],
    ),
    (
        "has_values",
        &[(
            "c.c",
            r####"#if __has_attribute(_Noreturn)
s1
#else
s0
#endif
#if __has_cpp_attribute(_Noreturn)
t1
#else
t0
#endif
#if __has_extension(cxx_binary_literals)
u1
#else
u0
#endif
#if __has_extension(gnu_asm_goto_with_outputs)
v1
#else
v0
#endif
#if __has_extension(gnu_asm_goto_with_outputs_full)
w1
#else
w0
#endif
"####,
        )],
    ),
];

#[test]
fn m16a_fix6_conditions() {
    check_all(CONDITIONS);
}

const DIRECTIVES: &[Case] = &[
    (
        "line_decimal",
        &[(
            "d.c",
            r####"#line 010
a __LINE__
#line 020 "f.c"
b __LINE__ __FILE__
# 030 "g.c"
c __LINE__ __FILE__
"####,
        )],
    ),
    (
        "import_then_include",
        &[
            (
                "d.c",
                r####"#include "h.h"
#import "h.h"
#include "h.h"
z
"####,
            ),
            (
                "h.h",
                r####"int a;
"####,
            ),
        ],
    ),
    (
        "embed_huge_limit",
        &[
            (
                "d.c",
                r####"#embed "one.bin" limit(18446744073709551615ULL)
"####,
            ),
            ("one.bin", r####"AB"####),
        ],
    ),
    (
        "assert_without_value",
        &[(
            "d.c",
            r####"#assert m(yes)
#if #m
y1
#else
n1
#endif
#unassert m
#if #m
y2
#else
n2
#endif
"####,
        )],
    ),
    (
        "ident_two_strings",
        &[(
            "d.c",
            r####"#ident "a" "b"
z
"####,
        )],
    ),
    (
        "digraph_pragma",
        &[(
            "d.c",
            r####"%:pragma pack(1)
int x;
%:pragma pack()
"####,
        )],
    ),
    (
        "line_then_has_include",
        &[
            (
                "d.c",
                r####"#line 7 "sub/q.c"
#if __has_include("h.h")
yes
#else
no
#endif
#include "h.h"
"####,
            ),
            (
                "h.h",
                r####"int h;
"####,
            ),
        ],
    ),
    (
        "line_then_pragma_once",
        &[
            (
                "d.c",
                r####"#include "o.h"
#include "o.h"
q
"####,
            ),
            (
                "o.h",
                r####"#line 1 "other.h"
_Pragma("once")
int o;
"####,
            ),
        ],
    ),
];

#[test]
fn m16a_fix6_directives() {
    check_all(DIRECTIVES);
}

const ERRORS: &[(&str, &str)] = &[
    ("#line 0x10\n", "line"),
    ("#line 10L\n", "line"),
    ("#line\n", "line"),
    ("#if __has_embed(\"one.bin\" limit())\n#endif\n", "limit"),
    ("#if __has_embed(\"one.bin\" limit(-1))\n#endif\n", "limit"),
    ("#if __has_embed(\"one.bin\" limit(1.0))\n#endif\n", "limit"),
    (
        "#if __has_embed(\"one.bin\" limit(1) limit(2))\n#endif\n",
        "limit",
    ),
    ("#if __has_embed(1)\n#endif\n", "embed"),
    ("#if __has_embed(<)\n#endif\n", "embed"),
    ("#embed \"one.bin\" limit()\n", "limit"),
    ("#assert m\n", "assert"),
    ("#assert m()\n", "assert"),
    ("#ident foo\n", "ident"),
    ("#ident 123\n", "ident"),
    ("#ident L\"wide\"\n", "ident"),
    ("#sccs foo\n", "sccs"),
    ("#pragma GCC poison zz_bad\n#assert m(zz_bad)\n", "poisoned"),
    (
        "#pragma GCC poison zz_bad\n#embed \"one.bin\" prefix(zz_bad)\n",
        "poisoned",
    ),
    (
        "#pragma GCC poison zz\n#define C(a, b) a##b\nC(z, z)\n",
        "poisoned",
    ),
    ("R\"a\x0bb(x)a\x0bb\"\n", "raw string"),
    ("R\"a\x0cb(x)a\x0cb\"\n", "raw string"),
    ("R\"a\x01b(x)a\x01b\"\n", "raw string"),
];

#[test]
fn m16a_fix6_errors_stop() {
    let dir = std::env::temp_dir().join(format!("kaze_m16a_fix6_error_{}", std::process::id()));
    fs::create_dir_all(&dir).expect("mkdir temp");
    fs::write(dir.join("one.bin"), "AB").expect("write data");
    let mut failures = Vec::new();
    for (i, (source, word)) in ERRORS.iter().enumerate() {
        let input = dir.join(format!("e{i}.c"));
        fs::write(&input, source).expect("write input");
        let gcc = Command::new("gcc")
            .args(["-std=gnu11", "-E", "-P"])
            .arg(&input)
            .output()
            .expect("run gcc");
        assert!(!gcc.status.success(), "gcc should fail: {source:?}");
        let ours = Command::new(build_stage1())
            .arg("--preprocess")
            .arg(&input)
            .output()
            .expect("run stage1 --preprocess");
        let message = String::from_utf8_lossy(&ours.stderr).into_owned()
            + &String::from_utf8_lossy(&ours.stdout);
        if ours.status.success() {
            failures.push(format!("{source:?}: did not stop"));
        } else if !message.contains(word) {
            failures.push(format!(
                "{source:?}: message lacks {word:?}: {}",
                message.trim()
            ));
        }
    }
    let _ = fs::remove_dir_all(&dir);
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}
