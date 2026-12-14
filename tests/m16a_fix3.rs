// M16a 追加修正 3（設計書 kaze.md §24.8）の受け入れテスト。
//
// `__has_attribute` / `__has_builtin` の表、`_Pragma` 演算子、`__has_*` の別名、
// `__has_include_next`、`#pragma push_macro` / `pop_macro`。
// 期待値は手書きせず、同じ入力に対する `gcc -std=gnu11 -E -P` の出力と比べる。
// `#pragma` 行は、トークンだけでなく行の区切りも比べる。

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::OnceLock;

static STAGE1: OnceLock<PathBuf> = OnceLock::new();

fn build_stage1() -> &'static PathBuf {
    STAGE1.get_or_init(|| {
        let entry = Path::new(env!("CARGO_MANIFEST_DIR")).join("selfhost/main.kz");
        let stage1 = std::env::temp_dir().join(format!("kaze_m16a_fix3_stage1_{}", std::process::id()));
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

fn gcc_include_dir() -> String {
    let out = Command::new("gcc")
        .arg("-print-file-name=include")
        .output()
        .expect("run gcc -print-file-name");
    String::from_utf8_lossy(&out.stdout).trim().to_string()
}

fn is_ws(b: u8) -> bool {
    matches!(b, b' ' | b'\t' | b'\n' | b'\r' | 0x0b | 0x0c)
}

fn is_ident_start(b: u8) -> bool {
    b.is_ascii_alphabetic() || b == b'_' || b == b'$'
}

fn is_ident_cont(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_' || b == b'$'
}

fn is_digit(b: u8) -> bool {
    b.is_ascii_digit()
}

fn scan_string(text: &[u8], start: usize) -> usize {
    // text[start] == '"'
    let mut j = start + 1;
    while j < text.len() {
        if text[j] == b'\\' {
            j += 2;
            continue;
        }
        if text[j] == b'"' {
            return j + 1;
        }
        j += 1;
    }
    text.len()
}

fn scan_char(text: &[u8], start: usize) -> usize {
    // text[start] == '\''
    let mut j = start + 1;
    while j < text.len() {
        if text[j] == b'\\' {
            j += 2;
            continue;
        }
        if text[j] == b'\'' {
            return j + 1;
        }
        j += 1;
    }
    text.len()
}

fn scan_raw_string(text: &[u8], quote: usize) -> usize {
    // text[quote] == '"'（R"delim( ... )delim" の開き側）
    let mut j = quote + 1;
    while j < text.len() && text[j] != b'(' && text[j] != b'"' {
        j += 1;
    }
    if j >= text.len() {
        return text.len();
    }
    if text[j] == b'"' {
        return j + 1;
    }
    // text[j] == '('、デリミタは text[quote+1..j]
    let delim = &text[quote + 1..j];
    let mut k = j + 1;
    while k < text.len() {
        if text[k] == b')'
            && k + delim.len() + 1 < text.len()
            && &text[k + 1..k + 1 + delim.len()] == delim
            && text[k + 1 + delim.len()] == b'"'
        {
            return k + 1 + delim.len() + 1;
        }
        k += 1;
    }
    text.len()
}

fn tokenize(text: &[u8]) -> Vec<Vec<u8>> {
    let mut out: Vec<Vec<u8>> = Vec::new();
    let n = text.len();
    let mut i = 0;
    while i < n {
        let b = text[i];
        if is_ws(b) {
            i += 1;
            continue;
        }
        if is_ident_start(b) {
            let start = i;
            while i < n && is_ident_cont(text[i]) {
                i += 1;
            }
            // 文字列・文字リテラルの接頭辞 (L/u/U/u8) は同じトークンとして扱う。
            let ident = &text[start..i];
            if ident == b"L" || ident == b"u" || ident == b"U" || ident == b"u8" {
                if i < n && text[i] == b'"' {
                    out.push(text[start..scan_string(text, i)].to_vec());
                    i = scan_string(text, i);
                    continue;
                }
                if i < n && text[i] == b'\'' {
                    out.push(text[start..scan_char(text, i)].to_vec());
                    i = scan_char(text, i);
                    continue;
                }
                if i + 1 < n && text[i] == b'R' && text[i + 1] == b'"' {
                    let end = scan_raw_string(text, i + 1);
                    out.push(text[start..end].to_vec());
                    i = end;
                    continue;
                }
            }
            out.push(text[start..i].to_vec());
            continue;
        }
        if is_digit(b) || (b == b'.' && i + 1 < n && is_digit(text[i + 1])) {
            let start = i;
            while i < n && (text[i].is_ascii_alphanumeric() || text[i] == b'.' || text[i] == b'_') {
                i += 1;
            }
            // 指数部 (1e+3, 0x1p-3 等)
            if i < n && matches!(text[i], b'e' | b'E' | b'p' | b'P') {
                let mut j = i + 1;
                if j < n && (text[j] == b'+' || text[j] == b'-') {
                    j += 1;
                }
                if j < n && is_digit(text[j]) {
                    while j < n && is_digit(text[j]) {
                        j += 1;
                    }
                    i = j;
                }
            }
            out.push(text[start..i].to_vec());
            continue;
        }
        if b == b'"' {
            let end = scan_string(text, i);
            out.push(text[i..end].to_vec());
            i = end;
            continue;
        }
        if b == b'\'' {
            let end = scan_char(text, i);
            out.push(text[i..end].to_vec());
            i = end;
            continue;
        }
        // 区切り子（長いもの優先）
        const PUNCTS: &[&[u8]] = &[
            b"<<=".as_slice(),
            b">>=".as_slice(),
            b"...".as_slice(),
            b"->".as_slice(),
            b"++".as_slice(),
            b"--".as_slice(),
            b"<<".as_slice(),
            b">>".as_slice(),
            b"<=".as_slice(),
            b">=".as_slice(),
            b"==".as_slice(),
            b"!=".as_slice(),
            b"&&".as_slice(),
            b"||".as_slice(),
            b"+=".as_slice(),
            b"-=".as_slice(),
            b"*=".as_slice(),
            b"/=".as_slice(),
            b"%=".as_slice(),
            b"&=".as_slice(),
            b"|=".as_slice(),
            b"^=".as_slice(),
            b"##".as_slice(),
        ];
        let mut matched = false;
        for p in PUNCTS {
            if i + p.len() <= n && &text[i..i + p.len()] == *p {
                out.push(p.to_vec());
                i += p.len();
                matched = true;
                break;
            }
        }
        if matched {
            continue;
        }
        out.push(vec![text[i]]);
        i += 1;
    }
    out
}


// /usr/include と gcc の include ディレクトリで調べられる名前に、GCC の属性と組み込み関数を足した一覧。
const ATTRIBUTES: &[&str] = &[
    "FEATURE", "_", "__x", "access", "acquire_capability", "alias", "aligned", "alloc_align",
    "alloc_size", "always_inline", "analyzer_noreturn", "artificial", "assume", "assume_aligned",
    "attr", "attribute", "bpf_fastcall", "cdecl", "cf_check", "cleanup", "cold", "common", "const",
    "constructor", "copy", "counted_by", "deprecated", "designated_init", "destructor",
    "diagnose_if", "dllexport", "dllimport", "enable_if", "enum_extensibility", "error",
    "exclude_from_explicit_instantiation", "externally_visible", "fallthough", "fallthrough",
    "fastcall", "fd_arg", "flag_enum", "flatten", "force_align_arg_pointer", "format", "format_arg",
    "function_return", "gnu_inline", "hot", "ifunc", "indirect_branch", "indirect_return",
    "init_priority", "internal_linkage", "interrupt", "leaf", "malloc", "may_alias", "maybe_unused",
    "minsize", "mode", "ms_abi", "ms_hook_prologue", "ms_struct", "musttail", "naked", "name",
    "no_address_safety_analysis", "no_caller_saved_registers", "no_icf", "no_instrument_function",
    "no_profile_instrument_function", "no_reorder", "no_sanitize", "no_sanitize_address",
    "no_sanitize_coverage", "no_sanitize_thread", "no_sanitize_undefined", "no_split_stack",
    "no_stack_limit", "no_stack_protector", "no_thread_safety_analysis", "no_unique_address",
    "nocf_check", "noclone", "nocommon", "nodebug", "noderef", "nodiscard", "noescape", "noinline",
    "noipa", "nonnull", "nonnull_if_nonzero", "nonstring", "noplt", "noreturn", "nothrow",
    "nouwtable", "null_terminated_string_arg", "objc_boxable", "objc_designated_initializer",
    "objc_root_class", "optimize", "optnone", "packed", "patchable_function_entry",
    "preferred_type", "preserve_most", "preserve_none", "pure", "regparm", "reproducible",
    "require_constant_initialization", "retain", "returns_nonnull", "returns_twice",
    "scalar_storage_order", "section", "selectany", "sentinel", "shared", "simd", "sseregparm",
    "stdcall", "strict_flex_array", "swift_error", "swift_name", "symver", "sysv_abi",
    "tainted_args", "target", "target_clones", "target_version", "thiscall", "tls_model",
    "transparent_union", "trivial_abi", "type_visibility", "unavailable", "uninitialized",
    "unsafe_buffer_usage", "unsequenced", "unused", "used", "vector_size", "visibility",
    "warn_if_not_aligned", "warn_unused_result", "warning", "weak", "weakref", "x",
    "zero_call_used_regs",
];

const BUILTINS: &[&str] = &[
    "B", "BT", "_", "_BitScanForward64", "_BitScanReverse64", "_InterlockedAnd64",
    "_InterlockedCompareExchange128", "_InterlockedDecrement64", "_InterlockedExchangeAdd64",
    "_InterlockedIncrement64", "_InterlockedOr64", "_InterlockedXor64", "__RISCV_VXRM_RDN",
    "__atomic_add_fetch", "__atomic_always_lock_free", "__atomic_clear",
    "__atomic_compare_exchange", "__atomic_compare_exchange_n", "__atomic_exchange",
    "__atomic_exchange_n", "__atomic_fetch_add", "__atomic_fetch_and", "__atomic_fetch_nand",
    "__atomic_fetch_or", "__atomic_fetch_sub", "__atomic_fetch_xor", "__atomic_is_lock_free",
    "__atomic_load", "__atomic_load_n", "__atomic_signal_fence", "__atomic_store",
    "__atomic_store_n", "__atomic_sub_fetch", "__atomic_test_and_set", "__atomic_thread_fence",
    "__bases", "__builtin_FILE", "__builtin_abort", "__builtin_abs", "__builtin_add_overflow",
    "__builtin_addcll", "__builtin_addressof", "__builtin_alloca", "__builtin_alloca_with_align",
    "__builtin_altivec_vmuleuw", "__builtin_amdgcn_is_invocable", "__builtin_amdgcn_processor_is",
    "__builtin_arm_crypto_vmullp64", "__builtin_arm_yield", "__builtin_assoc_barrier",
    "__builtin_assume", "__builtin_assume_aligned", "__builtin_available", "__builtin_bit_cast",
    "__builtin_bitreverse16", "__builtin_bitreverse32", "__builtin_bitreverse64",
    "__builtin_bitreverse8", "__builtin_bswap128", "__builtin_bswap16", "__builtin_bswap32",
    "__builtin_bswap64", "__builtin_choose_expr", "__builtin_classify_type",
    "__builtin_clear_padding", "__builtin_clrsb", "__builtin_clrsbll", "__builtin_clz",
    "__builtin_clzg", "__builtin_clzl", "__builtin_clzll", "__builtin_clzs",
    "__builtin_common_type", "__builtin_complex", "__builtin_constant_p",
    "__builtin_constexpr_diag", "__builtin_convertvector", "__builtin_copysign",
    "__builtin_coro_noop", "__builtin_counted_by_ref", "__builtin_cpu_init", "__builtin_cpu_is",
    "__builtin_cpu_supports", "__builtin_creal", "__builtin_ctz", "__builtin_ctzg",
    "__builtin_ctzll", "__builtin_ctzs", "__builtin_debugtrap", "__builtin_dynamic_object_size",
    "__builtin_eh_ptr_adjust_ref", "__builtin_elementwise_fshl", "__builtin_exit",
    "__builtin_exp10", "__builtin_exp10f", "__builtin_expect", "__builtin_expect_with_probability",
    "__builtin_extend_pointer", "__builtin_extract_return_addr", "__builtin_fabs",
    "__builtin_fabsf", "__builtin_fclose", "__builtin_ffs", "__builtin_ffsll",
    "__builtin_frame_address", "__builtin_has_attribute", "__builtin_huge_val",
    "__builtin_huge_valf", "__builtin_ia32_addcarryx_u64", "__builtin_ia32_bzhi_di",
    "__builtin_ia32_bzhi_si", "__builtin_ia32_pause", "__builtin_ia32_pdep_di",
    "__builtin_ia32_pdep_si", "__builtin_ia32_pext_di", "__builtin_ia32_pext_si",
    "__builtin_ia32_sbb_u64", "__builtin_ia32_subborrow_u64", "__builtin_ia32_undef128",
    "__builtin_ia32_undef256", "__builtin_inf", "__builtin_inff", "__builtin_is_constant_evaluated",
    "__builtin_is_corresponding_member", "__builtin_is_digit", "__builtin_is_implicit_lifetime",
    "__builtin_is_pointer_interconvertible_with_class", "__builtin_is_string_literal",
    "__builtin_is_structural", "__builtin_is_virtual_base_of", "__builtin_isfinite",
    "__builtin_isgreater", "__builtin_isinf", "__builtin_isinff", "__builtin_isless",
    "__builtin_isnan", "__builtin_isnanf", "__builtin_isnormalf", "__builtin_issignaling",
    "__builtin_isunordered", "__builtin_launder", "__builtin_memchr", "__builtin_memcmp",
    "__builtin_memcpy", "__builtin_memmove", "__builtin_memset", "__builtin_mma_assemble_acc",
    "__builtin_mul_overflow", "__builtin_nan", "__builtin_nanf", "__builtin_nansf128",
    "__builtin_nansq", "__builtin_nextafter", "__builtin_nextafterf",
    "__builtin_nondeterministic_value", "__builtin_nontemporal_load", "__builtin_nontemporal_store",
    "__builtin_observable_checkpoint", "__builtin_offsetof", "__builtin_operator_delete",
    "__builtin_operator_new", "__builtin_parity", "__builtin_parityll", "__builtin_popcount",
    "__builtin_popcountg", "__builtin_popcountll", "__builtin_prefetch", "__builtin_printf",
    "__builtin_readcyclecounter", "__builtin_return_address", "__builtin_rotateleft32",
    "__builtin_rotateleft64", "__builtin_round", "__builtin_roundeven", "__builtin_roundevenf",
    "__builtin_s390_vsumqf", "__builtin_s390_vsumqg", "__builtin_sadd_overflow",
    "__builtin_shuffle", "__builtin_shufflevector", "__builtin_signbit", "__builtin_smul_overflow",
    "__builtin_snprintf", "__builtin_source_location", "__builtin_speculation_safe_value",
    "__builtin_sponentry", "__builtin_sprintf", "__builtin_ssub_overflow",
    "__builtin_stack_restore", "__builtin_stack_save", "__builtin_stdc_bit_ceil",
    "__builtin_stdc_bit_floor", "__builtin_stdc_bit_width", "__builtin_stdc_count_ones",
    "__builtin_stdc_count_zeros", "__builtin_stdc_first_leading_one",
    "__builtin_stdc_first_leading_zero", "__builtin_stdc_first_trailing_one",
    "__builtin_stdc_first_trailing_zero", "__builtin_stdc_has_single_bit",
    "__builtin_stdc_leading_ones", "__builtin_stdc_leading_zeros", "__builtin_stdc_rotate_left",
    "__builtin_stdc_trailing_ones", "__builtin_stdc_trailing_zeros", "__builtin_strchr",
    "__builtin_strcmp", "__builtin_strcpy", "__builtin_strlen", "__builtin_strncmp",
    "__builtin_structured_binding_size", "__builtin_sub_overflow", "__builtin_subcll",
    "__builtin_tgmath", "__builtin_thread_pointer", "__builtin_toupper", "__builtin_trap",
    "__builtin_type_order", "__builtin_types_compatible_p", "__builtin_uadd_overflow",
    "__builtin_umul_overflow", "__builtin_unpredictable", "__builtin_unreachable",
    "__builtin_va_arg", "__builtin_va_arg_pack", "__builtin_va_copy", "__builtin_va_end",
    "__builtin_va_start", "__builtin_vsx_assemble_pair", "__builtin_vsx_disassemble_pair",
    "__builtin_vsx_xvcpsgndp", "__builtin_vsx_xvcpsgnsp", "__builtin_vsx_xvcvspbf16",
    "__builtin_vsx_xvcvsphp", "__builtin_vsx_xvcvspsxds", "__builtin_vsx_xvcvspuxds",
    "__builtin_wmemchr", "__builtin_zero_non_value_bits", "__cpuid", "__cpuidex", "__debugbreak",
    "__direct_bases", "__has_nothing", "__has_unique_object_representations", "__integer_pack",
    "__is_aggregate", "__is_convertible", "__is_layout_compatible", "__is_nothrow_assignable",
    "__is_nothrow_constructible", "__is_pointer_interconvertible_base_of",
    "__is_trivially_assignable", "__is_trivially_constructible", "__is_trivially_copyable",
    "__is_trivially_destructible", "__make_integer_seq", "__popcnt", "__popcnt16", "__popcnt64",
    "__reference_constructs_from_temporary", "__reference_converts_from_temporary",
    "__sync_bool_compare_and_swap", "__sync_fetch_and_add", "__sync_lock_release",
    "__sync_lock_test_and_set", "__sync_synchronize", "__sync_val_compare_and_swap",
    "__type_pack_element", "__underlying_type", "__x", "__yield", "_m_prefetch", "_setjmpex", "abs",
    "arg", "builtin", "free", "isinf", "malloc", "memcpy", "memset", "name", "printf", "strlen",
    "x",
];

// 1 単位は、`#` で始まる 1 行か、`#` で始まらない行の並び。改行の位置は後者では問わない。
fn units(text: &[u8]) -> Vec<(bool, Vec<Vec<u8>>)> {
    let mut list: Vec<(bool, Vec<Vec<u8>>)> = Vec::new();
    for line in text.split(|&b| b == b'\n') {
        let line = line.trim_ascii();
        if line.is_empty() {
            continue;
        }
        let tokens = tokenize(line);
        if line.starts_with(b"#") {
            list.push((true, tokens));
        } else if let Some((false, last)) = list.last_mut() {
            last.extend(tokens);
        } else {
            list.push((false, tokens));
        }
    }
    list
}

fn show(unit: Option<&(bool, Vec<Vec<u8>>)>, from: usize) -> String {
    match unit {
        None => "(なし)".to_string(),
        Some((_, tokens)) => tokens
            .iter()
            .skip(from)
            .take(20)
            .map(|t| String::from_utf8_lossy(t).into_owned())
            .collect::<Vec<_>>()
            .join(" "),
    }
}

// files の先頭を入力にして、前処理した結果を gcc と比べる。
fn check(name: &str, files: &[(&str, &str)], include_dirs: &[&str]) -> Result<(), String> {
    let dir = std::env::temp_dir().join(format!("kaze_m16a_fix3_{}_{}", name, std::process::id()));
    fs::create_dir_all(&dir).expect("mkdir temp");
    for (file, content) in files {
        let path = dir.join(file);
        fs::create_dir_all(path.parent().expect("parent")).expect("mkdir input");
        fs::write(path, content).expect("write input");
    }
    let input = dir.join(files[0].0);

    let mut command = Command::new(build_stage1());
    command.arg("--preprocess").arg(&input);
    for d in include_dirs {
        command.arg("-I").arg(dir.join(d));
    }
    let ours = command.output().expect("run stage1 --preprocess");
    if !ours.status.success() {
        return Err(format!(
            "preprocessor failed: {}{}",
            String::from_utf8_lossy(&ours.stdout),
            String::from_utf8_lossy(&ours.stderr)
        ));
    }
    let mut reference = Command::new("gcc");
    reference.args(["-std=gnu11", "-E", "-P"]).arg(&input);
    for d in include_dirs {
        reference.arg("-I").arg(dir.join(d));
    }
    let gcc = reference.output().expect("run gcc -E -P");
    assert!(
        gcc.status.success(),
        "gcc failed: {}",
        String::from_utf8_lossy(&gcc.stderr)
    );
    let _ = fs::remove_dir_all(&dir);

    let a = units(&ours.stdout);
    let b = units(&gcc.stdout);
    for i in 0..a.len().max(b.len()) {
        if a.get(i) == b.get(i) {
            continue;
        }
        let same = match (a.get(i), b.get(i)) {
            (Some(x), Some(y)) => x.1.iter().zip(&y.1).take_while(|(p, q)| p == q).count(),
            _ => 0,
        };
        let from = same.saturating_sub(5);
        return Err(format!(
            "unit {i} differs from gcc (token {same})\n  kaze: {}\n  gcc : {}",
            show(a.get(i), from),
            show(b.get(i), from)
        ));
    }
    Ok(())
}

// 名前ごとに `#if op(名前)` を作り、gcc と真偽が違う名前を集める。
fn assert_has_op(op: &str, names: &[String]) {
    let mut source = String::new();
    for (i, n) in names.iter().enumerate() {
        source.push_str(&format!("#if {op}({n})\nT{i}\n#else\nF{i}\n#endif\n"));
    }
    let dir = std::env::temp_dir().join(format!("kaze_m16a_fix3_has{}_{}", op, std::process::id()));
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
        "preprocessor failed: {}",
        String::from_utf8_lossy(&ours.stderr)
    );
    let gcc = Command::new("gcc")
        .args(["-std=gnu11", "-E", "-P"])
        .arg(&input)
        .output()
        .expect("run gcc -E -P");
    assert!(gcc.status.success(), "gcc failed");
    let _ = fs::remove_dir_all(&dir);

    let ours_text = String::from_utf8_lossy(&ours.stdout).into_owned();
    let gcc_text = String::from_utf8_lossy(&gcc.stdout).into_owned();
    let ours_words: Vec<&str> = ours_text.split_whitespace().collect();
    let gcc_words: Vec<&str> = gcc_text.split_whitespace().collect();
    assert_eq!(gcc_words.len(), names.len(), "gcc output count");
    assert_eq!(ours_words.len(), names.len(), "preprocessor output count");
    let differences: Vec<String> = (0..names.len())
        .filter(|&i| ours_words[i] != gcc_words[i])
        .map(|i| format!("{}(gcc={})", names[i], if gcc_words[i].starts_with('T') { 1 } else { 0 }))
        .collect();
    assert!(
        differences.is_empty(),
        "{op}: {} of {} differ from gcc:\n{}",
        differences.len(),
        names.len(),
        differences.join(" ")
    );
}

#[test]
fn m16a_fix3_has_attribute() {
    let mut names = Vec::new();
    for n in ATTRIBUTES {
        names.push(n.to_string());
        if !n.starts_with("__") {
            names.push(format!("__{n}__"));
        }
    }
    assert_has_op("__has_attribute", &names);
}

#[test]
fn m16a_fix3_has_builtin() {
    let names: Vec<String> = BUILTINS.iter().map(|n| n.to_string()).collect();
    assert_has_op("__has_builtin", &names);
}

const ALIAS_SOURCE: &str = r#"#define HI __has_include
#if HI(<stdio.h>)
A1
#else
A0
#endif
#if HI(<no/such.h>)
B1
#else
B0
#endif
#if HI("o.h")
C1
#else
C0
#endif
#if HI(<linux/types.h>)
D1
#else
D0
#endif
#define HA __has_attribute
#if HA(packed) && HA(__packed__) && !HA(no_such_attribute_zzz)
E1
#else
E0
#endif
#define HB __has_builtin
#if HB(__builtin_expect) && !HB(__builtin_no_such_zzz)
F1
#else
F0
#endif
#define HI2 HI
#if HI2(<sys/types.h>)
G1
#else
G0
#endif
#define HAS(x) __has_include(x)
#if HAS(<stdio.h>) && !HAS(<no/such.h>)
H1
#else
H0
#endif
#define GET() __has_include
#if GET()(<stdio.h>)
I1
#else
I0
#endif
#if defined(HI) && (1 && HI(<stdio.h>))
J1
#else
J0
#endif
#define HC __has_c_attribute
#if HC(deprecated)
K1
#else
K0
#endif
#if 0
#elif HI(<stdio.h>)
L1
#else
L0
#endif
#if 0 && HI(<stdio.h>)
M1
#else
M0
#endif
"#;

#[test]
fn m16a_fix3_has_operator_alias() {
    // 前処理器は既定の検索パスを持たない（§24.4）。システムヘッダを調べるので、両方に -I で渡す。
    let gcc_include = gcc_include_dir();
    check(
        "alias",
        &[("t.c", ALIAS_SOURCE), ("o.h", "int in_o;\n")],
        &[gcc_include.as_str(), "/usr/include"],
    )
    .unwrap();
}

const PRAGMA_SOURCE: &str = r#"_Pragma("GCC diagnostic push")
int a; _Pragma("pack(1)") int b;
#define DO(x) _Pragma(#x)
DO(GCC diagnostic ignored "-Wunused")
_Pragma("GCC diagnostic ignored \"-Wfoo\"")
_Pragma(L"omp barrier")
#define S "omp parallel"
_Pragma(S)
#define B _Pragma("omp barrier")
B c;
#define W(x) do { _Pragma("omp critical") x } while (0)
W(y++;)
#if 0
_Pragma("nope")
#endif
f(_Pragma("inarg") 1);
#define ID(x) x
ID(_Pragma("via arg") z)
_Pragma("back\\slash")
_Pragma("GCC system_header")
d
_Pragma
("split line")
e
#define P _Pragma
P("alias pragma") g
#define STR(x) #x
#define PACK(n) _Pragma(STR(pack(push, n)))
PACK(4) h
#define NL _Pragma("one") _Pragma("two")
i NL j
#include "o.h"
#include "o.h"
"#;

#[test]
fn m16a_fix3_pragma_operator() {
    let header = "_Pragma(\"once\")\nint in_o;\n";
    check("pragma", &[("t.c", PRAGMA_SOURCE), ("o.h", header)], &[]).unwrap();
}

#[test]
fn m16a_fix3_system_headers() {
    let gcc_include = gcc_include_dir();
    let dirs = [gcc_include.as_str(), "/usr/include"];
    let mut failures = Vec::new();
    for header in [
        "talloc.h",
        "tdb.h",
        "tevent.h",
        "unistr.h",
        "microhttpd.h",
        "ompx.h",
        "xxh3.h",
    ] {
        let source = format!("#include <{header}>\n");
        let name = header.replace('.', "_");
        if let Err(message) = check(&name, &[("t.c", &source)], &dirs) {
            failures.push(format!("{header}: {message}"));
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

const INCLUDE_NEXT_MAIN: &str = r#"#include <x.h>
#ifdef __has_include_next
def_yes
#else
def_no
#endif
#if defined(__has_include_next) && __has_include_next(<stdio.h>)
m_yes
#endif
#if __has_include_next(<no/such.h>)
bad
#else
good
#endif
#define HN __has_include_next
#if HN(<stdio.h>)
alias_yes
#else
alias_no
#endif
"#;

const INCLUDE_NEXT_D1: &str = r#"#if __has_include_next(<x.h>)
d1_has_next
#include_next <x.h>
#else
d1_no_next
#endif
#if __has_include_next(<only1.h>)
only1_yes
#else
only1_no
#endif
#if __has_include_next("x.h")
q_yes
#else
q_no
#endif
"#;

const INCLUDE_NEXT_D2: &str = r#"#if __has_include_next(<x.h>)
d2_has_next
#else
d2_no_next
#endif
"#;

#[test]
fn m16a_fix3_has_include_next() {
    let files = [
        ("t.c", INCLUDE_NEXT_MAIN),
        ("d1/x.h", INCLUDE_NEXT_D1),
        ("d1/only1.h", "int only;\n"),
        ("d2/x.h", INCLUDE_NEXT_D2),
    ];
    let gcc_include = gcc_include_dir();
    let dirs = ["d1", "d2", gcc_include.as_str(), "/usr/include"];
    check("include_next", &files, &dirs).unwrap();
}

const PUSH_POP_SOURCE: &str = r#"#define X 1
#pragma push_macro("X")
#undef X
#define X 2
a X
#pragma push_macro("X")
#define F(a) a + X
#pragma push_macro("F")
#undef F
b F(1) X
#pragma pop_macro("F")
c F(1)
#pragma pop_macro("X")
d X
#pragma pop_macro("X")
e X
#pragma pop_macro("X")
f X
#pragma push_macro("U")
#define U 9
g U
#pragma pop_macro("U")
h U
#pragma pop_macro("NEVER")
i NEVER
#pragma push_macro("linux")
#undef linux
j linux
#pragma pop_macro("linux")
k linux
_Pragma("push_macro(\"X\")")
#undef X
l X
_Pragma("pop_macro(\"X\")")
m X
#if 0
#pragma push_macro("X")
#endif
#pragma pop_macro("X")
n X
#define PUSH(n) _Pragma(#n)
PUSH(push_macro("X"))
#define X 7
PUSH(pop_macro("X"))
o X
"#;

#[test]
fn m16a_fix3_push_pop_macro() {
    check("push_pop", &[("t.c", PUSH_POP_SOURCE)], &[]).unwrap();
}

const NO_DEFAULT_SOURCE: &str = r#"#if __has_include(<stdio.h>)
direct_yes
#else
direct_no
#endif
#define HI __has_include
#if HI(<stdio.h>)
alias_yes
#else
alias_no
#endif
#define HAS(x) __has_include(x)
#if HAS(<stdio.h>)
wrapper_yes
#else
wrapper_no
#endif
#if __has_include_next(<stdio.h>)
next_yes
#else
next_no
#endif
#define HN __has_include_next
#if HN(<stdio.h>)
next_alias_yes
#else
next_alias_no
#endif
"#;

// -I を渡さないときは、書き方によらず、既定のディレクトリを見ない（§24.4）。
#[test]
fn m16a_fix3_no_default_dirs() {
    let dir = std::env::temp_dir().join(format!("kaze_m16a_fix3_nodefault_{}", std::process::id()));
    fs::create_dir_all(&dir).expect("mkdir temp");
    let input = dir.join("t.c");
    fs::write(&input, NO_DEFAULT_SOURCE).expect("write input");
    let ours = Command::new(build_stage1())
        .arg("--preprocess")
        .arg(&input)
        .output()
        .expect("run stage1 --preprocess");
    assert!(
        ours.status.success(),
        "preprocessor failed: {}",
        String::from_utf8_lossy(&ours.stderr)
    );
    let gcc = Command::new("gcc")
        .args(["-std=gnu11", "-nostdinc", "-E", "-P"])
        .arg(&input)
        .output()
        .expect("run gcc -E -P");
    assert!(gcc.status.success(), "gcc failed");
    let _ = fs::remove_dir_all(&dir);
    let ours_text = String::from_utf8_lossy(&ours.stdout).into_owned();
    let gcc_text = String::from_utf8_lossy(&gcc.stdout).into_owned();
    assert_eq!(
        ours_text.split_whitespace().collect::<Vec<_>>(),
        gcc_text.split_whitespace().collect::<Vec<_>>()
    );
}
