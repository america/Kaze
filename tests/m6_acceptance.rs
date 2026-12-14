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
            "kaze_m6_test_{}_{}_{}",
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

fn compile_and_run_raw(name: &str, src: &str) -> RunResult {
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
        stderr: String::from_utf8_lossy(&run.stderr).into_owned(),
    }
}

fn compile_and_run(name: &str, src: &str) -> RunResult {
    compile_and_run_raw(name, src)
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
fn m6_list_literal_index_and_len() {
    let res = compile_and_run(
        "list_basic",
        r#"
main() {
    nums = [10, 20, 30]
    print(len(nums))
    print(nums[0])
    print(nums[2])
    nums[1] = 99
    print(nums[1])

    words = ["kaze", "lang"]
    print(words[0] + " " + words[1])
}
"#,
    );
    assert_eq!(res.stdout, "3\n10\n30\n99\nkaze lang\n");
    assert_eq!(res.exit_code, 0);
}

#[test]
fn m6_list_empty_push_pop_and_growth() {
    let res = compile_and_run(
        "list_push_pop",
        r#"
main() {
    xs: [int] = []
    print(len(xs))
    i = 0
    while i < 20 {
        push(xs, i * 2)
        i = i + 1
    }
    print(len(xs))
    print(xs[19])
    last = pop(xs)
    print(last)
    print(len(xs))
}
"#,
    );
    assert_eq!(res.stdout, "0\n20\n38\n38\n19\n");
    assert_eq!(res.exit_code, 0);
}

#[test]
fn m6_nested_list_and_pass_to_function() {
    let res = compile_and_run(
        "list_nested_fn",
        r#"
append_double(xs: [int], v: int) {
    push(xs, v * 2)
}

make_pair(a: int, b: int) [int] {
    return [a, b]
}

main() {
    grid = [[1, 2], [3, 4]]
    grid[0][1] = 20
    print(grid[0][1])
    print(grid[1][0])

    xs = make_pair(5, 6)
    append_double(xs, 7)
    print(len(xs))
    print(xs[2])
}
"#,
    );
    assert_eq!(res.stdout, "20\n3\n3\n14\n");
    assert_eq!(res.exit_code, 0);
}

#[test]
fn m6_split_strings() {
    let res = compile_and_run(
        "split",
        r#"
main() {
    parts = split("a,b,c", ",")
    print(len(parts))
    for p in parts {
        print(p)
    }

    single = split("hello", ",")
    print(len(single))
    print(single[0])
}
"#,
    );
    assert_eq!(res.stdout, "3\na\nb\nc\n1\nhello\n");
    assert_eq!(res.exit_code, 0);
}

#[test]
fn m6_map_literal_get_set_has_len() {
    let res = compile_and_run(
        "map_basic",
        r#"
main() {
    prices = {"apple": 100, "banana": 200}
    print(len(prices))
    print(prices["apple"])
    print(has(prices, "banana"))
    print(has(prices, "grape"))
    prices["apple"] = 150
    prices["grape"] = 300
    print(len(prices))
    print(prices["apple"])
    print(prices["grape"])
}
"#,
    );
    assert_eq!(res.stdout, "2\n100\ntrue\nfalse\n3\n150\n300\n");
    assert_eq!(res.exit_code, 0);
}

#[test]
fn m6_map_empty_and_keys_order() {
    let res = compile_and_run(
        "map_empty_keys",
        r#"
main() {
    m: map[str, str] = {}
    print(len(m))
    m["first"] = "one"
    m["second"] = "two"
    m["third"] = "three"
    for k in keys(m) {
        print(k + "=" + m[k])
    }
}
"#,
    );
    assert_eq!(res.stdout, "0\nfirst=one\nsecond=two\nthird=three\n");
    assert_eq!(res.exit_code, 0);
}

#[test]
fn m6_for_loop_basic_empty_and_nested() {
    let res = compile_and_run(
        "for_basic",
        r#"
main() {
    sum = 0
    for n in [1, 2, 3, 4] {
        sum = sum + n
    }
    print(sum)

    empty: [int] = []
    for x in empty {
        print(999)
    }

    total = 0
    for a in [1, 2] {
        for b in [10, 20, 30] {
            total = total + a * b
        }
    }
    print(total)
}
"#,
    );
    // (1+2)*(10+20+30) = 3 * 60 = 180
    assert_eq!(res.stdout, "10\n180\n");
    assert_eq!(res.exit_code, 0);
}

#[test]
fn m6_range_one_and_two_args() {
    let res = compile_and_run(
        "range",
        r#"
main() {
    for i in range(4) {
        print(i)
    }
    for j in range(3, 6) {
        print(j)
    }
    print(len(range(0)))
    print(len(range(5, 3)))
}
"#,
    );
    assert_eq!(res.stdout, "0\n1\n2\n3\n3\n4\n5\n0\n0\n");
    assert_eq!(res.exit_code, 0);
}

#[test]
fn m6_while_break_and_continue() {
    let res = compile_and_run(
        "while_bc",
        r#"
main() {
    i = 0
    while i < 10 {
        i = i + 1
        if i % 2 == 0 {
            continue
        }
        if i > 7 {
            break
        }
        print(i)
    }
}
"#,
    );
    assert_eq!(res.stdout, "1\n3\n5\n7\n");
    assert_eq!(res.exit_code, 0);
}

#[test]
fn m6_for_break_and_continue() {
    let res = compile_and_run(
        "for_bc",
        r#"
main() {
    for i in range(1, 10) {
        if i % 2 == 0 {
            continue
        }
        if i == 7 {
            break
        }
        print(i)
    }
}
"#,
    );
    assert_eq!(res.stdout, "1\n3\n5\n");
    assert_eq!(res.exit_code, 0);
}

#[test]
fn m6_multiline_literals_and_word_count() {
    let res = compile_and_run(
        "word_count",
        r#"
main() {
    words = [
        "go",
        "rust",
        "kaze",
    ]
    print(len(words))

    counts: map[str, int] = {}
    for w in split("a b a c a b", " ") {
        if has(counts, w) {
            counts[w] = counts[w] + 1
        } else {
            counts[w] = 1
        }
    }
    for k in keys(counts) {
        print(k + ":" + to_str(counts[k]))
    }
}
"#,
    );
    assert_eq!(res.stdout, "3\na:3\nb:2\nc:1\n");
    assert_eq!(res.exit_code, 0);
}

#[test]
fn m6_runtime_errors_oob_pop_missing_key() {
    let oob = compile_and_run_raw(
        "rt_oob",
        "main() {\n    xs = [1, 2]\n    print(xs[5])\n}\n",
    );
    assert_ne!(oob.exit_code, 0);
    assert!(!oob.stderr.trim().is_empty());

    let empty_pop = compile_and_run_raw(
        "rt_pop",
        "main() {\n    xs: [int] = []\n    print(pop(xs))\n}\n",
    );
    assert_ne!(empty_pop.exit_code, 0);
    assert!(!empty_pop.stderr.trim().is_empty());

    let missing_key = compile_and_run_raw(
        "rt_key",
        "main() {\n    m = {\"a\": 1}\n    print(m[\"nope\"])\n}\n",
    );
    assert_ne!(missing_key.exit_code, 0);
    assert!(!missing_key.stderr.trim().is_empty());
}

#[test]
fn m6_err_break_continue_outside_loop() {
    assert_compile_error("err_break", "main() {\n    break\n}\n");
    assert_compile_error("err_continue", "main() {\n    continue\n}\n");
}

#[test]
fn m6_err_untyped_empty_list_or_map() {
    assert_compile_error("err_empty_list", "main() {\n    xs = []\n}\n");
    assert_compile_error("err_empty_map", "main() {\n    m = {}\n}\n");
}

#[test]
fn m6_err_heterogeneous_list_or_map_and_non_str_key() {
    assert_compile_error("err_mix_list", "main() {\n    xs = [1, \"a\"]\n}\n");
    assert_compile_error(
        "err_mix_map",
        "main() {\n    m = {\"a\": 1, \"b\": \"x\"}\n}\n",
    );
    assert_compile_error("err_int_key", "main() {\n    m = {1: 2}\n}\n");
}

#[test]
fn m6_err_index_type_mismatch() {
    assert_compile_error(
        "err_list_str_idx",
        "main() {\n    xs = [1, 2]\n    print(xs[\"0\"])\n}\n",
    );
    assert_compile_error(
        "err_map_int_idx",
        "main() {\n    m = {\"a\": 1}\n    print(m[0])\n}\n",
    );
    assert_compile_error(
        "err_int_index",
        "main() {\n    x = 10\n    print(x[0])\n}\n",
    );
}

#[test]
fn m6_err_builtin_type_mismatch() {
    assert_compile_error(
        "err_push_type",
        "main() {\n    xs = [1, 2]\n    push(xs, \"a\")\n}\n",
    );
    assert_compile_error(
        "err_has_non_map",
        "main() {\n    print(has([1, 2], \"a\"))\n}\n",
    );
    assert_compile_error(
        "err_split_int",
        "main() {\n    print(len(split(123, \",\")))\n}\n",
    );
    assert_compile_error(
        "err_range_str",
        "main() {\n    print(len(range(\"5\")))\n}\n",
    );
}

#[test]
fn m6_err_for_non_list() {
    assert_compile_error(
        "err_for_int",
        "main() {\n    for x in 123 {\n        print(x)\n    }\n}\n",
    );
}
