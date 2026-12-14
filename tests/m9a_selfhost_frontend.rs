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
            "kaze_m9a_test_{}_{}_{}",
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

fn build_stage1() -> &'static Path {
    STAGE1_BIN
        .get_or_init(|| {
            let entry = selfhost_main();
            assert!(
                entry.exists(),
                "selfhost/main.kz does not exist at {}",
                entry.display()
            );
            let out_bin = std::env::temp_dir().join(format!(
                "kaze_m9a_stage1_{}",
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
                "stage0 failed to compile selfhost/main.kz (status={:?})\nstdout:\n{}\nstderr:\n{}",
                compile.status.code(),
                String::from_utf8_lossy(&compile.stdout),
                String::from_utf8_lossy(&compile.stderr),
            );
            out_bin
        })
        .as_path()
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
fn m9a_stage0_compiles_selfhost_frontend() {
    let bin = build_stage1();
    assert!(bin.exists(), "stage1 binary was not created");
}

#[test]
fn m9a_dump_tokens_covers_v2_syntax() {
    let bin = build_stage1();
    let dir = TempDir::new("tokens");
    let src = dir.path().join("sample.kz");
    fs::write(
        &src,
        r#"// comment
pack Item { name: str, price: int }
main() {
    x = (
        10 + 20
    ) % 7
    s = "hi\n\"kaze\""
    if x <= 5 and not (x != 0) {
        print(s)
    }
}
"#,
    )
    .expect("write sample");

    let out = Command::new(bin)
        .arg(&src)
        .arg("--dump-tokens")
        .output()
        .expect("run stage1 --dump-tokens");
    assert!(
        out.status.success(),
        "--dump-tokens failed\nstderr:\n{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(stdout.contains("pack"), "missing pack token:\n{}", stdout);
    assert!(stdout.contains("Item"), "missing Item token:\n{}", stdout);
    assert!(stdout.contains("main"), "missing main token:\n{}", stdout);
    assert!(stdout.contains("10"), "missing 10 token:\n{}", stdout);
    assert!(stdout.contains("<="), "missing <= token:\n{}", stdout);
    assert!(stdout.contains("and"), "missing and token:\n{}", stdout);
    assert!(stdout.contains("not"), "missing not token:\n{}", stdout);
    assert!(stdout.contains("!="), "missing != token:\n{}", stdout);
    assert!(stdout.contains("EOF"), "missing EOF token:\n{}", stdout);
}

#[test]
fn m9a_dump_ast_full_language_constructs() {
    let bin = build_stage1();
    let dir = TempDir::new("ast_full");
    let src = dir.path().join("full.kz");
    fs::write(
        &src,
        r#"
pack Item {
    name: str
    price: int
}

pack Box { items: [Item], meta: map[str, int] }

calc(a: int, b: str, c: bool) int {
    xs: [int] = [1, 2, 3]
    m: map[str, int] = {"k": a}
    it = Item { name: b, price: m["k"] }
    it.price = it.price + xs[0]
    for x in xs {
        if x == 2 {
            continue
        } else if x == 3 {
            break
        }
    }
    while c and not false {
        break
    }
    return it.price
}

main() {
    print(calc(10, "tea", true))
}
"#,
    )
    .expect("write full.kz");

    let out = Command::new(bin)
        .arg(&src)
        .arg("--dump-ast")
        .output()
        .expect("run stage1 --dump-ast");
    assert!(
        out.status.success(),
        "--dump-ast failed\nstderr:\n{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(
        stdout.contains("pack Item") && stdout.contains("name:str") && stdout.contains("price:int"),
        "missing pack Item summary:\n{}",
        stdout
    );
    assert!(
        stdout.contains("pack Box"),
        "missing pack Box summary:\n{}",
        stdout
    );
    assert!(
        stdout.contains("fn calc(") && stdout.contains("int"),
        "missing fn calc summary:\n{}",
        stdout
    );
    assert!(
        stdout.contains("fn main("),
        "missing fn main summary:\n{}",
        stdout
    );
}

#[test]
fn m9a_dump_ast_use_transitive_and_diamond() {
    let bin = build_stage1();
    let dir = TempDir::new("use_ast");
    fs::create_dir_all(dir.path().join("sub")).expect("mkdir sub");
    fs::write(
        dir.path().join("sub/common.kz"),
        "pack Common { id: int }\nbase() int {\n    return 1\n}\n",
    )
    .expect("write common");
    fs::write(
        dir.path().join("a.kz"),
        "use \"sub/common.kz\"\nfa() int {\n    return base()\n}\n",
    )
    .expect("write a");
    fs::write(
        dir.path().join("b.kz"),
        "use \"sub/common.kz\"\nfb() int {\n    return base()\n}\n",
    )
    .expect("write b");
    let main_kz = dir.path().join("main.kz");
    fs::write(
        &main_kz,
        "use \"a.kz\"\nuse \"b.kz\"\nmain() {\n    print(fa() + fb())\n}\n",
    )
    .expect("write main");

    let out = Command::new(bin)
        .arg(&main_kz)
        .arg("--dump-ast")
        .output()
        .expect("run stage1 --dump-ast");
    assert!(
        out.status.success(),
        "--dump-ast with use failed\nstderr:\n{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert_eq!(
        stdout.matches("pack Common").count(),
        1,
        "diamond use must deduplicate Common:\n{}",
        stdout
    );
    assert_eq!(
        stdout.matches("fn base(").count(),
        1,
        "diamond use must deduplicate base:\n{}",
        stdout
    );
    assert!(stdout.contains("fn fa("), "missing fa:\n{}", stdout);
    assert!(stdout.contains("fn fb("), "missing fb:\n{}", stdout);
    assert!(stdout.contains("fn main("), "missing main:\n{}", stdout);
}

#[test]
fn m9a_self_parse_selfhost_compiler() {
    let bin = build_stage1();
    let entry = selfhost_main();

    let out = Command::new(bin)
        .arg(&entry)
        .arg("--dump-ast")
        .output()
        .expect("run stage1 on selfhost/main.kz");
    assert!(
        out.status.success(),
        "selfhost failed to parse itself\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(
        stdout.contains("fn main("),
        "self-parse output missing fn main:\n{}",
        stdout
    );
    assert!(
        stdout.contains("pack "),
        "self-parse output missing pack definitions:\n{}",
        stdout
    );
}

#[test]
fn m9a_err_lexer_errors() {
    let bin = build_stage1();
    let cases = [
        ("semi", "main() {\n    x = 1;\n}\n"),
        ("unterm", "main() {\n    s = \"abc\n}\n"),
        ("bang", "main() {\n    b = !true\n}\n"),
    ];
    for (name, code) in cases {
        let dir = TempDir::new(&format!("lex_err_{}", name));
        let src = dir.path().join("bad.kz");
        fs::write(&src, code).expect("write bad.kz");
        let out = Command::new(bin)
            .arg(&src)
            .arg("--dump-tokens")
            .output()
            .expect("run stage1");
        assert!(!out.status.success(), "expected lex error for {}", name);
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
fn m9a_err_parser_and_missing_use() {
    let bin = build_stage1();
    let cases = [
        ("empty_fn", "main() {}\n"),
        ("same_line", "main() {\n    x = 1 y = 2\n}\n"),
        ("missing_rparen", "main() {\n    print(1 + 2\n}\n"),
        ("missing_use", "use \"no_such_file.kz\"\nmain() {\n    print(1)\n}\n"),
    ];
    for (name, code) in cases {
        let dir = TempDir::new(&format!("parse_err_{}", name));
        let src = dir.path().join("bad.kz");
        fs::write(&src, code).expect("write bad.kz");
        let out = Command::new(bin)
            .arg(&src)
            .arg("--dump-ast")
            .output()
            .expect("run stage1");
        assert!(!out.status.success(), "expected parse error for {}", name);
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
fn m9a_err_cli_args_and_missing_file() {
    let bin = build_stage1();
    let no_args = Command::new(bin).output().expect("run stage1 no args");
    assert!(!no_args.status.success());
    assert!(!String::from_utf8_lossy(&no_args.stderr).trim().is_empty());

    let missing = Command::new(bin)
        .arg("/tmp/kaze_m9a_nonexistent_99999.kz")
        .arg("--dump-ast")
        .output()
        .expect("run stage1 missing file");
    assert!(!missing.status.success());
    assert!(!String::from_utf8_lossy(&missing.stderr).trim().is_empty());
}

#[test]
fn m9a_postfix_assignment_targets_valid_and_invalid() {
    let bin = build_stage1();
    let dir = TempDir::new("assign_targets");
    let ok_src = dir.path().join("ok.kz");
    fs::write(
        &ok_src,
        r#"
pack Item { x: int }
make() Item {
    return Item { x: 1 }
}
make_list() [int] {
    return [1, 2, 3]
}
main() {
    make().x = 2
    make_list()[0] = 5
    xs = [1, 2, 3]
    (xs)[0] = 5
    Item { x: 1 }.x = 2
}
"#,
    )
    .expect("write ok.kz");
    let ok_out = Command::new(bin)
        .arg(&ok_src)
        .arg("--dump-ast")
        .output()
        .expect("run stage1 ok.kz");
    assert!(
        ok_out.status.success(),
        "valid postfix assignments must parse\nstderr:\n{}",
        String::from_utf8_lossy(&ok_out.stderr)
    );

    let bad_cases = [
        ("lit", "main() {\n    1 = 2\n}\n"),
        ("call", "foo() int {\n    return 1\n}\nmain() {\n    foo() = 2\n}\n"),
        ("binop", "main() {\n    x = 1\n    x + 1 = 2\n}\n"),
    ];
    for (name, code) in bad_cases {
        let bad_src = dir.path().join(format!("bad_{}.kz", name));
        fs::write(&bad_src, code).expect("write bad");
        let out = Command::new(bin)
            .arg(&bad_src)
            .arg("--dump-ast")
            .output()
            .expect("run stage1 bad");
        assert!(
            !out.status.success(),
            "invalid assignment '{}' must fail",
            name
        );
    }
}
