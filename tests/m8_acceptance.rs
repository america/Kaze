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
            "kaze_m8_test_{}_{}_{}",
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

fn compile_and_run_files(name: &str, files: &[(&str, &str)], main_file: &str) -> RunResult {
    let dir = TempDir::new(name);
    for (rel, content) in files {
        let full = dir.path().join(rel);
        if let Some(parent) = full.parent() {
            fs::create_dir_all(parent).expect("create parent dir");
        }
        fs::write(&full, content).expect("write source file");
    }
    let src_path = dir.path().join(main_file);
    let bin_path = dir.path().join("test_bin");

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
    compile_and_run_files(name, &[("test.kz", src)], "test.kz")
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
fn m8_pack_basic_create_read_mutate() {
    let res = compile_and_run(
        "pack_basic",
        r#"
pack Item {
    name: str
    price: int
}

main() {
    a = Item { price: 120, name: "apple" }
    print(a.name)
    print(a.price)
    a.price = 150
    print(a.price)
}
"#,
    );
    assert_eq!(res.stdout, "apple\n120\n150\n");
    assert_eq!(res.exit_code, 0);
}

#[test]
fn m8_pack_nested_access_and_mutate() {
    let res = compile_and_run(
        "pack_nested",
        r#"
pack Item {
    name: str
    price: int
}

pack Order {
    item: Item
    qty: int
}

main() {
    o = Order { item: Item { name: "tea", price: 100 }, qty: 3 }
    print(o.item.name)
    print(o.item.price * o.qty)
    o.item.price = 110
    print(o.item.price * o.qty)
}
"#,
    );
    assert_eq!(res.stdout, "tea\n300\n330\n");
    assert_eq!(res.exit_code, 0);
}

#[test]
fn m8_pack_in_functions_lists_and_maps() {
    let res = compile_and_run(
        "pack_colls",
        r#"
pack User {
    name: str
    score: int
}

boost(u: User, delta: int) {
    u.score = u.score + delta
}

make_user(name: str, score: int) User {
    return User { name: name, score: score }
}

main() {
    users = [make_user("alice", 10), make_user("bob", 20)]
    boost(users[0], 5)
    print(users[0].name + ":" + to_str(users[0].score))

    by_name: map[str, User] = {}
    for u in users {
        by_name[u.name] = u
    }
    by_name["bob"].score = 99
    print(users[1].score)
}
"#,
    );
    assert_eq!(res.stdout, "alice:15\n99\n");
    assert_eq!(res.exit_code, 0);
}

#[test]
fn m8_pack_inline_def_and_multiline_init() {
    let res = compile_and_run(
        "pack_syntax",
        r#"
pack Point { x: int, y: int }

main() {
    p = Point {
        x: 3,
        y: 4,
    }
    if p.x == 3 {
        print(p.x + p.y)
    }
}
"#,
    );
    assert_eq!(res.stdout, "7\n");
    assert_eq!(res.exit_code, 0);
}

#[test]
fn m8_use_multi_file_and_subdir() {
    let res = compile_and_run_files(
        "use_basic",
        &[
            (
                "lib/math.kz",
                r#"
pack Pair {
    a: int
    b: int
}

sum_pair(p: Pair) int {
    return p.a + p.b
}
"#,
            ),
            (
                "main.kz",
                r#"
use "lib/math.kz"

main() {
    p = Pair { a: 19, b: 23 }
    print(sum_pair(p))
}
"#,
            ),
        ],
        "main.kz",
    );
    assert_eq!(res.stdout, "42\n");
    assert_eq!(res.exit_code, 0);
}

#[test]
fn m8_use_transitive_and_diamond_dedup() {
    let res = compile_and_run_files(
        "use_diamond",
        &[
            (
                "common.kz",
                "base() int {\n    return 10\n}\n",
            ),
            (
                "a.kz",
                "use \"common.kz\"\nfrom_a() int {\n    return base() + 1\n}\n",
            ),
            (
                "b.kz",
                "use \"common.kz\"\nfrom_b() int {\n    return base() + 2\n}\n",
            ),
            (
                "main.kz",
                "use \"a.kz\"\nuse \"b.kz\"\nmain() {\n    print(from_a() + from_b())\n}\n",
            ),
        ],
        "main.kz",
    );
    assert_eq!(res.stdout, "23\n");
    assert_eq!(res.exit_code, 0);
}

#[test]
fn m8_json_get_and_has() {
    let res = compile_and_run(
        "json_get",
        r#"
main() {
    j = "{\"name\":\"kaze\",\"ver\":8,\"ok\":true,\"nested\":{\"msg\":\"hi\\\"there\"}}"
    print(json_has(j, "name"))
    print(json_has(j, "missing"))
    print(json_get(j, "name"))
    print(to_int(json_get(j, "ver")) + 1)
    print(json_get(j, "ok"))
    nested = json_get(j, "nested")
    print(json_get(nested, "msg"))
}
"#,
    );
    assert_eq!(res.stdout, "true\nfalse\nkaze\n9\ntrue\nhi\"there\n");
    assert_eq!(res.exit_code, 0);
}

#[test]
fn m8_json_array_parse() {
    let res = compile_and_run(
        "json_arr",
        r#"
main() {
    arr = json_array("[\"one\", 2, {\"k\":\"v\"}]")
    print(len(arr))
    print(arr[0])
    print(arr[1])
    print(json_get(arr[2], "k"))
}
"#,
    );
    assert_eq!(res.stdout, "3\none\n2\nv\n");
    assert_eq!(res.exit_code, 0);
}

#[test]
fn m8_json_encode_map_roundtrip() {
    let res = compile_and_run(
        "json_encode",
        r#"
main() {
    m: map[str, str] = {}
    m["lang"] = "kaze"
    m["quote"] = "a\"b\\c"
    encoded = json_encode_map(m)
    print(json_get(encoded, "lang"))
    print(json_get(encoded, "quote"))
}
"#,
    );
    assert_eq!(res.stdout, "kaze\na\"b\\c\n");
    assert_eq!(res.exit_code, 0);
}

#[test]
fn m8_char_at_and_substr() {
    let res = compile_and_run(
        "char_substr",
        r#"
main() {
    s = "kaze2026"
    print(char_at(s, 0))
    print(char_at(s, 3))
    print(substr(s, 0, 4))
    print(substr(s, 4, 4))
    print(substr(s, 4, 0) == "")
}
"#,
    );
    assert_eq!(res.stdout, "k\ne\nkaze\n2026\ntrue\n");
    assert_eq!(res.exit_code, 0);
}

#[test]
fn m8_runtime_errors_json_and_char_oob() {
    let bad_json = compile_and_run(
        "rt_bad_json",
        "main() {\n    print(json_get(\"not json\", \"a\"))\n}\n",
    );
    assert_ne!(bad_json.exit_code, 0);
    assert!(!bad_json.stderr.trim().is_empty());

    let missing_key = compile_and_run(
        "rt_json_key",
        "main() {\n    print(json_get(\"{\\\"a\\\":1}\", \"b\"))\n}\n",
    );
    assert_ne!(missing_key.exit_code, 0);
    assert!(!missing_key.stderr.trim().is_empty());

    let oob_char = compile_and_run(
        "rt_char_oob",
        "main() {\n    print(char_at(\"ab\", 5))\n}\n",
    );
    assert_ne!(oob_char.exit_code, 0);
    assert!(!oob_char.stderr.trim().is_empty());

    let oob_sub = compile_and_run(
        "rt_sub_oob",
        "main() {\n    print(substr(\"ab\", 1, 5))\n}\n",
    );
    assert_ne!(oob_sub.exit_code, 0);
    assert!(!oob_sub.stderr.trim().is_empty());
}

#[test]
fn m8_err_pack_init_mismatch() {
    assert_compile_error(
        "err_pack_missing_field",
        "pack P { a: int, b: int }\nmain() {\n    p = P { a: 1 }\n}\n",
    );
    assert_compile_error(
        "err_pack_extra_field",
        "pack P { a: int }\nmain() {\n    p = P { a: 1, b: 2 }\n}\n",
    );
    assert_compile_error(
        "err_pack_field_type",
        "pack P { a: int }\nmain() {\n    p = P { a: \"x\" }\n}\n",
    );
    assert_compile_error(
        "err_pack_unknown",
        "main() {\n    p = Nope { a: 1 }\n}\n",
    );
}

#[test]
fn m8_err_field_access_invalid() {
    assert_compile_error(
        "err_no_field",
        "pack P { a: int }\nmain() {\n    p = P { a: 1 }\n    print(p.b)\n}\n",
    );
    assert_compile_error(
        "err_non_pack_dot",
        "main() {\n    x = 1\n    print(x.a)\n}\n",
    );
}

#[test]
fn m8_err_duplicate_pack_or_field() {
    assert_compile_error(
        "err_dup_pack",
        "pack P { a: int }\npack P { b: int }\nmain() {\n    return 0\n}\n",
    );
    assert_compile_error(
        "err_dup_field",
        "pack P { a: int, a: str }\nmain() {\n    return 0\n}\n",
    );
}

#[test]
fn m8_err_use_missing_file() {
    assert_compile_error(
        "err_use_missing",
        "use \"does_not_exist.kz\"\nmain() {\n    return 0\n}\n",
    );
}

#[test]
fn m8_err_json_and_char_builtin_types() {
    assert_compile_error("err_jget", "main() {\n    s = json_get(1, \"a\")\n}\n");
    assert_compile_error("err_jarr", "main() {\n    a = json_array(1)\n}\n");
    assert_compile_error(
        "err_jenc",
        "main() {\n    m = {\"a\": 1}\n    s = json_encode_map(m)\n}\n",
    );
    assert_compile_error(
        "err_char_at",
        "main() {\n    s = char_at(\"ab\", \"0\")\n}\n",
    );
    assert_compile_error(
        "err_substr",
        "main() {\n    s = substr(\"ab\", 0)\n}\n",
    );
}

#[test]
fn m8_recursive_pack_direct_and_mutual_err_but_list_allowed() {
    assert_compile_error(
        "err_rec_pack_direct",
        "pack Node {\n    value: int\n    next: Node\n}\nmake(n: Node) Node {\n    return n\n}\nmain() {\n    print(1)\n}\n",
    );
    assert_compile_error(
        "err_rec_pack_mutual",
        "pack A {\n    b: B\n}\npack B {\n    a: A\n}\nmain() {\n    print(1)\n}\n",
    );

    let res = compile_and_run(
        "rec_pack_via_list",
        r#"
pack Tree {
    val: int
    children: [Tree]
}

main() {
    empty: [Tree] = []
    leaf = Tree { val: 7, children: empty }
    root = Tree { val: 1, children: [leaf] }
    print(root.val)
    print(root.children[0].val)
}
"#,
    );
    assert_eq!(res.stdout, "1\n7\n");
    assert_eq!(res.exit_code, 0);
}
