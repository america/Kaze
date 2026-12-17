use std::collections::{HashMap, HashSet};
use std::fmt::Write;

use crate::ast::{BinaryOp, Expr, Function, Program, Stmt, Type, UnaryOp};

const ARG_REGISTERS: [&str; 6] = ["rdi", "rsi", "rdx", "rcx", "r8", "r9"];

fn symbol_name(name: &str) -> String {
    format!("kaze_fn_{}", name)
}

#[derive(Clone)]
struct FnSig {
    params: Vec<Type>,
    ret: Type,
}

#[derive(Clone)]
struct PackLayout {
    fields: Vec<(String, Type)>,
}

#[derive(Clone)]
enum VarLoc {
    Local(usize),
    Global(usize),
}

#[derive(Clone)]
struct GlobalSlot {
    name: String,
    ty: Type,
    init: Expr,
}

pub fn generate(program: &Program) -> String {
    let mut out = String::new();
    writeln!(out, ".intel_syntax noprefix").unwrap();
    writeln!(out, ".text").unwrap();

    let global_slots: Vec<GlobalSlot> = program
        .globals
        .iter()
        .map(|global| GlobalSlot {
            name: global.name.clone(),
            ty: global.ty.clone(),
            init: global.init.clone(),
        })
        .collect();
    let globals: HashMap<String, (usize, Type)> = global_slots
        .iter()
        .enumerate()
        .map(|(index, global)| (global.name.clone(), (index, global.ty.clone())))
        .collect();

    let mut generator = Generator {
        out: &mut out,
        label_counter: 0,
        stack_depth: 0,
        strings: Vec::new(),
        signatures: build_signatures(program),
        extern_symbols: build_extern_symbols(program),
        packs: build_pack_layouts(program),
        globals,
        global_slots,
        current_ret: Type::Void,
        loop_labels: Vec::new(),
    };

    for func in &program.functions {
        generator.gen_function(func);
    }

    generator.emit_main_wrapper();
    generator.emit_globals();
    generator.emit_runtime();
    generator.emit_rodata();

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
            },
        );
    }
    for function in &program.functions {
        signatures.insert(
            function.name.clone(),
            FnSig {
                params: function.params.iter().map(|p| p.ty.clone()).collect(),
                ret: effective_return(function),
            },
        );
    }
    signatures
}

fn build_extern_symbols(program: &Program) -> HashMap<String, String> {
    program
        .externs
        .iter()
        .map(|extern_fn| (extern_fn.name.clone(), extern_fn.c_symbol.clone()))
        .collect()
}

fn build_pack_layouts(program: &Program) -> HashMap<String, PackLayout> {
    program
        .packs
        .iter()
        .map(|pack| {
            (
                pack.name.clone(),
                PackLayout {
                    fields: pack
                        .fields
                        .iter()
                        .map(|field| (field.name.clone(), field.ty.clone()))
                        .collect(),
                },
            )
        })
        .collect()
}

fn effective_return(function: &Function) -> Type {
    if function.name == "main" && function.ret == Type::Void {
        Type::Int
    } else {
        function.ret.clone()
    }
}

struct Generator<'a> {
    out: &'a mut String,
    label_counter: usize,
    stack_depth: usize,
    strings: Vec<String>,
    signatures: HashMap<String, FnSig>,
    extern_symbols: HashMap<String, String>,
    packs: HashMap<String, PackLayout>,
    globals: HashMap<String, (usize, Type)>,
    global_slots: Vec<GlobalSlot>,
    current_ret: Type,
    loop_labels: Vec<(String, String)>,
}

impl<'a> Generator<'a> {
    fn gen_function(&mut self, func: &Function) {
        let local_count = count_locals(func);
        let param_count = func.params.len();
        let total_slots = param_count + local_count;
        let stack_size = (total_slots * 8).div_ceil(16) * 16;

        let symbol = symbol_name(&func.name);
        writeln!(self.out, ".globl {}", symbol).unwrap();
        writeln!(self.out, "{}:", symbol).unwrap();
        writeln!(self.out, "  push rbp").unwrap();
        writeln!(self.out, "  mov rbp, rsp").unwrap();
        if stack_size > 0 {
            writeln!(self.out, "  sub rsp, {}", stack_size).unwrap();
        }

        self.stack_depth = 0;
        self.loop_labels.clear();
        self.current_ret = effective_return(func);

        let mut scopes: Vec<HashMap<String, (usize, Type)>> = vec![HashMap::new()];
        {
            let scope = scopes
                .last_mut()
                .expect("scope stack must not be empty");
            let mut gpr = 0usize;
            let mut xmm = 0usize;
            for (index, param) in func.params.iter().enumerate() {
                let offset = (index + 1) * 8;
                scope.insert(param.name.clone(), (offset, param.ty.clone()));
                if param.ty == Type::Float {
                    writeln!(self.out, "  movq [rbp - {}], xmm{}", offset, xmm).unwrap();
                    xmm += 1;
                } else {
                    writeln!(
                        self.out,
                        "  mov [rbp - {}], {}",
                        offset, ARG_REGISTERS[gpr]
                    )
                    .unwrap();
                    gpr += 1;
                }
            }
        }

        let mut next_offset = param_count;
        self.gen_stmts(&func.body, &mut scopes, &mut next_offset);

        // Reaching the end of a non-void function without an explicit
        // `return` must still produce a value of the declared type. In
        // particular, `str` must never fall through as NULL.
        match self.current_ret {
            Type::Str => {
                writeln!(self.out, "  lea rax, [rip + .Lempty_str]").unwrap();
            }
            Type::List(_) => {
                writeln!(self.out, "  mov rdi, 0").unwrap();
                self.call("kaze_list_new");
            }
            Type::Map(_) => {
                self.call("kaze_map_new");
            }
            Type::Pack(ref name) => {
                let name = name.clone();
                let mut visiting = HashSet::new();
                self.gen_default_pack(&name, &mut visiting);
            }
            Type::Ptr => {
                writeln!(self.out, "  mov rax, 0").unwrap();
            }
            Type::Float => {
                writeln!(self.out, "  mov rax, 0").unwrap();
                writeln!(self.out, "  movq xmm0, rax").unwrap();
            }
            _ => {
                writeln!(self.out, "  mov rax, 0").unwrap();
            }
        }
        self.emit_epilogue();
    }

    /// Emit the default value of a type into `rax`. This is used when a
    /// function reaches its end without an explicit `return`, so reference
    /// types never fall through as NULL.
    fn gen_default_value(&mut self, ty: &Type, visiting: &mut HashSet<String>) {
        match ty {
            Type::Str => {
                writeln!(self.out, "  lea rax, [rip + .Lempty_str]").unwrap();
            }
            Type::List(_) => {
                writeln!(self.out, "  mov rdi, 0").unwrap();
                self.call("kaze_list_new");
            }
            Type::Map(_) => {
                self.call("kaze_map_new");
            }
            Type::Pack(name) => self.gen_default_pack(name, visiting),
            Type::Int | Type::Float | Type::Bool | Type::Ptr | Type::Void => {
                writeln!(self.out, "  mov rax, 0").unwrap();
            }
        }
    }

    /// Allocate a zero-initialized pack and recursively fill every
    /// reference-typed field with an empty value so field access is safe.
    fn gen_default_pack(&mut self, name: &str, visiting: &mut HashSet<String>) {
        if !visiting.insert(name.to_string()) {
            writeln!(self.out, "  mov rax, 0").unwrap();
            return;
        }
        let layout = self
            .packs
            .get(name)
            .cloned()
            .unwrap_or(PackLayout { fields: Vec::new() });
        writeln!(self.out, "  mov rdi, {}", layout.fields.len()).unwrap();
        self.call("kaze_pack_new");
        self.push_rax();
        for (index, (_, field_ty)) in layout.fields.iter().enumerate() {
            self.gen_default_value(field_ty, visiting);
            writeln!(self.out, "  mov rdx, [rsp]").unwrap();
            writeln!(self.out, "  mov [rdx + {}], rax", index * 8).unwrap();
        }
        self.pop_into("rax");
        visiting.remove(name);
    }

    fn emit_main_wrapper(&mut self) {
        // User functions are emitted under mangled symbols so that legal
        // function names cannot collide with libc, assembler, or runtime
        // symbols. A thin `main` wrapper provides the process entry point.
        writeln!(self.out, ".globl main").unwrap();
        writeln!(self.out, "main:").unwrap();
        writeln!(self.out, "  push rbp").unwrap();
        writeln!(self.out, "  mov rbp, rsp").unwrap();
        // Preserve the process arguments so `args()` works from any function.
        writeln!(self.out, "  call kaze_init_args").unwrap();
        // Register every global slot as a GC root; conservative stack scanning
        // cannot see `.data` slots on its own.
        for index in 0..self.global_slots.len() {
            writeln!(self.out, "  lea rdi, [rip + kaze_g_{}]", index).unwrap();
            writeln!(self.out, "  call kaze_gc_add_root").unwrap();
        }
        writeln!(self.out, "  call {}", symbol_name("main")).unwrap();
        writeln!(self.out, "  mov rsp, rbp").unwrap();
        writeln!(self.out, "  pop rbp").unwrap();
        writeln!(self.out, "  ret").unwrap();
    }

    fn emit_epilogue(&mut self) {
        writeln!(self.out, "  mov rsp, rbp").unwrap();
        writeln!(self.out, "  pop rbp").unwrap();
        writeln!(self.out, "  ret").unwrap();
    }

    fn push_rax(&mut self) {
        writeln!(self.out, "  push rax").unwrap();
        self.stack_depth += 1;
    }

    fn pop_into(&mut self, register: &str) {
        writeln!(self.out, "  pop {}", register).unwrap();
        self.stack_depth -= 1;
    }

    fn call(&mut self, target: &str) {
        // The SysV AMD64 ABI requires rsp to be 16-byte aligned right before
        // a call. The prologue leaves rsp aligned, so an odd number of
        // outstanding pushes must be compensated for.
        if self.stack_depth % 2 == 1 {
            writeln!(self.out, "  sub rsp, 8").unwrap();
            writeln!(self.out, "  call {}", target).unwrap();
            writeln!(self.out, "  add rsp, 8").unwrap();
        } else {
            writeln!(self.out, "  call {}", target).unwrap();
        }
    }

    fn resolve(&self, scopes: &[HashMap<String, (usize, Type)>], name: &str) -> (VarLoc, Type) {
        if let Some(entry) = self.resolve_opt(scopes, name) {
            return entry;
        }
        panic!("codegen: unknown variable '{}'", name)
    }

    fn resolve_opt(
        &self,
        scopes: &[HashMap<String, (usize, Type)>],
        name: &str,
    ) -> Option<(VarLoc, Type)> {
        for scope in scopes.iter().rev() {
            if let Some((offset, ty)) = scope.get(name) {
                return Some((VarLoc::Local(*offset), ty.clone()));
            }
        }
        self.globals
            .get(name)
            .map(|(index, ty)| (VarLoc::Global(*index), ty.clone()))
    }

    fn gen_stmts(
        &mut self,
        stmts: &[Stmt],
        scopes: &mut Vec<HashMap<String, (usize, Type)>>,
        next_offset: &mut usize,
    ) {
        for stmt in stmts {
            self.gen_stmt(stmt, scopes, next_offset);
        }
    }

    fn gen_stmt(
        &mut self,
        stmt: &Stmt,
        scopes: &mut Vec<HashMap<String, (usize, Type)>>,
        next_offset: &mut usize,
    ) {
        match stmt {
            Stmt::TypedDecl {
                name, ty, init, ..
            } => {
                // Evaluate the initializer in the enclosing scope before
                // declaring the variable, so shadowing declarations can refer
                // to the outer variable.
                self.gen_expr_expected(init, Some(ty), scopes);
                *next_offset += 1;
                let offset = *next_offset * 8;
                scopes
                    .last_mut()
                    .expect("scope stack must not be empty")
                    .insert(name.clone(), (offset, ty.clone()));
                writeln!(self.out, "  mov [rbp - {}], rax", offset).unwrap();
            }
            Stmt::AssignOrInfer { name, expr, .. } => {
                if let Some((loc, ty)) = self.resolve_opt(scopes, name) {
                    self.gen_expr_expected(expr, Some(&ty), scopes);
                    match loc {
                        VarLoc::Local(offset) => {
                            writeln!(self.out, "  mov [rbp - {}], rax", offset).unwrap();
                        }
                        VarLoc::Global(index) => {
                            writeln!(self.out, "  mov [rip + kaze_g_{}], rax", index)
                                .unwrap();
                        }
                    }
                } else {
                    let expr_ty = self.gen_expr(expr, scopes);
                    *next_offset += 1;
                    let offset = *next_offset * 8;
                    scopes
                        .last_mut()
                        .expect("scope stack must not be empty")
                        .insert(name.clone(), (offset, expr_ty));
                    writeln!(self.out, "  mov [rbp - {}], rax", offset).unwrap();
                }
            }
            Stmt::Print { expr, .. } => {
                let ty = self.gen_expr(expr, scopes);
                match ty {
                    Type::Int => {
                        writeln!(self.out, "  mov rsi, rax").unwrap();
                        writeln!(self.out, "  lea rdi, [rip + .Lfmt_int]").unwrap();
                        writeln!(self.out, "  mov rax, 0").unwrap();
                        self.call("printf@PLT");
                    }
                    Type::Str => {
                        writeln!(self.out, "  mov rsi, rax").unwrap();
                        writeln!(self.out, "  lea rdi, [rip + .Lfmt_str]").unwrap();
                        writeln!(self.out, "  mov rax, 0").unwrap();
                        self.call("printf@PLT");
                    }
                    Type::Ptr => {
                        writeln!(self.out, "  mov rsi, rax").unwrap();
                        writeln!(self.out, "  lea rdi, [rip + .Lfmt_ptr]").unwrap();
                        writeln!(self.out, "  mov rax, 0").unwrap();
                        self.call("printf@PLT");
                    }
                    Type::Bool => {
                        let id = self.label_counter;
                        self.label_counter += 1;
                        let false_label = format!(".Lbool_false_{}", id);
                        let end_label = format!(".Lbool_end_{}", id);
                        writeln!(self.out, "  cmp rax, 0").unwrap();
                        writeln!(self.out, "  je {}", false_label).unwrap();
                        writeln!(self.out, "  lea rdi, [rip + .Ltrue]").unwrap();
                        writeln!(self.out, "  jmp {}", end_label).unwrap();
                        writeln!(self.out, "{}:", false_label).unwrap();
                        writeln!(self.out, "  lea rdi, [rip + .Lfalse]").unwrap();
                        writeln!(self.out, "{}:", end_label).unwrap();
                        writeln!(self.out, "  mov rax, 0").unwrap();
                        self.call("printf@PLT");
                    }
                    Type::Float => {
                        writeln!(self.out, "  movq xmm0, rax").unwrap();
                        self.call("kaze_print_float");
                    }
                    Type::Void | Type::List(_) | Type::Map(_) | Type::Pack(_) => {
                        unreachable!("unsupported type passed to print")
                    }
                }
            }
            Stmt::Return { value, .. } => {
                match value {
                    Some(expr) => {
                        let ret = self.current_ret.clone();
                        self.gen_expr_expected(expr, Some(&ret), scopes);
                        if ret == Type::Float {
                            writeln!(self.out, "  movq xmm0, rax").unwrap();
                        }
                    }
                    None => {
                        writeln!(self.out, "  mov rax, 0").unwrap();
                    }
                }
                self.emit_epilogue();
            }
            Stmt::Expr(expr) => {
                self.gen_expr(expr, scopes);
            }
            Stmt::Block(stmts) => {
                scopes.push(HashMap::new());
                self.gen_stmts(stmts, scopes, next_offset);
                scopes.pop();
            }
            Stmt::If {
                cond,
                then_branch,
                else_branch,
                ..
            } => {
                let id = self.label_counter;
                self.label_counter += 1;
                let else_label = format!(".Lelse_{}", id);
                let end_label = format!(".Lend_{}", id);

                self.gen_expr(cond, scopes);
                writeln!(self.out, "  cmp rax, 0").unwrap();
                if else_branch.is_some() {
                    writeln!(self.out, "  je {}", else_label).unwrap();
                } else {
                    writeln!(self.out, "  je {}", end_label).unwrap();
                }

                scopes.push(HashMap::new());
                self.gen_stmts(then_branch, scopes, next_offset);
                scopes.pop();

                if let Some(else_branch) = else_branch {
                    writeln!(self.out, "  jmp {}", end_label).unwrap();
                    writeln!(self.out, "{}:", else_label).unwrap();
                    self.gen_stmt(else_branch, scopes, next_offset);
                    writeln!(self.out, "{}:", end_label).unwrap();
                } else {
                    writeln!(self.out, "{}:", end_label).unwrap();
                }
            }
            Stmt::While { cond, body, .. } => {
                let id = self.label_counter;
                self.label_counter += 1;
                let begin_label = format!(".Lwhile_begin_{}", id);
                let end_label = format!(".Lwhile_end_{}", id);

                writeln!(self.out, "{}:", begin_label).unwrap();
                self.gen_expr(cond, scopes);
                writeln!(self.out, "  cmp rax, 0").unwrap();
                writeln!(self.out, "  je {}", end_label).unwrap();

                self.loop_labels
                    .push((begin_label.clone(), end_label.clone()));
                scopes.push(HashMap::new());
                self.gen_stmts(body, scopes, next_offset);
                scopes.pop();
                self.loop_labels.pop();

                writeln!(self.out, "  jmp {}", begin_label).unwrap();
                writeln!(self.out, "{}:", end_label).unwrap();
            }
            Stmt::For {
                name, iter, body, ..
            } => {
                let id = self.label_counter;
                self.label_counter += 1;
                let begin_label = format!(".Lfor_begin_{}", id);
                let step_label = format!(".Lfor_step_{}", id);
                let end_label = format!(".Lfor_end_{}", id);

                let iter_ty = self.gen_expr(iter, scopes);
                let elem_ty = match iter_ty {
                    Type::List(elem) => *elem,
                    _ => Type::Int,
                };

                *next_offset += 1;
                let list_offset = *next_offset * 8;
                *next_offset += 1;
                let index_offset = *next_offset * 8;
                *next_offset += 1;
                let var_offset = *next_offset * 8;

                writeln!(self.out, "  mov [rbp - {}], rax", list_offset).unwrap();
                writeln!(self.out, "  mov QWORD PTR [rbp - {}], 0", index_offset).unwrap();

                writeln!(self.out, "{}:", begin_label).unwrap();
                writeln!(self.out, "  mov rdi, [rbp - {}]", list_offset).unwrap();
                self.call("kaze_list_len");
                writeln!(self.out, "  mov rdi, rax").unwrap();
                writeln!(self.out, "  mov rsi, [rbp - {}]", index_offset).unwrap();
                writeln!(self.out, "  cmp rsi, rdi").unwrap();
                writeln!(self.out, "  jge {}", end_label).unwrap();
                writeln!(self.out, "  mov rdi, [rbp - {}]", list_offset).unwrap();
                writeln!(self.out, "  mov rsi, [rbp - {}]", index_offset).unwrap();
                self.call("kaze_list_get");
                writeln!(self.out, "  mov [rbp - {}], rax", var_offset).unwrap();

                self.loop_labels
                    .push((step_label.clone(), end_label.clone()));
                scopes.push(HashMap::new());
                scopes
                    .last_mut()
                    .expect("scope stack must not be empty")
                    .insert(name.clone(), (var_offset, elem_ty));
                self.gen_stmts(body, scopes, next_offset);
                scopes.pop();
                self.loop_labels.pop();

                writeln!(self.out, "{}:", step_label).unwrap();
                writeln!(self.out, "  mov rax, [rbp - {}]", index_offset).unwrap();
                writeln!(self.out, "  add rax, 1").unwrap();
                writeln!(self.out, "  mov [rbp - {}], rax", index_offset).unwrap();
                writeln!(self.out, "  jmp {}", begin_label).unwrap();
                writeln!(self.out, "{}:", end_label).unwrap();
            }
            Stmt::Break { .. } => {
                let (_, break_label) = self
                    .loop_labels
                    .last()
                    .expect("break outside of a loop")
                    .clone();
                writeln!(self.out, "  jmp {}", break_label).unwrap();
            }
            Stmt::Continue { .. } => {
                let (continue_label, _) = self
                    .loop_labels
                    .last()
                    .expect("continue outside of a loop")
                    .clone();
                writeln!(self.out, "  jmp {}", continue_label).unwrap();
            }
            Stmt::IndexAssign {
                target,
                index,
                value,
                ..
            } => {
                let target_ty = self.gen_expr(target, scopes);
                self.push_rax();
                self.gen_expr(index, scopes);
                self.push_rax();
                match target_ty {
                    Type::List(elem) => {
                        self.gen_expr_expected(value, Some(&elem), scopes);
                        writeln!(self.out, "  mov rdx, rax").unwrap();
                        self.pop_into("rsi");
                        self.pop_into("rdi");
                        self.call("kaze_list_set");
                    }
                    Type::Map(val) => {
                        self.gen_expr_expected(value, Some(&val), scopes);
                        writeln!(self.out, "  mov rdx, rax").unwrap();
                        self.pop_into("rsi");
                        self.pop_into("rdi");
                        self.call("kaze_map_set");
                    }
                    _ => panic!("codegen: index assignment on a non-indexable type"),
                }
            }
            Stmt::FieldAssign {
                target,
                field,
                value,
                ..
            } => {
                let target_ty = self.gen_expr(target, scopes);
                let Type::Pack(pack_name) = target_ty else {
                    panic!("codegen: field assignment on a non-pack type");
                };
                let layout = self
                    .packs
                    .get(&pack_name)
                    .expect("codegen: pack layout must exist");
                let (index, field_ty) = layout
                    .fields
                    .iter()
                    .enumerate()
                    .find(|(_, (name, _))| name == field)
                    .map(|(index, (_, ty))| (index, ty.clone()))
                    .expect("codegen: field must exist");
                self.push_rax();
                self.gen_expr_expected(value, Some(&field_ty), scopes);
                writeln!(self.out, "  mov rdx, [rsp]").unwrap();
                writeln!(self.out, "  mov [rdx + {}], rax", index * 8).unwrap();
                self.pop_into("rdx");
            }
        }
    }

    fn gen_expr(
        &mut self,
        expr: &Expr,
        scopes: &[HashMap<String, (usize, Type)>],
    ) -> Type {
        self.gen_expr_expected(expr, None, scopes)
    }

    fn gen_expr_expected(
        &mut self,
        expr: &Expr,
        expected: Option<&Type>,
        scopes: &[HashMap<String, (usize, Type)>],
    ) -> Type {
        match expr {
            Expr::Int(v) => {
                writeln!(self.out, "  mov rax, {}", v).unwrap();
                Type::Int
            }
            Expr::Float(bits) => {
                writeln!(self.out, "  mov rax, 0x{:x}", bits).unwrap();
                Type::Float
            }
            Expr::FnPtr { name, .. } => {
                writeln!(self.out, "  lea rax, [rip + {}]", symbol_name(name)).unwrap();
                Type::Ptr
            }
            Expr::Str(value) => {
                let id = self.strings.len();
                self.strings.push(value.clone());
                writeln!(self.out, "  lea rax, [rip + .Lstr_{}]", id).unwrap();
                Type::Str
            }
            Expr::Bool(value) => {
                writeln!(self.out, "  mov rax, {}", if *value { 1 } else { 0 }).unwrap();
                Type::Bool
            }
            Expr::Null => {
                writeln!(self.out, "  mov rax, 0").unwrap();
                Type::Ptr
            }
            Expr::Var { name, .. } => {
                let (loc, ty) = self.resolve(scopes, name);
                match loc {
                    VarLoc::Local(offset) => {
                        writeln!(self.out, "  mov rax, [rbp - {}]", offset).unwrap();
                    }
                    VarLoc::Global(index) => {
                        writeln!(self.out, "  mov rax, [rip + kaze_g_{}]", index)
                            .unwrap();
                    }
                }
                ty
            }
            Expr::Call { name, args, .. } => self.gen_call(name, args, scopes),
            Expr::Unary { op, expr, .. } => {
                let ty = self.gen_expr(expr, scopes);
                match op {
                    UnaryOp::Plus => ty,
                    UnaryOp::Minus => {
                        if ty == Type::Float {
                            writeln!(self.out, "  btc rax, 63").unwrap();
                        } else {
                            writeln!(self.out, "  neg rax").unwrap();
                        }
                        ty
                    }
                    UnaryOp::Not => {
                        writeln!(self.out, "  cmp rax, 0").unwrap();
                        writeln!(self.out, "  sete al").unwrap();
                        writeln!(self.out, "  movzx rax, al").unwrap();
                        Type::Bool
                    }
                }
            }
            Expr::Binary {
                op, lhs, rhs, ..
            } => self.gen_binary(*op, lhs, rhs, scopes),
            Expr::ListLit { items, .. } => {
                let expected_elem = match expected {
                    Some(Type::List(elem)) => Some(elem.as_ref()),
                    _ => None,
                };
                let len = items.len() as i64;
                writeln!(self.out, "  mov rdi, {}", len).unwrap();
                self.call("kaze_list_new");
                self.push_rax();

                let mut elem_ty: Option<Type> = expected_elem.cloned();
                for item in items {
                    let item_ty = {
                        let item_expected = elem_ty.as_ref();
                        self.gen_expr_expected(item, item_expected, scopes)
                    };
                    if elem_ty.is_none() {
                        elem_ty = Some(item_ty);
                    }
                    writeln!(self.out, "  mov rsi, rax").unwrap();
                    writeln!(self.out, "  mov rdi, [rsp]").unwrap();
                    self.call("kaze_list_push");
                }
                self.pop_into("rax");

                Type::List(Box::new(elem_ty.unwrap_or(Type::Int)))
            }
            Expr::MapLit { entries, .. } => {
                let expected_val = match expected {
                    Some(Type::Map(val)) => Some(val.as_ref()),
                    _ => None,
                };
                self.call("kaze_map_new");
                self.push_rax();

                let mut val_ty: Option<Type> = expected_val.cloned();
                for (key, value) in entries {
                    self.gen_expr(key, scopes);
                    self.push_rax();
                    let value_ty = {
                        let value_expected = val_ty.as_ref();
                        self.gen_expr_expected(value, value_expected, scopes)
                    };
                    if val_ty.is_none() {
                        val_ty = Some(value_ty);
                    }
                    writeln!(self.out, "  mov rdx, rax").unwrap();
                    self.pop_into("rsi");
                    writeln!(self.out, "  mov rdi, [rsp]").unwrap();
                    self.call("kaze_map_set");
                }
                self.pop_into("rax");

                Type::Map(Box::new(val_ty.unwrap_or(Type::Int)))
            }
            Expr::Field {
                target,
                field,
                ..
            } => {
                let target_ty = self.gen_expr(target, scopes);
                let Type::Pack(pack_name) = target_ty else {
                    panic!("codegen: field access on a non-pack type");
                };
                let layout = self
                    .packs
                    .get(&pack_name)
                    .expect("codegen: pack layout must exist");
                let (index, field_ty) = layout
                    .fields
                    .iter()
                    .enumerate()
                    .find(|(_, (name, _))| name == field)
                    .map(|(index, (_, ty))| (index, ty.clone()))
                    .expect("codegen: field must exist");
                writeln!(self.out, "  mov rax, [rax + {}]", index * 8).unwrap();
                field_ty
            }
            Expr::PackLit { name, fields, .. } => {
                let layout = self
                    .packs
                    .get(name)
                    .expect("codegen: pack layout must exist")
                    .clone();
                writeln!(self.out, "  mov rdi, {}", layout.fields.len()).unwrap();
                self.call("kaze_pack_new");
                self.push_rax();
                for (index, (field_name, field_ty)) in layout.fields.iter().enumerate() {
                    let value = fields
                        .iter()
                        .find(|(provided, _)| provided == field_name)
                        .map(|(_, expr)| expr)
                        .expect("codegen: pack literal field must exist");
                    self.gen_expr_expected(value, Some(field_ty), scopes);
                    writeln!(self.out, "  mov rdx, [rsp]").unwrap();
                    writeln!(self.out, "  mov [rdx + {}], rax", index * 8).unwrap();
                }
                self.pop_into("rax");
                Type::Pack(name.clone())
            }
            Expr::Index {
                target,
                index,
                ..
            } => {
                let target_ty = self.gen_expr(target, scopes);
                self.push_rax();
                self.gen_expr(index, scopes);
                writeln!(self.out, "  mov rsi, rax").unwrap();
                self.pop_into("rdi");
                match target_ty {
                    Type::List(elem) => {
                        self.call("kaze_list_get");
                        *elem
                    }
                    Type::Map(val) => {
                        self.call("kaze_map_get");
                        *val
                    }
                    _ => panic!("codegen: indexing a non-indexable value"),
                }
            }
        }
    }

    fn gen_call(
        &mut self,
        name: &str,
        args: &[Expr],
        scopes: &[HashMap<String, (usize, Type)>],
    ) -> Type {
        match name {
            "len" => {
                let ty = self.gen_expr(&args[0], scopes);
                writeln!(self.out, "  mov rdi, rax").unwrap();
                match ty {
                    Type::Str => {
                        self.call("strlen@PLT");
                    }
                    Type::List(_) => {
                        self.call("kaze_list_len");
                    }
                    Type::Map(_) => {
                        self.call("kaze_map_len");
                    }
                    _ => panic!("codegen: invalid argument to len"),
                }
                Type::Int
            }
            "contains" => {
                self.gen_expr(&args[0], scopes);
                self.push_rax();
                self.gen_expr(&args[1], scopes);
                writeln!(self.out, "  mov rsi, rax").unwrap();
                self.pop_into("rdi");
                self.call("strstr@PLT");
                writeln!(self.out, "  cmp rax, 0").unwrap();
                writeln!(self.out, "  setne al").unwrap();
                writeln!(self.out, "  movzx rax, al").unwrap();
                Type::Bool
            }
            "to_str" => {
                let ty = self.gen_expr(&args[0], scopes);
                if ty == Type::Float {
                    writeln!(self.out, "  movq xmm0, rax").unwrap();
                    self.call("kaze_float_to_str");
                } else {
                    writeln!(self.out, "  mov rdi, rax").unwrap();
                    self.call(".Lkaze_to_str");
                }
                Type::Str
            }
            "to_float" => {
                let ty = self.gen_expr(&args[0], scopes);
                if ty == Type::Str {
                    writeln!(self.out, "  mov rdi, rax").unwrap();
                    self.call("kaze_str_to_float");
                } else {
                    writeln!(self.out, "  mov rdi, rax").unwrap();
                    self.call("kaze_int_to_float");
                }
                writeln!(self.out, "  movq rax, xmm0").unwrap();
                Type::Float
            }
            "push" => {
                let list_ty = self.gen_expr(&args[0], scopes);
                let elem = match list_ty {
                    Type::List(elem) => *elem,
                    _ => Type::Int,
                };
                self.push_rax();
                self.gen_expr_expected(&args[1], Some(&elem), scopes);
                writeln!(self.out, "  mov rsi, rax").unwrap();
                self.pop_into("rdi");
                self.call("kaze_list_push");
                Type::Void
            }
            "pop" => {
                let list_ty = self.gen_expr(&args[0], scopes);
                let elem = match list_ty {
                    Type::List(elem) => *elem,
                    _ => Type::Int,
                };
                writeln!(self.out, "  mov rdi, rax").unwrap();
                self.call("kaze_list_pop");
                elem
            }
            "has" => {
                self.gen_expr(&args[0], scopes);
                self.push_rax();
                self.gen_expr(&args[1], scopes);
                writeln!(self.out, "  mov rsi, rax").unwrap();
                self.pop_into("rdi");
                self.call("kaze_map_has");
                Type::Bool
            }
            "keys" => {
                self.gen_expr(&args[0], scopes);
                writeln!(self.out, "  mov rdi, rax").unwrap();
                self.call("kaze_map_keys");
                Type::List(Box::new(Type::Str))
            }
            "split" => {
                self.gen_expr(&args[0], scopes);
                self.push_rax();
                self.gen_expr(&args[1], scopes);
                writeln!(self.out, "  mov rsi, rax").unwrap();
                self.pop_into("rdi");
                self.call("kaze_split");
                Type::List(Box::new(Type::Str))
            }
            "range" => {
                if args.len() == 1 {
                    self.gen_expr(&args[0], scopes);
                    writeln!(self.out, "  mov rdi, rax").unwrap();
                    self.call("kaze_range1");
                } else {
                    self.gen_expr(&args[0], scopes);
                    self.push_rax();
                    self.gen_expr(&args[1], scopes);
                    writeln!(self.out, "  mov rsi, rax").unwrap();
                    self.pop_into("rdi");
                    self.call("kaze_range2");
                }
                Type::List(Box::new(Type::Int))
            }
            "args" => {
                self.call("kaze_args");
                Type::List(Box::new(Type::Str))
            }
            "read_stdin" => {
                self.call("kaze_read_stdin");
                Type::Str
            }
            "env" => {
                self.gen_expr(&args[0], scopes);
                writeln!(self.out, "  mov rdi, rax").unwrap();
                self.call("kaze_env");
                Type::Str
            }
            "exit" => {
                self.gen_expr(&args[0], scopes);
                writeln!(self.out, "  mov rdi, rax").unwrap();
                self.call("kaze_exit");
                Type::Void
            }
            "read_file" => {
                self.gen_expr(&args[0], scopes);
                writeln!(self.out, "  mov rdi, rax").unwrap();
                self.call("kaze_read_file");
                Type::Str
            }
            "file_exists" => {
                self.gen_expr(&args[0], scopes);
                writeln!(self.out, "  mov rdi, rax").unwrap();
                self.call("kaze_file_exists");
                Type::Bool
            }
            "read_lines" => {
                self.gen_expr(&args[0], scopes);
                writeln!(self.out, "  mov rdi, rax").unwrap();
                self.call("kaze_read_lines");
                Type::List(Box::new(Type::Str))
            }
            "write_file" => {
                self.gen_expr(&args[0], scopes);
                self.push_rax();
                self.gen_expr(&args[1], scopes);
                writeln!(self.out, "  mov rsi, rax").unwrap();
                self.pop_into("rdi");
                self.call("kaze_write_file");
                Type::Void
            }
            "eprint" => {
                let ty = self.gen_expr(&args[0], scopes);
                match ty {
                    Type::Int => {
                        writeln!(self.out, "  mov rdi, rax").unwrap();
                        self.call("kaze_eprint_int");
                    }
                    Type::Float => {
                        writeln!(self.out, "  movq xmm0, rax").unwrap();
                        self.call("kaze_eprint_float");
                    }
                    Type::Bool => {
                        writeln!(self.out, "  mov rdi, rax").unwrap();
                        self.call("kaze_eprint_bool");
                    }
                    Type::Str => {
                        writeln!(self.out, "  mov rdi, rax").unwrap();
                        self.call("kaze_eprint_str");
                    }
                    Type::Ptr => {
                        writeln!(self.out, "  mov rdi, rax").unwrap();
                        self.call("kaze_eprint_ptr");
                    }
                    _ => panic!("codegen: unsupported type passed to eprint"),
                }
                Type::Void
            }
            "exec" => {
                self.gen_expr(&args[0], scopes);
                writeln!(self.out, "  mov rdi, rax").unwrap();
                self.call("kaze_exec");
                Type::Str
            }
            "exec_code" => {
                self.gen_expr(&args[0], scopes);
                writeln!(self.out, "  mov rdi, rax").unwrap();
                self.call("kaze_exec_code");
                Type::Int
            }
            "trim" => {
                self.gen_expr(&args[0], scopes);
                writeln!(self.out, "  mov rdi, rax").unwrap();
                self.call("kaze_trim");
                Type::Str
            }
            "starts_with" | "ends_with" => {
                self.gen_expr(&args[0], scopes);
                self.push_rax();
                self.gen_expr(&args[1], scopes);
                writeln!(self.out, "  mov rsi, rax").unwrap();
                self.pop_into("rdi");
                if name == "starts_with" {
                    self.call("kaze_starts_with");
                } else {
                    self.call("kaze_ends_with");
                }
                Type::Bool
            }
            "replace" => {
                self.gen_expr(&args[0], scopes);
                self.push_rax();
                self.gen_expr(&args[1], scopes);
                self.push_rax();
                self.gen_expr(&args[2], scopes);
                writeln!(self.out, "  mov rdx, rax").unwrap();
                self.pop_into("rsi");
                self.pop_into("rdi");
                self.call("kaze_replace");
                Type::Str
            }
            "to_int" => {
                let ty = self.gen_expr(&args[0], scopes);
                if ty == Type::Ptr {
                    return Type::Int;
                }
                if ty == Type::Float {
                    writeln!(self.out, "  movq xmm0, rax").unwrap();
                    self.call("kaze_float_to_int");
                } else {
                    writeln!(self.out, "  mov rdi, rax").unwrap();
                    self.call("kaze_to_int");
                }
                Type::Int
            }
            "to_ptr" => {
                self.gen_expr_expected(&args[0], Some(&Type::Int), scopes);
                Type::Ptr
            }
            "load_i32" => {
                self.gen_expr_expected(&args[0], Some(&Type::Ptr), scopes);
                writeln!(self.out, "  movsxd rax, dword ptr [rax]").unwrap();
                Type::Int
            }
            "load_i64" => {
                self.gen_expr_expected(&args[0], Some(&Type::Ptr), scopes);
                writeln!(self.out, "  mov rax, [rax]").unwrap();
                Type::Int
            }
            "load_ptr" => {
                self.gen_expr_expected(&args[0], Some(&Type::Ptr), scopes);
                writeln!(self.out, "  mov rax, [rax]").unwrap();
                Type::Ptr
            }
            "load_u8" => {
                self.gen_expr_expected(&args[0], Some(&Type::Ptr), scopes);
                writeln!(self.out, "  movzx rax, byte ptr [rax]").unwrap();
                Type::Int
            }
            "load_f64" => {
                self.gen_expr_expected(&args[0], Some(&Type::Ptr), scopes);
                writeln!(self.out, "  mov rax, [rax]").unwrap();
                Type::Float
            }
            "store_i32" | "store_i64" | "store_ptr" | "store_u8" | "store_f64" => {
                self.gen_expr_expected(&args[0], Some(&Type::Ptr), scopes);
                self.push_rax();
                let value_ty = match name {
                    "store_ptr" => Type::Ptr,
                    "store_f64" => Type::Float,
                    _ => Type::Int,
                };
                self.gen_expr_expected(&args[1], Some(&value_ty), scopes);
                self.pop_into("rdi");
                match name {
                    "store_i32" => {
                        writeln!(self.out, "  mov dword ptr [rdi], eax").unwrap();
                    }
                    "store_i64" | "store_ptr" | "store_f64" => {
                        writeln!(self.out, "  mov [rdi], rax").unwrap();
                    }
                    _ => {
                        writeln!(self.out, "  mov byte ptr [rdi], al").unwrap();
                    }
                }
                Type::Void
            }
            "ptr_add" => {
                self.gen_expr_expected(&args[0], Some(&Type::Ptr), scopes);
                self.push_rax();
                self.gen_expr_expected(&args[1], Some(&Type::Int), scopes);
                writeln!(self.out, "  mov rdi, rax").unwrap();
                self.pop_into("rax");
                writeln!(self.out, "  add rax, rdi").unwrap();
                Type::Ptr
            }
            "str_as_ptr" => {
                self.gen_expr_expected(&args[0], Some(&Type::Str), scopes);
                Type::Ptr
            }
            "ptr_as_str" => {
                self.gen_expr_expected(&args[0], Some(&Type::Ptr), scopes);
                Type::Str
            }
            "json_get" => {
                self.gen_expr(&args[0], scopes);
                self.push_rax();
                self.gen_expr(&args[1], scopes);
                writeln!(self.out, "  mov rsi, rax").unwrap();
                self.pop_into("rdi");
                self.call("kaze_json_get");
                Type::Str
            }
            "json_has" => {
                self.gen_expr(&args[0], scopes);
                self.push_rax();
                self.gen_expr(&args[1], scopes);
                writeln!(self.out, "  mov rsi, rax").unwrap();
                self.pop_into("rdi");
                self.call("kaze_json_has");
                Type::Bool
            }
            "json_array" => {
                self.gen_expr(&args[0], scopes);
                writeln!(self.out, "  mov rdi, rax").unwrap();
                self.call("kaze_json_array");
                Type::List(Box::new(Type::Str))
            }
            "json_encode_map" => {
                self.gen_expr(&args[0], scopes);
                writeln!(self.out, "  mov rdi, rax").unwrap();
                self.call("kaze_json_encode_map");
                Type::Str
            }
            "char_at" => {
                self.gen_expr(&args[0], scopes);
                self.push_rax();
                self.gen_expr(&args[1], scopes);
                writeln!(self.out, "  mov rsi, rax").unwrap();
                self.pop_into("rdi");
                self.call("kaze_char_at");
                Type::Str
            }
            "substr" => {
                self.gen_expr(&args[0], scopes);
                self.push_rax();
                self.gen_expr(&args[1], scopes);
                self.push_rax();
                self.gen_expr(&args[2], scopes);
                writeln!(self.out, "  mov rdx, rax").unwrap();
                self.pop_into("rsi");
                self.pop_into("rdi");
                self.call("kaze_substr");
                Type::Str
            }
            "free_list" | "free_map" | "free_pack" => {
                self.gen_expr(&args[0], scopes);
                writeln!(self.out, "  mov rdi, rax").unwrap();
                let target = match name {
                    "free_list" => "kaze_list_free",
                    "free_map" => "kaze_map_free",
                    _ => "kaze_pack_free",
                };
                self.call(target);
                Type::Void
            }
            _ => {
                let params = self
                    .signatures
                    .get(name)
                    .map(|sig| sig.params.clone())
                    .unwrap_or_default();
                let ret = self
                    .signatures
                    .get(name)
                    .map(|sig| sig.ret.clone())
                    .unwrap_or(Type::Void);

                let mut locations: Vec<(bool, usize)> = Vec::with_capacity(params.len());
                let mut gpr_count = 0usize;
                let mut xmm_count = 0usize;
                for expected in &params {
                    if *expected == Type::Float {
                        locations.push((true, xmm_count));
                        xmm_count += 1;
                    } else {
                        locations.push((false, gpr_count));
                        gpr_count += 1;
                    }
                }

                for (arg, expected) in args.iter().zip(params.iter()) {
                    self.gen_expr_expected(arg, Some(expected), scopes);
                    self.push_rax();
                }
                for index in (0..args.len()).rev() {
                    let (is_float, register) = locations[index];
                    if is_float {
                        self.pop_into("rax");
                        writeln!(self.out, "  movq xmm{}, rax", register).unwrap();
                    } else {
                        self.pop_into(ARG_REGISTERS[register]);
                    }
                }

                if let Some(c_symbol) = self.extern_symbols.get(name) {
                    self.call(&format!("{}@PLT", c_symbol));
                } else {
                    self.call(&symbol_name(name));
                }
                if ret == Type::Float {
                    writeln!(self.out, "  movq rax, xmm0").unwrap();
                }
                ret
            }
        }
    }

    fn gen_binary(
        &mut self,
        op: BinaryOp,
        lhs: &Expr,
        rhs: &Expr,
        scopes: &[HashMap<String, (usize, Type)>],
    ) -> Type {
        if op == BinaryOp::And {
            let id = self.label_counter;
            self.label_counter += 1;
            let false_label = format!(".Llogic_false_{}", id);
            let end_label = format!(".Llogic_end_{}", id);
            self.gen_expr(lhs, scopes);
            writeln!(self.out, "  cmp rax, 0").unwrap();
            writeln!(self.out, "  je {}", false_label).unwrap();
            self.gen_expr(rhs, scopes);
            writeln!(self.out, "  cmp rax, 0").unwrap();
            writeln!(self.out, "  je {}", false_label).unwrap();
            writeln!(self.out, "  mov rax, 1").unwrap();
            writeln!(self.out, "  jmp {}", end_label).unwrap();
            writeln!(self.out, "{}:", false_label).unwrap();
            writeln!(self.out, "  mov rax, 0").unwrap();
            writeln!(self.out, "{}:", end_label).unwrap();
            return Type::Bool;
        }

        if op == BinaryOp::Or {
            let id = self.label_counter;
            self.label_counter += 1;
            let true_label = format!(".Llogic_true_{}", id);
            let end_label = format!(".Llogic_end_{}", id);
            self.gen_expr(lhs, scopes);
            writeln!(self.out, "  cmp rax, 0").unwrap();
            writeln!(self.out, "  jne {}", true_label).unwrap();
            self.gen_expr(rhs, scopes);
            writeln!(self.out, "  cmp rax, 0").unwrap();
            writeln!(self.out, "  jne {}", true_label).unwrap();
            writeln!(self.out, "  mov rax, 0").unwrap();
            writeln!(self.out, "  jmp {}", end_label).unwrap();
            writeln!(self.out, "{}:", true_label).unwrap();
            writeln!(self.out, "  mov rax, 1").unwrap();
            writeln!(self.out, "{}:", end_label).unwrap();
            return Type::Bool;
        }

        let lhs_ty = self.gen_expr(lhs, scopes);
        self.push_rax();
        let rhs_ty = self.gen_expr(rhs, scopes);

        match op {
            BinaryOp::Add if lhs_ty == Type::Float && rhs_ty == Type::Float => {
                writeln!(self.out, "  movq xmm1, rax").unwrap();
                self.pop_into("rax");
                writeln!(self.out, "  movq xmm0, rax").unwrap();
                writeln!(self.out, "  addsd xmm0, xmm1").unwrap();
                writeln!(self.out, "  movq rax, xmm0").unwrap();
                Type::Float
            }
            BinaryOp::Sub if lhs_ty == Type::Float && rhs_ty == Type::Float => {
                writeln!(self.out, "  movq xmm1, rax").unwrap();
                self.pop_into("rax");
                writeln!(self.out, "  movq xmm0, rax").unwrap();
                writeln!(self.out, "  subsd xmm0, xmm1").unwrap();
                writeln!(self.out, "  movq rax, xmm0").unwrap();
                Type::Float
            }
            BinaryOp::Mul if lhs_ty == Type::Float && rhs_ty == Type::Float => {
                writeln!(self.out, "  movq xmm1, rax").unwrap();
                self.pop_into("rax");
                writeln!(self.out, "  movq xmm0, rax").unwrap();
                writeln!(self.out, "  mulsd xmm0, xmm1").unwrap();
                writeln!(self.out, "  movq rax, xmm0").unwrap();
                Type::Float
            }
            BinaryOp::Div if lhs_ty == Type::Float && rhs_ty == Type::Float => {
                writeln!(self.out, "  movq xmm1, rax").unwrap();
                self.pop_into("rax");
                writeln!(self.out, "  movq xmm0, rax").unwrap();
                writeln!(self.out, "  divsd xmm0, xmm1").unwrap();
                writeln!(self.out, "  movq rax, xmm0").unwrap();
                Type::Float
            }
            BinaryOp::Eq | BinaryOp::Ne | BinaryOp::Lt | BinaryOp::Le | BinaryOp::Gt
            | BinaryOp::Ge
                if lhs_ty == Type::Float && rhs_ty == Type::Float =>
            {
                writeln!(self.out, "  movq xmm1, rax").unwrap();
                self.pop_into("rax");
                writeln!(self.out, "  movq xmm0, rax").unwrap();
                writeln!(self.out, "  ucomisd xmm0, xmm1").unwrap();
                // ucomisd sets PF when either operand is NaN (unordered).
                // IEEE 754 comparisons are all false for NaN except !=,
                // so combine the condition with the parity flag.
                let set_instr = match op {
                    BinaryOp::Eq => "sete",
                    BinaryOp::Ne => "setne",
                    BinaryOp::Lt => "setb",
                    BinaryOp::Le => "setbe",
                    BinaryOp::Gt => "seta",
                    _ => "setae",
                };
                writeln!(self.out, "  {} al", set_instr).unwrap();
                if op == BinaryOp::Ne {
                    writeln!(self.out, "  setp cl").unwrap();
                    writeln!(self.out, "  or al, cl").unwrap();
                } else {
                    writeln!(self.out, "  setnp cl").unwrap();
                    writeln!(self.out, "  and al, cl").unwrap();
                }
                writeln!(self.out, "  movzx rax, al").unwrap();
                Type::Bool
            }
            BinaryOp::Add if lhs_ty == Type::Str && rhs_ty == Type::Str => {
                writeln!(self.out, "  mov rsi, rax").unwrap();
                self.pop_into("rdi");
                self.call(".Lkaze_str_concat");
                Type::Str
            }
            BinaryOp::Eq | BinaryOp::Ne if lhs_ty == Type::Str && rhs_ty == Type::Str => {
                writeln!(self.out, "  mov rsi, rax").unwrap();
                self.pop_into("rdi");
                self.call("strcmp@PLT");
                writeln!(self.out, "  cmp rax, 0").unwrap();
                let set_instr = if op == BinaryOp::Eq { "sete" } else { "setne" };
                writeln!(self.out, "  {} al", set_instr).unwrap();
                writeln!(self.out, "  movzx rax, al").unwrap();
                Type::Bool
            }
            _ => {
                writeln!(self.out, "  mov rdi, rax").unwrap();
                self.pop_into("rax");
                match op {
                    BinaryOp::Add => {
                        writeln!(self.out, "  add rax, rdi").unwrap();
                    }
                    BinaryOp::Sub => {
                        writeln!(self.out, "  sub rax, rdi").unwrap();
                    }
                    BinaryOp::Mul => {
                        writeln!(self.out, "  imul rax, rdi").unwrap();
                    }
                    BinaryOp::Div => {
                        writeln!(self.out, "  cqo").unwrap();
                        writeln!(self.out, "  idiv rdi").unwrap();
                    }
                    BinaryOp::Mod => {
                        writeln!(self.out, "  cqo").unwrap();
                        writeln!(self.out, "  idiv rdi").unwrap();
                        writeln!(self.out, "  mov rax, rdx").unwrap();
                    }
                    BinaryOp::BitAnd => {
                        writeln!(self.out, "  and rax, rdi").unwrap();
                    }
                    BinaryOp::BitOr => {
                        writeln!(self.out, "  or rax, rdi").unwrap();
                    }
                    BinaryOp::BitXor => {
                        writeln!(self.out, "  xor rax, rdi").unwrap();
                    }
                    BinaryOp::Shl => {
                        writeln!(self.out, "  mov rcx, rdi").unwrap();
                        writeln!(self.out, "  shl rax, cl").unwrap();
                    }
                    BinaryOp::Shr => {
                        writeln!(self.out, "  mov rcx, rdi").unwrap();
                        writeln!(self.out, "  sar rax, cl").unwrap();
                    }
                    BinaryOp::Eq => emit_compare(self.out, "sete"),
                    BinaryOp::Ne => emit_compare(self.out, "setne"),
                    BinaryOp::Lt => emit_compare(self.out, "setl"),
                    BinaryOp::Le => emit_compare(self.out, "setle"),
                    BinaryOp::Gt => emit_compare(self.out, "setg"),
                    BinaryOp::Ge => emit_compare(self.out, "setge"),
                    BinaryOp::And | BinaryOp::Or => {
                        unreachable!("logical operators handled before operand evaluation")
                    }
                }
                match op {
                    BinaryOp::Eq
                    | BinaryOp::Ne
                    | BinaryOp::Lt
                    | BinaryOp::Le
                    | BinaryOp::Gt
                    | BinaryOp::Ge => Type::Bool,
                    _ => Type::Int,
                }
            }
        }
    }

    fn emit_globals(&mut self) {
        if self.global_slots.is_empty() {
            return;
        }
        let slots = self.global_slots.clone();
        writeln!(self.out, ".data").unwrap();
        writeln!(self.out, ".align 8").unwrap();
        for (index, global) in slots.iter().enumerate() {
            writeln!(self.out, "kaze_g_{}:", index).unwrap();
            let value = match (&global.ty, &global.init) {
                (Type::Str, Expr::Str(_)) => format!(".Lgstr_{}", index),
                (Type::Float, Expr::Float(bits)) => format!("0x{:016x}", bits),
                (Type::Int, Expr::Int(value)) => value.to_string(),
                (Type::Bool, Expr::Bool(value)) => {
                    (if *value { 1 } else { 0 }).to_string()
                }
                (Type::Ptr, Expr::Null) => "0".to_string(),
                _ => unreachable!("sema: global initializer must be a literal"),
            };
            writeln!(self.out, "  .quad {}", value).unwrap();
        }
    }

    fn emit_runtime(&mut self) {
        // `emit_globals` may have switched to `.data`; the runtime helpers
        // contain instructions and must be placed back in `.text`.
        writeln!(self.out, ".text").unwrap();
        self.out.push_str(
            r#"
.globl kaze_gc_current_sp
kaze_gc_current_sp:
  mov rax, rsp
  ret
.globl kaze_gc_scan_regs_and_stack
kaze_gc_scan_regs_and_stack:
  push rbx
  push rbp
  push r12
  push r13
  push r14
  push r15
  mov rax, rdi
  mov rdi, rsp
  sub rsp, 8
  call rax
  add rsp, 56
  ret
.globl kaze_float_to_int_asm
kaze_float_to_int_asm:
  cvttsd2si rax, xmm0
  ret
.Lkaze_str_concat:
  push rbp
  mov rbp, rsp
  push rbx
  push r12
  push r13
  push r14
  push r15
  sub rsp, 8
  mov rbx, rdi
  mov r12, rsi
  mov rdi, rbx
  call strlen@PLT
  mov r13, rax
  mov rdi, r12
  call strlen@PLT
  mov r14, rax
  lea rdi, [r13 + r14 + 1]
  call kaze_alloc_atomic@PLT
  mov r15, rax
  mov rdi, r15
  mov rsi, rbx
  mov rdx, r13
  call memcpy@PLT
  lea rdi, [r15 + r13]
  mov rsi, r12
  lea rdx, [r14 + 1]
  call memcpy@PLT
  mov rax, r15
  add rsp, 8
  pop r15
  pop r14
  pop r13
  pop r12
  pop rbx
  pop rbp
  ret

.Lkaze_to_str:
  push rbp
  mov rbp, rsp
  push rbx
  push r12
  mov r12, rdi
  mov edi, 32
  call kaze_alloc_atomic@PLT
  mov rbx, rax
  mov rdi, rbx
  mov esi, 32
  lea rdx, [rip + .Lfmt_num]
  mov rcx, r12
  mov eax, 0
  call snprintf@PLT
  mov rax, rbx
  pop r12
  pop rbx
  pop rbp
  ret
"#,
        );
    }

    fn emit_rodata(&mut self) {
        writeln!(self.out, ".section .rodata").unwrap();
        writeln!(self.out, ".Lfmt_int:").unwrap();
        writeln!(self.out, "  .asciz \"%ld\\n\"").unwrap();
        writeln!(self.out, ".Lfmt_str:").unwrap();
        writeln!(self.out, "  .asciz \"%s\\n\"").unwrap();
        writeln!(self.out, ".Lfmt_ptr:").unwrap();
        writeln!(self.out, "  .asciz \"0x%lx\\n\"").unwrap();
        writeln!(self.out, ".Lfmt_num:").unwrap();
        writeln!(self.out, "  .asciz \"%ld\"").unwrap();
        writeln!(self.out, ".Ltrue:").unwrap();
        writeln!(self.out, "  .asciz \"true\\n\"").unwrap();
        writeln!(self.out, ".Lfalse:").unwrap();
        writeln!(self.out, "  .asciz \"false\\n\"").unwrap();
        writeln!(self.out, ".Lempty_str:").unwrap();
        writeln!(self.out, "  .asciz \"\"").unwrap();
        for (id, value) in self.strings.iter().enumerate() {
            writeln!(self.out, ".Lstr_{}:", id).unwrap();
            writeln!(self.out, "  .asciz \"{}\"", escape_asm_string(value)).unwrap();
        }
        let global_strings: Vec<(usize, String)> = self
            .global_slots
            .iter()
            .enumerate()
            .filter_map(|(index, global)| match &global.init {
                Expr::Str(value) => Some((index, value.clone())),
                _ => None,
            })
            .collect();
        for (index, value) in global_strings {
            writeln!(self.out, ".Lgstr_{}:", index).unwrap();
            writeln!(self.out, "  .asciz \"{}\"", escape_asm_string(&value)).unwrap();
        }
        writeln!(self.out, ".section .note.GNU-stack,\"\",@progbits").unwrap();
    }
}

fn emit_compare(out: &mut String, set_instr: &str) {
    writeln!(out, "  cmp rax, rdi").unwrap();
    writeln!(out, "  {} al", set_instr).unwrap();
    writeln!(out, "  movzx rax, al").unwrap();
}

fn escape_asm_string(value: &str) -> String {
    let mut escaped = String::new();
    for &byte in value.as_bytes() {
        match byte {
            b'"' => escaped.push_str("\\\""),
            b'\\' => escaped.push_str("\\\\"),
            b'\n' => escaped.push_str("\\n"),
            b'\t' => escaped.push_str("\\t"),
            b'\r' => escaped.push_str("\\r"),
            0x20..=0x7e => escaped.push(byte as char),
            _ => escaped.push_str(&format!("\\{:03o}", byte)),
        }
    }
    escaped
}

fn name_declared(name: &str, scopes: &[HashSet<String>]) -> bool {
    scopes.iter().rev().any(|scope| scope.contains(name))
}

fn count_locals(function: &Function) -> usize {
    let mut scopes: Vec<HashSet<String>> = vec![HashSet::new()];
    for param in &function.params {
        scopes
            .last_mut()
            .expect("scope stack must not be empty")
            .insert(param.name.clone());
    }
    count_new_stmts(&function.body, &mut scopes)
}

fn count_new_stmts(stmts: &[Stmt], scopes: &mut Vec<HashSet<String>>) -> usize {
    stmts.iter().map(|stmt| count_new_stmt(stmt, scopes)).sum()
}

fn count_new_stmt(stmt: &Stmt, scopes: &mut Vec<HashSet<String>>) -> usize {
    match stmt {
        Stmt::TypedDecl { name, .. } => {
            scopes
                .last_mut()
                .expect("scope stack must not be empty")
                .insert(name.clone());
            1
        }
        Stmt::AssignOrInfer { name, .. } => {
            if name_declared(name, scopes) {
                0
            } else {
                scopes
                    .last_mut()
                    .expect("scope stack must not be empty")
                    .insert(name.clone());
                1
            }
        }
        Stmt::Block(stmts) => {
            scopes.push(HashSet::new());
            let count = count_new_stmts(stmts, scopes);
            scopes.pop();
            count
        }
        Stmt::If {
            then_branch,
            else_branch,
            ..
        } => {
            scopes.push(HashSet::new());
            let mut count = count_new_stmts(then_branch, scopes);
            scopes.pop();
            if let Some(else_branch) = else_branch {
                count += count_new_stmt(else_branch, scopes);
            }
            count
        }
        Stmt::While { body, .. } => {
            scopes.push(HashSet::new());
            let count = count_new_stmts(body, scopes);
            scopes.pop();
            count
        }
        Stmt::For { name, body, .. } => {
            // Two hidden slots (list pointer and index) plus the loop variable.
            scopes.push(HashSet::new());
            scopes
                .last_mut()
                .expect("scope stack must not be empty")
                .insert(name.clone());
            let count = 3 + count_new_stmts(body, scopes);
            scopes.pop();
            count
        }
        Stmt::Break { .. }
        | Stmt::Continue { .. }
        | Stmt::IndexAssign { .. }
        | Stmt::FieldAssign { .. }
        | Stmt::Print { .. }
        | Stmt::Return { .. }
        | Stmt::Expr(_) => 0,
    }
}
