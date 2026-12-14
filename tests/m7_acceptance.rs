use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};

static COUNTER: AtomicUsize = AtomicUsize::new(0);

struct TempDir {
    path: PathBuf,
}

impl TempDir {
    fn new(prefix: &str) -> Self {
        let id = COUNTER.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "kaze_m7_test_{}_{}_{}",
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

fn compile_to(dir: &TempDir, src: &str) -> PathBuf {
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
    bin_path
}

fn compile_and_run_with(
    name: &str,
    src: &str,
    cli_args: &[&str],
    envs: &[(&str, &str)],
    stdin_data: Option<&str>,
) -> RunResult {
    let dir = TempDir::new(name);
    let bin_path = compile_to(&dir, src);

    let mut cmd = Command::new(&bin_path);
    cmd.args(cli_args);
    for (k, v) in envs {
        cmd.env(k, v);
    }
    cmd.stdout(Stdio::piped()).stderr(Stdio::piped());
    if stdin_data.is_some() {
        cmd.stdin(Stdio::piped());
    }

    let mut child = cmd.spawn().expect("failed to spawn compiled binary");
    if let Some(input) = stdin_data {
        child
            .stdin
            .as_mut()
            .expect("stdin pipe")
            .write_all(input.as_bytes())
            .expect("write stdin");
    }
    let output = child.wait_with_output().expect("wait compiled binary");

    RunResult {
        exit_code: output
            .status
            .code()
            .expect("compiled binary terminated by signal"),
        stdout: String::from_utf8_lossy(&output.stdout).into_owned(),
        stderr: String::from_utf8_lossy(&output.stderr).into_owned(),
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
fn m7_args_from_main_and_helper() {
    let res = compile_and_run_with(
        "args",
        r#"
show_args() {
    a = args()
    print(len(a))
    print(a[1])
    print(a[2])
}

main() {
    show_args()
}
"#,
        &["hello", "42"],
        &[],
        None,
    );
    assert_eq!(res.stdout, "3\nhello\n42\n");
    assert_eq!(res.exit_code, 0);
}

#[test]
fn m7_env_existing_and_missing() {
    let res = compile_and_run_with(
        "env",
        r#"
main() {
    print(env("KAZE_TEST_VAR"))
    print(env("KAZE_NONEXISTENT_VAR_99999") == "")
}
"#,
        &[],
        &[("KAZE_TEST_VAR", "arch_linux")],
        None,
    );
    assert_eq!(res.stdout, "arch_linux\ntrue\n");
    assert_eq!(res.exit_code, 0);
}

#[test]
fn m7_exit_from_helper_function() {
    let res = compile_and_run_with(
        "exit",
        r#"
bail() {
    print("before")
    exit(42)
    print("after_bail")
}

main() {
    bail()
    print("after_main")
}
"#,
        &[],
        &[],
        None,
    );
    assert_eq!(res.stdout, "before\n");
    assert_eq!(res.exit_code, 42);
}

#[test]
fn m7_file_read_write_and_exists() {
    let dir = TempDir::new("file_io");
    let target = dir.path().join("sample.txt");
    let target_str = target.to_string_lossy().into_owned();
    let bin = compile_to(
        &dir,
        r#"
main() {
    p = args()[1]
    print(file_exists(p))
    write_file(p, "こんにちは Kaze\n2行目")
    print(file_exists(p))
    print(read_file(p))
    write_file(p, "overwritten")
    print(read_file(p))
}
"#,
    );
    let out = Command::new(&bin)
        .arg(&target_str)
        .output()
        .expect("run bin");
    assert_eq!(out.status.code(), Some(0));
    assert_eq!(
        String::from_utf8_lossy(&out.stdout),
        "false\ntrue\nこんにちは Kaze\n2行目\noverwritten\n"
    );
}

#[test]
fn m7_read_lines_variants() {
    let dir = TempDir::new("read_lines");
    let f1 = dir.path().join("lines.txt");
    let f2 = dir.path().join("empty.txt");
    fs::write(&f1, "alpha\r\nbeta\ngamma").expect("write f1");
    fs::write(&f2, "").expect("write f2");

    let bin = compile_to(
        &dir,
        r#"
main() {
    ls = read_lines(args()[1])
    print(len(ls))
    for line in ls {
        print("[" + line + "]")
    }
    empty = read_lines(args()[2])
    print(len(empty))
}
"#,
    );
    let out = Command::new(&bin)
        .arg(f1.to_string_lossy().as_ref())
        .arg(f2.to_string_lossy().as_ref())
        .output()
        .expect("run bin");
    assert_eq!(out.status.code(), Some(0));
    assert_eq!(
        String::from_utf8_lossy(&out.stdout),
        "3\n[alpha]\n[beta]\n[gamma]\n0\n"
    );
}

#[test]
fn m7_read_stdin_pipe() {
    let res = compile_and_run_with(
        "stdin",
        r#"
main() {
    data = read_stdin()
    print(trim(data))
    print(len(split(trim(data), "\n")))
}
"#,
        &[],
        &[],
        Some("line1\nline2\nline3\n"),
    );
    assert_eq!(res.stdout, "line1\nline2\nline3\n3\n");
    assert_eq!(res.exit_code, 0);
}

#[test]
fn m7_eprint_writes_to_stderr() {
    let res = compile_and_run_with(
        "eprint",
        r#"
main() {
    print("out")
    eprint("err_msg")
    eprint(123)
    eprint(true)
}
"#,
        &[],
        &[],
        None,
    );
    assert_eq!(res.stdout, "out\n");
    assert_eq!(res.stderr, "err_msg\n123\ntrue\n");
    assert_eq!(res.exit_code, 0);
}

#[test]
fn m7_exec_and_trim() {
    let res = compile_and_run_with(
        "exec_ok",
        r#"
main() {
    out = exec("printf '  kaze-ok  \n'")
    print(trim(out))
}
"#,
        &[],
        &[],
        None,
    );
    assert_eq!(res.stdout, "kaze-ok\n");
    assert_eq!(res.exit_code, 0);
}

#[test]
fn m7_exec_code_zero_and_nonzero() {
    let res = compile_and_run_with(
        "exec_code",
        r#"
main() {
    print(exec_code("true"))
    print(exec_code("exit 7"))
}
"#,
        &[],
        &[],
        None,
    );
    assert_eq!(res.stdout, "0\n7\n");
    assert_eq!(res.exit_code, 0);
}

#[test]
fn m7_string_utilities_and_to_int() {
    let res = compile_and_run_with(
        "str_utils",
        r#"
main() {
    print("[" + trim(" \t hello \r\n ") + "]")
    print(starts_with("kaze-lang", "kaze"))
    print(starts_with("kaze-lang", "rust"))
    print(ends_with("main.kz", ".kz"))
    print(ends_with("main.kz", ".rs"))
    print(replace("a-b-c", "-", "::"))
    print(replace("hello", "", "x"))
    print(to_int(" 42 ") + to_int("-12"))
}
"#,
        &[],
        &[],
        None,
    );
    assert_eq!(
        res.stdout,
        "[hello]\ntrue\nfalse\ntrue\nfalse\na::b::c\nhello\n30\n"
    );
    assert_eq!(res.exit_code, 0);
}

#[test]
fn m7_practical_todo_filter_cli() {
    let dir = TempDir::new("todo_cli");
    let input_path = dir.path().join("notes.txt");
    let output_path = dir.path().join("todos.txt");
    fs::write(
        &input_path,
        "memo: nothing\nTODO: buy milk\nrandom line\nTODO: write kaze\n",
    )
    .expect("write input");

    let bin = compile_to(
        &dir,
        r#"
main() {
    a = args()
    if len(a) < 3 {
        eprint("usage: tool <in> <out>")
        exit(2)
    }
    out = ""
    count = 0
    for line in read_lines(a[1]) {
        if starts_with(line, "TODO:") {
            cleaned = trim(replace(line, "TODO:", "-"))
            out = out + cleaned + "\n"
            count = count + 1
        }
    }
    write_file(a[2], out)
    print(count)
}
"#,
    );
    let run = Command::new(&bin)
        .arg(input_path.to_string_lossy().as_ref())
        .arg(output_path.to_string_lossy().as_ref())
        .output()
        .expect("run cli");
    assert_eq!(run.status.code(), Some(0));
    assert_eq!(String::from_utf8_lossy(&run.stdout), "2\n");
    assert_eq!(
        fs::read_to_string(&output_path).expect("read output"),
        "- buy milk\n- write kaze\n"
    );
}

#[test]
fn m7_runtime_errors_file_exec_to_int() {
    let missing_file = compile_and_run_with(
        "rt_no_file",
        "main() {\n    print(read_file(\"/tmp/kaze_definitely_missing_99999.txt\"))\n}\n",
        &[],
        &[],
        None,
    );
    assert_ne!(missing_file.exit_code, 0);
    assert!(!missing_file.stderr.trim().is_empty());

    let bad_exec = compile_and_run_with(
        "rt_bad_exec",
        "main() {\n    print(exec(\"exit 3\"))\n}\n",
        &[],
        &[],
        None,
    );
    assert_ne!(bad_exec.exit_code, 0);
    assert!(!bad_exec.stderr.trim().is_empty());

    let bad_int = compile_and_run_with(
        "rt_bad_int",
        "main() {\n    print(to_int(\"not_a_number\"))\n}\n",
        &[],
        &[],
        None,
    );
    assert_ne!(bad_int.exit_code, 0);
    assert!(!bad_int.stderr.trim().is_empty());
}

#[test]
fn m7_err_zero_arg_and_io_builtin_types() {
    assert_compile_error("err_args_1", "main() {\n    a = args(1)\n}\n");
    assert_compile_error("err_stdin_1", "main() {\n    s = read_stdin(1)\n}\n");
    assert_compile_error("err_env_int", "main() {\n    s = env(1)\n}\n");
    assert_compile_error("err_read_int", "main() {\n    s = read_file(1)\n}\n");
    assert_compile_error("err_exists_int", "main() {\n    b = file_exists(1)\n}\n");
    assert_compile_error("err_exec_int", "main() {\n    s = exec(1)\n}\n");
}

#[test]
fn m7_err_write_exit_eprint_types() {
    assert_compile_error(
        "err_write_type",
        "main() {\n    write_file(1, \"a\")\n}\n",
    );
    assert_compile_error("err_exit_str", "main() {\n    exit(\"0\")\n}\n");
    assert_compile_error(
        "err_eprint_void",
        "noop() {\n    return\n}\nmain() {\n    eprint(noop())\n}\n",
    );
}

#[test]
fn m7_err_string_util_types() {
    assert_compile_error("err_trim_int", "main() {\n    s = trim(1)\n}\n");
    assert_compile_error(
        "err_starts_int",
        "main() {\n    b = starts_with(\"a\", 1)\n}\n",
    );
    assert_compile_error(
        "err_replace_arity",
        "main() {\n    s = replace(\"a\", \"b\")\n}\n",
    );
    assert_compile_error("err_to_int_int", "main() {\n    n = to_int(1)\n}\n");
}

#[test]
fn m7_err_reserved_builtin_names() {
    assert_compile_error("err_kw_args", "main() {\n    args = 1\n}\n");
    assert_compile_error("err_kw_exec", "main() {\n    exec = 1\n}\n");
    assert_compile_error("err_kw_read_file", "main() {\n    read_file = 1\n}\n");
    assert_compile_error("err_kw_exit", "main() {\n    exit = 1\n}\n");
}
