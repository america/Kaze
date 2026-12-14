use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::OnceLock;

static COUNTER: AtomicUsize = AtomicUsize::new(0);
static STAGE1_BIN: OnceLock<PathBuf> = OnceLock::new();

struct TempDir {
    path: PathBuf,
}

impl TempDir {
    fn new(prefix: &str) -> Self {
        let id = COUNTER.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "kaze_m9b_test_{}_{}_{}",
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
            let out_bin = std::env::temp_dir().join(format!(
                "kaze_m9b_stage1_{}",
                std::process::id()
            ));
            let compile = Command::new(kaze_stage0())
                .arg(&entry)
                .arg("-o")
                .arg(&out_bin)
                .output()
                .expect("failed to execute stage0 kaze");
            assert!(
                compile.status.success(),
                "stage0 failed to compile selfhost/main.kz\nstdout:\n{}\nstderr:\n{}",
                String::from_utf8_lossy(&compile.stdout),
                String::from_utf8_lossy(&compile.stderr),
            );
            out_bin
        })
        .as_path()
}

struct RunResult {
    exit_code: i32,
    stdout: String,
    stderr: String,
}

fn stage1_compile_and_run_files(
    name: &str,
    files: &[(&str, &str)],
    main_file: &str,
    cli_args: &[&str],
    envs: &[(&str, &str)],
) -> RunResult {
    let dir = TempDir::new(name);
    for (rel, content) in files {
        let full = dir.path().join(rel);
        if let Some(parent) = full.parent() {
            fs::create_dir_all(parent).expect("mkdir parent");
        }
        fs::write(&full, content).expect("write source");
    }
    let src_path = dir.path().join(main_file);
    let bin_path = dir.path().join("out_bin");

    let compile = Command::new(build_stage1())
        .env("KAZE_RUNTIME_C", runtime_c_path())
        .arg(&src_path)
        .arg("-o")
        .arg(&bin_path)
        .output()
        .expect("failed to execute stage1");
    assert!(
        compile.status.success(),
        "stage1 compile failed (status={:?})\nstdout:\n{}\nstderr:\n{}",
        compile.status.code(),
        String::from_utf8_lossy(&compile.stdout),
        String::from_utf8_lossy(&compile.stderr),
    );

    let mut cmd = Command::new(&bin_path);
    cmd.args(cli_args);
    for (k, v) in envs {
        cmd.env(k, v);
    }
    let run = cmd.output().expect("failed to run stage1-compiled binary");
    RunResult {
        exit_code: run.status.code().expect("terminated by signal"),
        stdout: String::from_utf8_lossy(&run.stdout).into_owned(),
        stderr: String::from_utf8_lossy(&run.stderr).into_owned(),
    }
}

fn stage1_compile_and_run(name: &str, src: &str) -> RunResult {
    stage1_compile_and_run_files(name, &[("test.kz", src)], "test.kz", &[], &[])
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
fn m9b_stage1_arithmetic_and_comments() {
    let res = stage1_compile_and_run(
        "arith",
        r#"
// arithmetic test
main() {
    print(2 + 3 * 4)
    print((
        10 + 5
    ) % 4)
    print(-7 / 2)
    print(-7 % 2)
    return 10000000000 / 1000000000
}
"#,
    );
    assert_eq!(res.stdout, "14\n3\n-3\n-1\n");
    assert_eq!(res.exit_code, 10);
}

#[test]
fn m9b_stage1_vars_logic_and_control_flow() {
    let res = stage1_compile_and_run(
        "ctrl",
        r#"
side(tag: str) bool {
    print(tag)
    return true
}

main() {
    x = 10
    if true {
        x: int = 99
        print(x)
    }
    print(x)
    a = false and side("no_and")
    b = true or side("no_or")
    print(a)
    print(b)

    sum = 0
    i = 1
    while i <= 5 {
        sum = sum + i
        i = i + 1
    }
    if sum == 15 {
        print("ok")
    } else {
        print("ng")
    }
}
"#,
    );
    assert_eq!(res.stdout, "99\n10\nfalse\ntrue\nok\n");
    assert_eq!(res.exit_code, 0);
}

#[test]
fn m9b_stage1_functions_recursion_and_alignment() {
    let res = stage1_compile_and_run(
        "funcs",
        r#"
main() {
    print(weighted(1, 2, 3, 4, 5, 6))
    print(fact(5))
    print(is_even(6))
    print(is_odd(6))
    r = 1 + show(10) + show(20)
    print(r)
}

weighted(a: int, b: int, c: int, d: int, e: int, f: int) int {
    return a * 1 + b * 2 + c * 3 + d * 4 + e * 5 + f * 6
}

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

show(v: int) int {
    print(v)
    return v
}
"#,
    );
    assert_eq!(res.stdout, "91\n120\ntrue\nfalse\n10\n20\n31\n");
    assert_eq!(res.exit_code, 0);
}

#[test]
fn m9b_stage1_strings_and_builtins() {
    let res = stage1_compile_and_run(
        "strings",
        r#"
main() {
    s = "  kaze-lang  "
    t = trim(s)
    print(t)
    print(len(t))
    print(contains(t, "kaze"))
    print(starts_with(t, "kaze"))
    print(ends_with(t, "lang"))
    print(replace(t, "-", "_"))
    print(char_at(t, 0) + substr(t, 1, 3))
    print("sum=" + to_str(to_int("40") + 2))
    print("a\"b\\c")
}
"#,
    );
    assert_eq!(
        res.stdout,
        "kaze-lang\n9\ntrue\ntrue\ntrue\nkaze_lang\nkaze\nsum=42\na\"b\\c\n"
    );
    assert_eq!(res.exit_code, 0);
}

#[test]
fn m9b_stage1_collections_and_for_loops() {
    let res = stage1_compile_and_run(
        "colls",
        r#"
main() {
    xs: [int] = []
    for i in range(1, 10) {
        if i % 2 == 0 {
            continue
        }
        if i > 7 {
            break
        }
        push(xs, i)
    }
    print(len(xs))
    print(pop(xs))
    print(len(xs))

    m: map[str, int] = {}
    for w in split("a b a c a", " ") {
        if has(m, w) {
            m[w] = m[w] + 1
        } else {
            m[w] = 1
        }
    }
    for k in keys(m) {
        print(k + "=" + to_str(m[k]))
    }
}
"#,
    );
    assert_eq!(res.stdout, "4\n7\n3\na=3\nb=1\nc=1\n");
    assert_eq!(res.exit_code, 0);
}

#[test]
fn m9b_stage1_pack_use_and_json() {
    let res = stage1_compile_and_run_files(
        "pack_use_json",
        &[
            (
                "lib/item.kz",
                r#"
pack Item {
    name: str
    price: int
}

total(it: Item, qty: int) int {
    return it.price * qty
}
"#,
            ),
            (
                "main.kz",
                r#"
use "lib/item.kz"

main() {
    it = Item { name: "tea", price: 120 }
    it.price = 150
    print(it.name + ":" + to_str(total(it, 2)))

    m: map[str, str] = {}
    m["lang"] = "kaze"
    j = json_encode_map(m)
    print(json_has(j, "lang"))
    print(json_get(j, "lang"))
    arr = json_array("[\"x\", \"y\"]")
    print(arr[0] + arr[1])
}
"#,
            ),
        ],
        "main.kz",
        &[],
        &[],
    );
    assert_eq!(res.stdout, "tea:300\ntrue\nkaze\nxy\n");
    assert_eq!(res.exit_code, 0);
}

#[test]
fn m9b_stage1_cli_io_exec_and_emit_asm() {
    let dir = TempDir::new("cli_io");
    let data_file = dir.path().join("data.txt");
    let data_str = data_file.to_string_lossy().into_owned();
    let res = stage1_compile_and_run_files(
        "io_run",
        &[(
            "main.kz",
            r#"
main() {
    p = args()[1]
    print(env("KAZE_M9B_ENV"))
    write_file(p, "line1\nline2\n")
    print(file_exists(p))
    print(len(read_lines(p)))
    print(trim(exec("echo stage1-ok")))
    print(exec_code("exit 3"))
    eprint("err-line")
}
"#,
        )],
        "main.kz",
        &[&data_str],
        &[("KAZE_M9B_ENV", "hello_env")],
    );
    assert_eq!(res.stdout, "hello_env\ntrue\n2\nstage1-ok\n3\n");
    assert_eq!(res.stderr, "err-line\n");
    assert_eq!(res.exit_code, 0);

    let asm_dir = TempDir::new("emit_asm");
    let src = asm_dir.path().join("a.kz");
    fs::write(&src, "main() {\n    return 0\n}\n").expect("write a.kz");
    let out = Command::new(build_stage1())
        .current_dir(asm_dir.path())
        .arg(&src)
        .arg("--emit-asm")
        .output()
        .expect("run stage1 --emit-asm");
    assert!(out.status.success());
    let asm = String::from_utf8_lossy(&out.stdout);
    assert!(asm.contains(".intel_syntax noprefix"));
    assert!(asm.contains(".section .note.GNU-stack,\"\",@progbits"));
    assert!(!asm_dir.path().join("a.out").exists());
}

#[test]
fn m9b_stage1_sema_errors() {
    let cases = [
        ("type_err", "main() {\n    x = 1\n    x = \"a\"\n}\n"),
        ("undecl", "main() {\n    print(nope)\n}\n"),
        ("arity", "f(a: int) int {\n    return a\n}\nmain() {\n    f(1, 2)\n}\n"),
        ("break_out", "main() {\n    break\n}\n"),
        (
            "rec_pack",
            "pack N {\n    next: N\n}\nmain() {\n    print(1)\n}\n",
        ),
    ];
    for (name, code) in cases {
        let dir = TempDir::new(&format!("sema_err_{}", name));
        let src = dir.path().join("bad.kz");
        let bin = dir.path().join("bad_bin");
        fs::write(&src, code).expect("write bad.kz");
        let out = Command::new(build_stage1())
            .env("KAZE_RUNTIME_C", runtime_c_path())
            .arg(&src)
            .arg("-o")
            .arg(&bin)
            .output()
            .expect("run stage1");
        assert!(!out.status.success(), "expected sema error for {}", name);
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert!(
            has_location_prefix(&stderr, "bad.kz"),
            "expected 'bad.kz:line:col:' for {}, got:\n{}",
            name,
            stderr
        );
    }
}

#[test]
fn m9b_stage1_use_symlink_and_unreadable_error() {
    use std::os::unix::fs::{symlink, PermissionsExt};

    let dir = TempDir::new("use_symlink");
    let other_inside = dir.path().join("other").join("inside");
    fs::create_dir_all(&other_inside).expect("mkdir other/inside");
    fs::write(
        dir.path().join("other").join("target.kz"),
        "pick() int {\n    return 7\n}\n",
    )
    .expect("write other/target.kz");
    fs::write(
        dir.path().join("target.kz"),
        "pick() int {\n    return 8\n}\n",
    )
    .expect("write target.kz");
    symlink(&other_inside, dir.path().join("link")).expect("create symlink");
    let main_kz = dir.path().join("main.kz");
    fs::write(
        &main_kz,
        "use \"link/../target.kz\"\nmain() {\n    print(pick())\n}\n",
    )
    .expect("write main.kz");

    let bin_path = dir.path().join("out_bin");
    let compile = Command::new(build_stage1())
        .env("KAZE_RUNTIME_C", runtime_c_path())
        .arg(&main_kz)
        .arg("-o")
        .arg(&bin_path)
        .output()
        .expect("run stage1 symlink");
    assert!(
        compile.status.success(),
        "symlink use failed\nstderr:\n{}",
        String::from_utf8_lossy(&compile.stderr)
    );
    let run = Command::new(&bin_path).output().expect("run out_bin");
    assert_eq!(String::from_utf8_lossy(&run.stdout), "7\n");

    let unreadable_dir = TempDir::new("use_unreadable");
    let secret = unreadable_dir.path().join("secret.kz");
    fs::write(&secret, "f() int {\n    return 1\n}\n").expect("write secret.kz");
    fs::set_permissions(&secret, fs::Permissions::from_mode(0o000)).expect("chmod 000");
    let u_main = unreadable_dir.path().join("main.kz");
    fs::write(&u_main, "use \"secret.kz\"\nmain() {\n    print(1)\n}\n").expect("write main.kz");
    let u_bin = unreadable_dir.path().join("out_bin");
    let u_out = Command::new(build_stage1())
        .env("KAZE_RUNTIME_C", runtime_c_path())
        .arg(&u_main)
        .arg("-o")
        .arg(&u_bin)
        .output()
        .expect("run stage1 unreadable");
    let _ = fs::set_permissions(&secret, fs::Permissions::from_mode(0o644));
    assert!(!u_out.status.success());
    let stderr = String::from_utf8_lossy(&u_out.stderr);
    assert!(
        has_location_prefix(&stderr, "main.kz"),
        "expected 'main.kz:line:col:' for unreadable use, got:\n{}",
        stderr
    );
}
