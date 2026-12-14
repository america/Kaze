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
            "kaze_m5_test_{}_{}_{}",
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
fn m5_bool_and_logic_operators() {
    let res = compile_and_run(
        "bool_logic",
        r#"
main() {
    a = true
    b = false
    print(a)
    print(b)
    print(a and b)
    print(a or b)
    print(not b)
    print(not a)
    print(not 1 == 2)
    print(true == true)
    print(true != false)
}
"#,
    );
    assert_eq!(
        res.stdout,
        "true\nfalse\nfalse\ntrue\ntrue\nfalse\ntrue\ntrue\ntrue\n"
    );
    assert_eq!(res.exit_code, 0);
}

#[test]
fn m5_short_circuit_and_or() {
    let res = compile_and_run(
        "short_circuit",
        r#"
boom(tag: str) bool {
    print(tag)
    return true
}

main() {
    x = false and boom("should_not_run_and")
    y = true or boom("should_not_run_or")
    z = true and boom("ran_and")
    w = false or boom("ran_or")
    print(x)
    print(y)
    print(z)
    print(w)
}
"#,
    );
    assert_eq!(res.stdout, "ran_and\nran_or\nfalse\ntrue\ntrue\ntrue\n");
    assert_eq!(res.exit_code, 0);
}

#[test]
fn m5_str_literal_escapes_and_utf8() {
    let res = compile_and_run(
        "str_lit",
        r#"
main() {
    s = "hello, kaze"
    jp = "こんにちは"
    esc = "a\tb\"c\\d"
    print(s)
    print(jp)
    print(esc)
    print("")
}
"#,
    );
    assert_eq!(res.stdout, "hello, kaze\nこんにちは\na\tb\"c\\d\n\n");
    assert_eq!(res.exit_code, 0);
}

#[test]
fn m5_str_concat_and_equality() {
    let res = compile_and_run(
        "str_ops",
        r#"
main() {
    a = "hello"
    b = " world"
    c = a + b
    print(c)
    print(c == "hello world")
    print(c != "hello")
    print(c == "other")
    print(("k" + "a") + ("z" + "e"))
}
"#,
    );
    assert_eq!(res.stdout, "hello world\ntrue\ntrue\nfalse\nkaze\n");
    assert_eq!(res.exit_code, 0);
}

#[test]
fn m5_str_builtins_len_contains_to_str() {
    let res = compile_and_run(
        "str_builtins",
        r#"
main() {
    s = "hello kaze"
    print(len(s))
    print(len(""))
    print(contains(s, "kaze"))
    print(contains(s, "rust"))
    print("n=" + to_str(42))
    print("neg=" + to_str(-123456789012))
}
"#,
    );
    assert_eq!(
        res.stdout,
        "10\n0\ntrue\nfalse\nn=42\nneg=-123456789012\n"
    );
    assert_eq!(res.exit_code, 0);
}

#[test]
fn m5_str_and_bool_in_functions() {
    let res = compile_and_run(
        "str_fn",
        r#"
greet(name: str, excited: bool) str {
    if excited {
        return "Hello, " + name + "!"
    }
    return "Hello, " + name
}

main() {
    print(greet("Kaze", true))
    print(greet("World", false))
}
"#,
    );
    assert_eq!(res.stdout, "Hello, Kaze!\nHello, World\n");
    assert_eq!(res.exit_code, 0);
}

#[test]
fn m5_void_function_and_early_return() {
    let res = compile_and_run(
        "void_fn",
        r#"
log_positive(n: int) {
    if n <= 0 {
        return
    }
    print("pos=" + to_str(n))
}

main() {
    log_positive(-3)
    log_positive(0)
    log_positive(7)
}
"#,
    );
    assert_eq!(res.stdout, "pos=7\n");
    assert_eq!(res.exit_code, 0);
}

#[test]
fn m5_fizzbuzz_combined() {
    let res = compile_and_run(
        "fizzbuzz",
        r#"
main() {
    i = 1
    while i <= 15 {
        if i % 15 == 0 {
            print("FizzBuzz")
        } else if i % 3 == 0 {
            print("Fizz")
        } else if i % 5 == 0 {
            print("Buzz")
        } else {
            print(i)
        }
        i = i + 1
    }
}
"#,
    );
    assert_eq!(
        res.stdout,
        "1\n2\nFizz\n4\nBuzz\nFizz\n7\n8\nFizz\nBuzz\n11\nFizz\n13\n14\nFizzBuzz\n"
    );
    assert_eq!(res.exit_code, 0);
}

#[test]
fn m5_err_semicolon_removed() {
    assert_compile_error("err_semi", "main() {\n    x = 1;\n}\n");
}

#[test]
fn m5_err_type_mismatch_reassign() {
    assert_compile_error(
        "err_reassign_type",
        "main() {\n    x = 10\n    x = \"hello\"\n}\n",
    );
}

#[test]
fn m5_err_type_mismatch_typed_decl() {
    assert_compile_error("err_typed_decl", "main() {\n    x: int = \"abc\"\n}\n");
}

#[test]
fn m5_err_non_bool_condition() {
    assert_compile_error("err_if_int", "main() {\n    if 1 {\n        print(1)\n    }\n}\n");
    assert_compile_error(
        "err_while_str",
        "main() {\n    while \"a\" {\n        print(1)\n    }\n}\n",
    );
}

#[test]
fn m5_err_mixed_arithmetic_and_comparison() {
    assert_compile_error("err_int_plus_str", "main() {\n    x = 1 + \"a\"\n}\n");
    assert_compile_error("err_int_eq_str", "main() {\n    b = 1 == \"1\"\n}\n");
    assert_compile_error("err_str_lt_str", "main() {\n    b = \"a\" < \"b\"\n}\n");
}

#[test]
fn m5_err_logic_non_bool() {
    assert_compile_error("err_and_int", "main() {\n    b = 1 and true\n}\n");
    assert_compile_error("err_not_int", "main() {\n    b = not 1\n}\n");
}

#[test]
fn m5_err_void_used_as_value() {
    assert_compile_error(
        "err_void_val",
        "say() {\n    print(\"hi\")\n}\nmain() {\n    x = say()\n}\n",
    );
    assert_compile_error(
        "err_void_return_val",
        "say() {\n    return 1\n}\nmain() {\n    say()\n}\n",
    );
}

#[test]
fn m5_err_function_return_and_arg_type_mismatch() {
    assert_compile_error(
        "err_ret_type",
        "f() int {\n    return \"oops\"\n}\nmain() {\n    f()\n}\n",
    );
    assert_compile_error(
        "err_arg_type",
        "f(s: str) {\n    print(s)\n}\nmain() {\n    f(123)\n}\n",
    );
}

#[test]
fn m5_err_builtin_type_mismatch() {
    assert_compile_error("err_len_int", "main() {\n    print(len(123))\n}\n");
    assert_compile_error("err_to_str_str", "main() {\n    print(to_str(\"a\"))\n}\n");
    assert_compile_error(
        "err_contains_int",
        "main() {\n    print(contains(\"abc\", 1))\n}\n",
    );
}

#[test]
fn m5_err_unterminated_string() {
    assert_compile_error("err_unterm_str", "main() {\n    s = \"abc\n}\n");
}
