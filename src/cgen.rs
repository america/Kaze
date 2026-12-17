use std::collections::HashMap;
use std::fmt::Write;

use crate::ast::{BinaryOp, Expr, Function, Program, Stmt, Type, UnaryOp};

#[derive(Clone)]
struct FnSig {
    params: Vec<Type>,
    ret: Type,
    c_symbol: Option<String>,
}

#[derive(Clone)]
struct VarBinding {
    c_name: String,
    ty: Type,
}

/// Generate a standalone C translation unit for the whole program.
///
/// The generated C is meant to be compiled together with `src/runtime.c`
/// (see `main.rs`).  All Kaze values use `int64_t` slots except `float`,
/// which uses `double`; list/map/pack slots therefore reinterpret float
/// bits when loading or storing them.
pub fn generate(program: &Program) -> String {
    let signatures = build_signatures(program);
    let packs: HashMap<String, Vec<(String, Type)>> = program
        .packs
        .iter()
        .map(|pack| {
            (
                pack.name.clone(),
                pack.fields
                    .iter()
                    .map(|field| (field.name.clone(), field.ty.clone()))
                    .collect(),
            )
        })
        .collect();

    let extern_aliases: Vec<(String, String)> = program
        .externs
        .iter()
        .enumerate()
        .map(|(index, extern_fn)| {
            (
                extern_fn.name.clone(),
                format!("kaze_ext_{}", index),
            )
        })
        .collect();
    let extern_alias_map: HashMap<String, String> = extern_aliases.iter().cloned().collect();

    let mut out = String::new();
    out.push_str(PRELUDE);

    for (extern_fn, (_, alias)) in program.externs.iter().zip(extern_aliases.iter()) {
        writeln!(
            out,
            "extern {} {}({}) __asm__(\"{}\");",
            c_type(&extern_fn.ret),
            alias,
            param_types(&extern_fn.params),
            escape_c_string(&extern_fn.c_symbol)
        )
        .unwrap();
    }

    for function in &program.functions {
        writeln!(
            out,
            "{} kaze_fn_{}({});",
            c_type(&effective_return(function)),
            function.name,
            param_types(&function.params)
        )
        .unwrap();
    }

    let mut globals = HashMap::new();
    for (index, global) in program.globals.iter().enumerate() {
        let c_name = format!("kz_g{}", index);
        match &global.ty {
            Type::Str => {
                let Expr::Str(value) = &global.init else {
                    unreachable!("sema: global str initializer must be a literal")
                };
                writeln!(
                    out,
                    "static const char {}_str[] = \"{}\";",
                    c_name,
                    escape_c_string(value)
                )
                .unwrap();
                writeln!(
                    out,
                    "static int64_t {} = (int64_t)(intptr_t){}_str;",
                    c_name, c_name
                )
                .unwrap();
            }
            Type::Float => {
                let Expr::Float(bits) = &global.init else {
                    unreachable!("sema: global float initializer must be a literal")
                };
                writeln!(
                    out,
                    "static double {} = {};",
                    c_name,
                    float_literal(f64::from_bits(*bits))
                )
                .unwrap();
            }
            Type::Int | Type::Bool | Type::Ptr => {
                let value = match &global.init {
                    Expr::Int(value) => int_literal(*value),
                    Expr::Bool(value) => {
                        if *value {
                            "INT64_C(1)".to_string()
                        } else {
                            "INT64_C(0)".to_string()
                        }
                    }
                    Expr::Null => "INT64_C(0)".to_string(),
                    _ => unreachable!("sema: global initializer must be a literal"),
                };
                writeln!(out, "static int64_t {} = {};", c_name, value).unwrap();
            }
            _ => unreachable!("sema: global type must be scalar"),
        }
        globals.insert(
            global.name.clone(),
            VarBinding {
                c_name,
                ty: global.ty.clone(),
            },
        );
    }

    let mut generator = Generator {
        out: &mut out,
        signatures,
        extern_aliases: extern_alias_map,
        packs,
        globals,
        tmp_counter: 0,
        var_counter: 0,
        label_counter: 0,
        scopes: Vec::new(),
        loop_labels: Vec::new(),
        current_ret: Type::Void,
    };

    for function in &program.functions {
        generator.gen_function(function);
    }

    generator.gen_main_wrapper();

    out
}

fn build_signatures(program: &Program) -> HashMap<String, FnSig> {
    let mut signatures = HashMap::new();
    for extern_fn in &program.externs {
        signatures.insert(
            extern_fn.name.clone(),
            FnSig {
                params: extern_fn.params.iter().map(|p| p.ty.clone()).collect(),
                ret: extern_fn.ret.clone(),
                c_symbol: Some(extern_fn.c_symbol.clone()),
            },
        );
    }
    for function in &program.functions {
        signatures.insert(
            function.name.clone(),
            FnSig {
                params: function.params.iter().map(|p| p.ty.clone()).collect(),
                ret: effective_return(function),
                c_symbol: None,
            },
        );
    }
    signatures
}

fn effective_return(function: &Function) -> Type {
    if function.name == "main" && function.ret == Type::Void {
        Type::Int
    } else {
        function.ret.clone()
    }
}

fn c_type(ty: &Type) -> &'static str {
    match ty {
        Type::Float => "double",
        Type::Void => "void",
        Type::Int
        | Type::Bool
        | Type::Str
        | Type::Ptr
        | Type::List(_)
        | Type::Map(_)
        | Type::Pack(_) => "int64_t",
    }
}

fn param_types(params: &[crate::ast::Param]) -> String {
    params
        .iter()
        .map(|param| c_type(&param.ty).to_string())
        .collect::<Vec<_>>()
        .join(", ")
}

/// Convert a 64-bit slot value into the C representation of `ty`.
fn slot_to_value(expr: &str, ty: &Type) -> String {
    if *ty == Type::Float {
        format!("kaze_cgen_double_from_bits((uint64_t)({}))", expr)
    } else {
        expr.to_string()
    }
}

/// Convert a C value of `ty` into a 64-bit slot value.
fn value_to_slot(expr: &str, ty: &Type) -> String {
    if *ty == Type::Float {
        format!("(int64_t)kaze_cgen_bits_from_double({})", expr)
    } else {
        expr.to_string()
    }
}

fn int_literal(value: i64) -> String {
    if value == i64::MIN {
        "(INT64_MIN)".to_string()
    } else if value < 0 {
        format!("(-INT64_C({}))", -(value as i128))
    } else {
        format!("INT64_C({})", value)
    }
}

fn float_literal(value: f64) -> String {
    // A finite Kaze float literal round-trips through 18 significant digits.
    // Non-finite values cannot be written as `{:.17e}` (that produces `inf` /
    // `NaN`, which are not valid C tokens); use GCC/Clang builtins, which are
    // constant expressions and therefore valid static initializers.
    if value.is_infinite() {
        if value.is_sign_negative() {
            "(-__builtin_inf())".to_string()
        } else {
            "(__builtin_inf())".to_string()
        }
    } else if value.is_nan() {
        "(__builtin_nan(\"\"))".to_string()
    } else {
        format!("{:.17e}", value)
    }
}

fn escape_c_string(value: &str) -> String {
    let mut escaped = String::new();
    for &byte in value.as_bytes() {
        match byte {
            b'"' => escaped.push_str("\\\""),
            b'\\' => escaped.push_str("\\\\"),
            b'?' => escaped.push_str("\\?"),
            0x20..=0x7e => escaped.push(byte as char),
            _ => escaped.push_str(&format!("\\{:03o}", byte)),
        }
    }
    escaped
}

const PRELUDE: &str = r#"#include <stdint.h>

static inline double kaze_cgen_double_from_bits(uint64_t bits) {
    union {
        uint64_t bits;
        double value;
    } converted;
    converted.bits = bits;
    return converted.value;
}

static inline uint64_t kaze_cgen_bits_from_double(double value) {
    union {
        uint64_t bits;
        double value;
    } converted;
    converted.value = value;
    return converted.bits;
}

void kaze_init_args(int argc, char **argv);
void kaze_gc_add_root(void *address);
void kaze_gc_collect(void);
__attribute__((noreturn)) void kaze_div_trap(void);

void kaze_print_int(int64_t value);
void kaze_print_bool(int64_t value);
void kaze_print_str(const char *value);
void kaze_print_ptr(int64_t value);
void kaze_print_float(double value);
void kaze_eprint_int(int64_t value);
void kaze_eprint_bool(int64_t value);
void kaze_eprint_str(const char *value);
void kaze_eprint_ptr(int64_t value);
void kaze_eprint_float(double value);

int64_t kaze_str_len(const char *text);
int64_t kaze_str_contains(const char *text, const char *needle);
int64_t kaze_str_eq(const char *left, const char *right);
char *kaze_str_concat(const char *left, const char *right);
char *kaze_int_to_str(int64_t value);
char *kaze_float_to_str(double value);
double kaze_str_to_float(const char *text);
double kaze_int_to_float(int64_t value);
int64_t kaze_float_to_int(double value);

int64_t *kaze_list_new(int64_t capacity);
void kaze_list_push(int64_t *handle, int64_t value);
int64_t kaze_list_pop(int64_t *handle);
int64_t kaze_list_len(int64_t *handle);
int64_t kaze_list_get(int64_t *handle, int64_t index);
int64_t kaze_list_set(int64_t *handle, int64_t index, int64_t value);
void kaze_list_free(int64_t *handle);

int64_t *kaze_map_new(void);
void kaze_map_set(int64_t *handle, const char *key, int64_t value);
int64_t kaze_map_get(int64_t *handle, const char *key);
int64_t kaze_map_has(int64_t *handle, const char *key);
int64_t kaze_map_len(int64_t *handle);
int64_t *kaze_map_keys(int64_t *handle);
void kaze_map_free(int64_t *handle);

int64_t *kaze_split(const char *text, const char *separator);
int64_t *kaze_range1(int64_t end);
int64_t *kaze_range2(int64_t start, int64_t end);

int64_t *kaze_args(void);
const char *kaze_env(const char *name);
void kaze_exit(int64_t code);
const char *kaze_read_file(const char *path);
void kaze_write_file(const char *path, const char *content);
int64_t kaze_file_exists(const char *path);
int64_t *kaze_read_lines(const char *path);
const char *kaze_read_stdin(void);
const char *kaze_exec(const char *command);
int64_t kaze_exec_code(const char *command);
const char *kaze_trim(const char *text);
int64_t kaze_starts_with(const char *text, const char *prefix);
int64_t kaze_ends_with(const char *text, const char *suffix);
const char *kaze_replace(const char *text, const char *from, const char *to);
int64_t kaze_to_int(const char *text);

int64_t *kaze_pack_new(int64_t field_count);
void kaze_pack_free(void *handle);

const char *kaze_json_get(const char *json, const char *key);
int64_t kaze_json_has(const char *json, const char *key);
int64_t *kaze_json_array(const char *json);
const char *kaze_json_encode_map(int64_t *handle);
const char *kaze_char_at(const char *text, int64_t index);
const char *kaze_substr(const char *text, int64_t start, int64_t length);

"#;

struct Generator<'a> {
    out: &'a mut String,
    signatures: HashMap<String, FnSig>,
    extern_aliases: HashMap<String, String>,
    packs: HashMap<String, Vec<(String, Type)>>,
    globals: HashMap<String, VarBinding>,
    tmp_counter: usize,
    var_counter: usize,
    label_counter: usize,
    scopes: Vec<HashMap<String, VarBinding>>,
    loop_labels: Vec<(String, String)>,
    current_ret: Type,
}

impl<'a> Generator<'a> {
    fn gen_function(&mut self, function: &Function) {
        self.tmp_counter = 0;
        self.var_counter = 0;
        self.label_counter = 0;
        self.loop_labels.clear();
        self.current_ret = effective_return(function);
        self.scopes = vec![HashMap::new()];

        let mut params = Vec::new();
        for (index, param) in function.params.iter().enumerate() {
            let c_name = format!("kz_p{}", index);
            params.push(format!("{} {}", c_type(&param.ty), c_name));
            self.scopes[0].insert(
                param.name.clone(),
                VarBinding {
                    c_name,
                    ty: param.ty.clone(),
                },
            );
        }

        writeln!(
            self.out,
            "{} kaze_fn_{}({}) {{",
            c_type(&self.current_ret),
            function.name,
            params.join(", ")
        )
        .unwrap();

        self.gen_stmts(&function.body);
        self.emit_fallthrough();

        writeln!(self.out, "}}").unwrap();
    }

    fn gen_main_wrapper(&mut self) {
        writeln!(self.out, "int main(int argc, char **argv) {{").unwrap();
        writeln!(self.out, "  kaze_init_args(argc, argv);").unwrap();
        // Global slots live outside the stack; register each as a GC root.
        let mut global_names: Vec<String> =
            self.globals.values().map(|binding| binding.c_name.clone()).collect();
        global_names.sort();
        for name in &global_names {
            writeln!(self.out, "  kaze_gc_add_root((void *)&{});", name).unwrap();
        }
        writeln!(self.out, "  return (int)kaze_fn_main();").unwrap();
        writeln!(self.out, "}}").unwrap();
    }

    fn emit_fallthrough(&mut self) {
        if self.current_ret == Type::Void {
            writeln!(self.out, "  return;").unwrap();
            return;
        }
        let value = self.default_value(&self.current_ret.clone());
        writeln!(self.out, "  return {};", value).unwrap();
    }

    fn default_value(&mut self, ty: &Type) -> String {
        match ty {
            Type::Int | Type::Bool | Type::Ptr => "(int64_t)0".to_string(),
            Type::Float => "0.0".to_string(),
            Type::Str => "(int64_t)(intptr_t)\"\"".to_string(),
            Type::List(_) => "(int64_t)(intptr_t)kaze_list_new(0)".to_string(),
            Type::Map(_) => "(int64_t)(intptr_t)kaze_map_new()".to_string(),
            Type::Pack(name) => {
                let fields = self.packs.get(name).cloned().unwrap_or_default();
                let handle = self.fresh_temp();
                writeln!(
                    self.out,
                    "  int64_t {} = (int64_t)(intptr_t)kaze_pack_new({});",
                    handle,
                    fields.len()
                )
                .unwrap();
                for (index, (_, field_ty)) in fields.iter().enumerate() {
                    let value = self.default_value(field_ty);
                    let slot = value_to_slot(&value, field_ty);
                    writeln!(
                        self.out,
                        "  ((int64_t*)(intptr_t){})[{}] = {};",
                        handle, index, slot
                    )
                    .unwrap();
                }
                handle
            }
            Type::Void => "(int64_t)0".to_string(),
        }
    }

    fn fresh_temp(&mut self) -> String {
        let name = format!("kz_t{}", self.tmp_counter);
        self.tmp_counter += 1;
        name
    }

    fn fresh_var(&mut self) -> String {
        let name = format!("kz_v{}", self.var_counter);
        self.var_counter += 1;
        name
    }

    fn fresh_label(&mut self) -> String {
        let name = format!("kz_l{}", self.label_counter);
        self.label_counter += 1;
        name
    }

    fn emit_temp(&mut self, ty: &Type, expr: &str) -> String {
        let name = self.fresh_temp();
        writeln!(self.out, "  {} {} = {};", c_type(ty), name, expr).unwrap();
        name
    }

    fn emit_void_call(&mut self, call: &str) {
        writeln!(self.out, "  {};", call).unwrap();
    }

    fn declare_local(&mut self, name: &str, ty: &Type, value: &str) -> String {
        let c_name = self.fresh_var();
        writeln!(
            self.out,
            "  {} {} = {};",
            c_type(ty),
            c_name,
            value
        )
        .unwrap();
        self.scopes
            .last_mut()
            .expect("scope stack must not be empty")
            .insert(
                name.to_string(),
                VarBinding {
                    c_name: c_name.clone(),
                    ty: ty.clone(),
                },
            );
        c_name
    }

    fn lookup(&self, name: &str) -> Option<VarBinding> {
        self.scopes
            .iter()
            .rev()
            .find_map(|scope| scope.get(name).cloned())
            .or_else(|| self.globals.get(name).cloned())
    }

    fn gen_stmts(&mut self, stmts: &[Stmt]) {
        for stmt in stmts {
            self.gen_stmt(stmt);
        }
    }

    fn gen_stmt(&mut self, stmt: &Stmt) {
        match stmt {
            Stmt::TypedDecl {
                name, ty, init, ..
            } => {
                let (value, _) = self.gen_expr_expected(init, Some(ty));
                self.declare_local(name, ty, &value);
            }
            Stmt::AssignOrInfer { name, expr, .. } => {
                if let Some(binding) = self.lookup(name) {
                    let (value, _) = self.gen_expr_expected(expr, Some(&binding.ty));
                    writeln!(self.out, "  {} = {};", binding.c_name, value).unwrap();
                } else {
                    let (value, ty) = self.gen_expr(expr);
                    self.declare_local(name, &ty, &value);
                }
            }
            Stmt::Print { expr, .. } => {
                let (value, ty) = self.gen_expr(expr);
                match ty {
                    Type::Int => self.emit_void_call(&format!("kaze_print_int({})", value)),
                    Type::Bool => self.emit_void_call(&format!("kaze_print_bool({})", value)),
                    Type::Str => self.emit_void_call(&format!(
                        "kaze_print_str((const char *)(intptr_t){})",
                        value
                    )),
                    Type::Ptr => self.emit_void_call(&format!("kaze_print_ptr({})", value)),
                    Type::Float => self.emit_void_call(&format!("kaze_print_float({})", value)),
                    other => panic!("cgen: cannot print type {:?}", other),
                }
            }
            Stmt::Return { value, .. } => {
                if let Some(expr) = value {
                    let ret = self.current_ret.clone();
                    let (result, _) = self.gen_expr_expected(expr, Some(&ret));
                    writeln!(self.out, "  return {};", result).unwrap();
                } else if self.current_ret == Type::Void {
                    writeln!(self.out, "  return;").unwrap();
                } else {
                    writeln!(self.out, "  return (int64_t)0;").unwrap();
                }
            }
            Stmt::Block(stmts) => {
                writeln!(self.out, "  {{").unwrap();
                self.scopes.push(HashMap::new());
                self.gen_stmts(stmts);
                self.scopes.pop();
                writeln!(self.out, "  }}").unwrap();
            }
            Stmt::If {
                cond,
                then_branch,
                else_branch,
                ..
            } => {
                let (condition, _) = self.gen_expr_expected(cond, Some(&Type::Bool));
                writeln!(self.out, "  if ({} != 0) {{", condition).unwrap();
                self.scopes.push(HashMap::new());
                self.gen_stmts(then_branch);
                self.scopes.pop();
                writeln!(self.out, "  }}").unwrap();
                if let Some(else_branch) = else_branch {
                    writeln!(self.out, "  else {{").unwrap();
                    self.gen_stmt(else_branch);
                    writeln!(self.out, "  }}").unwrap();
                }
            }
            Stmt::While { cond, body, .. } => {
                let begin_label = self.fresh_label();
                let end_label = self.fresh_label();
                writeln!(self.out, "  for (;;) {{").unwrap();
                let (condition, _) = self.gen_expr_expected(cond, Some(&Type::Bool));
                writeln!(
                    self.out,
                    "    if ({} == 0) goto {};",
                    condition, end_label
                )
                .unwrap();
                self.loop_labels
                    .push((begin_label.clone(), end_label.clone()));
                self.scopes.push(HashMap::new());
                writeln!(self.out, "    {{").unwrap();
                self.gen_stmts(body);
                writeln!(self.out, "    }}").unwrap();
                self.scopes.pop();
                self.loop_labels.pop();
                writeln!(self.out, "    {}: ;", begin_label).unwrap();
                writeln!(self.out, "  }}").unwrap();
                writeln!(self.out, "  {}: ;", end_label).unwrap();
            }
            Stmt::For {
                name,
                iter,
                body,
                ..
            } => {
                let step_label = self.fresh_label();
                let end_label = self.fresh_label();
                let (list, iter_ty) = self.gen_expr(iter);
                let elem_ty = match iter_ty {
                    Type::List(elem) => *elem,
                    other => panic!("cgen: for over non-list type {:?}", other),
                };
                let index = self.fresh_temp();
                writeln!(self.out, "  int64_t {} = 0;", index).unwrap();
                writeln!(self.out, "  for (;;) {{").unwrap();
                writeln!(
                    self.out,
                    "    if (!({} < kaze_list_len((int64_t*)(intptr_t){}))) goto {};",
                    index, list, end_label
                )
                .unwrap();
                let var_name = self.fresh_var();
                let slot = format!(
                    "kaze_list_get((int64_t*)(intptr_t){}, {})",
                    list, index
                );
                let value = slot_to_value(&slot, &elem_ty);
                writeln!(
                    self.out,
                    "    {} {} = {};",
                    c_type(&elem_ty),
                    var_name,
                    value
                )
                .unwrap();
                self.loop_labels
                    .push((step_label.clone(), end_label.clone()));
                self.scopes.push(HashMap::new());
                self.scopes
                    .last_mut()
                    .expect("scope stack must not be empty")
                    .insert(
                        name.clone(),
                        VarBinding {
                            c_name: var_name,
                            ty: elem_ty.clone(),
                        },
                    );
                writeln!(self.out, "    {{").unwrap();
                self.gen_stmts(body);
                writeln!(self.out, "    }}").unwrap();
                self.scopes.pop();
                self.loop_labels.pop();
                writeln!(self.out, "    {}: ;", step_label).unwrap();
                writeln!(self.out, "    {} = {} + 1;", index, index).unwrap();
                writeln!(self.out, "  }}").unwrap();
                writeln!(self.out, "  {}: ;", end_label).unwrap();
            }
            Stmt::Break { .. } => {
                let (_, end_label) = self
                    .loop_labels
                    .last()
                    .expect("break outside of a loop")
                    .clone();
                writeln!(self.out, "  goto {};", end_label).unwrap();
            }
            Stmt::Continue { .. } => {
                let (continue_label, _) = self
                    .loop_labels
                    .last()
                    .expect("continue outside of a loop")
                    .clone();
                writeln!(self.out, "  goto {};", continue_label).unwrap();
            }
            Stmt::IndexAssign {
                target,
                index,
                value,
                ..
            } => {
                let (target_value, target_ty) = self.gen_expr(target);
                let (index_value, index_ty) = self.gen_expr(index);
                match target_ty {
                    Type::List(elem) => {
                        let (value_value, _) =
                            self.gen_expr_expected(value, Some(&elem));
                        let slot = value_to_slot(&value_value, &elem);
                        self.emit_void_call(&format!(
                            "kaze_list_set((int64_t*)(intptr_t){}, {}, {})",
                            target_value, index_value, slot
                        ));
                    }
                    Type::Map(val) => {
                        let (value_value, _) = self.gen_expr_expected(value, Some(&val));
                        let slot = value_to_slot(&value_value, &val);
                        self.emit_void_call(&format!(
                            "kaze_map_set((int64_t*)(intptr_t){}, (const char *)(intptr_t){}, {})",
                            target_value, index_value, slot
                        ));
                    }
                    other => panic!(
                        "cgen: index assignment on {:?} (index {:?})",
                        other, index_ty
                    ),
                }
            }
            Stmt::FieldAssign {
                target,
                field,
                value,
                ..
            } => {
                let (target_value, target_ty) = self.gen_expr(target);
                let Type::Pack(pack_name) = target_ty else {
                    panic!("cgen: field assignment on a non-pack type");
                };
                let fields = self
                    .packs
                    .get(&pack_name)
                    .cloned()
                    .expect("cgen: pack layout must exist");
                let (index, field_ty) = fields
                    .iter()
                    .enumerate()
                    .find(|(_, (name, _))| name == field)
                    .map(|(index, (_, ty))| (index, ty.clone()))
                    .expect("cgen: field must exist");
                let (value_value, _) = self.gen_expr_expected(value, Some(&field_ty));
                let slot = value_to_slot(&value_value, &field_ty);
                writeln!(
                    self.out,
                    "  ((int64_t*)(intptr_t){})[{}] = {};",
                    target_value, index, slot
                )
                .unwrap();
            }
            Stmt::Expr(expr) => {
                self.gen_expr(expr);
            }
        }
    }

    fn gen_expr(&mut self, expr: &Expr) -> (String, Type) {
        self.gen_expr_expected(expr, None)
    }

    fn gen_expr_expected(&mut self, expr: &Expr, expected: Option<&Type>) -> (String, Type) {
        match expr {
            Expr::Int(value) => {
                let literal = int_literal(*value);
                (self.emit_temp(&Type::Int, &literal), Type::Int)
            }
            Expr::Float(bits) => {
                let literal = format!("kaze_cgen_double_from_bits(0x{:016x}ULL)", bits);
                (self.emit_temp(&Type::Float, &literal), Type::Float)
            }
            Expr::Str(value) => {
                let literal = format!(
                    "(int64_t)(intptr_t)\"{}\"",
                    escape_c_string(value)
                );
                (self.emit_temp(&Type::Str, &literal), Type::Str)
            }
            Expr::Bool(value) => {
                let literal = format!("(int64_t){}", if *value { 1 } else { 0 });
                (self.emit_temp(&Type::Bool, &literal), Type::Bool)
            }
            Expr::Null => (self.emit_temp(&Type::Ptr, "(int64_t)0"), Type::Ptr),
            Expr::FnPtr { name, .. } => {
                let literal = format!(
                    "(int64_t)(intptr_t)(void *)&kaze_fn_{}",
                    name
                );
                (self.emit_temp(&Type::Ptr, &literal), Type::Ptr)
            }
            Expr::Var { name, .. } => {
                let binding = self
                    .lookup(name)
                    .unwrap_or_else(|| panic!("cgen: unknown variable '{}'", name));
                let value = self.emit_temp(&binding.ty, &binding.c_name);
                (value, binding.ty)
            }
            Expr::Call { name, args, .. } => self.gen_call(name, args),
            Expr::Unary { op, expr, .. } => {
                let (value, ty) = self.gen_expr(expr);
                match op {
                    UnaryOp::Plus => {
                        let result = self.emit_temp(&ty, &value);
                        (result, ty)
                    }
                    UnaryOp::Minus => {
                        let result = self.emit_temp(&ty, &format!("-({})", value));
                        (result, ty)
                    }
                    UnaryOp::Not => {
                        let result = self.emit_temp(
                            &Type::Bool,
                            &format!("(int64_t)(({}) == 0)", value),
                        );
                        (result, Type::Bool)
                    }
                }
            }
            Expr::Binary { op, lhs, rhs, .. } => self.gen_binary(*op, lhs, rhs),
            Expr::ListLit { items, .. } => {
                let expected_elem = match expected {
                    Some(Type::List(elem)) => Some(elem.as_ref()),
                    _ => None,
                };
                let handle = self.fresh_temp();
                writeln!(
                    self.out,
                    "  int64_t {} = (int64_t)(intptr_t)kaze_list_new({});",
                    handle,
                    items.len()
                )
                .unwrap();
                let mut elem_ty: Option<Type> = expected_elem.cloned();
                for item in items {
                    let (value, item_ty) =
                        self.gen_expr_expected(item, elem_ty.as_ref());
                    if elem_ty.is_none() {
                        elem_ty = Some(item_ty.clone());
                    }
                    let slot = value_to_slot(&value, &item_ty);
                    writeln!(
                        self.out,
                        "  kaze_list_push((int64_t*)(intptr_t){}, {});",
                        handle, slot
                    )
                    .unwrap();
                }
                let elem_ty = elem_ty.unwrap_or(Type::Int);
                (handle, Type::List(Box::new(elem_ty)))
            }
            Expr::MapLit { entries, .. } => {
                let expected_val = match expected {
                    Some(Type::Map(val)) => Some(val.as_ref()),
                    _ => None,
                };
                let handle = self.fresh_temp();
                writeln!(
                    self.out,
                    "  int64_t {} = (int64_t)(intptr_t)kaze_map_new();",
                    handle
                )
                .unwrap();
                let mut val_ty: Option<Type> = expected_val.cloned();
                for (key, value) in entries {
                    let (key_value, _) =
                        self.gen_expr_expected(key, Some(&Type::Str));
                    let (item_value, item_ty) =
                        self.gen_expr_expected(value, val_ty.as_ref());
                    if val_ty.is_none() {
                        val_ty = Some(item_ty.clone());
                    }
                    let slot = value_to_slot(&item_value, &item_ty);
                    writeln!(
                        self.out,
                        "  kaze_map_set((int64_t*)(intptr_t){}, (const char *)(intptr_t){}, {});",
                        handle, key_value, slot
                    )
                    .unwrap();
                }
                let val_ty = val_ty.unwrap_or(Type::Int);
                (handle, Type::Map(Box::new(val_ty)))
            }
            Expr::Field {
                target,
                field,
                ..
            } => {
                let (target_value, target_ty) = self.gen_expr(target);
                let Type::Pack(pack_name) = target_ty else {
                    panic!("cgen: field access on a non-pack type");
                };
                let fields = self
                    .packs
                    .get(&pack_name)
                    .cloned()
                    .expect("cgen: pack layout must exist");
                let (index, field_ty) = fields
                    .iter()
                    .enumerate()
                    .find(|(_, (name, _))| name == field)
                    .map(|(index, (_, ty))| (index, ty.clone()))
                    .expect("cgen: field must exist");
                let slot = format!(
                    "((int64_t*)(intptr_t){})[{}]",
                    target_value, index
                );
                let value = slot_to_value(&slot, &field_ty);
                (self.emit_temp(&field_ty, &value), field_ty)
            }
            Expr::PackLit {
                name,
                fields,
                ..
            } => {
                let layout = self
                    .packs
                    .get(name)
                    .cloned()
                    .expect("cgen: pack layout must exist");
                let handle = self.fresh_temp();
                writeln!(
                    self.out,
                    "  int64_t {} = (int64_t)(intptr_t)kaze_pack_new({});",
                    handle,
                    layout.len()
                )
                .unwrap();
                for (index, (field_name, field_ty)) in layout.iter().enumerate() {
                    let value_expr = fields
                        .iter()
                        .find(|(provided, _)| provided == field_name)
                        .map(|(_, expr)| expr)
                        .expect("cgen: pack literal field must exist");
                    let (value, _) =
                        self.gen_expr_expected(value_expr, Some(field_ty));
                    let slot = value_to_slot(&value, field_ty);
                    writeln!(
                        self.out,
                        "  ((int64_t*)(intptr_t){})[{}] = {};",
                        handle, index, slot
                    )
                    .unwrap();
                }
                (handle, Type::Pack(name.clone()))
            }
            Expr::Index {
                target,
                index,
                ..
            } => {
                let (target_value, target_ty) = self.gen_expr(target);
                let (index_value, _) = self.gen_expr(index);
                match target_ty {
                    Type::List(elem) => {
                        let call = format!(
                            "kaze_list_get((int64_t*)(intptr_t){}, {})",
                            target_value, index_value
                        );
                        let value = slot_to_value(&call, &elem);
                        (self.emit_temp(&elem, &value), *elem)
                    }
                    Type::Map(val) => {
                        let call = format!(
                            "kaze_map_get((int64_t*)(intptr_t){}, (const char *)(intptr_t){})",
                            target_value, index_value
                        );
                        let value = slot_to_value(&call, &val);
                        (self.emit_temp(&val, &value), *val)
                    }
                    other => panic!("cgen: indexing a {:?}", other),
                }
            }
        }
    }

    fn gen_binary(
        &mut self,
        op: BinaryOp,
        lhs: &Expr,
        rhs: &Expr,
    ) -> (String, Type) {
        if op == BinaryOp::And || op == BinaryOp::Or {
            let (left, _) = self.gen_expr(lhs);
            let result = self.fresh_temp();
            writeln!(self.out, "  int64_t {} = 0;", result).unwrap();
            if op == BinaryOp::And {
                writeln!(self.out, "  if ({} != 0) {{", left).unwrap();
                let (right, _) = self.gen_expr_expected(rhs, Some(&Type::Bool));
                writeln!(
                    self.out,
                    "    {} = (int64_t)(({}) != 0);",
                    result, right
                )
                .unwrap();
                writeln!(self.out, "  }}").unwrap();
            } else {
                writeln!(self.out, "  if ({} != 0) {{", left).unwrap();
                writeln!(self.out, "    {} = (int64_t)1;", result).unwrap();
                writeln!(self.out, "  }} else {{").unwrap();
                let (right, _) = self.gen_expr_expected(rhs, Some(&Type::Bool));
                writeln!(
                    self.out,
                    "    {} = (int64_t)(({}) != 0);",
                    result, right
                )
                .unwrap();
                writeln!(self.out, "  }}").unwrap();
            }
            return (result, Type::Bool);
        }

        let (left, left_ty) = self.gen_expr(lhs);
        let (right, right_ty) = self.gen_expr(rhs);

        match op {
            BinaryOp::Add if left_ty == Type::Str && right_ty == Type::Str => {
                let name = self.fresh_temp();
                writeln!(
                    self.out,
                    "  int64_t {} = (int64_t)(intptr_t)kaze_str_concat((const char *)(intptr_t){}, (const char *)(intptr_t){});",
                    name, left, right
                )
                .unwrap();
                (name, Type::Str)
            }
            BinaryOp::Eq | BinaryOp::Ne
                if left_ty == Type::Str && right_ty == Type::Str =>
            {
                let call = format!(
                    "kaze_str_eq((const char *)(intptr_t){}, (const char *)(intptr_t){})",
                    left, right
                );
                let comparison = if op == BinaryOp::Eq {
                    format!("({} != 0)", call)
                } else {
                    format!("({} == 0)", call)
                };
                let name = self.emit_temp(
                    &Type::Bool,
                    &format!("(int64_t){}", comparison),
                );
                (name, Type::Bool)
            }
            BinaryOp::Add
            | BinaryOp::Sub
            | BinaryOp::Mul
            | BinaryOp::Div
                if left_ty == Type::Float && right_ty == Type::Float =>
            {
                let operator = match op {
                    BinaryOp::Add => "+",
                    BinaryOp::Sub => "-",
                    BinaryOp::Mul => "*",
                    _ => "/",
                };
                let name = self.emit_temp(
                    &Type::Float,
                    &format!("({}) {} ({})", left, operator, right),
                );
                (name, Type::Float)
            }
            BinaryOp::Eq
            | BinaryOp::Ne
            | BinaryOp::Lt
            | BinaryOp::Le
            | BinaryOp::Gt
            | BinaryOp::Ge
                if left_ty == Type::Float && right_ty == Type::Float =>
            {
                let operator = match op {
                    BinaryOp::Eq => "==",
                    BinaryOp::Ne => "!=",
                    BinaryOp::Lt => "<",
                    BinaryOp::Le => "<=",
                    BinaryOp::Gt => ">",
                    _ => ">=",
                };
                let name = self.emit_temp(
                    &Type::Bool,
                    &format!("(int64_t)(({}) {} ({}))", left, operator, right),
                );
                (name, Type::Bool)
            }
            BinaryOp::Div | BinaryOp::Mod if left_ty == Type::Int => {
                let condition = format!(
                    "(({right}) == 0 || (({left}) == INT64_MIN && ({right}) == -1))",
                    left = left,
                    right = right
                );
                writeln!(
                    self.out,
                    "  if ({}) kaze_div_trap();",
                    condition
                )
                .unwrap();
                let operator = if op == BinaryOp::Div { "/" } else { "%" };
                let name = self.emit_temp(
                    &Type::Int,
                    &format!("({}) {} ({})", left, operator, right),
                );
                (name, Type::Int)
            }
            BinaryOp::Shl => {
                let name = self.emit_temp(
                    &Type::Int,
                    &format!(
                        "(int64_t)((uint64_t)({}) << (uint64_t)(({}) & 63))",
                        left, right
                    ),
                );
                (name, Type::Int)
            }
            BinaryOp::Shr => {
                let name = self.emit_temp(
                    &Type::Int,
                    &format!("(({}) >> (({}) & 63))", left, right),
                );
                (name, Type::Int)
            }
            BinaryOp::Eq
            | BinaryOp::Ne
            | BinaryOp::Lt
            | BinaryOp::Le
            | BinaryOp::Gt
            | BinaryOp::Ge => {
                let operator = match op {
                    BinaryOp::Eq => "==",
                    BinaryOp::Ne => "!=",
                    BinaryOp::Lt => "<",
                    BinaryOp::Le => "<=",
                    BinaryOp::Gt => ">",
                    _ => ">=",
                };
                let name = self.emit_temp(
                    &Type::Bool,
                    &format!("(int64_t)(({}) {} ({}))", left, operator, right),
                );
                (name, Type::Bool)
            }
            BinaryOp::Add => {
                let name = self.emit_temp(
                    &Type::Int,
                    &format!("({}) + ({})", left, right),
                );
                (name, Type::Int)
            }
            BinaryOp::Sub => {
                let name = self.emit_temp(
                    &Type::Int,
                    &format!("({}) - ({})", left, right),
                );
                (name, Type::Int)
            }
            BinaryOp::Mul => {
                let name = self.emit_temp(
                    &Type::Int,
                    &format!("({}) * ({})", left, right),
                );
                (name, Type::Int)
            }
            BinaryOp::BitAnd => {
                let name = self.emit_temp(
                    &Type::Int,
                    &format!("({}) & ({})", left, right),
                );
                (name, Type::Int)
            }
            BinaryOp::BitOr => {
                let name = self.emit_temp(
                    &Type::Int,
                    &format!("({}) | ({})", left, right),
                );
                (name, Type::Int)
            }
            BinaryOp::BitXor => {
                let name = self.emit_temp(
                    &Type::Int,
                    &format!("({}) ^ ({})", left, right),
                );
                (name, Type::Int)
            }
            BinaryOp::Div | BinaryOp::Mod => {
                panic!("cgen: division on non-int operands")
            }
            BinaryOp::And | BinaryOp::Or => unreachable!(),
        }
    }

    fn gen_call(&mut self, name: &str, args: &[Expr]) -> (String, Type) {
        match name {
            "len" => {
                let (value, ty) = self.gen_expr(&args[0]);
                let call = match ty {
                    Type::Str => format!(
                        "kaze_str_len((const char *)(intptr_t){})",
                        value
                    ),
                    Type::List(_) => {
                        format!("kaze_list_len((int64_t*)(intptr_t){})", value)
                    }
                    Type::Map(_) => {
                        format!("kaze_map_len((int64_t*)(intptr_t){})", value)
                    }
                    other => panic!("cgen: len on {:?}", other),
                };
                (self.emit_temp(&Type::Int, &call), Type::Int)
            }
            "contains" => {
                let (text, _) = self.gen_expr_expected(&args[0], Some(&Type::Str));
                let (needle, _) = self.gen_expr_expected(&args[1], Some(&Type::Str));
                let call = format!(
                    "(int64_t)(kaze_str_contains((const char *)(intptr_t){}, (const char *)(intptr_t){}) != 0)",
                    text, needle
                );
                (self.emit_temp(&Type::Bool, &call), Type::Bool)
            }
            "to_str" => {
                let (value, ty) = self.gen_expr(&args[0]);
                let call = if ty == Type::Float {
                    format!(
                        "(int64_t)(intptr_t)kaze_float_to_str({})",
                        value
                    )
                } else {
                    format!("(int64_t)(intptr_t)kaze_int_to_str({})", value)
                };
                (self.emit_temp(&Type::Str, &call), Type::Str)
            }
            "to_float" => {
                let (value, ty) = self.gen_expr(&args[0]);
                let call = if ty == Type::Str {
                    format!(
                        "kaze_str_to_float((const char *)(intptr_t){})",
                        value
                    )
                } else {
                    format!("kaze_int_to_float({})", value)
                };
                (self.emit_temp(&Type::Float, &call), Type::Float)
            }
            "push" => {
                let (list, list_ty) = self.gen_expr(&args[0]);
                let elem = match list_ty {
                    Type::List(elem) => *elem,
                    other => panic!("cgen: push on {:?}", other),
                };
                let (value, _) = self.gen_expr_expected(&args[1], Some(&elem));
                let slot = value_to_slot(&value, &elem);
                self.emit_void_call(&format!(
                    "kaze_list_push((int64_t*)(intptr_t){}, {})",
                    list, slot
                ));
                (String::new(), Type::Void)
            }
            "pop" => {
                let (list, list_ty) = self.gen_expr(&args[0]);
                let elem = match list_ty {
                    Type::List(elem) => *elem,
                    other => panic!("cgen: pop on {:?}", other),
                };
                let call = format!(
                    "kaze_list_pop((int64_t*)(intptr_t){})",
                    list
                );
                let value = slot_to_value(&call, &elem);
                let temp = self.emit_temp(&elem, &value);
                (temp, elem)
            }
            "has" => {
                let (map, _) = self.gen_expr(&args[0]);
                let (key, _) = self.gen_expr_expected(&args[1], Some(&Type::Str));
                let call = format!(
                    "kaze_map_has((int64_t*)(intptr_t){}, (const char *)(intptr_t){})",
                    map, key
                );
                (self.emit_temp(&Type::Bool, &call), Type::Bool)
            }
            "keys" => {
                let (map, _) = self.gen_expr(&args[0]);
                let call = format!(
                    "(int64_t)(intptr_t)kaze_map_keys((int64_t*)(intptr_t){})",
                    map
                );
                (
                    self.emit_temp(&Type::List(Box::new(Type::Str)), &call),
                    Type::List(Box::new(Type::Str)),
                )
            }
            "split" => {
                let (text, _) = self.gen_expr_expected(&args[0], Some(&Type::Str));
                let (separator, _) =
                    self.gen_expr_expected(&args[1], Some(&Type::Str));
                let call = format!(
                    "(int64_t)(intptr_t)kaze_split((const char *)(intptr_t){}, (const char *)(intptr_t){})",
                    text, separator
                );
                (
                    self.emit_temp(&Type::List(Box::new(Type::Str)), &call),
                    Type::List(Box::new(Type::Str)),
                )
            }
            "range" => {
                let ret_ty = Type::List(Box::new(Type::Int));
                let call = if args.len() == 1 {
                    let (end, _) = self.gen_expr_expected(&args[0], Some(&Type::Int));
                    format!("(int64_t)(intptr_t)kaze_range1({})", end)
                } else {
                    let (start, _) =
                        self.gen_expr_expected(&args[0], Some(&Type::Int));
                    let (end, _) = self.gen_expr_expected(&args[1], Some(&Type::Int));
                    format!(
                        "(int64_t)(intptr_t)kaze_range2({}, {})",
                        start, end
                    )
                };
                (self.emit_temp(&ret_ty, &call), ret_ty)
            }
            "args" => {
                let call = "(int64_t)(intptr_t)kaze_args()";
                let ty = Type::List(Box::new(Type::Str));
                (self.emit_temp(&ty, call), ty)
            }
            "read_stdin" => {
                let call = "(int64_t)(intptr_t)kaze_read_stdin()";
                (self.emit_temp(&Type::Str, call), Type::Str)
            }
            "env" => {
                let (value, _) = self.gen_expr_expected(&args[0], Some(&Type::Str));
                let call = format!(
                    "(int64_t)(intptr_t)kaze_env((const char *)(intptr_t){})",
                    value
                );
                (self.emit_temp(&Type::Str, &call), Type::Str)
            }
            "exit" => {
                let (value, _) = self.gen_expr_expected(&args[0], Some(&Type::Int));
                self.emit_void_call(&format!("kaze_exit({})", value));
                (String::new(), Type::Void)
            }
            "read_file" => {
                let (value, _) = self.gen_expr_expected(&args[0], Some(&Type::Str));
                let call = format!(
                    "(int64_t)(intptr_t)kaze_read_file((const char *)(intptr_t){})",
                    value
                );
                (self.emit_temp(&Type::Str, &call), Type::Str)
            }
            "write_file" => {
                let (path, _) = self.gen_expr_expected(&args[0], Some(&Type::Str));
                let (content, _) =
                    self.gen_expr_expected(&args[1], Some(&Type::Str));
                self.emit_void_call(&format!(
                    "kaze_write_file((const char *)(intptr_t){}, (const char *)(intptr_t){})",
                    path, content
                ));
                (String::new(), Type::Void)
            }
            "file_exists" => {
                let (value, _) = self.gen_expr_expected(&args[0], Some(&Type::Str));
                let call = format!(
                    "kaze_file_exists((const char *)(intptr_t){})",
                    value
                );
                (self.emit_temp(&Type::Bool, &call), Type::Bool)
            }
            "read_lines" => {
                let (value, _) = self.gen_expr_expected(&args[0], Some(&Type::Str));
                let call = format!(
                    "(int64_t)(intptr_t)kaze_read_lines((const char *)(intptr_t){})",
                    value
                );
                let ty = Type::List(Box::new(Type::Str));
                (self.emit_temp(&ty, &call), ty)
            }
            "eprint" => {
                let (value, ty) = self.gen_expr(&args[0]);
                let call = match ty {
                    Type::Int => format!("kaze_eprint_int({})", value),
                    Type::Bool => format!("kaze_eprint_bool({})", value),
                    Type::Str => format!(
                        "kaze_eprint_str((const char *)(intptr_t){})",
                        value
                    ),
                    Type::Ptr => format!("kaze_eprint_ptr({})", value),
                    Type::Float => format!("kaze_eprint_float({})", value),
                    other => panic!("cgen: eprint on {:?}", other),
                };
                self.emit_void_call(&call);
                (String::new(), Type::Void)
            }
            "exec" => {
                let (value, _) = self.gen_expr_expected(&args[0], Some(&Type::Str));
                let call = format!(
                    "(int64_t)(intptr_t)kaze_exec((const char *)(intptr_t){})",
                    value
                );
                (self.emit_temp(&Type::Str, &call), Type::Str)
            }
            "exec_code" => {
                let (value, _) = self.gen_expr_expected(&args[0], Some(&Type::Str));
                let call = format!(
                    "kaze_exec_code((const char *)(intptr_t){})",
                    value
                );
                (self.emit_temp(&Type::Int, &call), Type::Int)
            }
            "trim" => {
                let (value, _) = self.gen_expr_expected(&args[0], Some(&Type::Str));
                let call = format!(
                    "(int64_t)(intptr_t)kaze_trim((const char *)(intptr_t){})",
                    value
                );
                (self.emit_temp(&Type::Str, &call), Type::Str)
            }
            "starts_with" | "ends_with" => {
                let (text, _) = self.gen_expr_expected(&args[0], Some(&Type::Str));
                let (affix, _) = self.gen_expr_expected(&args[1], Some(&Type::Str));
                let function = if name == "starts_with" {
                    "kaze_starts_with"
                } else {
                    "kaze_ends_with"
                };
                let call = format!(
                    "{}((const char *)(intptr_t){}, (const char *)(intptr_t){})",
                    function, text, affix
                );
                (self.emit_temp(&Type::Bool, &call), Type::Bool)
            }
            "replace" => {
                let (text, _) = self.gen_expr_expected(&args[0], Some(&Type::Str));
                let (from, _) = self.gen_expr_expected(&args[1], Some(&Type::Str));
                let (to, _) = self.gen_expr_expected(&args[2], Some(&Type::Str));
                let call = format!(
                    "(int64_t)(intptr_t)kaze_replace((const char *)(intptr_t){}, (const char *)(intptr_t){}, (const char *)(intptr_t){})",
                    text, from, to
                );
                (self.emit_temp(&Type::Str, &call), Type::Str)
            }
            "to_int" => {
                let (value, ty) = self.gen_expr(&args[0]);
                if ty == Type::Ptr {
                    return (value, Type::Int);
                }
                let call = if ty == Type::Float {
                    format!("kaze_float_to_int({})", value)
                } else {
                    format!("kaze_to_int((const char *)(intptr_t){})", value)
                };
                (self.emit_temp(&Type::Int, &call), Type::Int)
            }
            "to_ptr" => {
                let (value, _) = self.gen_expr_expected(&args[0], Some(&Type::Int));
                (self.emit_temp(&Type::Ptr, &value), Type::Ptr)
            }
            "json_get" => {
                let (json, _) = self.gen_expr_expected(&args[0], Some(&Type::Str));
                let (key, _) = self.gen_expr_expected(&args[1], Some(&Type::Str));
                let call = format!(
                    "(int64_t)(intptr_t)kaze_json_get((const char *)(intptr_t){}, (const char *)(intptr_t){})",
                    json, key
                );
                (self.emit_temp(&Type::Str, &call), Type::Str)
            }
            "json_has" => {
                let (json, _) = self.gen_expr_expected(&args[0], Some(&Type::Str));
                let (key, _) = self.gen_expr_expected(&args[1], Some(&Type::Str));
                let call = format!(
                    "kaze_json_has((const char *)(intptr_t){}, (const char *)(intptr_t){})",
                    json, key
                );
                (self.emit_temp(&Type::Bool, &call), Type::Bool)
            }
            "json_array" => {
                let (json, _) = self.gen_expr_expected(&args[0], Some(&Type::Str));
                let call = format!(
                    "(int64_t)(intptr_t)kaze_json_array((const char *)(intptr_t){})",
                    json
                );
                let ty = Type::List(Box::new(Type::Str));
                (self.emit_temp(&ty, &call), ty)
            }
            "json_encode_map" => {
                let (map, _) = self.gen_expr_expected(
                    &args[0],
                    Some(&Type::Map(Box::new(Type::Str))),
                );
                let call = format!(
                    "(int64_t)(intptr_t)kaze_json_encode_map((int64_t*)(intptr_t){})",
                    map
                );
                (self.emit_temp(&Type::Str, &call), Type::Str)
            }
            "char_at" => {
                let (text, _) = self.gen_expr_expected(&args[0], Some(&Type::Str));
                let (index, _) = self.gen_expr_expected(&args[1], Some(&Type::Int));
                let call = format!(
                    "(int64_t)(intptr_t)kaze_char_at((const char *)(intptr_t){}, {})",
                    text, index
                );
                (self.emit_temp(&Type::Str, &call), Type::Str)
            }
            "substr" => {
                let (text, _) = self.gen_expr_expected(&args[0], Some(&Type::Str));
                let (start, _) = self.gen_expr_expected(&args[1], Some(&Type::Int));
                let (length, _) = self.gen_expr_expected(&args[2], Some(&Type::Int));
                let call = format!(
                    "(int64_t)(intptr_t)kaze_substr((const char *)(intptr_t){}, {}, {})",
                    text, start, length
                );
                (self.emit_temp(&Type::Str, &call), Type::Str)
            }
            "load_i32" => {
                let (pointer, _) = self.gen_expr_expected(&args[0], Some(&Type::Ptr));
                let call = format!("(int64_t)*(int32_t*)(intptr_t){}", pointer);
                (self.emit_temp(&Type::Int, &call), Type::Int)
            }
            "load_i64" => {
                let (pointer, _) = self.gen_expr_expected(&args[0], Some(&Type::Ptr));
                let call = format!("*(int64_t*)(intptr_t){}", pointer);
                (self.emit_temp(&Type::Int, &call), Type::Int)
            }
            "load_ptr" => {
                let (pointer, _) = self.gen_expr_expected(&args[0], Some(&Type::Ptr));
                let call = format!(
                    "(int64_t)(intptr_t)*(void**)(intptr_t){}",
                    pointer
                );
                (self.emit_temp(&Type::Ptr, &call), Type::Ptr)
            }
            "load_u8" => {
                let (pointer, _) = self.gen_expr_expected(&args[0], Some(&Type::Ptr));
                let call = format!("(int64_t)*(uint8_t*)(intptr_t){}", pointer);
                (self.emit_temp(&Type::Int, &call), Type::Int)
            }
            "load_f64" => {
                let (pointer, _) = self.gen_expr_expected(&args[0], Some(&Type::Ptr));
                let call = format!("*(double*)(intptr_t){}", pointer);
                (self.emit_temp(&Type::Float, &call), Type::Float)
            }
            "store_i32" | "store_i64" | "store_ptr" | "store_u8" | "store_f64" => {
                let (pointer, _) = self.gen_expr_expected(&args[0], Some(&Type::Ptr));
                let pointer = self.emit_temp(&Type::Ptr, &pointer);
                let value_ty = match name {
                    "store_ptr" => Type::Ptr,
                    "store_f64" => Type::Float,
                    _ => Type::Int,
                };
                let (value, _) =
                    self.gen_expr_expected(&args[1], Some(&value_ty));
                let store = match name {
                    "store_i32" => format!(
                        "*(int32_t*)(intptr_t){} = (int32_t){};",
                        pointer, value
                    ),
                    "store_i64" => {
                        format!("*(int64_t*)(intptr_t){} = {};", pointer, value)
                    }
                    "store_ptr" => format!(
                        "*(int64_t*)(intptr_t){} = (int64_t){};",
                        pointer, value
                    ),
                    "store_u8" => format!(
                        "*(uint8_t*)(intptr_t){} = (uint8_t){};",
                        pointer, value
                    ),
                    _ => format!("*(double*)(intptr_t){} = {};", pointer, value),
                };
                self.emit_void_call(&store);
                (String::new(), Type::Void)
            }
            "ptr_add" => {
                let (pointer, _) = self.gen_expr_expected(&args[0], Some(&Type::Ptr));
                let pointer = self.emit_temp(&Type::Ptr, &pointer);
                let (offset, _) = self.gen_expr_expected(&args[1], Some(&Type::Int));
                let call = format!(
                    "(int64_t)(intptr_t)((char*)(intptr_t){} + {})",
                    pointer, offset
                );
                (self.emit_temp(&Type::Ptr, &call), Type::Ptr)
            }
            "str_as_ptr" => {
                let (value, _) = self.gen_expr_expected(&args[0], Some(&Type::Str));
                (value, Type::Ptr)
            }
            "ptr_as_str" => {
                let (value, _) = self.gen_expr_expected(&args[0], Some(&Type::Ptr));
                (value, Type::Str)
            }
            "free_list" | "free_map" | "free_pack" => {
                let (value, _) = self.gen_expr(&args[0]);
                let call = match name {
                    "free_list" => format!(
                        "kaze_list_free((int64_t*)(intptr_t){})",
                        value
                    ),
                    "free_map" => format!(
                        "kaze_map_free((int64_t*)(intptr_t){})",
                        value
                    ),
                    _ => format!("kaze_pack_free((void *)(intptr_t){})", value),
                };
                self.emit_void_call(&call);
                (String::new(), Type::Void)
            }
            _ => self.gen_user_call(name, args),
        }
    }

    fn gen_user_call(&mut self, name: &str, args: &[Expr]) -> (String, Type) {
        let signature = self
            .signatures
            .get(name)
            .cloned()
            .unwrap_or_else(|| panic!("cgen: unknown function '{}'", name));
        let mut evaluated = Vec::with_capacity(args.len());
        for (arg, param_ty) in args.iter().zip(signature.params.iter()) {
            let (value, _) = self.gen_expr_expected(arg, Some(param_ty));
            evaluated.push(value);
        }
        let target = match &signature.c_symbol {
            Some(_) => self
                .extern_aliases
                .get(name)
                .cloned()
                .expect("cgen: extern alias must exist"),
            None => format!("kaze_fn_{}", name),
        };
        let call = format!("{}({})", target, evaluated.join(", "));
        match &signature.ret {
            Type::Void => {
                self.emit_void_call(&call);
                (String::new(), Type::Void)
            }
            ret => {
                let ret = ret.clone();
                let value = self.emit_temp(&ret, &call);
                (value, ret)
            }
        }
    }
}
