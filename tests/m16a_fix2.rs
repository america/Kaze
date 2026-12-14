// M16a 追加修正 2（設計書 kaze.md §24.7）の受け入れテスト。
//
// `#if` の式の「結果の型（符号付きか符号なしか）」を、全部の演算子について gcc と比べる。
// 評価しない側（`?:` の選ばれない分岐、`&&` / `||` の短絡される右辺）でも、型は同じ規則で決まる。
// 期待値は手書きせず、同じ入力に対する `gcc -std=gnu11 -E -P` の出力と 1 式ずつ比べる。

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::OnceLock;

static STAGE1: OnceLock<PathBuf> = OnceLock::new();

fn build_stage1() -> &'static PathBuf {
    STAGE1.get_or_init(|| {
        let entry = Path::new(env!("CARGO_MANIFEST_DIR")).join("selfhost/main.kz");
        let stage1 = std::env::temp_dir().join(format!("kaze_m16a_fix2_stage1_{}", std::process::id()));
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

// 二項演算子の式を、符号付き・符号なしの組み合わせで全部作る。右辺は 0 にしない。
fn expressions() -> Vec<String> {
    let binary = [
        "*", "/", "%", "+", "-", "<<", ">>", "<", "<=", ">", ">=", "==", "!=", "&", "^", "|",
        "&&", "||",
    ];
    let operands = [("1", "1"), ("1U", "1"), ("1", "1U"), ("1U", "1U")];
    let mut list = Vec::new();
    for op in binary {
        for (left, right) in operands {
            list.push(format!("{left} {op} {right}"));
        }
    }
    for operand in ["1", "1U"] {
        for op in ["-", "+", "~", "!"] {
            list.push(format!("{op}{operand}"));
        }
    }
    for extra in [
        "defined(X)",
        "defined(X) + 0U",
        "defined X",
        "'a'",
        "1 ? 1U : 1",
        "0 ? 1U : 1",
        "1 ? 1 : 1",
        "(1U == 1U) + 0U",
        "(0U && 1) | 1U",
        "((1U < 2U) << 1)",
    ] {
        list.push(extra.to_string());
    }
    list
}

// 1 式につき 1 行の印（T<番号> / F<番号>）を出す入力を作り、gcc と食い違う行を集める。
fn assert_all_match(name: &str, conditions: &[String]) {
    let mut source = String::new();
    for (i, condition) in conditions.iter().enumerate() {
        source.push_str(&format!("#if {condition}\nT{i}\n#else\nF{i}\n#endif\n"));
    }
    let dir = std::env::temp_dir().join(format!("kaze_m16a_fix2_{}_{}", name, std::process::id()));
    fs::create_dir_all(&dir).expect("mkdir temp");
    let input = dir.join("t.c");
    fs::write(&input, &source).expect("write input");

    let ours = Command::new(build_stage1())
        .arg("--preprocess")
        .arg(&input)
        .output()
        .expect("run stage1 --preprocess");
    assert!(
        ours.status.success(),
        "preprocessor failed: {}{}",
        String::from_utf8_lossy(&ours.stdout),
        String::from_utf8_lossy(&ours.stderr)
    );
    let gcc = Command::new("gcc")
        .args(["-std=gnu11", "-E", "-P"])
        .arg(&input)
        .output()
        .expect("run gcc -E -P");
    assert!(
        gcc.status.success(),
        "gcc failed: {}",
        String::from_utf8_lossy(&gcc.stderr)
    );

    let ours_text = String::from_utf8_lossy(&ours.stdout).into_owned();
    let gcc_text = String::from_utf8_lossy(&gcc.stdout).into_owned();
    let ours_words: Vec<&str> = ours_text.split_whitespace().collect();
    let gcc_words: Vec<&str> = gcc_text.split_whitespace().collect();
    assert_eq!(gcc_words.len(), conditions.len(), "gcc output count");
    assert_eq!(ours_words.len(), conditions.len(), "preprocessor output count");
    let differences: Vec<String> = (0..conditions.len())
        .filter(|&i| ours_words[i] != gcc_words[i])
        .map(|i| {
            format!(
                "#if {} : kaze={} gcc={}",
                conditions[i], ours_words[i], gcc_words[i]
            )
        })
        .collect();
    assert!(
        differences.is_empty(),
        "{} of {} differ from gcc:\n{}",
        differences.len(),
        conditions.len(),
        differences.join("\n")
    );
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn m16a_fix2_result_type_in_unevaluated_operand() {
    let mut conditions = Vec::new();
    for e in expressions() {
        // 選ばれない分岐の型が、`?:` の結果の型を決める。
        conditions.push(format!("(1 ? -1 : ({e})) > 0"));
        conditions.push(format!("(0 ? ({e}) : -1) > 0"));
        // 短絡される右辺の中にあっても同じ。
        conditions.push(format!("(0 && ((1 ? -1 : ({e})) > 0)) == 0"));
        conditions.push(format!("(1 ? -1 : (0 && ({e}))) > 0"));
        conditions.push(format!("(1 ? -1 : (1 || ({e}))) > 0"));
    }
    // 評価しない側の 0 除算はエラーにしない。型は符号なしのまま。
    for e in ["1U / 0", "1U % 0", "1 / 0U", "1 / 0", "1 % 0"] {
        conditions.push(format!("(1 ? -1 : ({e})) > 0"));
        conditions.push(format!("(0 ? ({e}) : -1) > 0"));
    }
    assert_all_match("unevaluated", &conditions);
}

#[test]
fn m16a_fix2_result_type_in_evaluated_operand() {
    // 式の型が符号なしなら `(式) * 0 - 1` は大きな正の数、符号付きなら -1。
    let conditions: Vec<String> = expressions()
        .into_iter()
        .map(|e| format!("(({e}) * 0 - 1) > 0"))
        .collect();
    assert_all_match("evaluated", &conditions);
}
