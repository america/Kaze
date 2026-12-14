// M16c（設計書 §23.4）: Kaze のプログラムから C ヘッダの型と定数を参照する
// 書き方の受け入れテスト。
//
// 新しい書き方（設計書「変える動作 1」）:
//
//   cinclude "wlr/util/box.h"        （トップレベルの指令。繰り返し可。use した
//                                      ファイルの中にも書ける。関数の中は書けない）
//
//   c_const("BTN_LEFT")               定数（#define のオブジェクトマクロ → enum）
//   c_sizeof("struct wlr_box")        sizeof(型名)
//   c_alignof("struct wlr_box")       __alignof__(型名)
//   c_offsetof("struct wlr_box", "width")           offsetof(型名, パス)
//   c_member_size("struct wlr_box", "width")       メンバーの型のバイト数
//
// いずれもコンパイル時に整数へ畳まれる（sema の前に Int リテラルへ置き換わる）。
// cinclude が 1 個でもあるときだけこの 5 つの名前が有効になる。cinclude が
// 無いプログラムでは 1 バイトも変わらない（設計書 D5）。Stage 1（selfhost）の
// 機能で、Stage 0（Rust 版）はこの書き方を位置付きエラーで拒否する（設計書 D6）。
//
// 受け入れ（テーマの指示どおり）: 新しい書き方を使った Kaze のプログラムを
// 実物のヘッダ（/usr/include 等）でビルドして実行し、結果が同じ内容の
// C プログラム（gcc -std=gnu11）と一致する。gcc は期待値を作るときだけ使う。
//
// 期待値は手書きしない。値の比較はすべて「同じ入力を gcc に与えて作った
// オラクル」との比較で行う。クエリの値の一覧（QUERIES）は (Kaze の式,
// 同じ値を計算させる C の式) の対で持つので、両側のプログラムはこの表から
// 機械的に作られ、手で書いた期待値を挟む余地が無い。実物のヘッダが無ければ
// テストは失敗する止まりで、ダミーのヘッダやダミーの値は作らない。
//
// テストが自分で作る入力は次の 3 形だけ（設計書「受け入れテスト」の冒頭）:
//   1. wayland-scanner が生成する xdg-shell-protocol.h（hibiki と同じ生成物）
//   2. エラー位置と解決順の確認だけに使う小さな入力（_Atomic 1 行、
//      ビットフィールド 1 行、空本体マクロ 1 行（#define EMPTY）、
//      -I の先勝ちを確かめる同名ヘッダ 2 個）。
//      いずれも期待値の供給源には使わない。
//   3. 実物 box.h の写し（.kz の隣を探索しないことの確認だけに使い、
//      解析も期待値の作成にも使わない）。
// 値の供給源として使うヘッダはすべて実物である。成功経路（テスト 1〜5、8、
// 10）に合成ヘッダは 1 個も無い。
//
// 解析できない構文や、見つからない型・メンバー・定数は、黙って通さず
// ファイル名と行番号の付いたエラーで止まる（標準出力は空、終了コード 1）。
// 値の評価に失敗したときの位置は Kaze ソースの呼び出し行（kaze-cparse: 接頭辞、
// 列番号無し）、引数の形の誤りは file:line:col、ヘッダ内部の解析エラーは
// ヘッダの行（設計書「変える動作 6」）。関数本体の中の cinclude は Kaze 側の
// 既存の構文エラー（expected statement）で止まる。
//
// メモリと所要時間の上限: `ulimit -v 2097152`（2 GB）と 30 秒（暫定）を
// m16c_fits_in_2gb_and_time_limit で確かめる（設計書 D12）。
//
// 工程 02 の点検（audit.md）への対応:
//   - 成功経路のダミーヘッダ good.h をやめて実物 <wlr/util/box.h> にした（1.1）。
//   - Stage 0 の拒否が設計書のメッセージ（expected '(' / call to undefined
//     function 'c_sizeof'）と終了コード 1・標準出力空まで検査する（1.2）。
//   - エラー系が終了コード 1・標準出力空・3 種類の位置形式を検査し、
//     cquery 由来のメッセージは本文全体を検査する（1.3）。
//   - テスト 2 の x も ptr_add + c_offsetof で書く（1.4）。
//   - use したファイルの中の cinclude、重複 cinclude、-I の探索順、.kz の
//     隣を探索しないこと、[n] 添字、struct 以外の型名（typedef・enum・union・
//     基本型・ポインタ・void *）、入れ子・無名昇格・union・typedef の
//     c_member_size、if/while の条件・グローバル初期化子・main 以外の関数・
//     比較、各クエリの引数検査、extern の予約、cinclude が無いときの
//     同名関数の自由、-D マクロの c_const、--pkg-config の -I 非転送、
//     --dump-tokens / --dump-ast の非干渉を確かめるテストを足した（2 章）。
//
// 工程 01 の指摘（利用者）への対応:
//   - m16c_queries_compose_in_expressions が SIGINT を参照するのに
//     cinclude "signal.h"（Kaze 側）と #include <signal.h>（C オラクル側）
//     の両方が抜けていたのを足した（指摘 1）。SIGINT は <signal.h> から
//     bits/signum-generic.h:48 で定義され、もとの 4 ヘッダ
//     （input-event-codes / time / wayland-server-core / box）のどれからも
//     届かない。
//   - m16c_errors の「c_const("WLR_USE_UNSTABLE") がエラーになる」は誤り
//     （指摘 2）。-D WLR_USE_UNSTABLE は値省略の -D で 1 と定義される
//     （cpp_add_define の value = "1"、selfhost/cpp.kz:871。M16a の受け入れ
//     tests/m16a_preprocess.rs:851-855 が同じ意味論を gcc との一致で固定
//     済み）。空本体のエラー検証はヘッダ内の #define EMPTY と -D EMPTY= の
//     2 ケースで書き直した。値省略の -D が 1 になることは
//     m16c_queries_compose_in_expressions が c_const("WLR_USE_UNSTABLE")
//     を gcc オラクルとの一致で固定する。
//
// 工程 02 の再点検（2 回目の audit.md）への対応:
//   - 型名として解析できない文字列と壊れたメンバーパス (a..b) は
//     「値の評価エラー」（kaze-cparse: 接頭辞、列番号無し）に統一した。
//     既存の cparse_type_name / cparse_spec は解釈できないとき cparse_err
//     を呼ぶ（selfhost/cparse.kz:1557,1595）なので、cquery_fail では
//     無い。設計書の cquery_eval のコメントをこの実装に合わせた（1.1）。
//   - 全テストの -D を _GNU_SOURCE 付きの 2 個（wlr_glue.c:4-5 の
//     #define _GNU_SOURCE と #define WLR_USE_UNSTABLE と同じ）に揃えた。
//     M16a/M16b の受け入れ入力もこの 2 行を写している
//     （tests/m16a_preprocess.rs:383-386、tests/m16b_layout.rs:310-314）。
//     M16d も -D WLR_USE_UNSTABLE -D _GNU_SOURCE を渡す（設計書「変える
//     動作 4」）ので、テストの条件を実際のビルド条件と一致させた（1.2）。
//   - 重複 cinclude に #pragma once 単独の実物 <graphite2/Types.h>
//     （/usr/include/graphite2/Types.h:3。ガードマクロは無い。typedef と
//     enum gr_encform を定義）を足した。既読表（st.once / st.included）の
//     確認が無いと 2 回目の展開が cparse の「redefinition of
//     'enum gr_encform'」に落ちるので、このヘッダで成功経路として観測
//     できる（1.3、2.6-19 の経路の直接の担保）。(B) の time.h と
//     wayland-server-core.h は通常のインクルードガードを持つ
//     （/usr/include/time.h:22-23、wayland-server-core.h:26-27）ので、
//     (B) はマクロ表の共有だけを観測する。
//   - テスト 1・4 のオラクルが常に前置する <stdio.h> と <stddef.h> を
//     Kaze 側の cinclude にも足し、両側のヘッダ一式を一致させた（1.4）。
//   - use 先と本体の両方に cinclude がある場合の順序を、両方を解決不能
//     にした失敗経路で観測した（use 先が先。2.1）。./x.h と x.h の書き方
//     の違いが path_normalize（字句正規化、selfhost/main.kz:40-67）で
//     同一視されることを (D) で観測した（2.7）。
//   - 予約名 5 個の全数（c_sizeof / c_alignof / c_offsetof /
//     c_member_size の関数・extern 定義）、cinclude より前に同名定義が
//     ある場合の定義位置、引数の個数（0 個・2 個・3 個）と非リテラルの
//     組み合わせ、空文字列の残りの組み合わせ、不完全型（c_alignof /
//     c_offsetof / c_member_size）、非構造体型・未知の型、壊れた
//     メンバーパス（invalid offsetof path）、関数形式マクロ（実物
//     signal.h:168 の sigmask）を m16c_errors に足した（2.2-2.5）。
//   - テスト 8 の時間上限を timeout 30 で強制し、コンパイルがハングして
//     もテストが必ず（exit 124 で）失敗するようにした（2.9）。
//   - --dump-ast が cinclude を読むが表示しないことを、実物 box.h での
//     成功で確かめた（2.6）。
//   - 型名の広がりとして char / short（基本型）、struct pixman_transform
//     （pixman.h。多次元配列メンバー matrix[3][3]）、struct wlr_session
//     （wlr/backend/session.h。char[256] のメンバー seat と _Bool の
//     active）、c_alignof のポインタ・union・typedef（関数ポインタ
//     typedef を含む）、入れ子の名前付きメンバー（wlr_keyboard の
//     repeat_info.rate / delay。匿名構造体の型を持つ名前付きメンバー）、
//     マクロ次元の typedef 配列（wlr_keyboard の led_indexes）を QUERIES
//     に足した。すべて設計時に M16b の --layout と gcc 16.2.1 で一致を
//     確認済み（2.8）。
//
// `cargo` は `tests/*.rs` を自動発見するためビルド設定への登録は不要、
// `run_tests` も変更しない（M16a/M16b と同じ）。テストが実行する
// Stage 1 のビルド（Stage 0 が selfhost/main.kz をコンパイル）で
// selfhost/ 側の新しいソース（cquery.kz 等）も自動的に対象に入る。
//
// 本テストは設計段階で書かれた受け入れの定義であり、この時点では
// 実行していない（M16c の実装段で初めて通る）。

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::OnceLock;
use std::time::Instant;

static COUNTER: AtomicUsize = AtomicUsize::new(0);
static STAGE1: OnceLock<PathBuf> = OnceLock::new();

// 時間上限（暫定）。ヘッダ一式の前処理 + 解析は実測で約 0.75 秒
// （探索報告 §6.1）。実装後に実測して縮める（設計書 D12）。
const TIME_LIMIT_SECS: f64 = 30.0;

// 仮想メモリの上限(KB)。ヘッダ一式の前処理のピークは実測で約 720 MB
// （探索報告 §6.1）。Kaze ランタイムは文字列を解放しないため 2 GB で抑える。
const MEMORY_LIMIT_KB: u64 = 2 * 1024 * 1024;

struct TempDir {
    path: PathBuf,
}

impl TempDir {
    fn new(prefix: &str) -> Self {
        let id = COUNTER.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "kaze_m16c_test_{}_{}_{}",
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

fn runtime_c_path() -> PathBuf {
    manifest_dir().join("src").join("runtime.c")
}

// Stage 0（Rust 版）で selfhost/main.kz をビルドした Stage 1（kaze1）。
// このビルド自身が「Stage 0 は cinclude を使わない selfhost ソースを
// 今までどおりコンパイルできる」ことの回帰にもなる。
fn build_stage1() -> &'static PathBuf {
    STAGE1.get_or_init(|| {
        let entry = selfhost_main();
        let stage1 = std::env::temp_dir().join(format!("kaze_m16c_stage1_{}", std::process::id()));
        let c1 = Command::new(kaze_stage0())
            .arg(&entry)
            .arg("-o")
            .arg(&stage1)
            .output()
            .expect("failed to execute stage0");
        assert!(
            c1.status.success(),
            "stage0 failed to build stage1\nstdout:\n{}\nstderr:\n{}",
            String::from_utf8_lossy(&c1.stdout),
            String::from_utf8_lossy(&c1.stderr),
        );
        stage1
    })
}

fn gcc_include_dir() -> String {
    let out = Command::new("gcc")
        .arg("-print-file-name=include")
        .output()
        .expect("failed to run gcc -print-file-name=include");
    assert!(out.status.success(), "gcc -print-file-name=include failed");
    String::from_utf8(out.stdout).expect("non-utf8 gcc include dir").trim().to_string()
}

// hibiki のビルド（hibiki/build.sh）と gcc の既定検索順に合わせた検索パス。
// Stage 1 にもオラクルの gcc にも同じ 7 本を -I として渡す
// （tests/m16a_preprocess.rs、tests/m16b_layout.rs と同じ方針）。
// inc_dir は xdg-shell-protocol.h の生成先（使わない場合は空ディレクトリ）。
fn hibiki_include_dirs(inc_dir: &Path) -> Vec<String> {
    vec![
        "/usr/include/wlroots-0.19".to_string(),
        "/usr/include/pixman-1".to_string(),
        "/usr/include/libdrm".to_string(),
        inc_dir.to_string_lossy().into_owned(),
        gcc_include_dir(),
        "/usr/local/include".to_string(),
        "/usr/include".to_string(),
    ]
}

// xdg-shell-protocol.h は wayland-scanner が生成するものなので、テスト内で
// 一時ディレクトリに作る（tests/m16b_layout.rs と同じ手順）。
fn generate_xdg_shell_header(dir: &Path) -> PathBuf {
    let proto_hdr = dir.join("xdg-shell-protocol.h");
    let s = Command::new("wayland-scanner")
        .args([
            "server-header",
            "/usr/share/wayland-protocols/stable/xdg-shell/xdg-shell.xml",
        ])
        .arg(&proto_hdr)
        .status()
        .expect("wayland-scanner failed");
    assert!(s.success(), "wayland-scanner server-header failed");
    proto_hdr
}

// ---- 実行ヘルパー ----

// Stage 1 の既定モード（gcc リンク）で Kaze プログラムをコンパイルする。
// -I / -D は cinclude の解決とヘッダ前処理の両方に使う（設計書「変える動作 2」）。
// --pkg-config はリンクだけに使う（cflags の -I は前処理へ渡さない）。
fn stage1_compile(
    stage1: &Path,
    input: &Path,
    output: &Path,
    include_dirs: &[String],
    defines: &[&str],
    libs: &[&str],
    pkg_configs: &[&str],
) -> std::process::Output {
    let mut cmd = Command::new(stage1);
    cmd.env("KAZE_RUNTIME_C", runtime_c_path());
    cmd.arg(input).arg("-o").arg(output);
    for d in include_dirs {
        cmd.arg("-I").arg(d);
    }
    for d in defines {
        cmd.arg("-D").arg(d);
    }
    for l in libs {
        cmd.arg("-l").arg(l);
    }
    for pkg in pkg_configs {
        cmd.arg("--pkg-config").arg(pkg);
    }
    cmd.output().expect("failed to run stage1")
}

// Stage 1 の --emit-asm（アセンブリを標準出力へ）。
fn stage1_emit_asm(
    stage1: &Path,
    input: &Path,
    include_dirs: &[String],
    defines: &[&str],
) -> std::process::Output {
    let mut cmd = Command::new(stage1);
    cmd.env("KAZE_RUNTIME_C", runtime_c_path());
    cmd.arg(input).arg("--emit-asm");
    for d in include_dirs {
        cmd.arg("-I").arg(d);
    }
    for d in defines {
        cmd.arg("-D").arg(d);
    }
    cmd.output().expect("failed to run stage1 --emit-asm")
}

// Stage 1 の解析のみのモード（--dump-tokens / --dump-ast）。ヘッダの解決も
// 前処理も行わない（設計書「変える動作 2」: この 2 モードは変わらない）。
fn stage1_dump_mode(stage1: &Path, input: &Path, mode: &str) -> std::process::Output {
    let mut cmd = Command::new(stage1);
    cmd.env("KAZE_RUNTIME_C", runtime_c_path());
    cmd.arg(input).arg(mode);
    cmd.output().expect("failed to run stage1 dump mode")
}

fn run_binary(path: &Path) -> std::process::Output {
    Command::new(path).output().expect("failed to run compiled kaze program")
}

// gcc オラクル: C ソースを Kaze 側と同じ -I / -D で -std=gnu11 コンパイル・
// 実行し、標準出力を返す。期待値はここでだけ作る。
fn run_gcc_oracle(
    dir: &Path,
    c_src: &str,
    include_dirs: &[String],
    defines: &[&str],
    libs: &[&str],
) -> String {
    let src = dir.join("oracle.c");
    let bin = dir.join("oracle_bin");
    fs::write(&src, c_src).expect("write oracle source");
    let mut cmd = Command::new("gcc");
    cmd.arg("-std=gnu11");
    for d in include_dirs {
        cmd.arg("-I").arg(d);
    }
    for d in defines {
        cmd.arg("-D").arg(d);
    }
    cmd.arg(&src).arg("-o").arg(&bin);
    for l in libs {
        cmd.arg("-l").arg(l);
    }
    let out = cmd.output().expect("failed to compile gcc oracle");
    assert!(
        out.status.success(),
        "gcc oracle compile failed\nsrc:\n{}\nstderr:\n{}",
        c_src,
        String::from_utf8_lossy(&out.stderr),
    );
    let run = Command::new(&bin).output().expect("failed to run gcc oracle");
    assert!(
        run.status.success(),
        "oracle binary failed\nstderr:\n{}",
        String::from_utf8_lossy(&run.stderr),
    );
    String::from_utf8(run.stdout).expect("non-utf8 oracle output")
}

// ---- プログラムの組み立て ----

// cinclude 行 + main の本体行から Kaze プログラムを作る。
fn build_kz_program(headers: &[&str], body: &[String]) -> String {
    let mut s = String::new();
    for h in headers {
        s.push_str("cinclude \"");
        s.push_str(h);
        s.push_str("\"\n");
    }
    s.push_str("\nmain() {\n");
    for line in body {
        s.push_str("    ");
        s.push_str(line);
        s.push('\n');
    }
    s.push_str("}\n");
    s
}

// 同じヘッダ一式 + 各式を printf する main から C プログラムを作る。
fn build_oracle_c(headers: &[&str], exprs: &[&str]) -> String {
    let mut s = String::new();
    s.push_str("#include <stdio.h>\n#include <stddef.h>\n");
    for h in headers {
        s.push_str("#include <");
        s.push_str(h);
        s.push_str(">\n");
    }
    s.push_str("\nint main(void) {\n");
    for e in exprs {
        s.push_str("    printf(\"%lld\\n\", (long long)(");
        s.push_str(e);
        s.push_str("));\n");
    }
    s.push_str("    return 0;\n}\n");
    s
}

// ---- クエリの一覧 ----

// wlr_glue.c が使う型・定数をカバーするヘッダ一式。stdio.h / stddef.h は
// C オラクル（build_oracle_c が常に前置する）とヘッダ一式を一致させる
// ために Kaze 側にも入れる（再点検 1.4）。wlr/backend/session.h と
// pixman.h は型名・メンバー幅の広がり（char[256]・_Bool のメンバー、
// 多次元配列メンバー）のための実物ヘッダ（再点検 2.8）。
// wlr/types/* と wlr/backend/* には -D WLR_USE_UNSTABLE が要る
// （wlr_glue.c:5 と同じ意味）。-D _GNU_SOURCE も wlr_glue.c:4 と同じ
// 意味で渡す（再点検 1.2）。
const BATTERY_HEADERS: &[&str] = &[
    "stdio.h",
    "stddef.h",
    "linux/input-event-codes.h",
    "time.h",
    "signal.h",
    "wayland-server-core.h",
    "wayland-server-protocol.h",
    "wlr/types/wlr_input_device.h",
    "wlr/types/wlr_keyboard.h",
    "wlr/types/wlr_output.h",
    "wlr/types/wlr_pointer.h",
    "wlr/types/wlr_cursor.h",
    "wlr/types/wlr_scene.h",
    "wlr/types/wlr_seat.h",
    "wlr/backend/session.h",
    "xkbcommon/xkbcommon.h",
    "pixman.h",
];

// (Kaze の式, 同じ値を gcc に計算させる C の式) の対。両側のプログラムは
// この表から作る。定数 13 個（wlr_glue.c が使う全て）、sizeof / alignof 35 個
// （基本型・typedef・enum・union・ポインタ・void * の文法と、棚卸し表の
// wlr_output_state / xkb_rule_names、c_alignof のポインタ・union・typedef、
// char / short、多次元配列の struct pixman_transform を含む）、offsetof 26 個
// （入れ子のパス (pointer_state.focused_client)、無名メンバーの昇格
// (events.frame)、union (wl_argument)、入れ子の名前付きメンバー
// (repeat_info.rate。匿名構造体の型を持つ名前付きメンバー) を含む）、
// メンバーの幅 16 個（配列・enum・float・double・関数ポインタ・typedef・
// union・入れ子ポインタ・無名昇格・多次元配列 (matrix[3][3])・マクロ次元の
// typedef 配列 (led_indexes[WLR_LED_COUNT])・char[256]・_Bool を含む）の
// 計 90（13 + 35 + 26 + 16）。文法の広がりの分は設計時に M16b の --layout と gcc 16.2.1 で全数
// 一致を確認済み（設計書「実機の確認」）。
const QUERIES: &[(&str, &str)] = &[
    // ---- 定数 13 個（wlr_glue.c が使う全て。enum 9 個 + #define 4 個） ----
    ("c_const(\"BTN_LEFT\")", "BTN_LEFT"),
    ("c_const(\"CLOCK_MONOTONIC\")", "CLOCK_MONOTONIC"),
    ("c_const(\"SIGINT\")", "SIGINT"),
    ("c_const(\"SIGTERM\")", "SIGTERM"),
    ("c_const(\"WLR_INPUT_DEVICE_KEYBOARD\")", "WLR_INPUT_DEVICE_KEYBOARD"),
    ("c_const(\"WLR_INPUT_DEVICE_POINTER\")", "WLR_INPUT_DEVICE_POINTER"),
    ("c_const(\"WLR_SCENE_NODE_BUFFER\")", "WLR_SCENE_NODE_BUFFER"),
    ("c_const(\"WL_KEYBOARD_KEY_STATE_PRESSED\")", "WL_KEYBOARD_KEY_STATE_PRESSED"),
    ("c_const(\"WL_POINTER_BUTTON_STATE_PRESSED\")", "WL_POINTER_BUTTON_STATE_PRESSED"),
    ("c_const(\"WL_SEAT_CAPABILITY_KEYBOARD\")", "WL_SEAT_CAPABILITY_KEYBOARD"),
    ("c_const(\"WL_SEAT_CAPABILITY_POINTER\")", "WL_SEAT_CAPABILITY_POINTER"),
    ("c_const(\"XKB_CONTEXT_NO_FLAGS\")", "XKB_CONTEXT_NO_FLAGS"),
    ("c_const(\"XKB_KEYMAP_COMPILE_NO_FLAGS\")", "XKB_KEYMAP_COMPILE_NO_FLAGS"),
    // ---- sizeof / alignof: 構造体タグ（wlr_glue.c が領域確保に使う型） ----
    ("c_sizeof(\"struct wlr_box\")", "sizeof(struct wlr_box)"),
    ("c_alignof(\"struct wlr_box\")", "__alignof__(struct wlr_box)"),
    ("c_sizeof(\"struct timespec\")", "sizeof(struct timespec)"),
    ("c_alignof(\"struct timespec\")", "__alignof__(struct timespec)"),
    ("c_sizeof(\"struct wl_list\")", "sizeof(struct wl_list)"),
    ("c_alignof(\"struct wl_list\")", "__alignof__(struct wl_list)"),
    ("c_sizeof(\"struct wl_listener\")", "sizeof(struct wl_listener)"),
    ("c_alignof(\"struct wl_listener\")", "__alignof__(struct wl_listener)"),
    ("c_sizeof(\"struct wlr_seat\")", "sizeof(struct wlr_seat)"),
    ("c_sizeof(\"struct wlr_keyboard\")", "sizeof(struct wlr_keyboard)"),
    (
        "c_sizeof(\"struct wlr_pointer_button_event\")",
        "sizeof(struct wlr_pointer_button_event)",
    ),
    // 棚卸し表（設計書 §7）の sizeof: M16d が calloc で確保する残り 2 型。
    (
        "c_sizeof(\"struct wlr_output_state\")",
        "sizeof(struct wlr_output_state)",
    ),
    (
        "c_alignof(\"struct wlr_output_state\")",
        "__alignof__(struct wlr_output_state)",
    ),
    (
        "c_sizeof(\"struct xkb_rule_names\")",
        "sizeof(struct xkb_rule_names)",
    ),
    (
        "c_alignof(\"struct xkb_rule_names\")",
        "__alignof__(struct xkb_rule_names)",
    ),
    // ---- sizeof / alignof: 型名の文法（--layout と同一。設計書
    //      「変える動作 1」）。基本型、基本型の組合せ、void *、タグ +
    //      ポインタ、enum タグ、union タグ、typedef 名（関数ポインタ typedef
    //      を含む）。 ----
    ("c_sizeof(\"int\")", "sizeof(int)"),
    ("c_alignof(\"int\")", "__alignof__(int)"),
    (
        "c_sizeof(\"unsigned long long\")",
        "sizeof(unsigned long long)",
    ),
    ("c_sizeof(\"void *\")", "sizeof(void *)"),
    ("c_sizeof(\"struct wlr_box *\")", "sizeof(struct wlr_box *)"),
    (
        "c_sizeof(\"enum wlr_input_device_type\")",
        "sizeof(enum wlr_input_device_type)",
    ),
    (
        "c_alignof(\"enum wlr_input_device_type\")",
        "__alignof__(enum wlr_input_device_type)",
    ),
    ("c_sizeof(\"union wl_argument\")", "sizeof(union wl_argument)"),
    ("c_sizeof(\"time_t\")", "sizeof(time_t)"),
    ("c_sizeof(\"pid_t\")", "sizeof(pid_t)"),
    ("c_sizeof(\"uint32_t\")", "sizeof(uint32_t)"),
    ("c_sizeof(\"wl_notify_func_t\")", "sizeof(wl_notify_func_t)"),
    // c_alignof の型の広がり（再点検 2.8）: ポインタ、union タグ、typedef 名。
    // （関数ポインタ typedef の alignof も同時に確かめる。）
    ("c_alignof(\"struct wlr_box *\")", "__alignof__(struct wlr_box *)"),
    ("c_alignof(\"union wl_argument\")", "__alignof__(union wl_argument)"),
    ("c_alignof(\"time_t\")", "__alignof__(time_t)"),
    ("c_alignof(\"wl_notify_func_t\")", "__alignof__(wl_notify_func_t)"),
    // 基本型の広がり: char と short（再点検 2.8）。
    ("c_sizeof(\"char\")", "sizeof(char)"),
    ("c_sizeof(\"short\")", "sizeof(short)"),
    // 多次元配列メンバーを持つ実物の構造体（pixman.h。hibiki と同じ -I の
    // /usr/include/pixman-1 から届く）。
    (
        "c_sizeof(\"struct pixman_transform\")",
        "sizeof(struct pixman_transform)",
    ),
    (
        "c_alignof(\"struct pixman_transform\")",
        "__alignof__(struct pixman_transform)",
    ),
    // ---- offsetof（名前付きメンバー、入れ子、無名メンバーの昇格） ----
    ("c_offsetof(\"struct wlr_box\", \"x\")", "offsetof(struct wlr_box, x)"),
    ("c_offsetof(\"struct wlr_box\", \"y\")", "offsetof(struct wlr_box, y)"),
    ("c_offsetof(\"struct wlr_box\", \"width\")", "offsetof(struct wlr_box, width)"),
    ("c_offsetof(\"struct wlr_box\", \"height\")", "offsetof(struct wlr_box, height)"),
    ("c_offsetof(\"struct timespec\", \"tv_sec\")", "offsetof(struct timespec, tv_sec)"),
    ("c_offsetof(\"struct timespec\", \"tv_nsec\")", "offsetof(struct timespec, tv_nsec)"),
    ("c_offsetof(\"struct wl_list\", \"next\")", "offsetof(struct wl_list, next)"),
    ("c_offsetof(\"struct wl_list\", \"prev\")", "offsetof(struct wl_list, prev)"),
    ("c_offsetof(\"struct wl_listener\", \"link\")", "offsetof(struct wl_listener, link)"),
    ("c_offsetof(\"struct wl_listener\", \"notify\")", "offsetof(struct wl_listener, notify)"),
    (
        "c_offsetof(\"struct wlr_seat\", \"pointer_state\")",
        "offsetof(struct wlr_seat, pointer_state)",
    ),
    (
        "c_offsetof(\"struct wlr_seat\", \"pointer_state.focused_client\")",
        "offsetof(struct wlr_seat, pointer_state.focused_client)",
    ),
    (
        "c_offsetof(\"struct wlr_output\", \"events.frame\")",
        "offsetof(struct wlr_output, events.frame)",
    ),
    ("c_offsetof(\"struct wlr_output\", \"scale\")", "offsetof(struct wlr_output, scale)"),
    (
        "c_offsetof(\"struct wlr_keyboard\", \"keycodes\")",
        "offsetof(struct wlr_keyboard, keycodes)",
    ),
    (
        "c_offsetof(\"struct wlr_keyboard\", \"num_keycodes\")",
        "offsetof(struct wlr_keyboard, num_keycodes)",
    ),
    ("c_offsetof(\"struct wlr_cursor\", \"x\")", "offsetof(struct wlr_cursor, x)"),
    ("c_offsetof(\"struct wlr_cursor\", \"y\")", "offsetof(struct wlr_cursor, y)"),
    (
        "c_offsetof(\"struct wlr_pointer_button_event\", \"button\")",
        "offsetof(struct wlr_pointer_button_event, button)",
    ),
    (
        "c_offsetof(\"struct wlr_pointer_button_event\", \"time_msec\")",
        "offsetof(struct wlr_pointer_button_event, time_msec)",
    ),
    // union タグの基底（offsetof の歩き方は struct/union で同じ）。
    (
        "c_offsetof(\"union wl_argument\", \"s\")",
        "offsetof(union wl_argument, s)",
    ),
    // 入れ子の名前付きメンバー（wlr_keyboard の repeat_info。匿名構造体の
    // 型を持つ名前付きメンバーの中へ歩く。再点検 2.8）。
    (
        "c_offsetof(\"struct wlr_keyboard\", \"repeat_info.rate\")",
        "offsetof(struct wlr_keyboard, repeat_info.rate)",
    ),
    (
        "c_offsetof(\"struct wlr_keyboard\", \"repeat_info.delay\")",
        "offsetof(struct wlr_keyboard, repeat_info.delay)",
    ),
    // 多次元配列メンバーの基底（pixman.h の matrix[3][3]）。
    (
        "c_offsetof(\"struct pixman_transform\", \"matrix\")",
        "offsetof(struct pixman_transform, matrix)",
    ),
    // 小さい基本型のメンバーを持つ実物の構造体（wlr/backend/session.h の
    // struct wlr_session。char seat[256] と _Bool active。再点検 2.8）。
    (
        "c_offsetof(\"struct wlr_session\", \"seat\")",
        "offsetof(struct wlr_session, seat)",
    ),
    (
        "c_offsetof(\"struct wlr_session\", \"active\")",
        "offsetof(struct wlr_session, active)",
    ),
    // ---- メンバーの幅（配列は全体のバイト数、enum メンバーは 4） ----
    (
        "c_member_size(\"struct wlr_box\", \"width\")",
        "sizeof(((struct wlr_box *)0)->width)",
    ),
    (
        "c_member_size(\"struct timespec\", \"tv_nsec\")",
        "sizeof(((struct timespec *)0)->tv_nsec)",
    ),
    (
        "c_member_size(\"struct wl_listener\", \"notify\")",
        "sizeof(((struct wl_listener *)0)->notify)",
    ),
    (
        "c_member_size(\"struct wlr_input_device\", \"type\")",
        "sizeof(((struct wlr_input_device *)0)->type)",
    ),
    (
        "c_member_size(\"struct wlr_keyboard\", \"keycodes\")",
        "sizeof(((struct wlr_keyboard *)0)->keycodes)",
    ),
    (
        "c_member_size(\"struct wlr_cursor\", \"x\")",
        "sizeof(((struct wlr_cursor *)0)->x)",
    ),
    (
        "c_member_size(\"struct wlr_output\", \"scale\")",
        "sizeof(((struct wlr_output *)0)->scale)",
    ),
    // メンバーの型の広がり: typedef 名のメンバー (time_t)、union のメンバー、
    // 入れ子パス（c_offsetof と同じ歩き方）、無名メンバーの昇格。
    (
        "c_member_size(\"struct timespec\", \"tv_sec\")",
        "sizeof(((struct timespec *)0)->tv_sec)",
    ),
    (
        "c_member_size(\"union wl_argument\", \"s\")",
        "sizeof(((union wl_argument *)0)->s)",
    ),
    (
        "c_member_size(\"struct wlr_seat\", \"pointer_state.focused_client\")",
        "sizeof(((struct wlr_seat *)0)->pointer_state.focused_client)",
    ),
    (
        "c_member_size(\"struct wlr_output\", \"events.frame\")",
        "sizeof(((struct wlr_output *)0)->events.frame)",
    ),
    // メンバーの型の広がり（再点検 2.8）: マクロ次元の typedef 配列
    // （led_indexes[WLR_LED_COUNT]、WLR_LED_COUNT は wlr_keyboard.h:19 の
    // #define 3）、入れ子の名前付きメンバー、多次元配列の全体幅
    // （matrix[3][3] は 36）、char[256]、_Bool。
    (
        "c_member_size(\"struct wlr_keyboard\", \"led_indexes\")",
        "sizeof(((struct wlr_keyboard *)0)->led_indexes)",
    ),
    (
        "c_member_size(\"struct wlr_keyboard\", \"repeat_info.rate\")",
        "sizeof(((struct wlr_keyboard *)0)->repeat_info.rate)",
    ),
    (
        "c_member_size(\"struct pixman_transform\", \"matrix\")",
        "sizeof(((struct pixman_transform *)0)->matrix)",
    ),
    (
        "c_member_size(\"struct wlr_session\", \"seat\")",
        "sizeof(((struct wlr_session *)0)->seat)",
    ),
    (
        "c_member_size(\"struct wlr_session\", \"active\")",
        "sizeof(((struct wlr_session *)0)->active)",
    ),
];

// 資源上限のテスト用。hibiki/wlr_glue.c:7-44 の #include 一式（35 個）を
// cinclude に写したもの（xdg-shell-protocol.h は一時ディレクトリに生成）。
const RESOURCE_HEADERS: &[&str] = &[
    "errno.h",
    "signal.h",
    "stdbool.h",
    "stdint.h",
    "stdio.h",
    "stdlib.h",
    "string.h",
    "time.h",
    "unistd.h",
    "linux/input-event-codes.h",
    "sys/types.h",
    "sys/wait.h",
    "wayland-server-core.h",
    "wayland-server-protocol.h",
    "wlr/backend.h",
    "wlr/backend/headless.h",
    "wlr/backend/multi.h",
    "wlr/backend/session.h",
    "wlr/render/allocator.h",
    "wlr/render/wlr_renderer.h",
    "wlr/types/wlr_compositor.h",
    "wlr/types/wlr_cursor.h",
    "wlr/types/wlr_data_device.h",
    "wlr/types/wlr_input_device.h",
    "wlr/types/wlr_keyboard.h",
    "wlr/types/wlr_output.h",
    "wlr/types/wlr_output_layout.h",
    "wlr/types/wlr_pointer.h",
    "wlr/types/wlr_scene.h",
    "wlr/types/wlr_seat.h",
    "wlr/types/wlr_shm.h",
    "wlr/types/wlr_subcompositor.h",
    "wlr/types/wlr_xcursor_manager.h",
    "wlr/types/wlr_xdg_shell.h",
    "wlr/util/box.h",
    "xkbcommon/xkbcommon.h",
];

fn battery_body() -> Vec<String> {
    QUERIES
        .iter()
        .map(|(kz, _)| format!("print({})", kz))
        .collect()
}

// 失敗すべき Kaze プログラムの共通検査（設計書「変える動作 6」）:
//   * 終了コードは 1（すべてのエラーは exit(1)）
//   * 標準出力は空
//   * stderr は期待する断片をすべて含む
// 値の評価の失敗には "kaze-cparse: " 接頭辞と "main.kz:<行>: "（行の直後に
// 列番号が付かない）を、Kaze 側の引数の形の誤りには "main.kz:<行>:<列>:" を
// 断片として渡すことで、3 種類の位置形式を検査する。
// cquery 由来のメッセージ（設計書 §6 の一覧）は本文全体を渡して検査する。
// cparse / parser の既存の文面は M16b の流儀（refs/specs/
// kaze-20261213-090218.md の点検対応「エラーメッセージ全体の固定」）に従い、
// 接頭辞・位置・識別名で特定する。
fn assert_compile_fails(kz_src: &str, dirs: &[String], expected_fragments: &[&str]) {
    // 既定の -D WLR_USE_UNSTABLE -D _GNU_SOURCE で失敗を確認する
    // （wlr_glue.c:4-5 の #define 2 行と同じ意味。他の全ケースの共通。
    // 再点検 1.2）。
    assert_compile_fails_with_defines(
        kz_src,
        dirs,
        &["WLR_USE_UNSTABLE", "_GNU_SOURCE"],
        expected_fragments,
    );
}

// -D の内容を明示できる版。-D EMPTY=（空本体のマクロ）のように既定の
// -D WLR_USE_UNSTABLE 以外の定義で失敗を確認するときだけ使う
// （工程 01 の指摘 2 の反映）。
fn assert_compile_fails_with_defines(
    kz_src: &str,
    dirs: &[String],
    defines: &[&str],
    expected_fragments: &[&str],
) {
    let dir = TempDir::new("err");
    let kz = dir.path().join("main.kz");
    fs::write(&kz, kz_src).expect("write main.kz");
    let out = stage1_compile(
        build_stage1(),
        &kz,
        &dir.path().join("out"),
        dirs,
        defines,
        &[],
        &[],
    );
    assert!(
        !out.status.success(),
        "stage1 must fail for this program:\n{}\nstdout:\n{}\nstderr:\n{}",
        kz_src,
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr),
    );
    assert_eq!(
        out.status.code(),
        Some(1),
        "every error must exit(1) for:\n{}\nstdout:\n{}\nstderr:\n{}",
        kz_src,
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr),
    );
    let stderr = String::from_utf8_lossy(&out.stderr);
    for frag in expected_fragments {
        assert!(
            stderr.contains(frag),
            "stderr must contain {:?}, got:\n{}",
            frag,
            stderr
        );
    }
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(
        stdout.trim().is_empty(),
        "stdout must stay empty on failure, got:\n{}",
        stdout
    );
}

// ---- 受け入れテスト ----

#[test]
fn m16c_queries_match_gcc_for_real_headers() {
    // クエリの値の全数一致。Kaze 側は c_sizeof 等を print するだけの
    // プログラムで、実物のヘッダを cinclude してビルド・実行する。
    // 期待値は同じヘッダ・同じ -I/-D で作った gcc オラクルの stdout。
    let dir = TempDir::new("battery");
    let inc_dir = dir.path().join("inc");
    fs::create_dir_all(&inc_dir).expect("mkdir inc");
    let include_dirs = hibiki_include_dirs(&inc_dir);

    let kz_src = build_kz_program(BATTERY_HEADERS, &battery_body());
    let kz_path = dir.path().join("battery.kz");
    fs::write(&kz_path, &kz_src).expect("write battery.kz");
    let bin = dir.path().join("battery_bin");
    // -D は wlr_glue.c:4-5 の #define 2 行と同じ意味（再点検 1.2）。
    let out = stage1_compile(
        build_stage1(),
        &kz_path,
        &bin,
        &include_dirs,
        &["WLR_USE_UNSTABLE", "_GNU_SOURCE"],
        &[],
        &[],
    );
    assert!(
        out.status.success(),
        "stage1 failed to compile the battery program\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr),
    );
    let run = run_binary(&bin);
    assert!(
        run.status.success(),
        "battery program failed\nstderr:\n{}",
        String::from_utf8_lossy(&run.stderr),
    );
    let ours = String::from_utf8(run.stdout).expect("non-utf8 battery output");

    let c_exprs: Vec<&str> = QUERIES.iter().map(|(_, c)| *c).collect();
    let oracle_src = build_oracle_c(BATTERY_HEADERS, &c_exprs);
    let reference =
        run_gcc_oracle(dir.path(), &oracle_src, &include_dirs, &["WLR_USE_UNSTABLE", "_GNU_SOURCE"], &[]);

    let ours_lines: Vec<&str> = ours.lines().collect();
    let ref_lines: Vec<&str> = reference.lines().collect();
    assert_eq!(
        ours_lines.len(),
        QUERIES.len(),
        "battery program printed {} values for {} queries\noutput:\n{}",
        ours_lines.len(),
        QUERIES.len(),
        ours
    );
    assert_eq!(
        ref_lines.len(),
        QUERIES.len(),
        "oracle printed {} values for {} queries",
        ref_lines.len(),
        QUERIES.len()
    );
    assert_eq!(
        ours_lines, ref_lines,
        "query values differ between Kaze and gcc\nkaze:\n{}\ngcc:\n{}",
        ours, reference
    );
}

#[test]
fn m16c_member_rw_address_and_header_fn_match_c() {
    // メンバーの読み書き・メンバーのアドレス・ヘッダ関数の呼び出し。
    // 実物の <wlr/util/box.h>（struct wlr_box は box.h:28-31、
    // wlr_box_contains_point は box.h:72、wlr_box_empty は box.h:87）を
    // cinclude し、c_sizeof / c_offsetof で calloc の大きさと 4 個の
    // メンバー全部の位置を決める。x も ptr_add + c_offsetof で書く
    // （工程 02 の点検 1.4 の反映）。同じ内容の C プログラム
    // （gcc -std=gnu11）と実行結果が一致すること。
    //
    // リンクは --pkg-config wlroots-0.19 で行う（hibiki/build.sh:20 と同じ）。
    // 設計書「変える動作 2」のとおり --pkg-config の cflags (-I) は
    // cinclude の解決にもヘッダの前処理にも渡らないので、-I は明示分だけ。
    let dir = TempDir::new("box");
    let inc_dir = dir.path().join("inc");
    fs::create_dir_all(&inc_dir).expect("mkdir inc");
    let include_dirs = hibiki_include_dirs(&inc_dir);

    let kz_src = r#"cinclude "wlr/util/box.h"

extern "calloc" c_calloc(n: int, sz: int) ptr
extern "free" c_free(p: ptr)
extern "wlr_box_contains_point" wlr_box_contains_point(box: ptr, x: float, y: float) bool
extern "wlr_box_empty" wlr_box_empty(box: ptr) bool

main() {
    box = c_calloc(1, c_sizeof("struct wlr_box"))
    store_i32(ptr_add(box, c_offsetof("struct wlr_box", "x")), 10)
    store_i32(ptr_add(box, c_offsetof("struct wlr_box", "y")), 20)
    wptr = ptr_add(box, c_offsetof("struct wlr_box", "width"))
    store_i32(wptr, 30)
    store_i32(ptr_add(box, c_offsetof("struct wlr_box", "height")), 40)
    print(wlr_box_contains_point(box, 15.0, 25.0))
    print(wlr_box_contains_point(box, 41.0, 25.0))
    print(wlr_box_empty(box))
    print(load_i32(wptr))
    c_free(box)
}
"#;
    let kz_path = dir.path().join("box.kz");
    fs::write(&kz_path, kz_src).expect("write box.kz");

    // --pkg-config の cflags は前処理へ渡らないことの担保（点検 2.7-21）。
    // -I を 1 個も渡さなければ、pkg-config が -I/usr/include/wlroots-0.19
    // を返しても cinclude の解決に失敗して止まる。
    {
        let noinc = stage1_compile(
            build_stage1(),
            &kz_path,
            &dir.path().join("box_noinc_bin"),
            &[],
            &["WLR_USE_UNSTABLE", "_GNU_SOURCE"],
            &[],
            &["wlroots-0.19"],
        );
        assert!(
            !noinc.status.success(),
            "pkg-config cflags must not reach cinclude resolution"
        );
        assert_eq!(
            noinc.status.code(),
            Some(1),
            "the resolution failure must exit(1)"
        );
        let stderr = String::from_utf8_lossy(&noinc.stderr);
        assert!(
            stderr.contains("main.kz:1:1: cannot find C header 'wlr/util/box.h'"),
            "the failure must be the cinclude resolution at the directive, got:\n{}",
            stderr
        );
        assert!(
            String::from_utf8_lossy(&noinc.stdout).trim().is_empty(),
            "stdout must stay empty, got:\n{}",
            String::from_utf8_lossy(&noinc.stdout)
        );
    }

    // 本番: -I は明示的に渡し、リンクは --pkg-config で。
    let bin = dir.path().join("box_bin");
    let out = stage1_compile(
        build_stage1(),
        &kz_path,
        &bin,
        &include_dirs,
        &["WLR_USE_UNSTABLE", "_GNU_SOURCE"],
        &[],
        &["wlroots-0.19"],
    );
    assert!(
        out.status.success(),
        "stage1 failed to compile the box program\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr),
    );
    let run = run_binary(&bin);
    assert!(
        run.status.success(),
        "box program failed\nstderr:\n{}",
        String::from_utf8_lossy(&run.stderr),
    );
    let ours = String::from_utf8(run.stdout).expect("non-utf8 box output");

    let c_src = r#"#include <stdio.h>
#include <stdlib.h>
#include <stdbool.h>
#include <wlr/util/box.h>
int main(void) {
    struct wlr_box *box = calloc(1, sizeof(struct wlr_box));
    box->x = 10;
    box->y = 20;
    box->width = 30;
    box->height = 40;
    printf("%s\n", wlr_box_contains_point(box, 15.0, 25.0) ? "true" : "false");
    printf("%s\n", wlr_box_contains_point(box, 41.0, 25.0) ? "true" : "false");
    printf("%s\n", wlr_box_empty(box) ? "true" : "false");
    printf("%d\n", box->width);
    free(box);
    return 0;
}
"#;
    let reference = run_gcc_oracle(
        dir.path(),
        c_src,
        &include_dirs,
        &["WLR_USE_UNSTABLE", "_GNU_SOURCE"],
        &["wlroots-0.19"],
    );
    assert_eq!(
        ours, reference,
        "box program output differs from the C reference\nkaze:\n{}\ngcc:\n{}",
        ours, reference
    );
}

#[test]
fn m16c_callback_wl_listener_matches_c() {
    // コールバック。実物の <wayland-server-core.h> を cinclude し、
    // sizeof(struct wl_listener) と offsetof(notify)（wayland-server-core.h:443-449、
    // wl_notify_func_t は :180）で wl_listener を calloc + store_ptr で組み立て、
    // wl_display_add_destroy_listener（:242）に登録して wl_display_destroy で
    // 呼ばれる。C 側の .c グルーは無し（M16d で hibiki の .c をゼロにする形）。
    // 同じ内容の C プログラム（-lwayland-server）と一致すること。
    let dir = TempDir::new("cb");
    let inc_dir = dir.path().join("inc");
    fs::create_dir_all(&inc_dir).expect("mkdir inc");
    let include_dirs = hibiki_include_dirs(&inc_dir);

    let kz_src = r#"cinclude "wayland-server-core.h"

extern "calloc" c_calloc(n: int, sz: int) ptr
extern "free" c_free(p: ptr)
extern "wl_display_create" wl_display_create() ptr
extern "wl_display_add_destroy_listener" wl_display_add_destroy_listener(display: ptr, listener: ptr)
extern "wl_display_destroy" wl_display_destroy(display: ptr)

on_destroy(listener: ptr, data: ptr) {
    print("destroy_cb")
}

main() {
    dpy = wl_display_create()
    li = c_calloc(1, c_sizeof("struct wl_listener"))
    store_ptr(ptr_add(li, c_offsetof("struct wl_listener", "notify")), fn_ptr(on_destroy))
    wl_display_add_destroy_listener(dpy, li)
    wl_display_destroy(dpy)
    print("after_destroy")
    c_free(li)
}
"#;
    let kz_path = dir.path().join("cb.kz");
    fs::write(&kz_path, kz_src).expect("write cb.kz");
    let bin = dir.path().join("cb_bin");
    let out = stage1_compile(
        build_stage1(),
        &kz_path,
        &bin,
        &include_dirs,
        &["WLR_USE_UNSTABLE", "_GNU_SOURCE"],
        &["wayland-server"],
        &[],
    );
    assert!(
        out.status.success(),
        "stage1 failed to compile the callback program\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr),
    );
    let run = run_binary(&bin);
    assert!(
        run.status.success(),
        "callback program failed\nstderr:\n{}",
        String::from_utf8_lossy(&run.stderr),
    );
    let ours = String::from_utf8(run.stdout).expect("non-utf8 callback output");

    let c_src = r#"#include <stdio.h>
#include <stdlib.h>
#include <wayland-server-core.h>
static void on_destroy_cb(struct wl_listener *listener, void *data) {
    (void)listener;
    (void)data;
    printf("destroy_cb\n");
}
int main(void) {
    struct wl_display *dpy = wl_display_create();
    struct wl_listener *li = calloc(1, sizeof(struct wl_listener));
    li->notify = on_destroy_cb;
    wl_display_add_destroy_listener(dpy, li);
    wl_display_destroy(dpy);
    printf("after_destroy\n");
    free(li);
    return 0;
}
"#;
    let reference = run_gcc_oracle(
        dir.path(),
        c_src,
        &include_dirs,
        &["WLR_USE_UNSTABLE", "_GNU_SOURCE"],
        &["wayland-server"],
    );
    assert_eq!(
        ours, reference,
        "callback output differs from the C reference\nkaze:\n{}\ngcc:\n{}",
        ours, reference
    );
}

#[test]
fn m16c_queries_compose_in_expressions() {
    // クエリは Int リテラルへ畳まれるので、四則・比較・if / while の条件、
    // グローバルの初期化子、main 以外の関数の中で普通の整数として使える
    // （設計書「変える動作 3」。工程 02 の点検 2.3 の反映）。同じ式を C で
    // 書いたものと一致すること。-D で定義したマクロ（M16C_TEST_DEFINE）も
    // c_const で読める（設計書「変える動作 4」の -D と同じ意味）。
    // 工程 01 の指摘の反映: SIGINT を参照するので signal.h を Kaze 側の
    // cinclude と C オラクル側の #include の両方に入れる（指摘 1）。値省略の
    // -D WLR_USE_UNSTABLE は 1 と定義される（selfhost/cpp.kz:871）ので
    // c_const で読んで gcc オラクルと一致させる（指摘 2）。
    let dir = TempDir::new("compose");
    let inc_dir = dir.path().join("inc");
    fs::create_dir_all(&inc_dir).expect("mkdir inc");
    let include_dirs = hibiki_include_dirs(&inc_dir);

    // cinclude は Kaze 側、#include は C 側のソースにそれぞれ書いてある
    // （下の 2 つの文字列は同じヘッダ一式を参照している。stdio.h と
    // stddef.h は C 側の printf / offsetof のために常に要るので、Kaze 側も
    // 同じ一式を持つ。再点検 1.4）。
    let kz_src = r#"cinclude "stdio.h"
cinclude "stddef.h"
cinclude "linux/input-event-codes.h"
cinclude "time.h"
cinclude "signal.h"
cinclude "wayland-server-core.h"
cinclude "wlr/util/box.h"

g: int = c_sizeof("struct wlr_box")

box_size() int {
    return c_sizeof("struct wlr_box")
}

main() {
    print(g)
    print(box_size())
    x = c_const("BTN_LEFT") + c_sizeof("struct wlr_box") * 2
    print(x)
    y = 0
    i = 0
    while i < c_const("SIGINT") - 1 {
        y = y + c_offsetof("struct wlr_box", "width")
        i = i + 1
    }
    print(y)
    if c_sizeof("struct wl_listener") > c_alignof("struct timespec") {
        print(c_member_size("struct wl_listener", "notify") + c_alignof("struct timespec"))
    } else {
        print(0)
    }
    print(c_const("M16C_TEST_DEFINE") + 1)
    print(c_const("WLR_USE_UNSTABLE"))
}
"#;
    let kz_path = dir.path().join("compose.kz");
    fs::write(&kz_path, kz_src).expect("write compose.kz");
    let bin = dir.path().join("compose_bin");
    let out = stage1_compile(
        build_stage1(),
        &kz_path,
        &bin,
        &include_dirs,
        &["WLR_USE_UNSTABLE", "_GNU_SOURCE", "M16C_TEST_DEFINE=123"],
        &[],
        &[],
    );
    assert!(
        out.status.success(),
        "stage1 failed to compile the compose program\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr),
    );
    let run = run_binary(&bin);
    assert!(
        run.status.success(),
        "compose program failed\nstderr:\n{}",
        String::from_utf8_lossy(&run.stderr),
    );
    let ours = String::from_utf8(run.stdout).expect("non-utf8 compose output");

    let c_src = r#"#include <stdio.h>
#include <stddef.h>
#include <linux/input-event-codes.h>
#include <time.h>
#include <signal.h>
#include <wayland-server-core.h>
#include <wlr/util/box.h>
long long g = (long long)sizeof(struct wlr_box);
static long long box_size(void) {
    return (long long)sizeof(struct wlr_box);
}
int main(void) {
    printf("%lld\n", g);
    printf("%lld\n", box_size());
    long long x = (long long)BTN_LEFT + (long long)sizeof(struct wlr_box) * 2;
    printf("%lld\n", x);
    long long y = 0;
    for (long long i = 0; i < (long long)SIGINT - 1; i++) {
        y += (long long)offsetof(struct wlr_box, width);
    }
    printf("%lld\n", y);
    if ((long long)sizeof(struct wl_listener) > (long long)__alignof__(struct timespec)) {
        printf("%lld\n",
            (long long)sizeof(((struct wl_listener *)0)->notify)
            + (long long)__alignof__(struct timespec));
    } else {
        printf("%lld\n", 0LL);
    }
    printf("%lld\n", (long long)M16C_TEST_DEFINE + 1);
    printf("%lld\n", (long long)WLR_USE_UNSTABLE);
    return 0;
}
"#;
    let reference = run_gcc_oracle(
        dir.path(),
        c_src,
        &include_dirs,
        &["WLR_USE_UNSTABLE", "_GNU_SOURCE", "M16C_TEST_DEFINE=123"],
        &[],
    );
    assert_eq!(
        ours, reference,
        "composed expressions differ from the C reference\nkaze:\n{}\ngcc:\n{}",
        ours, reference
    );
}

#[test]
fn m16c_emit_asm_folds_queries_to_literals() {
    // クエリはコード生成の前に Int リテラルへ置き換わるため、生成された
    // アセンブリに c_sizeof 等の名前は残らない（実行時コスト 0 の担保）。
    let dir = TempDir::new("emit");
    let inc_dir = dir.path().join("inc");
    fs::create_dir_all(&inc_dir).expect("mkdir inc");
    let include_dirs = hibiki_include_dirs(&inc_dir);

    let kz_src = build_kz_program(BATTERY_HEADERS, &battery_body());
    let kz_path = dir.path().join("emit.kz");
    fs::write(&kz_path, &kz_src).expect("write emit.kz");
    let out = stage1_emit_asm(
        build_stage1(),
        &kz_path,
        &include_dirs,
        &["WLR_USE_UNSTABLE", "_GNU_SOURCE"],
    );
    assert!(
        out.status.success(),
        "stage1 --emit-asm failed\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr),
    );
    let asm = String::from_utf8_lossy(&out.stdout);
    assert!(
        asm.contains(".intel_syntax"),
        "assembly must be x86_64 intel syntax, got:\n{}",
        asm
    );
    for name in [
        "c_sizeof",
        "c_alignof",
        "c_offsetof",
        "c_member_size",
        "c_const",
    ] {
        assert!(
            !asm.contains(name),
            "assembly must not mention '{}' — queries fold to literals",
            name
        );
    }
}

#[test]
fn m16c_cinclude_without_queries() {
    // クエリが 1 個も無くても cinclude はヘッダの前処理・解析を行う
    // （設計書 D8: 壊れたヘッダを黙って通さない）。解析が無事なら、
    // プログラムは通常どおりコンパイル・実行できる。
    // 成功側は実物の <wlr/util/box.h>（ダミーのヘッダは作らない。
    // 工程 02 の点検 1.1 の反映）。
    let dir = TempDir::new("inert");
    let inc_dir = dir.path().join("inc");
    fs::create_dir_all(&inc_dir).expect("mkdir inc");
    let include_dirs = hibiki_include_dirs(&inc_dir);

    let good = "cinclude \"wlr/util/box.h\"\n\nmain() {\n    print(7)\n}\n";
    let kz_path = dir.path().join("good.kz");
    fs::write(&kz_path, good).expect("write good.kz");
    let bin = dir.path().join("good_bin");
    let out = stage1_compile(
        build_stage1(),
        &kz_path,
        &bin,
        &include_dirs,
        &["WLR_USE_UNSTABLE", "_GNU_SOURCE"],
        &[],
        &[],
    );
    assert!(
        out.status.success(),
        "stage1 must compile a cinclude program without queries\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr),
    );
    let run = run_binary(&bin);
    assert!(run.status.success(), "good.kz binary failed");
    assert_eq!(
        String::from_utf8_lossy(&run.stdout).trim(),
        "7",
        "good.kz must print its own literal"
    );

    // ヘッダの解析エラーはヘッダの行で止まる。クエリが無くても黙って通さない。
    // bad.h はエラー位置確認用の小さな入力（設計書が認める例外。期待値の
    // 作成には使わない）。
    let hdr_dir = dir.path().join("h");
    fs::create_dir_all(&hdr_dir).expect("mkdir h");
    fs::write(hdr_dir.join("bad.h"), "int ok_var;\n_Atomic int a;\n").expect("write bad.h");
    let dirs: Vec<String> = vec![hdr_dir.to_string_lossy().into_owned()];

    let bad = "cinclude \"bad.h\"\n\nmain() {\n    print(7)\n}\n";
    let bad_path = dir.path().join("bad.kz");
    fs::write(&bad_path, bad).expect("write bad.kz");
    let out = stage1_compile(
        build_stage1(),
        &bad_path,
        &dir.path().join("bad_bin"),
        &dirs,
        &[],
        &[],
        &[],
    );
    assert!(
        !out.status.success(),
        "a cinclude of an unparseable header must stop even with no queries"
    );
    assert_eq!(
        out.status.code(),
        Some(1),
        "the header analysis error must exit(1)"
    );
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        stderr.contains("bad.h:2:"),
        "the error must point into the header, got:\n{}",
        stderr
    );
    assert!(
        stderr.contains("kaze-cparse: "),
        "the error must carry the kaze-cparse prefix, got:\n{}",
        stderr
    );
    assert!(
        String::from_utf8_lossy(&out.stdout).trim().is_empty(),
        "stdout must stay empty, got:\n{}",
        String::from_utf8_lossy(&out.stdout)
    );
}

#[test]
fn m16c_errors() {
    let dir = TempDir::new("errs");
    let inc_dir = dir.path().join("inc");
    fs::create_dir_all(&inc_dir).expect("mkdir inc");
    let include_dirs = hibiki_include_dirs(&inc_dir);

    // ---- 値の評価の失敗: kaze-cparse: 接頭辞 + Kaze ソースの呼び出し行
    //      （列番号は付かない。設計書「変える動作 6」の表の 1 行目） ----

    // 見つからない定数。
    assert_compile_fails(
        "cinclude \"wlr/util/box.h\"\n\nmain() {\n    print(c_const(\"NO_SUCH_CONSTANT\"))\n}\n",
        &include_dirs,
        &["kaze-cparse: ", "main.kz:4: ", "NO_SUCH_CONSTANT"],
    );

    // 見つからないメンバー。
    assert_compile_fails(
        "cinclude \"wlr/util/box.h\"\n\nmain() {\n    print(c_offsetof(\"struct wlr_box\", \"no_such_member\"))\n}\n",
        &include_dirs,
        &["kaze-cparse: ", "main.kz:4: ", "no_such_member"],
    );

    // 見つからない（定義の無い）構造体。
    assert_compile_fails(
        "cinclude \"wlr/util/box.h\"\n\nmain() {\n    print(c_sizeof(\"struct no_such_struct\"))\n}\n",
        &include_dirs,
        &["kaze-cparse: ", "main.kz:4: ", "no_such_struct"],
    );

    // ---- 値の評価の失敗の広がり（再点検 2.4）: クエリごとに同じ経路を通る
    //      ことの担保。不完全型（struct wlr_keyboard_group は
    //      wlr/types/wlr_keyboard.h で前方参照だけが見える。TU の中に定義が
    //      無い）、非構造体型への offsetof、未知の型・メンバーへの
    //      c_member_size。 ----

    // c_alignof の不完全型（sizeof と同じ cparse_type_align の経路）。
    assert_compile_fails(
        "cinclude \"wlr/types/wlr_keyboard.h\"\n\nmain() {\n    print(c_alignof(\"struct wlr_keyboard_group\"))\n}\n",
        &include_dirs,
        &["kaze-cparse: ", "main.kz:4: ", "type 'struct wlr_keyboard_group' is incomplete"],
    );

    // c_offsetof の非構造体型。
    assert_compile_fails(
        "cinclude \"wlr/util/box.h\"\n\nmain() {\n    print(c_offsetof(\"int\", \"x\"))\n}\n",
        &include_dirs,
        &["kaze-cparse: ", "main.kz:4: ", "offsetof requires a struct or union type"],
    );

    // c_offsetof の不完全型（offsetof の歩き方の経路）。
    assert_compile_fails(
        "cinclude \"wlr/types/wlr_keyboard.h\"\n\nmain() {\n    print(c_offsetof(\"struct wlr_keyboard_group\", \"x\"))\n}\n",
        &include_dirs,
        &["kaze-cparse: ", "main.kz:4: ", "struct 'wlr_keyboard_group' not found"],
    );

    // c_offsetof の未知の型。
    assert_compile_fails(
        "cinclude \"wlr/util/box.h\"\n\nmain() {\n    print(c_offsetof(\"struct no_such_struct\", \"x\"))\n}\n",
        &include_dirs,
        &["kaze-cparse: ", "main.kz:4: ", "struct 'no_such_struct' not found"],
    );

    // c_member_size の未知の型。
    assert_compile_fails(
        "cinclude \"wlr/util/box.h\"\n\nmain() {\n    print(c_member_size(\"struct no_such_struct\", \"x\"))\n}\n",
        &include_dirs,
        &["kaze-cparse: ", "main.kz:4: ", "struct 'no_such_struct' not found"],
    );

    // c_member_size の未知のメンバー。
    assert_compile_fails(
        "cinclude \"wlr/util/box.h\"\n\nmain() {\n    print(c_member_size(\"struct wlr_box\", \"no_such_member\"))\n}\n",
        &include_dirs,
        &["kaze-cparse: ", "main.kz:4: ", "member 'no_such_member' not found"],
    );

    // c_member_size の不完全型（offsetof と同じ歩き方の経路）。
    assert_compile_fails(
        "cinclude \"wlr/types/wlr_keyboard.h\"\n\nmain() {\n    print(c_member_size(\"struct wlr_keyboard_group\", \"x\"))\n}\n",
        &include_dirs,
        &["kaze-cparse: ", "main.kz:4: ", "struct 'wlr_keyboard_group' not found"],
    );

    // 型名として解析できない文字列。
    assert_compile_fails(
        "cinclude \"wlr/util/box.h\"\n\nmain() {\n    print(c_sizeof(\"12345\"))\n}\n",
        &include_dirs,
        &["kaze-cparse: ", "main.kz:4: ", "type specifier"],
    );

    // sizeof(void)（void はポインタを伴うときだけ有効。--layout と同じ）。
    assert_compile_fails(
        "cinclude \"wlr/util/box.h\"\n\nmain() {\n    print(c_sizeof(\"void\"))\n}\n",
        &include_dirs,
        &["kaze-cparse: ", "main.kz:4: ", "sizeof(void)"],
    );

    // ビットフィールドへの c_offsetof と c_member_size（gcc も offsetof を
    // 拒否する）。bf.h はエラー位置確認用の小さな入力。
    {
        let hdr_dir = dir.path().join("bf_h");
        fs::create_dir_all(&hdr_dir).expect("mkdir bf_h");
        fs::write(hdr_dir.join("bf.h"), "struct B { int a:3; int x; };\n").expect("write bf.h");
        let dirs: Vec<String> = vec![hdr_dir.to_string_lossy().into_owned()];
        assert_compile_fails(
            "cinclude \"bf.h\"\n\nmain() {\n    print(c_offsetof(\"struct B\", \"a\"))\n}\n",
            &dirs,
            &["kaze-cparse: ", "main.kz:4: ", "bit-field"],
        );
        assert_compile_fails(
            "cinclude \"bf.h\"\n\nmain() {\n    print(c_member_size(\"struct B\", \"a\"))\n}\n",
            &dirs,
            &["kaze-cparse: ", "main.kz:4: ", "bit-field"],
        );
    }

    // パスの [n] 添字（--layout と同じ array subscript エラー。gcc の
    // offsetof と同じく拒否する）。
    assert_compile_fails(
        "cinclude \"wlr/types/wlr_keyboard.h\"\n\nmain() {\n    print(c_offsetof(\"struct wlr_keyboard\", \"keycodes[0]\"))\n}\n",
        &include_dirs,
        &["kaze-cparse: ", "main.kz:4: ", "array subscript is not supported in offsetof"],
    );

    // 壊れたメンバーパス（a..b）。パスの解析は --layout と同じ手続き
    // （cparse.kz の ident (. ident)* の歩き方）なので、これも値の評価
    // エラー（kaze-cparse:、列番号無し）として呼び出し行で止まる
    // （再点検 2.3。設計書「変える動作 6」でこの分類に統一）。
    assert_compile_fails(
        "cinclude \"wlr/util/box.h\"\n\nmain() {\n    print(c_offsetof(\"struct wlr_box\", \"a..b\"))\n}\n",
        &include_dirs,
        &["kaze-cparse: ", "main.kz:4: ", "invalid offsetof path"],
    );

    // 関数形式マクロへの c_const。実物 /usr/include/signal.h:168 の sigmask
    // （#define sigmask(sig) ...。__USE_MISC の下で見える）はオブジェクト
    // マクロではないので、cparse_const_lookup が呼び出し行で拒否する
    // （cparse.kz の "is not an object-like constant"）。マクロ表の経路の
    // 実物での確認（再点検 2.5）。
    assert_compile_fails(
        "cinclude \"signal.h\"\n\nmain() {\n    print(c_const(\"sigmask\"))\n}\n",
        &include_dirs,
        &["kaze-cparse: ", "main.kz:4: ", "macro 'sigmask' is not an object-like constant"],
    );

    // 空本体のマクロ。値省略の -D WLR_USE_UNSTABLE は 1 と定義されるため
    // 空本体ではない（cpp_add_define の value = "1"、selfhost/cpp.kz:871。
    // 工程 01 の指摘 2）。空本体は次の 2 形だけで作る:
    //   (a) ヘッダ内の #define EMPTY（本体のトークンが無い。empty.h は
    //       エラー位置確認用の小さな入力）。
    //   (b) -D EMPTY=（値が空文字列。selfhost/cpp.kz:876-881）。
    // どちらも c_const のマクロ表の経路で macro 'EMPTY' has an empty body
    // （cparse.kz:2329-2330）として呼び出し行で止まる。値省略の
    // -D WLR_USE_UNSTABLE が 1 として読めることはテスト 4 が gcc
    // オラクルとの一致で固定する（ヘッダの #ifndef ゲートは空本体でも
    // 通るため、値の経路だけがこの意味論を観測できる）。
    {
        let hdr_dir = dir.path().join("empty_h");
        fs::create_dir_all(&hdr_dir).expect("mkdir empty_h");
        fs::write(hdr_dir.join("empty.h"), "#define EMPTY\n").expect("write empty.h");
        let dirs: Vec<String> = vec![hdr_dir.to_string_lossy().into_owned()];
        assert_compile_fails(
            "cinclude \"empty.h\"\n\nmain() {\n    print(c_const(\"EMPTY\"))\n}\n",
            &dirs,
            &["kaze-cparse: ", "main.kz:4: ", "macro 'EMPTY' has an empty body"],
        );
    }
    assert_compile_fails_with_defines(
        "cinclude \"wlr/util/box.h\"\n\nmain() {\n    print(c_const(\"EMPTY\"))\n}\n",
        &include_dirs,
        &["WLR_USE_UNSTABLE", "EMPTY="],
        &["kaze-cparse: ", "main.kz:4: ", "macro 'EMPTY' has an empty body"],
    );

    // ---- ヘッダ内部の解析できない構文（_Atomic）: ヘッダの行 ----
    {
        let hdr_dir = dir.path().join("atomic_h");
        fs::create_dir_all(&hdr_dir).expect("mkdir atomic_h");
        fs::write(hdr_dir.join("bad.h"), "int ok_var;\n_Atomic int a;\n").expect("write bad.h");
        let dirs: Vec<String> = vec![hdr_dir.to_string_lossy().into_owned()];
        assert_compile_fails(
            "cinclude \"bad.h\"\n\nmain() {\n    print(c_sizeof(\"int\"))\n}\n",
            &dirs,
            &["kaze-cparse: ", "bad.h:2:"],
        );
    }

    // ---- Kaze 側の引数の形: file:line:col + 設計書 §6 のメッセージ本文 ----

    // 引数が文字列リテラルでない（c_sizeof）。
    assert_compile_fails(
        "cinclude \"wlr/util/box.h\"\n\nmain() {\n    s = \"struct wlr_box\"\n    print(c_sizeof(s))\n}\n",
        &include_dirs,
        &["main.kz:5:11: c_sizeof requires a string literal argument"],
    );

    // 引数が文字列リテラルでない（c_alignof）。
    assert_compile_fails(
        "cinclude \"wlr/util/box.h\"\n\nmain() {\n    s = \"struct wlr_box\"\n    print(c_alignof(s))\n}\n",
        &include_dirs,
        &["main.kz:5:11: c_alignof requires a string literal argument"],
    );

    // 第 2 引数が文字列リテラルでない（c_offsetof）。
    assert_compile_fails(
        "cinclude \"wlr/util/box.h\"\n\nmain() {\n    s = \"width\"\n    print(c_offsetof(\"struct wlr_box\", s))\n}\n",
        &include_dirs,
        &["main.kz:5:11: c_offsetof requires 2 string literal arguments"],
    );

    // 第 1 引数が文字列リテラルでない（c_offsetof・c_member_size）と
    // 第 2 引数が文字列リテラルでない（c_member_size）。再点検 2.3。
    assert_compile_fails(
        "cinclude \"wlr/util/box.h\"\n\nmain() {\n    s = \"struct wlr_box\"\n    print(c_offsetof(s, \"x\"))\n}\n",
        &include_dirs,
        &["main.kz:5:11: c_offsetof requires 2 string literal arguments"],
    );
    assert_compile_fails(
        "cinclude \"wlr/util/box.h\"\n\nmain() {\n    s = \"struct wlr_box\"\n    print(c_member_size(s, \"x\"))\n}\n",
        &include_dirs,
        &["main.kz:5:11: c_member_size requires 2 string literal arguments"],
    );
    assert_compile_fails(
        "cinclude \"wlr/util/box.h\"\n\nmain() {\n    s = \"width\"\n    print(c_member_size(\"struct wlr_box\", s))\n}\n",
        &include_dirs,
        &["main.kz:5:11: c_member_size requires 2 string literal arguments"],
    );

    // 引数の個数（c_const 0 個・2 個、c_offsetof 1 個、c_member_size 1 個）。
    assert_compile_fails(
        "cinclude \"wlr/util/box.h\"\n\nmain() {\n    print(c_const())\n}\n",
        &include_dirs,
        &["main.kz:4:11: c_const requires 1 string literal argument"],
    );
    assert_compile_fails(
        "cinclude \"wlr/util/box.h\"\n\nmain() {\n    print(c_const(\"SIGINT\", \"SIGTERM\"))\n}\n",
        &include_dirs,
        &["main.kz:4:11: c_const requires 1 string literal argument"],
    );
    assert_compile_fails(
        "cinclude \"wlr/util/box.h\"\n\nmain() {\n    print(c_offsetof(\"struct wlr_box\"))\n}\n",
        &include_dirs,
        &["main.kz:4:11: c_offsetof requires 2 string literal arguments"],
    );
    assert_compile_fails(
        "cinclude \"wlr/util/box.h\"\n\nmain() {\n    print(c_member_size(\"struct wlr_box\"))\n}\n",
        &include_dirs,
        &["main.kz:4:11: c_member_size requires 2 string literal arguments"],
    );

    // 引数の個数の残りの組み合わせ（再点検 2.3）: c_sizeof / c_alignof の
    // 0 個・2 個、c_offsetof / c_member_size の 0 個・3 個。
    assert_compile_fails(
        "cinclude \"wlr/util/box.h\"\n\nmain() {\n    print(c_sizeof())\n}\n",
        &include_dirs,
        &["main.kz:4:11: c_sizeof requires 1 string literal argument"],
    );
    assert_compile_fails(
        "cinclude \"wlr/util/box.h\"\n\nmain() {\n    print(c_sizeof(\"int\", \"int\"))\n}\n",
        &include_dirs,
        &["main.kz:4:11: c_sizeof requires 1 string literal argument"],
    );
    assert_compile_fails(
        "cinclude \"wlr/util/box.h\"\n\nmain() {\n    print(c_alignof())\n}\n",
        &include_dirs,
        &["main.kz:4:11: c_alignof requires 1 string literal argument"],
    );
    assert_compile_fails(
        "cinclude \"wlr/util/box.h\"\n\nmain() {\n    print(c_alignof(\"int\", \"int\"))\n}\n",
        &include_dirs,
        &["main.kz:4:11: c_alignof requires 1 string literal argument"],
    );
    assert_compile_fails(
        "cinclude \"wlr/util/box.h\"\n\nmain() {\n    print(c_offsetof())\n}\n",
        &include_dirs,
        &["main.kz:4:11: c_offsetof requires 2 string literal arguments"],
    );
    assert_compile_fails(
        "cinclude \"wlr/util/box.h\"\n\nmain() {\n    print(c_offsetof(\"struct wlr_box\", \"x\", \"y\"))\n}\n",
        &include_dirs,
        &["main.kz:4:11: c_offsetof requires 2 string literal arguments"],
    );
    assert_compile_fails(
        "cinclude \"wlr/util/box.h\"\n\nmain() {\n    print(c_member_size())\n}\n",
        &include_dirs,
        &["main.kz:4:11: c_member_size requires 2 string literal arguments"],
    );
    assert_compile_fails(
        "cinclude \"wlr/util/box.h\"\n\nmain() {\n    print(c_member_size(\"struct wlr_box\", \"x\", \"y\"))\n}\n",
        &include_dirs,
        &["main.kz:4:11: c_member_size requires 2 string literal arguments"],
    );

    // 空文字列の型名・メンバーパス。
    assert_compile_fails(
        "cinclude \"wlr/util/box.h\"\n\nmain() {\n    print(c_sizeof(\"\"))\n}\n",
        &include_dirs,
        &["main.kz:4:11: c_sizeof requires a non-empty type name"],
    );
    assert_compile_fails(
        "cinclude \"wlr/util/box.h\"\n\nmain() {\n    print(c_offsetof(\"struct wlr_box\", \"\"))\n}\n",
        &include_dirs,
        &["main.kz:4:11: c_offsetof requires a non-empty member path"],
    );
    assert_compile_fails(
        "cinclude \"wlr/util/box.h\"\n\nmain() {\n    print(c_member_size(\"struct wlr_box\", \"\"))\n}\n",
        &include_dirs,
        &["main.kz:4:11: c_member_size requires a non-empty member path"],
    );

    // 空文字列の残りの組み合わせ（再点検 2.3）: c_alignof("") と
    // c_member_size("", "x")。
    assert_compile_fails(
        "cinclude \"wlr/util/box.h\"\n\nmain() {\n    print(c_alignof(\"\"))\n}\n",
        &include_dirs,
        &["main.kz:4:11: c_alignof requires a non-empty type name"],
    );
    assert_compile_fails(
        "cinclude \"wlr/util/box.h\"\n\nmain() {\n    print(c_member_size(\"\", \"x\"))\n}\n",
        &include_dirs,
        &["main.kz:4:11: c_member_size requires a non-empty type name"],
    );

    // c_const の引数が 1 個の識別子でない（空白入り、空文字列）。
    assert_compile_fails(
        "cinclude \"wlr/util/box.h\"\n\nmain() {\n    print(c_const(\"BTN LEFT\"))\n}\n",
        &include_dirs,
        &["main.kz:4:11: c_const requires a single identifier name"],
    );
    assert_compile_fails(
        "cinclude \"wlr/util/box.h\"\n\nmain() {\n    print(c_const(\"\"))\n}\n",
        &include_dirs,
        &["main.kz:4:11: c_const requires a single identifier name"],
    );

    // ---- cinclude の形・置き場所・予約 ----

    // cinclude のヘッダが -I に見つからない: 宣言の位置（file:line:col）で止まる。
    assert_compile_fails(
        "cinclude \"no_such_header_zzz.h\"\n\nmain() {\n    print(1)\n}\n",
        &include_dirs,
        &["main.kz:1:1: cannot find C header 'no_such_header_zzz.h'"],
    );

    // cinclude の後が文字列でない（Kaze 側の構文エラー）。
    assert_compile_fails(
        "cinclude 42\n\nmain() {\n    print(1)\n}\n",
        &include_dirs,
        &["main.kz:1:10: expected a C header path after 'cinclude'"],
    );

    // cinclude の直後にトークンが無い。
    assert_compile_fails(
        "cinclude\n\nmain() {\n    print(1)\n}\n",
        &include_dirs,
        &["main.kz:1:", "expected a C header path after 'cinclude'"],
    );

    // 関数本体の中の cinclude は書けない（parse_stmt の既存の構文エラー）。
    assert_compile_fails(
        "cinclude \"wlr/util/box.h\"\n\nmain() {\n    cinclude \"wlr/util/box.h\"\n    print(1)\n}\n",
        &include_dirs,
        &["main.kz:4:5: expected statement"],
    );

    // cinclude があるとき 5 つの名前は予約される。同名の関数定義はエラー。
    assert_compile_fails(
        "cinclude \"wlr/util/box.h\"\n\nc_const() {\n    print(1)\n}\n\nmain() {\n    print(2)\n}\n",
        &include_dirs,
        &["main.kz:3:1: c_const is reserved by cinclude"],
    );

    // 同名の extern 定義もエラー（点検 2.5-15）。
    assert_compile_fails(
        "cinclude \"wlr/util/box.h\"\n\nextern \"c_const\" c_const(x: int) int\n\nmain() {\n    print(2)\n}\n",
        &include_dirs,
        &["main.kz:3:1: c_const is reserved by cinclude"],
    );

    // 予約は 5 つの名前すべてに効く（再点検 2.2）。c_const 以外の 4 つの
    // 関数定義も、それぞれの定義位置で同じメッセージで止まる。
    assert_compile_fails(
        "cinclude \"wlr/util/box.h\"\n\nc_sizeof(x: int) int {\n    return x\n}\n\nmain() {\n    print(2)\n}\n",
        &include_dirs,
        &["main.kz:3:1: c_sizeof is reserved by cinclude"],
    );
    assert_compile_fails(
        "cinclude \"wlr/util/box.h\"\n\nc_alignof(x: int) int {\n    return x\n}\n\nmain() {\n    print(2)\n}\n",
        &include_dirs,
        &["main.kz:3:1: c_alignof is reserved by cinclude"],
    );
    assert_compile_fails(
        "cinclude \"wlr/util/box.h\"\n\nc_offsetof(x: int) int {\n    return x\n}\n\nmain() {\n    print(2)\n}\n",
        &include_dirs,
        &["main.kz:3:1: c_offsetof is reserved by cinclude"],
    );
    assert_compile_fails(
        "cinclude \"wlr/util/box.h\"\n\nc_member_size(x: int) int {\n    return x\n}\n\nmain() {\n    print(2)\n}\n",
        &include_dirs,
        &["main.kz:3:1: c_member_size is reserved by cinclude"],
    );

    // extern 定義も c_const 以外の名前で同じ経路で止まる。
    assert_compile_fails(
        "cinclude \"wlr/util/box.h\"\n\nextern \"c_sizeof\" c_sizeof(x: int) int\n\nmain() {\n    print(2)\n}\n",
        &include_dirs,
        &["main.kz:3:1: c_sizeof is reserved by cinclude"],
    );

    // 同名の定義が cinclude より前にあっても、報告される位置は定義の
    // 位置（予約の検査は読み込みの後で一括なので、書いた順は無関係）。
    assert_compile_fails(
        "c_const() {\n    print(1)\n}\n\ncinclude \"wlr/util/box.h\"\n\nmain() {\n    print(2)\n}\n",
        &include_dirs,
        &["main.kz:1:1: c_const is reserved by cinclude"],
    );

    // ---- cinclude が無いプログラムでの c_* 呼び出しは通常の関数呼び出し ----

    // 未定義関数で止まる（設計書 D5: cinclude が無ければ意味が変わらない）。
    // 位置は sema の file:line:col（selfhost/sema.kz:929 と同じ書式）。
    assert_compile_fails(
        "main() {\n    print(c_sizeof(\"struct wlr_box\"))\n}\n",
        &include_dirs,
        &["main.kz:2:11: call to undefined function 'c_sizeof'"],
    );
}

#[test]
fn m16c_fits_in_2gb_and_time_limit() {
    // wlr_glue.c の #include 一式（hibiki/wlr_glue.c:7-44、35 個）を
    // cinclude したプログラムを、ulimit -v 2097152（2 GB）と 30 秒（暫定）の
    // 上限内でコンパイル・実行できること。値の内容は
    // m16c_queries_match_gcc_for_real_headers が同じクエリで担保する。
    // 時間上限は timeout（GNU coreutils）で強制する（再点検 2.9）: 30 秒を
    // 過ぎるとプロセスが打ち切られ、終了コード 124 でこの検査が必ず落ちる。
    // 「完了後に経過時間を測るだけ」だと、コンパイルがハングしたときに
    // テスト自体が終わらないため。メモリ上限は ulimit -v（超えたらプロセス
    // が殺される）で強制する。-D は wlr_glue.c:4-5 と同じ 2 個
    // （再点検 1.2）。
    let dir = TempDir::new("mem");
    let inc_dir = dir.path().join("inc");
    fs::create_dir_all(&inc_dir).expect("mkdir inc");
    generate_xdg_shell_header(&inc_dir);
    let include_dirs = hibiki_include_dirs(&inc_dir);

    let kz_src = build_kz_program(RESOURCE_HEADERS, &battery_body());
    let kz_path = dir.path().join("resource.kz");
    fs::write(&kz_path, &kz_src).expect("write resource.kz");
    let bin = dir.path().join("resource_bin");

    let mut cmd = Command::new("sh");
    cmd.arg("-c").arg(format!(
        "ulimit -v {}; exec timeout {} \"$0\" \"$@\"",
        MEMORY_LIMIT_KB,
        TIME_LIMIT_SECS as u64,
    ))
        .arg(build_stage1())
        .env("KAZE_RUNTIME_C", runtime_c_path())
        .arg(&kz_path)
        .arg("-o")
        .arg(&bin);
    for d in &include_dirs {
        cmd.arg("-I").arg(d);
    }
    cmd.arg("-D").arg("WLR_USE_UNSTABLE");
    cmd.arg("-D").arg("_GNU_SOURCE");

    let start = Instant::now();
    let out = cmd.output().expect("failed to run stage1 under ulimit");
    let elapsed = start.elapsed();

    assert!(
        out.status.success(),
        "stage1 did not finish within {} KB of virtual memory and {}s (exit: {:?})\nstderr:\n{}",
        MEMORY_LIMIT_KB,
        TIME_LIMIT_SECS as u64,
        out.status.code(),
        String::from_utf8_lossy(&out.stderr),
    );
    assert!(
        elapsed.as_secs_f64() < TIME_LIMIT_SECS,
        "compiling the full header set took {:.2}s, over the {}s limit",
        elapsed.as_secs_f64(),
        TIME_LIMIT_SECS,
    );

    let run = run_binary(&bin);
    assert!(
        run.status.success(),
        "resource program failed\nstderr:\n{}",
        String::from_utf8_lossy(&run.stderr),
    );
    let stdout = String::from_utf8(run.stdout).expect("non-utf8 resource output");
    let lines = stdout.lines().filter(|l| !l.trim().is_empty()).count();
    assert_eq!(
        lines,
        QUERIES.len(),
        "resource program printed {} values for {} queries",
        lines,
        QUERIES.len()
    );
}

#[test]
fn m16c_stage0_rejects_the_new_syntax() {
    // 新しい書き方を受け付けるのは selfhost（Stage 1 以降）だけ
    // （設計書 D6）。Stage 0（Rust 版）は src/ に前処理器・ヘッダパーサが
    // 無いため、cinclude も c_* も位置付きエラーで止まる。黙って別の意味に
    // しないことの担保。メッセージは設計時に Stage 0（src/ は凍結）で実測
    // したもの（点検 1.2 の反映）:
    //   cinclude 行 → '<file>:1:10: expected '('（parse_function が文字列
    //   トークンの位置で拒否。src/main.rs が exit(1)）
    //   c_sizeof 呼び出し → '<file>:2:11: call to undefined function 'c_sizeof''
    //   （src/sema.rs:1824）
    let dir = TempDir::new("stage0");

    // cinclude 行: Stage 0 の文法に無いので、その行の位置で構文エラー。
    let kz_cinclude = "cinclude \"wlr/util/box.h\"\n\nmain() {\n    print(1)\n}\n";
    let p1 = dir.path().join("cinclude.kz");
    fs::write(&p1, kz_cinclude).expect("write cinclude.kz");
    let out = Command::new(kaze_stage0())
        .arg(&p1)
        .arg("-o")
        .arg(dir.path().join("out1"))
        .output()
        .expect("failed to run stage0");
    assert!(
        !out.status.success(),
        "stage0 must not accept the cinclude directive"
    );
    assert_eq!(out.status.code(), Some(1), "stage0 must exit(1)");
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        stderr.contains("cinclude.kz:1:10: expected '('"),
        "stage0 must stop at the cinclude line with a position and the message, got:\n{}",
        stderr
    );
    assert!(
        String::from_utf8_lossy(&out.stdout).trim().is_empty(),
        "stdout must stay empty, got:\n{}",
        String::from_utf8_lossy(&out.stdout)
    );

    // cinclude の無い c_* 呼び出し: 未定義関数として止まる。
    let kz_call = "main() {\n    print(c_sizeof(\"struct wlr_box\"))\n}\n";
    let p2 = dir.path().join("call.kz");
    fs::write(&p2, kz_call).expect("write call.kz");
    let out = Command::new(kaze_stage0())
        .arg(&p2)
        .arg("-o")
        .arg(dir.path().join("out2"))
        .output()
        .expect("failed to run stage0");
    assert!(
        !out.status.success(),
        "stage0 must not accept the c_sizeof builtin"
    );
    assert_eq!(out.status.code(), Some(1), "stage0 must exit(1)");
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        stderr.contains("call.kz:2:11: call to undefined function 'c_sizeof'"),
        "stage0 must reject c_sizeof with the undefined-function diagnostic, got:\n{}",
        stderr
    );
    assert!(
        String::from_utf8_lossy(&out.stdout).trim().is_empty(),
        "stdout must stay empty, got:\n{}",
        String::from_utf8_lossy(&out.stdout)
    );
}

#[test]
fn m16c_cinclude_via_use_and_duplicate() {
    // cinclude の置き場所と共有状態（設計書「変える動作 1」「変える動作 4」）。
    // (A) use したファイルの中の cinclude も有効（load_file が集める）。
    // (B) 同じヘッダの重複 cinclude。time.h と wayland-server-core.h は
    //     どちらも通常のインクルードガード（/usr/include/time.h:22-23、
    //     /usr/include/wayland-server-core.h:26-27）を持つので、この 2 つは
    //     マクロ表が cinclude 間で共有されること（2 回目が空になること）
    //     の観測になる。#pragma once の既読表（st.once / st.included）は
    //     (D) で観測する。
    // (C) use 先と本体の両方に cinclude がある場合、use 先が先に処理
    //     される（load_file は uses の再帰を本体の収集の前に走らせる、
    //     selfhost/main.kz:112-115）。両方の cinclude を解決不能にすると、
    //     先に処理される use 先の位置で止まる（順序が逆なら本体側のヘッダ
    //     名が出る）。失敗経路だけの観測（再点検 2.1）。
    // (D) #pragma once 単独の実物ヘッダ <graphite2/Types.h>
    //     （/usr/include/graphite2/Types.h:3。#ifndef ガードは無い。
    //     typedef と enum gr_encform を定義）。cquery_build が各 cinclude
    //     の前に cpp_include と同じ once / included の確認をしないと、
    //     2 回目の展開が cparse の「redefinition of 'enum gr_encform'」
    //     （タグの二重定義、selfhost/cparse.kz:1655-1660）に落ちる。
    //     このヘッダを 2 回（片方は ./ を付けた別の書き方で）cinclude し
    //     て成功と値の一致で観測する。「./graphite2/Types.h」と
    //     「graphite2/Types.h」は path_normalize（字句正規化、
    //     selfhost/main.kz:40-67）で同じ解決済みパスに畳まれるので、
    //     ./ の違いも正規化の観測になる（再点検 1.3、2.7）。
    // (A)(B)(D) は同じヘッダの gcc オラクルと一致すること（点検 2.1-1、
    // 2.1-6、2.6-19 の反映）。
    let dir = TempDir::new("usedup");
    let inc_dir = dir.path().join("inc");
    fs::create_dir_all(&inc_dir).expect("mkdir inc");
    let include_dirs = hibiki_include_dirs(&inc_dir);
    let headers: &[&str] = &["time.h", "wayland-server-core.h"];
    let exprs: Vec<&str> = vec![
        "sizeof(struct timespec)",
        "offsetof(struct wl_listener, notify)",
    ];

    // (A) use したファイルの中の cinclude。
    let part = "cinclude \"time.h\"\ncinclude \"wayland-server-core.h\"\n";
    let part_path = dir.path().join("part.kz");
    fs::write(&part_path, part).expect("write part.kz");
    let kz_a = "use \"part.kz\"\n\nmain() {\n    print(c_sizeof(\"struct timespec\"))\n    print(c_offsetof(\"struct wl_listener\", \"notify\"))\n}\n";
    let kz_a_path = dir.path().join("via_use.kz");
    fs::write(&kz_a_path, kz_a).expect("write via_use.kz");
    let bin_a = dir.path().join("via_use_bin");
    let out = stage1_compile(
        build_stage1(),
        &kz_a_path,
        &bin_a,
        &include_dirs,
        &["WLR_USE_UNSTABLE", "_GNU_SOURCE"],
        &[],
        &[],
    );
    assert!(
        out.status.success(),
        "stage1 failed to compile a program whose cinclude lives in a use'd file\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr),
    );
    let run = run_binary(&bin_a);
    assert!(
        run.status.success(),
        "via_use program failed\nstderr:\n{}",
        String::from_utf8_lossy(&run.stderr),
    );
    let ours_a = String::from_utf8(run.stdout).expect("non-utf8 via_use output");

    // (B) 同じヘッダの重複 cinclude。
    let kz_b = "cinclude \"time.h\"\ncinclude \"time.h\"\ncinclude \"wayland-server-core.h\"\ncinclude \"wayland-server-core.h\"\n\nmain() {\n    print(c_sizeof(\"struct timespec\"))\n    print(c_offsetof(\"struct wl_listener\", \"notify\"))\n}\n";
    let kz_b_path = dir.path().join("dup.kz");
    fs::write(&kz_b_path, kz_b).expect("write dup.kz");
    let bin_b = dir.path().join("dup_bin");
    let out = stage1_compile(
        build_stage1(),
        &kz_b_path,
        &bin_b,
        &include_dirs,
        &["WLR_USE_UNSTABLE", "_GNU_SOURCE"],
        &[],
        &[],
    );
    assert!(
        out.status.success(),
        "a duplicated cinclude must compile (shared macro table / once table)\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr),
    );
    let run = run_binary(&bin_b);
    assert!(
        run.status.success(),
        "dup program failed\nstderr:\n{}",
        String::from_utf8_lossy(&run.stderr),
    );
    let ours_b = String::from_utf8(run.stdout).expect("non-utf8 dup output");

    // 期待値は gcc オラクル。C 側はガード マクロで 2 回目の #include が
    // 空になるのと同じ意味を 1 回の #include で表す。
    let oracle_src = build_oracle_c(headers, &exprs);
    let reference = run_gcc_oracle(
        dir.path(),
        &oracle_src,
        &include_dirs,
        &["WLR_USE_UNSTABLE", "_GNU_SOURCE"],
        &[],
    );
    assert_eq!(
        ours_a, reference,
        "cinclude in a use'd file differs from the C reference\nkaze:\n{}\ngcc:\n{}",
        ours_a, reference
    );
    assert_eq!(
        ours_b, reference,
        "duplicated cinclude differs from the C reference\nkaze:\n{}\ngcc:\n{}",
        ours_b, reference
    );

    // (C) use 先と本体の両方に cinclude がある場合の順序。両方を解決不能
    // にすると、先に処理される use 先の cinclude の位置（part_order.kz:1）
    // で止まる。本体側の cinclude が先に処理される実装だったら、
    // no_such_header_vzz.h のエラーが先に出るので、この検査で落ちる。
    {
        let part_order = "cinclude \"no_such_header_uzz.h\"\n";
        let part_order_path = dir.path().join("part_order.kz");
        fs::write(&part_order_path, part_order).expect("write part_order.kz");
        let kz_c = "use \"part_order.kz\"\n\ncinclude \"no_such_header_vzz.h\"\n\nmain() {\n    print(1)\n}\n";
        let kz_c_path = dir.path().join("order.kz");
        fs::write(&kz_c_path, kz_c).expect("write order.kz");
        let out = stage1_compile(
            build_stage1(),
            &kz_c_path,
            &dir.path().join("order_bin"),
            &include_dirs,
            &["WLR_USE_UNSTABLE", "_GNU_SOURCE"],
            &[],
            &[],
        );
        assert!(
            !out.status.success(),
            "an unresolvable cinclude (in the use'd file) must fail the compile"
        );
        assert_eq!(
            out.status.code(),
            Some(1),
            "the resolution failure must exit(1)"
        );
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert!(
            stderr.contains("part_order.kz:1:1: cannot find C header 'no_such_header_uzz.h'"),
            "the use'd file's cinclude must be processed (and fail) first, got:\n{}",
            stderr
        );
        assert!(
            !stderr.contains("no_such_header_vzz"),
            "the main file's cinclude must not be reached before the use'd one, got:\n{}",
            stderr
        );
        assert!(
            String::from_utf8_lossy(&out.stdout).trim().is_empty(),
            "stdout must stay empty, got:\n{}",
            String::from_utf8_lossy(&out.stdout)
        );
    }

    // (D) #pragma once 単独の実物ヘッダの重複 cinclude（2 回のうち 1 回は
    // ./ を付けた書き方）。once / included の確認と path_normalize による
    // 同一視が両方観測できる（確認が欠けていたら redefinition エラー、
    // 正規化が欠けていたら 2 回目の展開で同じく redefinition エラー）。
    let kz_d = "cinclude \"graphite2/Types.h\"\ncinclude \"./graphite2/Types.h\"\n\nmain() {\n    print(c_sizeof(\"gr_int32\"))\n    print(c_const(\"gr_utf8\"))\n}\n";
    let kz_d_path = dir.path().join("pragma_once.kz");
    fs::write(&kz_d_path, kz_d).expect("write pragma_once.kz");
    let bin_d = dir.path().join("pragma_once_bin");
    let out = stage1_compile(
        build_stage1(),
        &kz_d_path,
        &bin_d,
        &include_dirs,
        &["WLR_USE_UNSTABLE", "_GNU_SOURCE"],
        &[],
        &[],
    );
    assert!(
        out.status.success(),
        "a duplicated cinclude of a #pragma once header must compile (shared once table + normalized paths)\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr),
    );
    let run = run_binary(&bin_d);
    assert!(
        run.status.success(),
        "pragma_once program failed\nstderr:\n{}",
        String::from_utf8_lossy(&run.stderr),
    );
    let ours_d = String::from_utf8(run.stdout).expect("non-utf8 pragma_once output");
    let oracle_d_src = build_oracle_c(
        &["graphite2/Types.h"],
        &["sizeof(gr_int32)", "gr_utf8"],
    );
    let reference_d = run_gcc_oracle(
        dir.path(),
        &oracle_d_src,
        &include_dirs,
        &["WLR_USE_UNSTABLE", "_GNU_SOURCE"],
        &[],
    );
    assert_eq!(
        ours_d, reference_d,
        "duplicated #pragma once cinclude differs from the C reference\nkaze:\n{}\ngcc:\n{}",
        ours_d, reference_d
    );
}

#[test]
fn m16c_c_names_stay_free_without_cinclude() {
    // cinclude が 1 個も無いプログラムでは、5 つの名前は予約されず
    // 通常の識別子のまま（設計書 D5）。同名のユーザー関数を定義して
    // 呼べる（点検 2.5-16 の反映）。これは「既存のプログラムの意味を
    // 変えない」の直接の担保で、ヘッダ参照の値の一致はテスト 1〜5 が
    // 担う。ここではプログラム自身のリテラル（7）を出力するだけなので、
    // gcc オラクルは使わない（テスト 6 の print(7) と同じ性質）。
    let dir = TempDir::new("free");
    let kz_src = "c_sizeof(x: int) int {\n    return x + 1\n}\n\nc_const() int {\n    return 7\n}\n\nmain() {\n    print(c_sizeof(6))\n    print(c_const())\n}\n";
    let kz_path = dir.path().join("free.kz");
    fs::write(&kz_path, kz_src).expect("write free.kz");
    let bin = dir.path().join("free_bin");
    let out = stage1_compile(build_stage1(), &kz_path, &bin, &[], &[], &[], &[]);
    assert!(
        out.status.success(),
        "a program without cinclude must define c_sizeof / c_const as ordinary functions\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr),
    );
    let run = run_binary(&bin);
    assert!(run.status.success(), "free.kz binary failed");
    assert_eq!(
        String::from_utf8_lossy(&run.stdout).trim(),
        "7\n7",
        "user-defined c_sizeof / c_const must behave as ordinary functions"
    );
}

#[test]
fn m16c_include_resolution() {
    // cinclude のパス解決（設計書「変える動作 1」。点検 2.1-3、2.1-4 の反映）:
    //   * -I を先頭から順に探して先勝ち。
    //   * use と違って .kz ファイル自身のディレクトリは探索しない。
    // (a) の 2 個の order_probe.h は探索順の確認だけに使う小さな入力で、
    // 期待値の供給源にはしない。(b) は実物 box.h の写しで、解析も期待値の
    // 作成にも使わない（見つからないことを確かめるだけ）。
    let dir = TempDir::new("res");
    let dir_a = dir.path().join("a");
    let dir_b = dir.path().join("b");
    fs::create_dir_all(&dir_a).expect("mkdir a");
    fs::create_dir_all(&dir_b).expect("mkdir b");
    // 片方 (a) は解析できない行を含み、もう片方 (b) は解析できる。
    // 先勝ちなら、先頭の -I 側が選ばれる。
    fs::write(dir_a.join("order_probe.h"), "int ok_a;\n_Atomic int a;\n")
        .expect("write a/order_probe.h");
    fs::write(dir_b.join("order_probe.h"), "int ok_b;\n").expect("write b/order_probe.h");
    let src = "cinclude \"order_probe.h\"\n\nmain() {\n    print(c_sizeof(\"int\"))\n}\n";
    let dirs_a_first: Vec<String> = vec![
        dir_a.to_string_lossy().into_owned(),
        dir_b.to_string_lossy().into_owned(),
    ];
    let dirs_b_first: Vec<String> = vec![
        dir_b.to_string_lossy().into_owned(),
        dir_a.to_string_lossy().into_owned(),
    ];

    // -I の先頭が解析できない側: そちらが選ばれて order_probe.h:2 で止まる。
    assert_compile_fails(src, &dirs_a_first, &["kaze-cparse: ", "order_probe.h:2:"]);

    // -I の先頭が解析できる側: そちらが選ばれて普通にビルド・実行できる。
    // sizeof(int) は ABI の固定値（cparse_basic_size、cparse.kz:367-414）で、
    // 値の一致はテスト 1 が同じ文法で担保する。ここではどちらのファイルが
    // 選ばれたかの判定にだけ使う。
    {
        let dir_ok = TempDir::new("res_ok");
        let kz_path = dir_ok.path().join("main.kz");
        fs::write(&kz_path, src).expect("write main.kz");
        let bin = dir_ok.path().join("bin");
        let out = stage1_compile(
            build_stage1(),
            &kz_path,
            &bin,
            &dirs_b_first,
            &["WLR_USE_UNSTABLE", "_GNU_SOURCE"],
            &[],
            &[],
        );
        assert!(
            out.status.success(),
            "the first -I hit (parseable) must be chosen\nstdout:\n{}\nstderr:\n{}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr),
        );
        let run = run_binary(&bin);
        assert!(run.status.success(), "resolved program failed");
        assert_eq!(
            String::from_utf8_lossy(&run.stdout).trim(),
            "4",
            "sizeof(int) is the ABI-fixed 4"
        );
    }

    // (b) .kz の隣は探索しない。実物 box.h の写しを main.kz の隣に置いても、
    // -I に無ければ cinclude は解決に失敗する（use は .kz の隣を見るが、
    // cinclude は C と同じく -I だけ）。
    {
        let dir_adj = TempDir::new("res_adj");
        let real_box = PathBuf::from("/usr/include/wlroots-0.19/wlr/util/box.h");
        assert!(
            real_box.exists(),
            "the real header {:?} must exist (this test never fabricates it)",
            real_box
        );
        let wlr_dir = dir_adj.path().join("wlr").join("util");
        fs::create_dir_all(&wlr_dir).expect("mkdir wlr/util");
        fs::copy(&real_box, wlr_dir.join("box.h"))
            .expect("copy the real box.h next to main.kz");
        let src_adj = "cinclude \"wlr/util/box.h\"\n\nmain() {\n    print(1)\n}\n";
        let kz_path = dir_adj.path().join("main.kz");
        fs::write(&kz_path, src_adj).expect("write main.kz");
        let out = stage1_compile(
            build_stage1(),
            &kz_path,
            &dir_adj.path().join("bin"),
            &[],
            &["WLR_USE_UNSTABLE", "_GNU_SOURCE"],
            &[],
            &[],
        );
        assert!(
            !out.status.success(),
            "a header placed next to the .kz must not be found (only -I is searched)"
        );
        assert_eq!(
            out.status.code(),
            Some(1),
            "the resolution failure must exit(1)"
        );
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert!(
            stderr.contains("main.kz:1:1: cannot find C header 'wlr/util/box.h'"),
            "the failure must be the cinclude resolution at the directive, got:\n{}",
            stderr
        );
        assert!(
            String::from_utf8_lossy(&out.stdout).trim().is_empty(),
            "stdout must stay empty, got:\n{}",
            String::from_utf8_lossy(&out.stdout)
        );
    }
}

#[test]
fn m16c_dump_modes_do_not_process_cinclude() {
    // --dump-tokens / --dump-ast は 1 バイトも変わらない（設計書
    // 「変える動作 2」）。どちらも cinclude の解決もヘッダの前処理も
    // しないので、存在しないヘッダを cinclude したプログラムでも成功する
    // （点検 2.7-20 のうち、この 2 モードについての直接の担保）。
    // --preprocess / --layout の入力は C ファイルで、この 2 モードのコードは
    // M16c で触らない。既存の m16a / m16b テストが回帰を担保する。
    let dir = TempDir::new("dump");
    let kz_src = "cinclude \"no_such_header_zzz.h\"\n\nmain() {\n    print(1)\n}\n";
    let kz_path = dir.path().join("dump.kz");
    fs::write(&kz_path, kz_src).expect("write dump.kz");

    let tokens = stage1_dump_mode(build_stage1(), &kz_path, "--dump-tokens");
    assert!(
        tokens.status.success(),
        "--dump-tokens must not resolve cinclude\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&tokens.stdout),
        String::from_utf8_lossy(&tokens.stderr),
    );
    let tokens_out = String::from_utf8_lossy(&tokens.stdout);
    assert!(
        tokens_out.contains("cinclude"),
        "--dump-tokens must show the cinclude token, got:\n{}",
        tokens_out
    );
    assert!(
        !tokens_out.contains("cannot find"),
        "--dump-tokens must not attempt header resolution, got:\n{}",
        tokens_out
    );

    let ast = stage1_dump_mode(build_stage1(), &kz_path, "--dump-ast");
    assert!(
        ast.status.success(),
        "--dump-ast must not resolve cinclude\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&ast.stdout),
        String::from_utf8_lossy(&ast.stderr),
    );
    let ast_out = String::from_utf8_lossy(&ast.stdout);
    assert!(
        ast_out.contains("fn main"),
        "--dump-ast must print the functions, got:\n{}",
        ast_out
    );
    assert!(
        !ast_out.contains("cannot find"),
        "--dump-ast must not attempt header resolution, got:\n{}",
        ast_out
    );

    // --dump-ast は cinclude を「読むが表示しない」（設計書「変える動作 2」:
    // parse_program は cinclude を Loader の cincs に入れるが、dump_ast の
    // 出力は pack/fn/glob だけ）。実物 <wlr/util/box.h> で成功させて、
    // 出力に cinclude が現れないことを確認する（再点検 2.6）。cincs が
    // 集められていること自体は、コンパイル経路のテスト 10(A)（use 先の
    // cinclude が効く）が担保する。
    {
        let dir_real = TempDir::new("dump_real");
        let kz_real = "cinclude \"wlr/util/box.h\"\n\nmain() {\n    print(1)\n}\n";
        let kz_real_path = dir_real.path().join("real.kz");
        fs::write(&kz_real_path, kz_real).expect("write real.kz");
        let ast = stage1_dump_mode(build_stage1(), &kz_real_path, "--dump-ast");
        assert!(
            ast.status.success(),
            "--dump-ast must accept (read) a real cinclude\nstdout:\n{}\nstderr:\n{}",
            String::from_utf8_lossy(&ast.stdout),
            String::from_utf8_lossy(&ast.stderr),
        );
        let ast_out = String::from_utf8_lossy(&ast.stdout);
        assert!(
            ast_out.contains("fn main"),
            "--dump-ast must print the functions, got:\n{}",
            ast_out
        );
        assert!(
            !ast_out.contains("cinclude"),
            "--dump-ast must not print the cinclude directive, got:\n{}",
            ast_out
        );
    }
}
