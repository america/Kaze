// M16b（設計書 §23.4）: C ヘッダのパーサと構造体の配置計算の受け入れテスト。
//
// パーサと配置計算は `selfhost/cparse.kz` に Kaze で書かれ、`selfhost/main.kz` の
// `--layout` モード（`--preprocess` と同じ前処理を同一プロセスで走らせ、展開済み
// トークン列とマクロ表を受け取る）から呼ばれる。本テストでは Stage 0 で
// `selfhost/main.kz` をビルドした Stage 1 を実行する。
//
// 受け入れ: `wlr_glue.c` 全体（関数本体も含む）が使う構造体の sizeof / メンバーの
// offsetof、ヘッダの定数（enum 9 個 + #define 4 個）の値が、同じ式を `gcc -std=gnu11`
// で計算した値と全部一致する。「本体を含む」は一覧の抽出範囲の話で、探索報告 §5 の
// 一覧（本体の MemberExpr から抽出）を漏れなくテスト側に写す、という意味である。
// テストの入力ファイルは include 一式 + hibiki の型定義ブロック（`wlr_glue.c:46-122`）
// の写しで、関数本体は含めない（設計書 D10: 本体は配置に寄与しない。本体の読み飛ばし
// はヘッダ側の static inline 122 個の本体が担保する）。`wlr_glue.c` は M16d で
// 無くなるため、テストはそのファイルを参照しない。
//
// 期待値は手書きせず、オラクル（同じ入力 + 各クエリを printf する main を
// `gcc -std=gnu11` でコンパイル・実行）から作る。gcc は期待値の作成だけに使い、
// Kaze のビルド・実行の経路では呼ばない。実物のヘッダ（/usr/include 等）を使う。
//
// 配置の規則は x86_64 Linux（System V ABI）だけを対象にする。ビットフィールド、
// packed、aligned、#pragma pack、無名メンバー、配列、入れ子は小さな入力でも
// gcc と突き合わせる。ビットフィールド自体への offsetof は gcc が受け付けない
// ため、sizeof と直後の通常メンバーの offsetof で確かめる。
//
// 解析できない構文や、指定した構造体・メンバー・定数が見つからない場合は、
// 黙って値を出さず（標準出力が空のまま）非ゼロで止まり、stderr に
// `<file>:<line>:` が付くことを確かめる。
//
// `cargo` は `tests/*.rs` を自動発見するためビルド設定への登録は不要
// （M16a と同じ。`run_tests` も変更しない）。

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::OnceLock;
use std::time::Instant;

static COUNTER: AtomicUsize = AtomicUsize::new(0);
static STAGE1: OnceLock<PathBuf> = OnceLock::new();

// 時間上限（暫定）。前処理単体は約 0.74 秒（探索報告 §4.1）。
// 実装後に実測して縮める（設計書「決めた点と理由 D12」）。
const TIME_LIMIT_SECS: f64 = 30.0;

// 仮想メモリの上限(KB)。Kaze ランタイムは文字列を解放しないため、
// 前処理 + パース + 配置計算が 2 GB 以内で終わることを確かめる。
const MEMORY_LIMIT_KB: u64 = 2 * 1024 * 1024;

struct TempDir {
    path: PathBuf,
}

impl TempDir {
    fn new(prefix: &str) -> Self {
        let id = COUNTER.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "kaze_m16b_test_{}_{}_{}",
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

fn build_stage1() -> &'static PathBuf {
    STAGE1.get_or_init(|| {
        let entry = selfhost_main();
        let stage1 = std::env::temp_dir().join(format!("kaze_m16b_stage1_{}", std::process::id()));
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

// ---- 実行ヘルパー ----

// Stage 1 の --layout を実行する。--layout は第一引数形（--layout <input>）で
// 呼び、検索パスは --preprocess と同じ -I、クエリは --queries で渡す。
fn run_stage1_layout(
    stage1: &Path,
    input: &Path,
    include_dirs: &[&str],
    queries_path: &Path,
) -> std::process::Output {
    let mut cmd = Command::new(stage1);
    cmd.env("KAZE_RUNTIME_C", runtime_c_path())
        .arg("--layout")
        .arg(input);
    for d in include_dirs {
        cmd.arg("-I").arg(d);
    }
    cmd.arg("--queries").arg(queries_path);
    cmd.output().expect("failed to run stage1 --layout")
}

// 出力（1 行 1 値、10 進）を整数へパースする。
fn parse_values(stdout: &[u8]) -> Vec<i64> {
    let text = String::from_utf8_lossy(stdout);
    text.lines()
        .filter(|l| !l.trim().is_empty())
        .map(|l| l.trim().parse::<i64>().unwrap_or_else(|_| {
            panic!("non-numeric value line from layout tool: {:?}", l)
        }))
        .collect()
}

// オラクル: 同じ入力ファイルの中身 + stdio/stddef + 各クエリを
// printf("%lld\n", (long long)(クエリ)); する main を -std=gnu11 で
// コンパイル・実行し、値を 1 行ずつ取る。Kaze 側と同じ -I を渡す。
fn run_gcc_layout_oracle(
    dir: &Path,
    input_content: &str,
    include_dirs: &[&str],
    queries: &[&str],
) -> Vec<i64> {
    let mut body = String::new();
    for q in queries {
        body.push_str(&format!("    printf(\"%lld\\n\", (long long)({}));\n", q));
    }
    let oracle_src = format!(
        "{}\n#include <stdio.h>\n#include <stddef.h>\nint main(void) {{\n{}    return 0;\n}}\n",
        input_content, body
    );
    let src_path = dir.join("oracle.c");
    let bin_path = dir.join("oracle_bin");
    fs::write(&src_path, &oracle_src).expect("write oracle source");

    let mut cmd = Command::new("gcc");
    cmd.arg("-std=gnu11");
    for d in include_dirs {
        cmd.arg("-I").arg(d);
    }
    cmd.arg(&src_path).arg("-o").arg(&bin_path);
    let out = cmd.output().expect("failed to run gcc oracle compile");
    assert!(
        out.status.success(),
        "gcc oracle compile failed\nsrc:\n{}\nstderr:\n{}",
        oracle_src,
        String::from_utf8_lossy(&out.stderr),
    );

    let run = Command::new(&bin_path).output().expect("failed to run oracle binary");
    assert!(
        run.status.success(),
        "oracle binary failed\nstderr:\n{}",
        String::from_utf8_lossy(&run.stderr),
    );
    let values = parse_values(&run.stdout);
    assert_eq!(
        values.len(),
        queries.len(),
        "oracle printed {} values for {} queries",
        values.len(),
        queries.len()
    );
    values
}

fn write_tree(root: &Path, files: &[(&str, &str)]) {
    for (rel, content) in files {
        let full = root.join(rel);
        if let Some(parent) = full.parent() {
            fs::create_dir_all(parent).expect("mkdir parent");
        }
        fs::write(&full, content).expect("write file");
    }
}

// 小さな入力で「Kaze の値 == gcc の値」を全クエリ分だけ確かめる。
// クエリファイルの空行と `//` 行は無視されるので、期待値の比較からも除く。
fn assert_layout_matches(
    files: &[(&str, &str)],
    main_file: &str,
    include_dirs: &[&str],
    queries: &[&str],
) {
    let effective: Vec<&str> = queries
        .iter()
        .filter(|q| !q.trim().is_empty() && !q.trim().starts_with("//"))
        .cloned()
        .collect();
    let dir = TempDir::new("layout");
    write_tree(dir.path(), files);
    let input = dir.path().join(main_file);
    let queries_path = dir.path().join("queries.txt");
    fs::write(&queries_path, queries.join("\n") + "\n").expect("write queries");

    let stage1 = build_stage1();
    let out = run_stage1_layout(stage1, &input, include_dirs, &queries_path);
    assert!(
        out.status.success(),
        "stage1 --layout failed (input {})\nstdout:\n{}\nstderr:\n{}",
        main_file,
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr),
    );
    let ours = parse_values(&out.stdout);
    assert_eq!(
        ours.len(),
        effective.len(),
        "layout tool printed {} values for {} queries (input {})",
        ours.len(),
        effective.len(),
        main_file,
    );

    let input_content = fs::read_to_string(&input).expect("read input back");
    let reference = run_gcc_layout_oracle(dir.path(), &input_content, include_dirs, &effective);
    for (i, (a, b)) in ours.iter().zip(reference.iter()).enumerate() {
        assert_eq!(
            a, b,
            "query {} ('{}') mismatch: Kaze {} vs gcc {} (input {})",
            i + 1, effective[i], a, b, main_file
        );
    }
}

// 失敗すべき入力・クエリ: 非ゼロ終了、stderr に file:line、標準出力は空。
fn assert_layout_fails(
    files: &[(&str, &str)],
    main_file: &str,
    include_dirs: &[&str],
    queries: &[&str],
    stderr_must_contain: &str,
) {
    let dir = TempDir::new("layout_err");
    write_tree(dir.path(), files);
    let input = dir.path().join(main_file);
    let queries_path = dir.path().join("queries.txt");
    fs::write(&queries_path, queries.join("\n") + "\n").expect("write queries");

    let stage1 = build_stage1();
    let out = run_stage1_layout(stage1, &input, include_dirs, &queries_path);
    assert!(
        !out.status.success(),
        "stage1 --layout must fail (queries: {:?})",
        queries
    );
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        stderr.contains(stderr_must_contain),
        "stderr must contain {:?}, got:\n{}",
        stderr_must_contain,
        stderr
    );
    assert!(
        stderr.contains("kaze-cparse: "),
        "stderr must carry the kaze-cparse prefix, got:\n{}",
        stderr
    );
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(
        stdout.trim().is_empty(),
        "no values must be printed on failure, got:\n{}",
        stdout
    );
}

// ---- テスト対象の入力 ----

// hibiki/wlr_glue.c:4-44 の写し（#define 2 行 + #include 34 行）。
// wlr_glue.c は M16d で無くなるため、テスト側に写して持つ（M16a と同じ写し）。
const HIBIKI_INCLUDE_SET: &str = r#"#define _GNU_SOURCE
#define WLR_USE_UNSTABLE

#include <errno.h>
#include <signal.h>
#include <stdbool.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <time.h>
#include <unistd.h>
#include <linux/input-event-codes.h>
#include <sys/types.h>
#include <sys/wait.h>

#include <wayland-server-core.h>
#include <wayland-server-protocol.h>

#include <wlr/backend.h>
#include <wlr/backend/headless.h>
#include <wlr/backend/multi.h>
#include <wlr/render/allocator.h>
#include <wlr/render/wlr_renderer.h>
#include <wlr/types/wlr_compositor.h>
#include <wlr/types/wlr_cursor.h>
#include <wlr/types/wlr_data_device.h>
#include <wlr/types/wlr_input_device.h>
#include <wlr/types/wlr_keyboard.h>
#include <wlr/types/wlr_output.h>
#include <wlr/types/wlr_output_layout.h>
#include <wlr/types/wlr_pointer.h>
#include <wlr/types/wlr_scene.h>
#include <wlr/types/wlr_seat.h>
#include <wlr/types/wlr_shm.h>
#include <wlr/types/wlr_subcompositor.h>
#include <wlr/types/wlr_xcursor_manager.h>
#include <wlr/types/wlr_xdg_shell.h>
#include <wlr/util/box.h>

#include <xkbcommon/xkbcommon.h>
"#;

// hibiki/wlr_glue.c:46-122 の写し（コールバック typedef 2 個、前方宣言、
// 構造体 4 個、静的変数 2 個）。本体（関数定義）はパーサが読み飛ばすもので
// 配置に寄与しない（include 一式の前処理出力が本体付き出力の接頭であることを
// 設計時に実測済み）ため写さない。関数本体の読み飛ばしはヘッダ側の
// static inline 122 個が担保する。
const HIBIKI_LAYOUT_BLOCK: &str = r#"typedef int64_t (*kaze_view_callback)(int64_t view_id);
typedef int64_t (*kaze_key_callback)(int64_t mods, int64_t keysym,
	int64_t pressed);

struct hibiki_server;

struct hibiki_view {
	struct wl_list link;
	struct hibiki_server *server;
	struct wlr_xdg_toplevel *toplevel;
	struct wlr_scene_tree *scene_tree;
	struct wl_listener map;
	struct wl_listener unmap;
	struct wl_listener destroy;
	struct wl_listener commit;
	int64_t id;
	bool mapped;
	bool initial_configured;
	int x, y, w, h;
};

struct hibiki_output {
	struct wl_list link;
	struct hibiki_server *server;
	struct wlr_output *output;
	struct wl_listener frame;
	struct wl_listener destroy;
};

struct hibiki_keyboard {
	struct wl_list link;
	struct hibiki_server *server;
	struct wlr_keyboard *keyboard;
	struct wl_listener key;
	struct wl_listener modifiers;
	struct wl_listener destroy;
};

struct hibiki_server {
	struct wl_display *display;
	struct wlr_backend *backend;
	struct wlr_renderer *renderer;
	struct wlr_allocator *allocator;
	struct wlr_compositor *compositor;
	struct wlr_subcompositor *subcompositor;
	struct wlr_data_device_manager *data_device_manager;
	struct wlr_shm *shm;
	struct wlr_output_layout *output_layout;
	struct wlr_scene *scene;
	struct wlr_scene_output_layout *scene_layout;
	struct wlr_xdg_shell *xdg_shell;
	struct wlr_cursor *cursor;
	struct wlr_xcursor_manager *cursor_manager;
	struct wlr_seat *seat;
	struct wl_listener new_output;
	struct wl_listener new_input;
	struct wl_listener new_toplevel;
	struct wl_listener request_cursor;
	struct wl_listener cursor_motion;
	struct wl_listener cursor_motion_absolute;
	struct wl_listener cursor_button;
	struct wl_listener cursor_axis;
	struct wl_listener cursor_frame;
	struct wl_list views;
	struct wl_list outputs;
	struct wl_list keyboards;
	int64_t next_view_id;
	int64_t focused_view;
	size_t pointer_count;
	size_t keyboard_count;
	kaze_view_callback on_map;
	kaze_view_callback on_unmap;
	kaze_key_callback on_key;
};

static struct hibiki_server server;
static const char *server_socket_name;
"#;

// hibiki のビルド（`hibiki/build.sh`）と gcc の既定検索順に合わせた検索パス。
// Stage 1 にもオラクルの gcc にも同じ 7 本を -I として渡す
// （`tests/m16a_preprocess.rs` と同じ方針）。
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

// xdg-shell-protocol.h は .gitignore 対象で、ビルド時に wayland-scanner が作る。
// テスト内で一時ディレクトリに生成し、リポジトリに置かない。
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

// ---- wlr_glue.c が使う構造体・メンバー・定数の一覧（テスト側に写したもの） ----
//
// 出典: 探索報告 §5（wlr_glue.c 本体の全関数から clang の AST で MemberExpr を抽出。
// テスト作成時に wlr_glue.c の `.`/`->` 参照を grep で見直して漏れを確認した）。
// sizeof 33 個、offsetof 131 個、定数 13 個の計 177 クエリ
// （wlr_seat.pointer_state の直接 offset を含む）。

const ACCEPTANCE_QUERIES: &[&str] = &[
    // ---- 定数 13 個（enum 9 個 + #define 4 個） ----
    "BTN_LEFT",
    "CLOCK_MONOTONIC",
    "SIGINT",
    "SIGTERM",
    "WLR_INPUT_DEVICE_KEYBOARD",
    "WLR_INPUT_DEVICE_POINTER",
    "WLR_SCENE_NODE_BUFFER",
    "WL_KEYBOARD_KEY_STATE_PRESSED",
    "WL_POINTER_BUTTON_STATE_PRESSED",
    "WL_SEAT_CAPABILITY_KEYBOARD",
    "WL_SEAT_CAPABILITY_POINTER",
    "XKB_CONTEXT_NO_FLAGS",
    "XKB_KEYMAP_COMPILE_NO_FLAGS",
    // ---- wlr_glue.c 自身の typedef と構造体 ----
    "sizeof(kaze_view_callback)",
    "sizeof(kaze_key_callback)",
    "sizeof(struct hibiki_view)",
    "offsetof(struct hibiki_view, link)",
    "offsetof(struct hibiki_view, server)",
    "offsetof(struct hibiki_view, toplevel)",
    "offsetof(struct hibiki_view, scene_tree)",
    "offsetof(struct hibiki_view, map)",
    "offsetof(struct hibiki_view, unmap)",
    "offsetof(struct hibiki_view, destroy)",
    "offsetof(struct hibiki_view, commit)",
    "offsetof(struct hibiki_view, id)",
    "offsetof(struct hibiki_view, mapped)",
    "offsetof(struct hibiki_view, initial_configured)",
    "offsetof(struct hibiki_view, x)",
    "offsetof(struct hibiki_view, y)",
    "offsetof(struct hibiki_view, w)",
    "offsetof(struct hibiki_view, h)",
    "sizeof(struct hibiki_output)",
    "offsetof(struct hibiki_output, link)",
    "offsetof(struct hibiki_output, server)",
    "offsetof(struct hibiki_output, output)",
    "offsetof(struct hibiki_output, frame)",
    "offsetof(struct hibiki_output, destroy)",
    "sizeof(struct hibiki_keyboard)",
    "offsetof(struct hibiki_keyboard, link)",
    "offsetof(struct hibiki_keyboard, server)",
    "offsetof(struct hibiki_keyboard, keyboard)",
    "offsetof(struct hibiki_keyboard, key)",
    "offsetof(struct hibiki_keyboard, modifiers)",
    "offsetof(struct hibiki_keyboard, destroy)",
    "sizeof(struct hibiki_server)",
    "offsetof(struct hibiki_server, display)",
    "offsetof(struct hibiki_server, backend)",
    "offsetof(struct hibiki_server, renderer)",
    "offsetof(struct hibiki_server, allocator)",
    "offsetof(struct hibiki_server, compositor)",
    "offsetof(struct hibiki_server, subcompositor)",
    "offsetof(struct hibiki_server, data_device_manager)",
    "offsetof(struct hibiki_server, shm)",
    "offsetof(struct hibiki_server, output_layout)",
    "offsetof(struct hibiki_server, scene)",
    "offsetof(struct hibiki_server, scene_layout)",
    "offsetof(struct hibiki_server, xdg_shell)",
    "offsetof(struct hibiki_server, cursor)",
    "offsetof(struct hibiki_server, cursor_manager)",
    "offsetof(struct hibiki_server, seat)",
    "offsetof(struct hibiki_server, new_output)",
    "offsetof(struct hibiki_server, new_input)",
    "offsetof(struct hibiki_server, new_toplevel)",
    "offsetof(struct hibiki_server, request_cursor)",
    "offsetof(struct hibiki_server, cursor_motion)",
    "offsetof(struct hibiki_server, cursor_motion_absolute)",
    "offsetof(struct hibiki_server, cursor_button)",
    "offsetof(struct hibiki_server, cursor_axis)",
    "offsetof(struct hibiki_server, cursor_frame)",
    "offsetof(struct hibiki_server, views)",
    "offsetof(struct hibiki_server, outputs)",
    "offsetof(struct hibiki_server, keyboards)",
    "offsetof(struct hibiki_server, next_view_id)",
    "offsetof(struct hibiki_server, focused_view)",
    "offsetof(struct hibiki_server, pointer_count)",
    "offsetof(struct hibiki_server, keyboard_count)",
    "offsetof(struct hibiki_server, on_map)",
    "offsetof(struct hibiki_server, on_unmap)",
    "offsetof(struct hibiki_server, on_key)",
    // ---- 外部ヘッダの構造体 ----
    "sizeof(struct wl_list)",
    "offsetof(struct wl_list, prev)",
    "offsetof(struct wl_list, next)",
    "sizeof(struct wl_listener)",
    "offsetof(struct wl_listener, link)",
    "offsetof(struct wl_listener, notify)",
    "sizeof(struct wl_signal)",
    "offsetof(struct wl_signal, listener_list)",
    "sizeof(struct wlr_box)",
    "offsetof(struct wlr_box, width)",
    "offsetof(struct wlr_box, height)",
    "sizeof(struct wlr_output_layout)",
    "offsetof(struct wlr_output_layout, outputs)",
    "sizeof(struct wlr_output)",
    "offsetof(struct wlr_output, events.frame)",
    "offsetof(struct wlr_output, events.destroy)",
    "offsetof(struct wlr_output, scale)",
    "offsetof(struct wlr_output, width)",
    "offsetof(struct wlr_output, height)",
    "sizeof(struct wlr_scene)",
    "offsetof(struct wlr_scene, tree)",
    "sizeof(struct wlr_scene_tree)",
    "offsetof(struct wlr_scene_tree, node)",
    "sizeof(struct wlr_scene_node)",
    "offsetof(struct wlr_scene_node, type)",
    "sizeof(struct wlr_scene_surface)",
    "offsetof(struct wlr_scene_surface, surface)",
    "sizeof(struct wlr_surface)",
    "offsetof(struct wlr_surface, events.map)",
    "offsetof(struct wlr_surface, events.unmap)",
    "offsetof(struct wlr_surface, events.destroy)",
    "offsetof(struct wlr_surface, events.commit)",
    "sizeof(struct wlr_xdg_toplevel)",
    "offsetof(struct wlr_xdg_toplevel, base)",
    "sizeof(struct wlr_xdg_surface)",
    "offsetof(struct wlr_xdg_surface, surface)",
    "offsetof(struct wlr_xdg_surface, initialized)",
    "sizeof(struct wlr_xdg_shell)",
    "offsetof(struct wlr_xdg_shell, events.new_toplevel)",
    "sizeof(struct wlr_seat)",
    "offsetof(struct wlr_seat, pointer_state)",
    "offsetof(struct wlr_seat, pointer_state.focused_client)",
    "offsetof(struct wlr_seat, events.request_set_cursor)",
    "sizeof(struct wlr_seat_pointer_state)",
    "offsetof(struct wlr_seat_pointer_state, focused_client)",
    "sizeof(struct wlr_seat_pointer_request_set_cursor_event)",
    "offsetof(struct wlr_seat_pointer_request_set_cursor_event, seat_client)",
    "offsetof(struct wlr_seat_pointer_request_set_cursor_event, surface)",
    "offsetof(struct wlr_seat_pointer_request_set_cursor_event, hotspot_x)",
    "offsetof(struct wlr_seat_pointer_request_set_cursor_event, hotspot_y)",
    "sizeof(struct wlr_backend)",
    "offsetof(struct wlr_backend, events.new_output)",
    "offsetof(struct wlr_backend, events.new_input)",
    "sizeof(struct wlr_input_device)",
    "offsetof(struct wlr_input_device, type)",
    "offsetof(struct wlr_input_device, events.destroy)",
    "sizeof(struct wlr_keyboard)",
    "offsetof(struct wlr_keyboard, keycodes)",
    "offsetof(struct wlr_keyboard, num_keycodes)",
    "offsetof(struct wlr_keyboard, modifiers)",
    "offsetof(struct wlr_keyboard, xkb_state)",
    "offsetof(struct wlr_keyboard, events.key)",
    "offsetof(struct wlr_keyboard, events.modifiers)",
    "sizeof(struct wlr_keyboard_key_event)",
    "offsetof(struct wlr_keyboard_key_event, keycode)",
    "offsetof(struct wlr_keyboard_key_event, state)",
    "offsetof(struct wlr_keyboard_key_event, time_msec)",
    "sizeof(struct wlr_pointer)",
    "offsetof(struct wlr_pointer, base)",
    "sizeof(struct wlr_pointer_motion_event)",
    "offsetof(struct wlr_pointer_motion_event, pointer)",
    "offsetof(struct wlr_pointer_motion_event, delta_x)",
    "offsetof(struct wlr_pointer_motion_event, delta_y)",
    "offsetof(struct wlr_pointer_motion_event, time_msec)",
    "sizeof(struct wlr_pointer_motion_absolute_event)",
    "offsetof(struct wlr_pointer_motion_absolute_event, pointer)",
    "offsetof(struct wlr_pointer_motion_absolute_event, x)",
    "offsetof(struct wlr_pointer_motion_absolute_event, y)",
    "offsetof(struct wlr_pointer_motion_absolute_event, time_msec)",
    "sizeof(struct wlr_pointer_button_event)",
    "offsetof(struct wlr_pointer_button_event, state)",
    "offsetof(struct wlr_pointer_button_event, button)",
    "offsetof(struct wlr_pointer_button_event, time_msec)",
    "sizeof(struct wlr_pointer_axis_event)",
    "offsetof(struct wlr_pointer_axis_event, time_msec)",
    "offsetof(struct wlr_pointer_axis_event, orientation)",
    "offsetof(struct wlr_pointer_axis_event, delta)",
    "offsetof(struct wlr_pointer_axis_event, delta_discrete)",
    "offsetof(struct wlr_pointer_axis_event, source)",
    "offsetof(struct wlr_pointer_axis_event, relative_direction)",
    "sizeof(struct wlr_cursor)",
    "offsetof(struct wlr_cursor, x)",
    "offsetof(struct wlr_cursor, y)",
    "offsetof(struct wlr_cursor, events.motion)",
    "offsetof(struct wlr_cursor, events.motion_absolute)",
    "offsetof(struct wlr_cursor, events.button)",
    "offsetof(struct wlr_cursor, events.axis)",
    "offsetof(struct wlr_cursor, events.frame)",
];

// 受け入れ一式（xdg-shell-protocol.h の生成、入力とクエリの配置）を組み立てる。
struct AcceptanceFixture {
    dir: TempDir,
    input: PathBuf,
    queries_path: PathBuf,
    include_dirs: Vec<String>,
    input_content: String,
}

fn acceptance_fixture(prefix: &str) -> AcceptanceFixture {
    let dir = TempDir::new(prefix);
    let inc_dir = dir.path().join("inc");
    fs::create_dir_all(&inc_dir).expect("mkdir inc");
    generate_xdg_shell_header(&inc_dir);

    let input_content = format!("{}\n{}", HIBIKI_INCLUDE_SET, HIBIKI_LAYOUT_BLOCK);
    let input = dir.path().join("wlr_glue_layout.c");
    fs::write(&input, &input_content).expect("write input");
    let queries_path = dir.path().join("queries.txt");
    fs::write(&queries_path, ACCEPTANCE_QUERIES.join("\n") + "\n").expect("write queries");

    AcceptanceFixture {
        include_dirs: hibiki_include_dirs(&inc_dir),
        input,
        queries_path,
        dir,
        input_content,
    }
}

// ---- 受け入れテスト ----

#[test]
fn m16b_layout_matches_gcc_for_wlr_glue_structs() {
    let fx = acceptance_fixture("wlr_set");
    let include_dirs: Vec<&str> = fx.include_dirs.iter().map(|s| s.as_str()).collect();

    let stage1 = build_stage1();
    let out = run_stage1_layout(stage1, &fx.input, &include_dirs, &fx.queries_path);
    assert!(
        out.status.success(),
        "stage1 --layout failed for the hibiki include set\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr),
    );
    let ours = parse_values(&out.stdout);
    assert_eq!(
        ours.len(),
        ACCEPTANCE_QUERIES.len(),
        "layout tool printed {} values for {} queries",
        ours.len(),
        ACCEPTANCE_QUERIES.len(),
    );

    let reference = run_gcc_layout_oracle(
        fx.dir.path(),
        &fx.input_content,
        &include_dirs,
        ACCEPTANCE_QUERIES,
    );
    assert_eq!(reference.len(), ACCEPTANCE_QUERIES.len());
    for (i, (a, b)) in ours.iter().zip(reference.iter()).enumerate() {
        assert_eq!(
            a, b,
            "query {} ('{}') mismatch: Kaze {} vs gcc {}",
            i + 1, ACCEPTANCE_QUERIES[i], a, b
        );
    }
}

#[test]
fn m16b_layout_fits_in_2gb_and_time_limit() {
    let fx = acceptance_fixture("wlr_mem");
    let include_dirs = fx.include_dirs.clone();

    // sh の ulimit で仮想メモリを制限して Stage 1 に前処理 + 解析 + 配置計算させる。
    let mut cmd = Command::new("sh");
    cmd.arg("-c")
        .arg(format!("ulimit -v {}; exec \"$0\" \"$@\"", MEMORY_LIMIT_KB))
        .arg(build_stage1())
        .env("KAZE_RUNTIME_C", runtime_c_path())
        .arg("--layout")
        .arg(&fx.input);
    for d in &include_dirs {
        cmd.arg("-I").arg(d);
    }
    cmd.arg("--queries").arg(&fx.queries_path);

    let start = Instant::now();
    let out = cmd.output().expect("failed to run stage1 under ulimit");
    let elapsed = start.elapsed();

    assert!(
        out.status.success(),
        "stage1 did not finish within {} KB of virtual memory (exit: {:?})\nstderr:\n{}",
        MEMORY_LIMIT_KB,
        out.status.code(),
        String::from_utf8_lossy(&out.stderr),
    );
    assert!(
        elapsed.as_secs_f64() < TIME_LIMIT_SECS,
        "layout took {:.2}s, over the {}s limit",
        elapsed.as_secs_f64(),
        TIME_LIMIT_SECS,
    );
    // 値の内容は m16b_layout_matches_gcc_for_wlr_glue_structs が同じ入力で担保する。
    // ここでは資源上限内で全クエリの値が出力されていること（行数）を見る。
    let ours = parse_values(&out.stdout);
    assert_eq!(
        ours.len(),
        ACCEPTANCE_QUERIES.len(),
        "layout under the memory limit printed {} values for {} queries",
        ours.len(),
        ACCEPTANCE_QUERIES.len(),
    );
}

// ---- 配置の規則ごとの小さな入力 ----

#[test]
fn m16b_layout_bitfields() {
    // 格納単位をまたぐもの、名前の無いもの、幅 0、符号なし、char/short 基底。
    // ビットフィールド自体への offsetof は gcc が受け付けないため、
    // sizeof と直後の通常メンバーの offsetof で確かめる。
    let input = r#"struct BF1 { int a:3; int b:5; char c; };
struct BF2 { int a:3; int :5; int b:3; };
struct BF3 { char c:4; int i:20; int tail; };
struct BF4 { int a:31; int b:2; };
struct BF5 { int a:5; int :0; int b:5; int tail; };
struct BF6 { unsigned int u:20; int t; };
struct BF7 { char c:1; char d:7; short s; };
struct BF8 { short s:9; char c; int t; };
"#;
    let queries: &[&str] = &[
        "sizeof(struct BF1)",
        "offsetof(struct BF1, c)",
        "sizeof(struct BF2)",
        "sizeof(struct BF3)",
        "offsetof(struct BF3, tail)",
        "sizeof(struct BF4)",
        "sizeof(struct BF5)",
        "offsetof(struct BF5, tail)",
        "sizeof(struct BF6)",
        "offsetof(struct BF6, t)",
        "sizeof(struct BF7)",
        "offsetof(struct BF7, s)",
        "sizeof(struct BF8)",
        "offsetof(struct BF8, c)",
        "offsetof(struct BF8, t)",
    ];
    assert_layout_matches(&[("t.c", input)], "t.c", &[], queries);
}

#[test]
fn m16b_layout_unions() {
    // サイズ・整列が非対称なメンバーで決まる union:
    // サイズは最大のメンバー末尾（UN2 は 5、UN3 は 20）を最大整列に切り上げ、
    // 整列は全メンバーの最大（UN1 は double の 8、UN3 は long double の 16）。
    let input = r#"union UN1 { char c; double d; short s; };
union UN2 { char c[5]; double d; };
union UN3 { char c[20]; long double ld; };
struct UNWRAP { union UN1 u; char t; };
"#;
    let queries: &[&str] = &[
        "sizeof(union UN1)",
        "sizeof(union UN2)",
        "sizeof(union UN3)",
        "sizeof(struct UNWRAP)",
        "offsetof(struct UNWRAP, u)",
        "offsetof(struct UNWRAP, t)",
    ];
    assert_layout_matches(&[("t.c", input)], "t.c", &[], queries);
}

#[test]
fn m16b_layout_packed_and_aligned() {
    // packed（struct の前後両位置、__packed__ 綴り）、packed 構造体のビットフィールド、
    // packed + aligned の併用、メンバー・typedef の aligned(N)、
    // aligned(__alignof__(T))。
    let input = r#"struct PK1 { char c; int i; short s; } __attribute__((packed));
struct __attribute__((packed)) PK2 { char c; int i; };
struct PK3 { char c; int i; short s; } __attribute__((packed, aligned(4)));
struct PK4 { char c; int i; short s; } __attribute__((__packed__));
struct PKBF { char c; int a:20; int b:9; int tail; } __attribute__((packed));
struct AL1 { char c; } __attribute__((aligned(16)));
struct AL2 { char c __attribute__((aligned(8))); int i; };
struct AL3 { char c; short s __attribute__((__aligned__(8))); int i; };
typedef int at_t __attribute__((aligned(32)));
struct AL4 { at_t x; char c; };
struct AL5 { char c; long long l __attribute__((aligned(__alignof__(long long)))); };
"#;
    let queries: &[&str] = &[
        "sizeof(struct PK1)",
        "offsetof(struct PK1, i)",
        "offsetof(struct PK1, s)",
        "sizeof(struct PK2)",
        "offsetof(struct PK2, i)",
        "sizeof(struct PK3)",
        "offsetof(struct PK3, i)",
        "sizeof(struct PK4)",
        "offsetof(struct PK4, i)",
        "sizeof(struct PKBF)",
        "offsetof(struct PKBF, tail)",
        "sizeof(struct AL1)",
        "offsetof(struct AL1, c)",
        "sizeof(struct AL2)",
        "offsetof(struct AL2, i)",
        "sizeof(struct AL3)",
        "offsetof(struct AL3, s)",
        "offsetof(struct AL3, i)",
        "sizeof(at_t)",
        "sizeof(struct AL4)",
        "offsetof(struct AL4, x)",
        "offsetof(struct AL4, c)",
        "sizeof(struct AL5)",
        "offsetof(struct AL5, l)",
    ];
    assert_layout_matches(&[("t.c", input)], "t.c", &[], queries);
}

#[test]
fn m16b_layout_pragma_pack() {
    // pack(n) / pack(push) / pack(push, n) / pack(pop) / pack() と入れ子の push/pop。
    // 引数なし pack(push) は現在の pack 値を積み、pack(4) で値を変えても pop は積んだ
    // 値に戻す。_Pragma("pack(...)") の演算子形も指令行と同じ経路で届く。
    // pop 後の状態（外側の push に戻る）も確かめる。
    let input = r#"#pragma pack(push, 1)
struct PP1 { char c; int i; double d; };
struct PP2 { char c; short s; };
#pragma pack(push)
#pragma pack(4)
struct PPX { char c; double d; };
#pragma pack(pop)
struct PPY { char c; int i; };
#pragma pack(push, 2)
struct PP3 { char c; int i; };
#pragma pack(pop)
struct PP4 { char c; int i; };
#pragma pack(pop)
struct PP5 { char c; int i; };
#pragma pack(4)
struct PP6 { char c; double d; };
#pragma pack()
struct PP7 { char c; double d; };
_Pragma("pack(push, 2)")
struct PP8 { char c; int i; };
_Pragma("pack(pop)")
struct PP9 { char c; int i; };
"#;
    let queries: &[&str] = &[
        "sizeof(struct PP1)",
        "offsetof(struct PP1, i)",
        "offsetof(struct PP1, d)",
        "sizeof(struct PP2)",
        "offsetof(struct PP2, s)",
        "sizeof(struct PPX)",
        "offsetof(struct PPX, d)",
        "sizeof(struct PPY)",
        "offsetof(struct PPY, i)",
        "sizeof(struct PP3)",
        "offsetof(struct PP3, i)",
        "sizeof(struct PP4)",
        "offsetof(struct PP4, i)",
        "sizeof(struct PP5)",
        "offsetof(struct PP5, i)",
        "sizeof(struct PP6)",
        "offsetof(struct PP6, d)",
        "sizeof(struct PP7)",
        "offsetof(struct PP7, d)",
        "sizeof(struct PP8)",
        "offsetof(struct PP8, i)",
        "sizeof(struct PP9)",
        "offsetof(struct PP9, i)",
    ];
    assert_layout_matches(&[("t.c", input)], "t.c", &[], queries);
}

#[test]
fn m16b_layout_anonymous_and_nested() {
    // 無名 union/struct メンバー（内側の名前は親の直下で参照できる）、
    // 名前付きの無名型メンバー（パスで辿る）、深い入れ子。
    let input = r#"union AU { int i; float f; };
struct AN { union { int ui; float uf; }; struct { char a; char b; }; int tail; };
struct AN2 { struct { int in_a; char in_b; } named; int x; };
struct AN3 { union { struct { char x; short y; }; int z; }; char tail; };
struct NEST { struct AN2 inner; char c; };
"#;
    let queries: &[&str] = &[
        "sizeof(union AU)",
        "sizeof(struct AN)",
        "offsetof(struct AN, ui)",
        "offsetof(struct AN, uf)",
        "offsetof(struct AN, a)",
        "offsetof(struct AN, b)",
        "offsetof(struct AN, tail)",
        "sizeof(struct AN2)",
        "offsetof(struct AN2, named)",
        "offsetof(struct AN2, named.in_a)",
        "offsetof(struct AN2, named.in_b)",
        "offsetof(struct AN2, x)",
        "sizeof(struct AN3)",
        "offsetof(struct AN3, x)",
        "offsetof(struct AN3, y)",
        "offsetof(struct AN3, z)",
        "offsetof(struct AN3, tail)",
        "sizeof(struct NEST)",
        "offsetof(struct NEST, inner)",
        "offsetof(struct NEST, inner.named)",
        "offsetof(struct NEST, inner.x)",
        "offsetof(struct NEST, c)",
    ];
    assert_layout_matches(&[("t.c", input)], "t.c", &[], queries);
}

#[test]
fn m16b_layout_arrays_and_typedefs() {
    // sizeof(型名) を含む定数式の配列、キャストを含む大きさ、多次元配列、
    // 配列 typedef、関数ポインタ typedef とメンバー、ポインタ typedef、基本型の sizeof、
    // __builtin_va_list（24/8）とその typedef・メンバー、同一 typedef の反復
    // （C11 は同一の型への反復を許すのでエラーにしない）。
    let input = r#"typedef struct { int v[3]; char c; } vec3_t;
struct ARR1 { char pad[((128 / sizeof(int)) - 4)]; int x; };
struct ARR2 { unsigned long bits[1024 / (8 * sizeof(unsigned long))]; };
struct ARR3 { int m[2][3]; char c; };
struct ARR4 { void *ptrs[4]; char c; };
typedef int arr10_t[10];
struct ARR5 { arr10_t a; char c; };
typedef long (*cb_t)(int, char);
struct FP1 { void (*f)(int); char c; };
struct FP2 { cb_t cb; char c; };
typedef char *str_t;
struct PTR1 { str_t s; int x; };
struct CAST1 { int pad[1024 / (8 * (int) sizeof(long))]; };
typedef __builtin_va_list valist_t;
struct VL { valist_t v; char c; };
typedef int same_t;
typedef int same_t;
"#;
    let queries: &[&str] = &[
        "sizeof(vec3_t)",
        "sizeof(struct ARR1)",
        "offsetof(struct ARR1, x)",
        "sizeof(struct ARR2)",
        "sizeof(struct ARR3)",
        "offsetof(struct ARR3, c)",
        "sizeof(struct ARR4)",
        "offsetof(struct ARR4, c)",
        "sizeof(arr10_t)",
        "sizeof(struct ARR5)",
        "offsetof(struct ARR5, c)",
        "sizeof(cb_t)",
        "sizeof(struct FP1)",
        "offsetof(struct FP1, c)",
        "sizeof(struct FP2)",
        "offsetof(struct FP2, c)",
        "sizeof(str_t)",
        "sizeof(struct PTR1)",
        "offsetof(struct PTR1, s)",
        "offsetof(struct PTR1, x)",
        "sizeof(struct CAST1)",
        "sizeof(__builtin_va_list)",
        "sizeof(valist_t)",
        "sizeof(struct VL)",
        "offsetof(struct VL, c)",
        "sizeof(same_t)",
        "sizeof(char)",
        "sizeof(signed char)",
        "sizeof(unsigned char)",
        "sizeof(short)",
        "sizeof(int)",
        "sizeof(long)",
        "sizeof(long long)",
        "sizeof(float)",
        "sizeof(double)",
        "sizeof(long double)",
        "sizeof(_Bool)",
        "sizeof(void *)",
        "sizeof(__int128)",
    ];
    assert_layout_matches(&[("t.c", input)], "t.c", &[], queries);
}

#[test]
fn m16b_layout_enum_and_define_constants() {
    // enum の列挙子（参照・16 進・負・シフトと論理和・無名 enum・三項・
    // int32 外 [0, 2^32) 内の値）と #define（リテラル・式・マクロ参照・enum 参照・
    // 8 進・2 進・負・三項・比較・論理・単項 +/~/!）。
    // マクロと列挙子の名前衝突はマクロが勝つ（C と同じ。設計書 D13）。
    // #undef 後の名前は列挙子に戻る。#ident の行は collect モードで捨てる。
    let input = r#"#ident "m16b test"
enum color { RED, GREEN = 5, BLUE, MIXED = (RED | 0x10), NEG = -7 };
enum { ANON_A = 1, ANON_B = ANON_A + 2 };
enum shifted { SH_A = (1 << 4), SH_B = (SH_A | 3), SH_C = ((3 << 22) | (11 << 16)) };
enum wide { W_BIG = 0x80000000 };
enum ternary_e { TE = (1 ? 10 : 20) };
#define SIMPLE 42
#define EXPR ((2 * 8) + 1)
#define REFERENCE (EXPR + SIMPLE)
#define REF_ENUM (BLUE + NEG)
#define HEX 0x110
#define OCT 0755
#define NEG_M (-8)
#define BIN 0b1010
#define TERN (0 ? 1 : 2)
#define LOG ((2 > 1) && (1 > 2))
#define CMP ((3 > 2) - (2 > 3))
#define NOTQ (!7)
#define BNOTQ (~0)
#define UPLUS (+7)
enum { SHADOWED = 1 };
#define SHADOWED 100
enum { SH2 = 2 };
#define SH2 200
#undef SH2
"#;
    let queries: &[&str] = &[
        "RED",
        "GREEN",
        "BLUE",
        "MIXED",
        "NEG",
        "ANON_A",
        "ANON_B",
        "SH_A",
        "SH_B",
        "SH_C",
        "sizeof(enum color)",
        "sizeof(enum shifted)",
        "SIMPLE",
        "EXPR",
        "REFERENCE",
        "REF_ENUM",
        "HEX",
        "OCT",
        "NEG_M",
        "W_BIG",
        "sizeof(enum wide)",
        "TE",
        "BIN",
        "TERN",
        "LOG",
        "CMP",
        "NOTQ",
        "BNOTQ",
        "UPLUS",
        "SHADOWED",
        "SH2",
    ];
    assert_layout_matches(&[("t.c", input)], "t.c", &[], queries);
}

#[test]
fn m16b_layout_queries_file_format() {
    // 空行と // で始まる行は無視され、残りの行だけを評価する。
    let input = "struct QF { int x; char c; };\n";
    let queries: &[&str] = &[
        "// leading comment",
        "",
        "sizeof(struct QF)",
        "// middle comment",
        "offsetof(struct QF, c)",
        "",
        "sizeof(char)",
    ];
    assert_layout_matches(&[("t.c", input)], "t.c", &[], queries);
}

#[test]
fn m16b_layout_errors() {
    // 存在しない構造体・メンバー・定数はクエリファイルの位置で止まる。
    let ok_input: &[(&str, &str)] = &[("t.c", "struct S { int x; };\n")];
    assert_layout_fails(
        ok_input,
        "t.c",
        &[],
        &["sizeof(struct S)", "sizeof(struct no_such)"],
        "queries.txt:2:",
    );
    assert_layout_fails(
        ok_input,
        "t.c",
        &[],
        &["sizeof(struct S)", "offsetof(struct S, y)"],
        "queries.txt:2:",
    );
    assert_layout_fails(
        &[("t.c", "#define GOOD 1\n")],
        "t.c",
        &[],
        &["GOOD", "NO_SUCH_CONSTANT"],
        "queries.txt:2:",
    );

    // 解析できない構文 (_Atomic) は入力ファイルの位置で止まる。
    assert_layout_fails(
        &[("t.c", "struct S { int x; };\n_Atomic int a;\n")],
        "t.c",
        &[],
        &["sizeof(struct S)"],
        "t.c:2:",
    );

    // ビットフィールド自体への offsetof は gcc も拒否するので、こちらも止まる。
    assert_layout_fails(
        &[("t.c", "struct B { int a:3; int x; };\n")],
        "t.c",
        &[],
        &["offsetof(struct B, a)"],
        "queries.txt:1:",
    );

    // 整数定数式にならないマクロ。
    assert_layout_fails(
        &[("t.c", "#define STR \"x\"\n")],
        "t.c",
        &[],
        &["STR"],
        "queries.txt:1:",
    );

    // 関数形式マクロと本体が空のマクロ。
    assert_layout_fails(
        &[("t.c", "#define FN(x) ((x) + 1)\n")],
        "t.c",
        &[],
        &["FN"],
        "queries.txt:1:",
    );
    assert_layout_fails(
        &[("t.c", "#define EMPTY\n")],
        "t.c",
        &[],
        &["EMPTY"],
        "queries.txt:1:",
    );

    // #undef 済みで列挙子も無い名前。
    assert_layout_fails(
        &[("t.c", "#define GONE 1\n#undef GONE\n")],
        "t.c",
        &[],
        &["GONE"],
        "queries.txt:1:",
    );

    // クエリ側の sizeof(式)（型名以外は受け付けない）。
    assert_layout_fails(
        ok_input,
        "t.c",
        &[],
        &["sizeof(x)"],
        "queries.txt:1:",
    );

    // sizeof(void)（void は * を伴うときだけ有効）。
    assert_layout_fails(
        ok_input,
        "t.c",
        &[],
        &["sizeof(void)"],
        "queries.txt:1:",
    );

    // offsetof のパスへの [n] 添字。
    assert_layout_fails(
        &[("t.c", "struct A { int a[4]; };\n")],
        "t.c",
        &[],
        &["offsetof(struct A, a[0])"],
        "queries.txt:1:",
    );

    // 柔軟配列メンバー。
    assert_layout_fails(
        &[("t.c", "struct FAM { int n; int a[]; };\n")],
        "t.c",
        &[],
        &["sizeof(struct FAM)"],
        "t.c:1:",
    );

    // 入力中の sizeof(式)（配列の大きさに書いたもの）。
    assert_layout_fails(
        &[("t.c", "struct SE { int a[sizeof(1 + 2)]; };\n")],
        "t.c",
        &[],
        &["sizeof(int)"],
        "t.c:1:",
    );

    // 定義されていない型名（typedef は定義より前には使えないのでその場で止まる）。
    assert_layout_fails(
        &[("t.c", "struct UNDEF {\n    no_such_t x;\n};\n")],
        "t.c",
        &[],
        &["sizeof(int)"],
        "t.c:2:",
    );

    // 定義の無いタグを非ポインタのメンバーに使う（配置計算の段で止まる）。
    assert_layout_fails(
        &[("t.c", "struct UNDEF2 {\n    struct no_such_tag x;\n};\n")],
        "t.c",
        &[],
        &["sizeof(struct UNDEF2)"],
        "t.c:2:",
    );

    // タグの定義の重複（前方宣言は重複ではない）。
    assert_layout_fails(
        &[("t.c", "struct R { int x; };\nstruct R { int y; };\n")],
        "t.c",
        &[],
        &["sizeof(struct R)"],
        "t.c:2:",
    );

    // typedef の異なる型への再定義（同一の型への反復は許す）。
    assert_layout_fails(
        &[("t.c", "typedef int td_t;\ntypedef long td_t;\n")],
        "t.c",
        &[],
        &["sizeof(td_t)"],
        "t.c:2:",
    );

    // enum の値が int32 にも [0, 2^32) にも収まらない（gcc は 8 バイトに広げるが
    // 黙って誤った値を出さないための停止）。
    assert_layout_fails(
        &[("t.c", "enum big { BIG = 0x100000000 };\n")],
        "t.c",
        &[],
        &["sizeof(int)"],
        "t.c:1:",
    );
    assert_layout_fails(
        &[("t.c", "enum neg { NBIG = -2147483649 };\n")],
        "t.c",
        &[],
        &["sizeof(int)"],
        "t.c:1:",
    );

    // 未対応の構文は入力ファイルの位置で止まる（_Atomic と同じ扱い）。
    assert_layout_fails(
        &[("t.c", "struct S { int x; };\n_Complex double z;\n")],
        "t.c",
        &[],
        &["sizeof(struct S)"],
        "t.c:2:",
    );
    assert_layout_fails(
        &[("t.c", "struct S { int x; };\n_Thread_local int tl;\n")],
        "t.c",
        &[],
        &["sizeof(struct S)"],
        "t.c:2:",
    );
    assert_layout_fails(
        &[("t.c", "struct S { int x; };\n_Static_assert(1, \"x\");\n")],
        "t.c",
        &[],
        &["sizeof(struct S)"],
        "t.c:2:",
    );
    assert_layout_fails(
        &[("t.c", "struct S { int x; };\n_Alignas(16) int a;\n")],
        "t.c",
        &[],
        &["sizeof(struct S)"],
        "t.c:2:",
    );

    // #pragma pack の不正な引数。
    assert_layout_fails(
        &[("t.c", "#pragma pack(junk)\nstruct S { int x; };\n")],
        "t.c",
        &[],
        &["sizeof(struct S)"],
        "t.c:1:",
    );
}

#[test]
fn m16b_layout_requires_queries_option() {
    // --layout に --queries が無いときは非ゼロで止まる
    // （-I / -D / -o の引数欠落と同じ。設計書「変える動作 1」）。
    let dir = TempDir::new("noq");
    let input = dir.path().join("t.c");
    fs::write(&input, "struct S { int x; };\n").expect("write input");
    let stage1 = build_stage1();
    let out = Command::new(stage1)
        .env("KAZE_RUNTIME_C", runtime_c_path())
        .arg("--layout")
        .arg(&input)
        .output()
        .expect("run stage1");
    assert!(
        !out.status.success(),
        "--layout without --queries must stop with a non-zero exit"
    );
}

#[test]
fn m16b_layout_generic_option_form() {
    // `--preprocess` と同じく、`<input> ... --layout` の汎用オプション形でも動く
    // （`selfhost/main.kz:319-321` の `--preprocess` と同じ扱い。設計書「変える動作 1」）。
    let input = "struct GF { char c; int i; };\n";
    let dir = TempDir::new("generic");
    let input_path = dir.path().join("t.c");
    fs::write(&input_path, input).expect("write input");
    let queries: &[&str] = &["sizeof(struct GF)", "offsetof(struct GF, i)"];
    let queries_path = dir.path().join("queries.txt");
    fs::write(&queries_path, queries.join("\n") + "\n").expect("write queries");

    let stage1 = build_stage1();
    let out = Command::new(stage1)
        .env("KAZE_RUNTIME_C", runtime_c_path())
        .arg(&input_path)
        .arg("--layout")
        .arg("--queries")
        .arg(&queries_path)
        .output()
        .expect("run stage1");
    assert!(
        out.status.success(),
        "stage1 with the generic option form failed\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr),
    );
    let ours = parse_values(&out.stdout);
    assert_eq!(
        ours.len(),
        queries.len(),
        "layout tool printed {} values for {} queries (generic form)",
        ours.len(),
        queries.len(),
    );
    let reference = run_gcc_layout_oracle(dir.path(), input, &[], queries);
    assert_eq!(ours, reference);
}

#[test]
fn m16b_layout_requires_layout_option() {
    // --queries を付けたのに --layout が無いときは非ゼロで止まる
    // （設計書「変える動作 1」）。
    let dir = TempDir::new("nolayout");
    let input = dir.path().join("t.c");
    fs::write(&input, "struct S { int x; };\n").expect("write input");
    let queries = dir.path().join("queries.txt");
    fs::write(&queries, "sizeof(struct S)\n").expect("write queries");
    let stage1 = build_stage1();
    let out = Command::new(stage1)
        .env("KAZE_RUNTIME_C", runtime_c_path())
        .arg("--queries")
        .arg(&queries)
        .output()
        .expect("run stage1");
    assert!(
        !out.status.success(),
        "--queries without --layout must stop with a non-zero exit"
    );
}

#[test]
fn m16b_layout_queries_argument_errors() {
    // --queries の引数欠落（-I / -D / -o と同じ解析）と、
    // クエリファイルが読めないときのエラー（設計書「変える動作 7」）。
    let dir = TempDir::new("qarg");
    let input = dir.path().join("t.c");
    fs::write(&input, "struct S { int x; };\n").expect("write input");
    let queries = dir.path().join("queries.txt");
    fs::write(&queries, "sizeof(struct S)\n").expect("write queries");
    let stage1 = build_stage1();

    let out = Command::new(stage1)
        .env("KAZE_RUNTIME_C", runtime_c_path())
        .arg("--layout")
        .arg(&input)
        .arg("--queries")
        .output()
        .expect("run stage1");
    assert!(
        !out.status.success(),
        "--queries without an argument must stop with a non-zero exit"
    );
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        stderr.contains("kaze1: missing queries file after '--queries'"),
        "stderr must name the missing --queries argument, got:\n{}",
        stderr
    );
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(
        stdout.trim().is_empty(),
        "no values must be printed on failure, got:\n{}",
        stdout
    );

    let missing = dir.path().join("no_such_queries.txt");
    let out = Command::new(stage1)
        .env("KAZE_RUNTIME_C", runtime_c_path())
        .arg("--layout")
        .arg(&input)
        .arg("--queries")
        .arg(&missing)
        .output()
        .expect("run stage1");
    assert!(
        !out.status.success(),
        "--queries with an unreadable file must stop with a non-zero exit"
    );
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        stderr.contains("kaze1: cannot read queries file"),
        "stderr must report the unreadable queries file, got:\n{}",
        stderr
    );
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(
        stdout.trim().is_empty(),
        "no values must be printed on failure, got:\n{}",
        stdout
    );
}
