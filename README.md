# Kaze

> 注: このリポジトリの設計・実装の大半は、方針決定と確認を人間が行い、コード生成は AI エージェント（Claude Code / DeepSeek / GLM / Gemini）を用いて進めています。GitHub の Contributors 欄にはアカウント紐づけ仕様上オーナーのみが表示されますが、各コミットの Author に実際の生成元を記録しています。

読みやすさと速さを両立する自作プログラミング言語です。`.kz` ソースを Linux x86_64 向けのネイティブ実行ファイルへコンパイルします。

## 使い方

```bash
cargo build
./target/debug/kaze main.kz -o main
./main
```

アセンブリ出力のみ確認する場合：

```bash
./target/debug/kaze main.kz --emit-asm
```

`-o` を省略した場合は `a.out` を生成します。

既定では Kaze のプログラムを C に変換し、`gcc -O3`（`-flto` によるランタイムのインライン化つき）でネイティブ実行ファイルを生成します。生成した C を確認する場合：

```bash
./target/debug/kaze main.kz --emit-c
```

M13 までと同じ x86_64 アセンブリ方式でビルドする場合は `-O0` を指定します（`--emit-asm` の出力は `-O0` / `-O2` で変わりません）。

```bash
./target/debug/kaze main.kz -O0 -o main
```

`--emit-c` と `--emit-asm` は同時に指定できません。

C ライブラリをリンクする場合は `-l <lib>`・`--c-file <path.c>`・`--pkg-config <pkg>`（いずれも複数回指定可）を追加できます。

## 言語仕様（M15 / v2 文法）

文の区切りは改行です（セミコロンは使いません）。ブロックは `{ }` で囲み、`if` / `while` / `for` に丸括弧は不要です。ローカル変数は右辺から型を推論します。

- 型: `int`（64bit 符号付き整数）、`float`（64bit IEEE 754 倍精度浮動小数点数）、`bool`、`str`、生ポインタ `ptr`（`null` リテラル）、リスト `[T]`、辞書 `map[str, V]`、独自データ型 `pack`、戻り値型省略時の `void`
- 四則演算（`+` `-` `*` `/`）と剰余（`%`）、単項 `+` / `-`、ビット演算（`&` `|` `^` `<<` `>>`）。`float` は四則演算・単項 `+` / `-`・比較に対応（`%` とビット演算は `int` 専用）
- 比較演算子（`==` `!=` `<` `<=` `>` `>=`）
- 論理演算 `and` / `or` / `not`（`and` / `or` は短絡評価）
- 変数: `x = 10`（型推論）、`x: int = 10`（型付き宣言）、再代入
- グローバル変数: トップレベルに `name: type = expr`（型注釈・初期化子とも必須）。型は `int` / `float` / `bool` / `str` / `ptr` のスカラーのみ、初期化子はリテラルまたは `null` のみ。全関数から参照・代入できる
- 標準出力: `print(expr)`（`int` / `float` / `bool` / `str` / `ptr` を表示。`float` は `%g`、`ptr` は `0x...` 形式）
- 文字列: リテラル、エスケープ（`\"` `\\` `\n` `\t` `\r`）、`+` による連結、`==` / `!=` 比較
- リスト: リテラル `[1, 2, 3]`、参照 `xs[i]`、代入 `xs[i] = v`、ネスト
- 辞書: リテラル `{"a": 1}`、参照 `m[k]`、追加・更新 `m[k] = v`、ネスト
- 組み込み関数: `len`、`contains`、`to_str`、`to_float`、`push`、`pop`、`has`、`keys`、`split`、`range`
- CLI 引数・環境変数: `args()`（`argv[0]` を含む引数リスト）、`env(name)`
- ファイル I/O・標準入力: `read_file(path)`、`write_file(path, content)`、`file_exists(path)`、`read_lines(path)`、`read_stdin()`
- 外部コマンド実行: `exec(cmd)`（標準出力を返す）、`exec_code(cmd)`（終了コードを返す）
- 標準エラー出力: `eprint(expr)`（`print` と同じ形式で `stderr` へ）
- 文字列ユーティリティ: `trim`、`starts_with`、`ends_with`、`replace`、`to_int`
- 型変換: `to_float(x)`（`int` / `str` → `float`）、`to_int(x)`（`str` / `float` → `int`、0 方向切り捨て。`ptr` はビット列を `int` として解釈）、`to_str(x)`（`int` / `float` → `str`、`%g`）、`to_ptr(n)`（`int` → `ptr`、ビット再解釈）
- コールバック関数ポインタ: `fn_ptr(name)`（ユーザー定義関数のアドレスを `ptr` として取得し、`extern` 経由で C コールバックへ渡せる）
- ポインタ読み書き（生メモリアクセス）: `load_i32` / `load_i64` / `load_ptr` / `load_u8` / `load_f64`（`p` の指すメモリを読む）、`store_i32` / `store_i64` / `store_ptr` / `store_u8` / `store_f64`（`p` の指すメモリへ書く）、`ptr_add(p, offset)`（バイト単位のアドレス加算）。境界・`NULL` チェックはしない（C の生ポインタと同じ）
- メモリ管理: ヒープ値（文字列・リスト・辞書・`pack`）は自前の保守的 GC が自動回収します（M20）。`free_list(xs)` / `free_map(m)` / `free_pack(p)` は互換性のため残っていますが no-op です。C FFI の `c_malloc` / `c_calloc` で確保した領域は GC 管理外なので `c_free` で明示的に解放します
- 独自データ型 `pack`: `pack Item { name: str, price: int }`、生成 `Item { name: "tea", price: 120 }`、参照・代入 `item.price`
- 複数ファイル分割: `use "lib/math.kz"`（相対パス、推移的・ダイヤモンド依存の重複取り込みなし）
- C FFI: `extern` 宣言で C 関数を直接呼び出し（例: `extern "strlen" c_strlen(s: str) int`。`"..."` 省略時は関数名を C シンボルに使用。戻り値型省略時は `void`）
- JSON: `json_get(json, key)`、`json_has(json, key)`、`json_array(json)`、`json_encode_map(m)`
- 文字操作: `char_at(s, idx)`、`substr(s, start, length)`
- 即時終了: `exit(code)`
- 条件分岐: `if cond { ... } else if cond { ... } else { ... }`
- 繰り返し: `while cond { ... }`、`for x in list { ... }`、`break` / `continue`
- ブロックスコープとシャドーイング
- 関数定義と呼び出し（引数は 0〜6 個、前方呼び出し・再帰・相互再帰に対応）

例：

```text
fact(n: int) int {
    if n <= 1 {
        return 1
    }
    return n * fact(n - 1)
}

greet(name: str) str {
    return "Hello, " + name + "!"
}

main() {
    print(fact(5))
    print(greet("Kaze"))
    return 0
}
```

`pack` の例：

```text
pack Item {
    name: str
    price: int
}

pack Order {
    item: Item
    qty: int
}

main() {
    order = Order { item: Item { name: "tea", price: 120 }, qty: 3 }
    print(order.item.name)
    print(order.item.price * order.qty)
    order.qty = 5
    print(order.item.price * order.qty)
}
```

`extern`（C FFI）とビット演算の例：

```text
extern "strlen" c_strlen(s: str) int
extern "malloc" c_malloc(n: int) ptr
extern "free" c_free(p: ptr)

main() {
    print(c_strlen("hello kaze"))
    buf = c_malloc(32)
    print(buf != null)
    c_free(buf)

    flags = 1 | 4 | 8
    print(flags & 4 == 4)
    print(1 << 4)
}
```

`float`・`fn_ptr`・`pack` の例：

```text
pack Vec2 {
    x: float
    y: float
}

scale(v: Vec2, factor: float) float {
    return v.x * factor + v.y
}

main() {
    a = 1.5
    b: float = 2.5
    print(a + b)
    print(to_float("2.25") * 2.0)
    print(to_int(3.9))
    print("v=" + to_str(1.25))

    v = Vec2 { x: 3.0, y: 4.0 }
    print(scale(v, 2.0))

    // ユーザー定義関数のアドレスを ptr として取得（C コールバックへ渡せる）
    p = fn_ptr(scale)
    print(p != null)

    print("done")
}
```

グローバル変数とポインタ読み書きの例：

```text
counter: int = 0

extern "malloc" c_malloc(n: int) ptr
extern "free" c_free(p: ptr)

main() {
    counter = counter + 1
    print(counter)

    buf = c_malloc(16)
    store_i32(buf, 12345)
    print(load_i32(buf))
    store_u8(ptr_add(buf, 4), 7)
    print(load_u8(ptr_add(buf, 4)))
    c_free(buf)
}
```

その他のサンプルは `examples/` にあります。

## セルフホスティング（M20〜M23 で完全セルフホスト達成）

`selfhost/` に Kaze 自身で書いたフルコンパイラがあります。M9〜M15 の機能（Lexer / AST / Parser / Sema / x86_64 Codegen、`extern`・`ptr`/`null`・ビット演算・`float`・`fn_ptr`・グローバル変数・`load_*`/`store_*`/`ptr_add`・`to_ptr`）に加え、M20〜M23 でコンパイラ外部のツールチェーン依存を段階的に廃止しました。

- **M20 自前 GC**: 保守的マーク＆スイープ GC（`selfhost/runtime/rt_gc.kz`）。全ヒープ値（文字列・リスト・辞書・`pack`）を自動回収します。
- **M21 Kaze 製ランタイム**: `src/runtime.c` を使わず、Kaze で書いた `selfhost/runtime/runtime.kz` を直接アセンブル・リンクします（`gcc` 不要）。
- **M22 Kaze 製アセンブラ**: `selfhost/asm_x64.kz` + `selfhost/elf_obj.kz` が x86_64 機械語をエンコードし ELF64 `.o` を直接出力します（`as` 不要）。
- **M23 Kaze 製リンカ**: `selfhost/linker.kz` が複数の `.o` を結合して ELF64 実行ファイルを直接出力します（`ld` 不要）。

これにより Stage 1（`kaze1`）以降は `gcc` / `cc` / `clang` / `as` / `ld` / `lld` と `src/runtime.c` に一切依存せず、Kaze 製コンパイラ・ランタイム・アセンブラ・リンカだけでビルド・実行できます。

```bash
# Stage 0 -> Stage 1（Stage 0 は Rust 版 kaze。既定の C バックエンド + gcc でビルド）
./target/debug/kaze selfhost/main.kz -o kaze1

# Stage 1 -> Stage 2（自己コンパイル。gcc / as / ld を使わず Kaze 製ツールチェーンで完結）
./kaze1 selfhost/main.kz -o kaze2

# Stage 2 -> Stage 3（完全セルフホスト固定点確認）
./kaze2 selfhost/main.kz -o kaze3

# Stage 2 と Stage 3 の ELF 実行ファイル自体がバイト完全一致
cmp kaze2 kaze3
```

`--dump-tokens` / `--dump-ast` / `--emit-asm` / `--emit-obj <path>` / `--emit-runtime` / `-o <output>` / `-l <lib>` / `--c-file <path.c>` / `--pkg-config <pkg>` に対応しています。ランタイムは既定で `selfhost/runtime/runtime.kz`（環境変数 `KAZE_RUNTIME_KZ` で上書き可能）。`--c-file` を伴う FFI ビルドのみ、C ソースのオブジェクト化に `cc -c`、リンクに `ld` を使います。

### C プリプロセッサ（M16a）

`selfhost/cpp.kz` と `selfhost/cpp_predef.kz` に C プリプロセッサを実装しています。`--preprocess <input> [-I <dir>] [-D <def>] [-o <output>]` で、`gcc -std=gnu11 -E -P` と同じトークン列を出力します。

- `#if` / `#elif` は C11 6.10.1 に従い `intmax_t` / `uintmax_t`（この環境では 64 ビット）で評価します。`(1 << 31) > 0` は真です。
- 検索パスは `-I` と、`"..."` 形式のときの現在のファイルのディレクトリだけです。`__has_include` / `__has_include_next` も同じで、`/usr/include` などの既定のパスは見ません。
- `__DATE__` / `__TIME__` / `__TIMESTAMP__` は埋め込み時の固定値です（既知の制限）。
- 定義済みマクロ `__COUNTER__` / `__INCLUDE_LEVEL__` / `__BASE_FILE__` / `__FILE_NAME__` を展開します。
- `#line 番号` / `#line 番号 "名前"` / `# 番号 "名前"` は、以降の `__LINE__` と `__FILE__` に反映します（引数がマクロでも同じ）。番号は 10 進で読み（`010` は 10）、引数が無い・10 進でない場合はエラーにします。
- `#elifdef` / `#elifndef`、`#if` のカンマ演算子と 2 進定数（`0b101`）、文字定数の `\x`・8 進・`\e`・複数文字・符号を扱います。接頭辞の無い複数文字の文字定数は 32 ビットの `int` です。マクロ展開で現れた `defined` や、引数がマクロの `__has_include` / `__has_attribute` / `__has_builtin` も評価します。`?:` の中央の式にはコンマ演算子を書けます。
- マクロの `__VA_OPT__`、`, ## __VA_ARGS__`、展開結果の再走査、引数の中のディレクティブを扱います。引数は書いた順（固定引数、可変引数の順）に展開し、`__VA_OPT__` は `##` の隣でも gcc と同じく貼り合わせます。引数のないマクロでも `##` / `%:%:` を貼り合わせ、本体に閉じていない `(` は後ろに続くトークンと合わせて展開します。使われない引数と `#` / `##` のためだけの引数は展開しません。
- 代替表記 `%:` / `%:%:` を指令名・マクロ演算子として扱い、本文では元の綴りをそのまま出力します。`%:pragma` は `#pragma` として出力します。生文字列 `R"(...)"` は複数行・デリミタ付きに対応し、閉じない・不正なデリミタ・制御文字を含むデリミタはエラーにします。
- `#pragma GCC poison` は本文・`#define`・`#if` / `#ifdef`・`#undef` / `#line`・`#assert` / `#embed`・マクロの引数・`##` の貼り合わせ結果で止めます。`_Pragma("GCC poison ...")` も書いた位置からすぐ適用します。`#pragma GCC warning` / `dependency` は出力せず、`#pragma GCC error` は止めます。
- `#ident` / `#sccs` は、文字列でない引数をエラーにし、複数の文字列が続くときは最初の文字列だけを `#ident "文字列"` として出力します。`#assert` / `#unassert` / `#if #名前(値)` は値のトークン列まで比較し、値の無い `#assert` はエラー、`#if #名前` はその名前の値が 1 つでもあれば真になります。`#import` は `#include` で既に読んだファイルも再読み込みせず、その後の `#include` も抑制します。
- `#embed "ファイル"` はファイルの全バイト（NUL を含む）をコンマ区切りの数値にします。`limit` / `prefix` / `suffix` / `if_empty`（`__limit__` なども同じ）に対応し、負・浮動小数・重複した引数、無いファイルはエラーで止めます。`limit` は符号なし 64 ビットの値まで受け付けます。対象は `#include` と同じくマクロ展開し、`<...>` 形式は絶対パスだけを扱います。バイト列の読み出しには `od` を使います。`__has_embed(...)` も同じ引数でファイルを調べ、gcc と同じ `0`（無い）・`1`（有る）・`2`（有るが空）を返します（知らない引数は `0`）。`limit` の誤りや、ファイル名が文字列でも `<...>` でもない場合はエラーで止めます。
- `__has_c_attribute` は名前空間なしでは C 標準属性だけを、`gnu::` / `__gnu__::` では GNU 属性を調べます。`__has_attribute` / `__has_cpp_attribute` も名前空間ごとに判定し、`clang::` などは 0 です。名前空間なしの `_Noreturn` / `noreturn` は gcc と同じ `202311` を返し、`__has_extension` の `cxx_binary_literals` なども gcc と同じ値を返します。

### C ヘッダのパーサ（M16b）

`selfhost/cparse.kz` に C ヘッダのパーサと、System V ABI（x86_64 Linux）の構造体の配置計算を実装しています。`--layout <input> --queries <file>` で、`--preprocess` と同じ前処理を同一プロセスで行い、展開済みのトークン列とマクロ表をそのまま読みます（`-I` / `-D` は `--preprocess` と同じ意味）。`--preprocess` の出力は変わりません。Stage 1（`./kaze1`）の機能です。

```bash
./kaze1 --layout types.c --queries queries.txt
```

クエリファイルは 1 行 1 式です。空行と `//` で始まる行は無視します。

```text
// types.c: struct point { int x; int y; }; enum { ANSWER = 42 };
sizeof(struct point)
offsetof(struct point, y)
ANSWER
```

上の例は `8`、`4`、`42` を 1 行ずつ標準出力へ出します（`-o` は使いません）。

- `sizeof(型名)` / `__alignof__(型名)` / `offsetof(型名, メンバーのパス)` / 識別子を評価します。型名は `struct` / `union` / `enum` のタグ、typedef 名、基本型の組合せとポインタで、`void` はポインタのときだけ使えます。
- 配置は struct / union、ビットフィールド（無名・幅 0 を含む）、`__attribute__((packed))` / `__attribute__((aligned(N)))`、`#pragma pack`（`push` / `pop` / `_Pragma` 形を含む）、無名メンバー、配列、入れ子に対応します。`enum` は 4 バイト・整列 4 です。
- `offsetof` のパスは名前付きメンバーの中をたどり、無名 struct / union のメンバーは親の直下の名前で参照できます。ビットフィールドと `[n]` 添字はエラーにします。
- 宣言から typedef・struct / union / enum のタグと定義・列挙子を登録します。関数定義の本体、関数宣言、変数宣言は読み飛ばします。`packed` / `aligned` 以外の `__attribute__` は無視します。
- 定数は `#define` のオブジェクト形式マクロを整数定数式として評価し、無ければ `enum` の列挙子を引きます。`#undef` 済みの名前は列挙子に戻ります。
- `_Atomic` / `_Complex` / `_Thread_local` / `_Alignas` / `_Static_assert`、柔軟配列メンバー、`sizeof(式)` などは解析できない構文として止まります。
- エラーは `kaze-cparse: <file>:<line>: <内容>` を標準エラーへ出して終了コード 1 で止まり、標準出力には何も出しません（全クエリを評価してからまとめて出力するため）。

gcc との既知の違い：

- 定数式のキャストは値を変換しません。`((unsigned char)300)` は gcc では `44` ですが、`--layout` は `300` を返します。
- 関数 typedef の `(int *)` と `(int [])` の繰り返しを別の型として拒否します（gcc は同じ型として受け付けます）。

### C ヘッダの参照（M16c）

Kaze のプログラムのトップレベルに `cinclude "ヘッダのパス"` と書くと（`use` と同じ形。繰り返し可、`use` したファイルの中にも書けます）、そのヘッダを M16a の前処理器と M16b のパーサで 1 個の翻訳単位として前処理・解析し、式の中の 5 つのクエリ組み込みで C の型と定数の値を取れます。Stage 1（`./kaze1`）の機能で、既定のリンクモードと `--emit-asm` のどちらでも有効です（`--preprocess` / `--layout` / `--dump-tokens` / `--dump-ast` の出力は変わりません）。Stage 0（Rust 版 `kaze`）はこの書き方を位置付きエラーで拒否します。

```bash
./kaze1 box.kz -I /usr/include/wlroots-0.19 -I "$(gcc -print-file-name=include)" -I /usr/include --pkg-config wlroots-0.19 -o box
```

```text
cinclude "wlr/util/box.h"

extern "calloc" c_calloc(n: int, sz: int) ptr
extern "free" c_free(p: ptr)
extern "wlr_box_contains_point" wlr_box_contains_point(box: ptr, x: float, y: float) bool

main() {
    box = c_calloc(1, c_sizeof("struct wlr_box"))
    store_i32(ptr_add(box, c_offsetof("struct wlr_box", "x")), 10)
    store_i32(ptr_add(box, c_offsetof("struct wlr_box", "y")), 20)
    store_i32(ptr_add(box, c_offsetof("struct wlr_box", "width")), 30)
    store_i32(ptr_add(box, c_offsetof("struct wlr_box", "height")), 40)
    print(wlr_box_contains_point(box, 15.0, 25.0))
    c_free(box)
}
```

- クエリ組み込みは `c_const("N")`（`#define` のオブジェクト形式マクロを先に、無ければ `enum` の列挙子）、`c_sizeof("T")`（`sizeof(T)`）、`c_alignof("T")`（`__alignof__(T)`）、`c_offsetof("T", "m")`（`offsetof(T, m)`）、`c_member_size("T", "m")`（メンバー `m` の型のバイト数。配列は全体）の 5 個です。引数は文字列リテラルだけで、型名とメンバーのパスの文法は `--layout` と同一です。
- 値は sema の前に整数リテラルへ畳み込まれるため、式の中のどこにでも書けて、生成コード・ABI・ランタイムは変わりません。
- トップレベルの `cinclude` の探索は `-I` だけです（`use` と違って `.kz` ファイルの隣は見ません）。既定のパスは無いので、`stddef.h` などを直接 `cinclude` するときは `$(gcc -print-file-name=include)` も `-I` で渡します。一方、ヘッダの内側の `#include` が引く gcc 内蔵ヘッダ（`stdbool.h` など）は、前処理の探索列の末尾に gcc の include ディレクトリを補って解決します。この補完は `-I` の先頭解決を変えず、`--preprocess` には適用されません（`--preprocess` は渡した `-I` だけで解決します）。`--pkg-config` の cflags は `--c-file` の C ソースを `cc -c` するときだけに渡し、cinclude の探索やヘッダの前処理には届きません。`-D NAME` は `NAME` を `1` と定義し（`-D NAME=value` は `#define NAME value` と同じ）、`wlr/types/*` には `-D WLR_USE_UNSTABLE` が要ります。
- 同じヘッダの重複は C の `#include` と同じくインクルードガードと `#pragma once` で 1 回だけ読みます。ガードを持たないヘッダは C と同じく 2 回処理され、マクロの状態も C と同じように変わります。ヘッダのキャッシュは行いません。
- `#include_next` は、そのヘッダを解決したときの `-I` の位置 + 1 から探索します（gcc と同じ）。`cinclude` 自身の探索は `-I` の先頭からです。
- 関数のパラメータ上限は System V AMD64 のレジスタ渡しの範囲に合わせ、整数系（`int` / `bool` / `str` / `ptr`）が 6 個、`float` が 8 個までです。7 個以上の整数引数（スタック渡しが必要な形）は未対応で、`too many integer parameters (at most 6)` などの位置付きエラーになります。
- `extern` の戻り値型が `bool` のときは、C の `_Bool` の ABI（下位 8 ビットだけが定義される）に合わせて 0/1 に正規化して受け取ります。C 側が false を返したときに上位ビットの値で true と読むことはありません。
- `cinclude` があるプログラムでは 5 つの名前が予約され、同名の関数・`extern` 定義は `<name> is reserved by cinclude` で止まります。`cinclude` が無いプログラムは 1 バイトも変わらず、`c_*` は通常の識別子のままです。
- ヘッダが `-I` に見つからない・引数が文字列リテラルでない、といった Kaze 側の誤りは `<file>:<line>:<col>: <内容>` で止まります。型・メンバー・定数の評価の失敗は呼び出し行の `kaze-cparse: <file>:<line>: <内容>`（列番号無し）、ヘッダ内部の解析エラーはヘッダの行の同じ形式です。いずれも標準出力は空のまま終了コード 1 です。

## Wayland コンポジタ `hibiki`

Kaze で 100% 実装した Wayland タイリングコンポジタ `hibiki`（`wlroots-0.19` + `scenefx-0.4`）は別リポジトリ（`../hibiki`）に分離しています。このリポジトリの `hibiki/` に残るのは、凍結済みの `tests/m16d_glue.rs` が読み取る `hibiki/wlr_glue.kz` のみです。

## ベンチマーク

`benchmarks/run.sh` で再現できます（各 3 回実行の中央値、出力一致を検証）。

- 測定環境: AMD Ryzen 7 5700X / Arch Linux / GCC 16.2.1 / Python 3.14.10

| ベンチマーク | Kaze (C 出力 `-O2`) | Kaze (asm `-O0`) | C (`gcc -O3`) | Python 3 | 出力 |
|---|---:|---:|---:|---:|---|
| `fib(38)` 再帰 | 39.8 ms | 279.7 ms | 41.7 ms | 3687.9 ms | `39088169` |
| 50M 回整数ループ (LCG) | 186.4 ms | 208.1 ms | 187.9 ms | 11388.6 ms | `2399963724` |
| 素数篩 (`N=1,000,000`) | 6.8 ms | 14.4 ms | 3.5 ms | 338.7 ms | `78498` |

セルフホスト・`hibiki` ビルド時間（単発実測）：

- Stage 0 (Rust) → Stage 1（`selfhost/main.kz`、C 出力 + `gcc -O3 -flto`）: **5.00 s**
- Stage 1 (Kaze) → Stage 2（`selfhost/main.kz`、x86_64 アセンブリ直出力）: **0.84 s**
- `hibiki/build.sh`（Stage 1 生成 + `hibiki` 全ビルド）: **6.56 s**

```bash
./benchmarks/run.sh
```

## テスト

```bash
cargo test
```
