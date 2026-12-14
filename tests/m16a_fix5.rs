// M16a 追加修正 5（設計書 kaze.md §24.10）の受け入れテスト。
//
// 字句、ディレクティブ、エラーで止める入力、`__has_*` の残り。
// 期待値は手書きせず、同じ入力に対する `gcc -std=gnu11 -E -P` の出力と比べる。

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::OnceLock;

static STAGE1: OnceLock<PathBuf> = OnceLock::new();

fn build_stage1() -> &'static PathBuf {
    STAGE1.get_or_init(|| {
        let entry = Path::new(env!("CARGO_MANIFEST_DIR")).join("selfhost/main.kz");
        let stage1 = std::env::temp_dir().join(format!("kaze_m16a_fix5_stage1_{}", std::process::id()));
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
    let dir = std::env::temp_dir().join(format!("kaze_m16a_fix5_{}_{}", name, std::process::id()));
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

const LEXING: &str = r##"%:define D 1
D <% %> <: :>
%:if D
y
%:endif
#define CAT(a,b) a %:%: b
CAT(x,1)
#define ST(x) %:x
ST(abc)
#if 0
it's not closed
"nor this
#endif
z
R"(a
b)" 1
#define RS R"(x)"
RS
it's still open
say "open
q
"##;

#[test]
fn m16a_fix5_lexing() {
    check("m16a_fix5_lexing", &[("t.c", LEXING)], &[]).unwrap();
}

const DIRECTIVES: &str = r##"#pragma GCC poison zz_poisoned
a
#pragma GCC warning "w"
b
#pragma GCC dependency "dep.h"
c
_Pragma("GCC poison zz_poisoned2")
d
#ident "one"
e
#sccs "two"
f
#assert m(yes)
#if #m(yes)
g1
#else
g0
#endif
#if #m(no)
g2
#else
g3
#endif
#unassert m
#if #m(yes)
g4
#else
g5
#endif
#import "imp.h"
#import "imp.h"
h
int bytes[] = {
#embed "one.bin"
};
#if __has_embed("one.bin") == 1
i1
#else
i0
#endif
#if __has_embed("no.bin") == 0
j1
#else
j0
#endif
#define BEFORE zz_later
#pragma GCC poison zz_later
int k1 = BEFORE;
"zz_later" k2
#if 0
zz_later
#endif
int limited[] = {
#embed "one.bin" limit(1)
};
int fallback[] = {
#embed "one.bin" limit(0) if_empty(-1)
};
int around[] = {
#embed "one.bin" prefix(0, ) suffix(, 0)
};
int large[] = {
#embed "one.bin" limit(10) __prefix__(1,)
};
int empty1[] = {
#embed "empty.bin" prefix(5) suffix(6) if_empty(9)
};
int empty2[] = {
#embed "empty.bin"
};
#define ONE 1
int by_macro[] = {
#embed "one.bin" limit(ONE)
};
#if __has_embed("one.bin" limit(0)) == 2
m1
#else
m0
#endif
#if __has_embed("one.bin" limit(1)) == 1
n1
#else
n0
#endif
#if __has_embed("one.bin" no::such(1)) == 0
o1
#else
o0
#endif
#if 0
# !
#foo
#endif
p
"##;

#[test]
fn m16a_fix5_directives() {
    check("m16a_fix5_directives", &[("t.c", DIRECTIVES), ("dep.h", "int dep;\n"), ("imp.h", "int imp;\n"), ("one.bin", "AB"), ("empty.bin", "")], &[]).unwrap();
}

const HAS_REST: &str = r##"#if __has_c_attribute(deprecated)
caT0
#else
caF0
#endif
#if __has_c_attribute(nodiscard)
caT1
#else
caF1
#endif
#if __has_c_attribute(maybe_unused)
caT2
#else
caF2
#endif
#if __has_c_attribute(fallthrough)
caT3
#else
caF3
#endif
#if __has_c_attribute(noreturn)
caT4
#else
caF4
#endif
#if __has_c_attribute(_Noreturn)
caT5
#else
caF5
#endif
#if __has_c_attribute(unsequenced)
caT6
#else
caF6
#endif
#if __has_c_attribute(reproducible)
caT7
#else
caF7
#endif
#if __has_c_attribute(__deprecated__)
caT8
#else
caF8
#endif
#if __has_c_attribute(__nodiscard__)
caT9
#else
caF9
#endif
#if __has_c_attribute(gnu::packed)
caT10
#else
caF10
#endif
#if __has_c_attribute(gnu::unused)
caT11
#else
caF11
#endif
#if __has_c_attribute(__gnu__::__packed__)
caT12
#else
caF12
#endif
#if __has_c_attribute(gnu::no_such_zzz)
caT13
#else
caF13
#endif
#if __has_c_attribute(clang::no_such_zzz)
caT14
#else
caF14
#endif
#if __has_attribute(gnu::packed)
atT0
#else
atF0
#endif
#if __has_attribute(gnu::unused)
atT1
#else
atF1
#endif
#if __has_attribute(__gnu__::__packed__)
atT2
#else
atF2
#endif
#if __has_attribute(gnu::no_such_zzz)
atT3
#else
atF3
#endif
#if __has_attribute(clang::no_such_zzz)
atT4
#else
atF4
#endif
#if __has_feature(c_alignas)
feT0
#else
feF0
#endif
#if __has_feature(c_alignof)
feT1
#else
feF1
#endif
#if __has_feature(c_atomic)
feT2
#else
feF2
#endif
#if __has_feature(c_generic_selections)
feT3
#else
feF3
#endif
#if __has_feature(c_static_assert)
feT4
#else
feF4
#endif
#if __has_feature(c_thread_local)
feT5
#else
feF5
#endif
#if __has_feature(modules)
feT6
#else
feF6
#endif
#if __has_feature(address_sanitizer)
feT7
#else
feF7
#endif
#if __has_feature(tls)
feT8
#else
feF8
#endif
#if __has_feature(nullability)
feT9
#else
feF9
#endif
#if __has_feature(enumerator_attributes)
feT10
#else
feF10
#endif
#if __has_feature(attribute_deprecated_with_message)
feT11
#else
feF11
#endif
#if __has_feature(attribute_unavailable_with_message)
feT12
#else
feF12
#endif
#if __has_feature(c_fixed_enum)
feT13
#else
feF13
#endif
#if __has_feature(statement_expressions_with_return_type)
feT14
#else
feF14
#endif
#if __has_feature(c_variable_declarations_in_for_loops)
feT15
#else
feF15
#endif
#if __has_feature(no_such_zzz)
feT16
#else
feF16
#endif
#if __has_extension(c_alignas)
exT0
#else
exF0
#endif
#if __has_extension(c_alignof)
exT1
#else
exF1
#endif
#if __has_extension(c_atomic)
exT2
#else
exF2
#endif
#if __has_extension(c_generic_selections)
exT3
#else
exF3
#endif
#if __has_extension(c_static_assert)
exT4
#else
exF4
#endif
#if __has_extension(c_thread_local)
exT5
#else
exF5
#endif
#if __has_extension(modules)
exT6
#else
exF6
#endif
#if __has_extension(address_sanitizer)
exT7
#else
exF7
#endif
#if __has_extension(tls)
exT8
#else
exF8
#endif
#if __has_extension(nullability)
exT9
#else
exF9
#endif
#if __has_extension(enumerator_attributes)
exT10
#else
exF10
#endif
#if __has_extension(attribute_deprecated_with_message)
exT11
#else
exF11
#endif
#if __has_extension(attribute_unavailable_with_message)
exT12
#else
exF12
#endif
#if __has_extension(c_fixed_enum)
exT13
#else
exF13
#endif
#if __has_extension(statement_expressions_with_return_type)
exT14
#else
exF14
#endif
#if __has_extension(c_variable_declarations_in_for_loops)
exT15
#else
exF15
#endif
#if __has_extension(no_such_zzz)
exT16
#else
exF16
#endif
#ifdef __has_embed
y
#else
n
#endif
"##;

#[test]
fn m16a_fix5_has_operators() {
    check("m16a_fix5_has_operators", &[("t.c", HAS_REST)], &[]).unwrap();
}

// gcc がエラーにする入力は、こちらもエラーで止まる。黙って読み飛ばさない。
// 2 つ目の値は、エラーの文に含まれていなければならない語。
const ERRORS: &[(&str, &str)] = &[
    ("#pragma GCC error \"boom\"\n", "boom"),
    ("_Pragma(\"GCC error \\\"boom\\\"\")\n", "boom"),
    ("#pragma GCC poison zz_bad\nint zz_bad;\n", "zz_bad"),
    ("#pragma GCC poison zz_bad\n#define M zz_bad\n", "zz_bad"),
    ("#pragma GCC poison zz_bad\n#ifdef zz_bad\n#endif\n", "zz_bad"),
    ("#pragma GCC poison zz_bad\n#define zz_bad 1\n", "zz_bad"),
    ("#define F(x) x\n#pragma GCC poison zz_bad\nF(zz_bad)\n", "zz_bad"),
    ("#pragma GCC poison zz_one zz_two\nint zz_two;\n", "zz_two"),
    ("#zz_unknown bar\nz\n", "zz_unknown"),
    ("# !\nz\n", "!"),
    ("#if 1\n#elseif 0\n#endif\nz\n", "elseif"),
    ("#embed \"no_such_file.bin\"\nz\n", "no_such_file.bin"),
    ("#embed \"one.bin\" zz_bogus(1)\nz\n", "zz_bogus"),
];

#[test]
fn m16a_fix5_errors_stop() {
    let dir = std::env::temp_dir().join(format!("kaze_m16a_fix5_error_{}", std::process::id()));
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
            failures.push(format!("{source:?}: message lacks {word:?}: {}", message.trim()));
        }
    }
    let _ = fs::remove_dir_all(&dir);
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}
