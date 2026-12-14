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
            "kaze_v2_core_{}_{}_{}",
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

fn compile_and_run(name: &str, src: &str) -> RunResult {
    let dir = TempDir::new(name);
    let src_path = dir.path().join("test.kz");
    let bin_path = dir.path().join("test_bin");
    fs::write(&src_path, src).expect("failed to write source file");

    let compile = Command::new(kaze_bin())
        .arg(&src_path)
        .arg("-o")
        .arg(&bin_path)
        .output()
        .expect("failed to execute kaze");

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

fn assert_compile_error(name: &str, src: &str) {
    let dir = TempDir::new(name);
    let src_path = dir.path().join("test.kz");
    let bin_path = dir.path().join("test_bin");
    fs::write(&src_path, src).expect("failed to write source file");

    let compile = Command::new(kaze_bin())
        .arg(&src_path)
        .arg("-o")
        .arg(&bin_path)
        .output()
        .expect("failed to execute kaze");

    assert!(
        !compile.status.success(),
        "expected compile failure, but succeeded for:\n{}",
        src
    );

    let stderr = String::from_utf8_lossy(&compile.stderr);
    assert!(
        !stderr.trim().is_empty(),
        "expected error message on stderr, but it was empty"
    );
    assert!(
        has_location_prefix(&stderr, "test.kz"),
        "expected 'ファイル名:行:列:' format in stderr, got:\n{}",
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
fn v2_arithmetic_precedence_and_modulo() {
    let res = compile_and_run(
        "arith",
        r#"
main() {
    print(2 + 3 * 4)
    print((2 + 3) * 4)
    print(10 - 3 - 2)
    print(20 / 3)
    print(20 % 3)
    print(-7 / 2)
    print(-7 % 2)
    print(--5 + -+3)
    return 10000000000 / 1000000000
}
"#,
    );
    assert_eq!(res.stdout, "14\n20\n5\n6\n2\n-3\n-1\n2\n");
    assert_eq!(res.exit_code, 10);
}

#[test]
fn v2_comments_and_multiline_parens() {
    let res = compile_and_run(
        "comments_ml",
        r#"
// 先頭コメント
main() {
    x = (
        10 + 5 // 括弧内改行
    ) * 2 - 3
    print(x)
    return x
} // 末尾改行なしコメント"#,
    );
    assert_eq!(res.stdout, "27\n");
    assert_eq!(res.exit_code, 27);
}

#[test]
fn v2_vars_reassign_and_typed_shadowing() {
    let res = compile_and_run(
        "vars_scope",
        r#"
main() {
    x = 10
    x = x + 5
    print(x)
    if true {
        x: int = 99
        print(x)
    }
    print(x)
    if true {
        x = 42
    }
    print(x)
    return x
}
"#,
    );
    assert_eq!(res.stdout, "15\n99\n15\n42\n");
    assert_eq!(res.exit_code, 42);
}

#[test]
fn v2_comparisons_and_if_else_if() {
    let res = compile_and_run(
        "if_else",
        r#"
classify(n: int) int {
    if n < 0 {
        return 1
    } else if n == 0 {
        return 2
    } else if n <= 10 {
        return 3
    } else {
        return 4
    }
}

main() {
    print(classify(-5))
    print(classify(0))
    print(classify(10))
    print(classify(11))
    return 0
}
"#,
    );
    assert_eq!(res.stdout, "1\n2\n3\n4\n");
    assert_eq!(res.exit_code, 0);
}

#[test]
fn v2_while_and_nested_loops() {
    let res = compile_and_run(
        "while_loops",
        r#"
main() {
    i = 1
    sum = 0
    while i <= 10 {
        sum = sum + i
        i = i + 1
    }
    print(sum)

    total = 0
    a = 1
    while a <= 3 {
        b = 1
        while b <= 4 {
            tmp = a * b
            total = total + tmp
            b = b + 1
        }
        a = a + 1
    }
    print(total)
    return sum
}
"#,
    );
    assert_eq!(res.stdout, "55\n60\n");
    assert_eq!(res.exit_code, 55);
}

#[test]
fn v2_empty_control_blocks_and_inline_blocks() {
    let res = compile_and_run(
        "empty_blocks",
        r#"
main() {
    if true {}
    if false {} else {}
    while false {}
    {}
    if 1 == 1 { print(7) } else { print(8) }
}
"#,
    );
    assert_eq!(res.stdout, "7\n");
    assert_eq!(res.exit_code, 0);
}

#[test]
fn v2_functions_six_args_and_forward_call() {
    let res = compile_and_run(
        "fn_six_args",
        r#"
main() int {
    r = weighted(1, 2, 3, 4, 5, 6)
    print(r)
    return r
}

weighted(a: int, b: int, c: int, d: int, e: int, f: int) int {
    return a * 1 + b * 2 + c * 3 + d * 4 + e * 5 + f * 6
}
"#,
    );
    assert_eq!(res.stdout, "91\n");
    assert_eq!(res.exit_code, 91);
}

#[test]
fn v2_recursion_and_mutual_recursion() {
    let res = compile_and_run(
        "recursion",
        r#"
fact(n: int) int {
    if n <= 1 {
        return 1
    }
    return n * fact(n - 1)
}

is_even(n: int) bool {
    if n == 0 {
        return true
    }
    return is_odd(n - 1)
}

is_odd(n: int) bool {
    if n == 0 {
        return false
    }
    return is_even(n - 1)
}

main() {
    print(fact(5))
    print(is_even(6))
    print(is_odd(6))
    print(is_odd(7))
}
"#,
    );
    assert_eq!(res.stdout, "120\ntrue\nfalse\ntrue\n");
    assert_eq!(res.exit_code, 0);
}

#[test]
fn v2_mid_expr_call_alignment_and_pass_by_value() {
    let res = compile_and_run(
        "align_val",
        r#"
show(v: int) int {
    v = v * 2
    print(v)
    return v
}

main() {
    x = 10
    r = 1 + show(x) + show(20)
    print(x)
    print(r)
    return r
}
"#,
    );
    assert_eq!(res.stdout, "20\n40\n10\n61\n");
    assert_eq!(res.exit_code, 61);
}

#[test]
fn v2_cli_default_a_out_and_emit_asm() {
    let dir = TempDir::new("cli_default");
    let src_path = dir.path().join("main.kz");
    fs::write(&src_path, "main() {\n    return 42\n}\n").expect("write source");

    let asm_out = Command::new(kaze_bin())
        .current_dir(dir.path())
        .arg(&src_path)
        .arg("--emit-asm")
        .output()
        .expect("run --emit-asm");
    assert!(asm_out.status.success());
    let asm = String::from_utf8_lossy(&asm_out.stdout);
    assert!(asm.contains(".intel_syntax noprefix"));
    assert!(asm.contains(".section .note.GNU-stack,\"\",@progbits"));
    assert!(!dir.path().join("a.out").exists());

    let comp = Command::new(kaze_bin())
        .current_dir(dir.path())
        .arg(&src_path)
        .output()
        .expect("run default compile");
    assert!(comp.status.success());
    let run = Command::new(dir.path().join("a.out"))
        .output()
        .expect("run a.out");
    assert_eq!(run.status.code(), Some(42));
}

#[test]
fn v2_cli_missing_file_and_bad_args() {
    let dir = TempDir::new("cli_err");
    let missing = dir.path().join("nope.kz");
    let out = Command::new(kaze_bin())
        .arg(&missing)
        .output()
        .expect("run missing");
    assert!(!out.status.success());
    assert!(String::from_utf8_lossy(&out.stderr).contains("nope.kz"));

    let no_args = Command::new(kaze_bin()).output().expect("run no args");
    assert!(!no_args.status.success());
    assert!(!String::from_utf8_lossy(&no_args.stderr).trim().is_empty());
}

#[test]
fn v2_err_missing_main() {
    assert_compile_error("err_no_main", "foo() int {\n    return 1\n}\n");
}

#[test]
fn v2_err_empty_function_body() {
    assert_compile_error("err_empty_fn", "main() {}\n");
}

#[test]
fn v2_err_two_statements_same_line() {
    assert_compile_error("err_same_line", "main() {\n    x = 1 y = 2\n}\n");
}

#[test]
fn v2_err_undeclared_var_and_self_init() {
    assert_compile_error("err_undecl", "main() {\n    print(x)\n}\n");
    assert_compile_error("err_self_init", "main() {\n    x = x + 1\n}\n");
}

#[test]
fn v2_err_out_of_scope_var() {
    assert_compile_error(
        "err_scope",
        "main() {\n    if true {\n        inner = 5\n    }\n    print(inner)\n}\n",
    );
}

#[test]
fn v2_err_duplicate_typed_decl_same_scope() {
    assert_compile_error(
        "err_dup_decl",
        "main() {\n    x: int = 1\n    x: int = 2\n}\n",
    );
}

#[test]
fn v2_err_wrong_arity_and_undefined_fn() {
    assert_compile_error("err_undef_fn", "main() {\n    nope(1)\n}\n");
    assert_compile_error(
        "err_arity",
        "add(a: int, b: int) int {\n    return a + b\n}\nmain() {\n    add(1)\n}\n",
    );
}

#[test]
fn v2_err_duplicate_fn_and_too_many_params() {
    assert_compile_error(
        "err_dup_fn",
        "f() int {\n    return 1\n}\nf() int {\n    return 2\n}\nmain() {\n    f()\n}\n",
    );
    assert_compile_error(
        "err_7_params",
        "f(a: int, b: int, c: int, d: int, e: int, f: int, g: int) int {\n    return a\n}\nmain() {\n    return 0\n}\n",
    );
}

#[test]
fn v2_err_main_with_params() {
    assert_compile_error("err_main_param", "main(a: int) {\n    print(a)\n}\n");
}
