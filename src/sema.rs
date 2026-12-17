use std::collections::{HashMap, HashSet};

use crate::ast::{BinaryOp, Expr, Function, Program, Span, Stmt, Type, UnaryOp};
use crate::lexer::CompileError;

const MAX_PARAMS: usize = 6;

#[derive(Clone)]
struct FnSig {
    params: Vec<Type>,
    ret: Type,
    is_extern: bool,
}

#[derive(Clone)]
struct PackInfo {
    fields: Vec<(String, Type)>,
}

pub fn analyze(program: &Program) -> Result<(), CompileError> {
    let packs = collect_packs(program)?;
    let pack_names: HashSet<String> = packs.keys().cloned().collect();
    let mut signatures: HashMap<String, FnSig> = HashMap::new();

    for extern_fn in &program.externs {
        let located = |mut e: CompileError| {
            e.file = extern_fn.file;
            e
        };

        if signatures.contains_key(&extern_fn.name) {
            return Err(located(CompileError::new(
                extern_fn.span.line,
                extern_fn.span.col,
                format!("function '{}' is already defined", extern_fn.name),
            )));
        }

        if extern_fn.params.len() > MAX_PARAMS {
            return Err(located(CompileError::new(
                extern_fn.span.line,
                extern_fn.span.col,
                format!(
                    "function '{}' has too many parameters (at most {})",
                    extern_fn.name, MAX_PARAMS
                ),
            )));
        }

        let mut seen = HashSet::new();
        for param in &extern_fn.params {
            if !seen.insert(param.name.clone()) {
                return Err(located(CompileError::new(
                    param.span.line,
                    param.span.col,
                    format!("parameter '{}' is already declared", param.name),
                )));
            }
            check_type_defined(&param.ty, &pack_names, param.span).map_err(located)?;
        }

        check_type_defined(&extern_fn.ret, &pack_names, extern_fn.span).map_err(located)?;

        signatures.insert(
            extern_fn.name.clone(),
            FnSig {
                params: extern_fn.params.iter().map(|p| p.ty.clone()).collect(),
                ret: extern_fn.ret.clone(),
                is_extern: true,
            },
        );
    }

    for function in &program.functions {
        let located = |mut e: CompileError| {
            e.file = function.file;
            e
        };

        if function.name == "main" && function.ret != Type::Void && function.ret != Type::Int {
            return Err(located(CompileError::new(
                function.span.line,
                function.span.col,
                "'main' must return int",
            )));
        }

        if signatures.contains_key(&function.name) {
            return Err(located(CompileError::new(
                function.span.line,
                function.span.col,
                format!("function '{}' is already defined", function.name),
            )));
        }

        if function.params.len() > MAX_PARAMS {
            return Err(located(CompileError::new(
                function.span.line,
                function.span.col,
                format!(
                    "function '{}' has too many parameters (at most {})",
                    function.name, MAX_PARAMS
                ),
            )));
        }

        let mut seen = HashSet::new();
        for param in &function.params {
            if !seen.insert(param.name.clone()) {
                return Err(located(CompileError::new(
                    param.span.line,
                    param.span.col,
                    format!("parameter '{}' is already declared", param.name),
                )));
            }
            check_type_defined(&param.ty, &pack_names, param.span).map_err(located)?;
        }

        check_type_defined(&effective_return(function), &pack_names, function.span)
            .map_err(located)?;

        signatures.insert(
            function.name.clone(),
            FnSig {
                params: function.params.iter().map(|p| p.ty.clone()).collect(),
                ret: effective_return(function),
                is_extern: false,
            },
        );
    }

    let Some(main_fn) = program.functions.iter().find(|f| f.name == "main") else {
        let (span, file) = program
            .functions
            .first()
            .map(|f| (f.span, f.file))
            .unwrap_or_default();
        return Err(CompileError {
            line: span.line,
            col: span.col,
            message: "missing 'main' function".to_string(),
            file,
        });
    };

    let main_sig = signatures
        .get("main")
        .expect("main must have been inserted into the signature table");
    if !main_sig.params.is_empty() {
        return Err(CompileError {
            line: main_fn.span.line,
            col: main_fn.span.col,
            message: "'main' must not take parameters".to_string(),
            file: main_fn.file,
        });
    }

    let globals = collect_globals(program, &signatures, &pack_names)?;

    for function in &program.functions {
        analyze_function(function, &signatures, &packs, &globals).map_err(|mut e| {
            e.file = function.file;
            e
        })?;
    }

    Ok(())
}

fn collect_globals(
    program: &Program,
    signatures: &HashMap<String, FnSig>,
    pack_names: &HashSet<String>,
) -> Result<HashMap<String, Type>, CompileError> {
    let mut globals = HashMap::new();
    for global in &program.globals {
        let located = |mut e: CompileError| {
            e.file = global.file;
            e
        };

        if globals.contains_key(&global.name) {
            return Err(located(CompileError::new(
                global.span.line,
                global.span.col,
                format!("global '{}' is already defined", global.name),
            )));
        }
        if signatures.contains_key(&global.name) {
            return Err(located(CompileError::new(
                global.span.line,
                global.span.col,
                format!("global '{}' conflicts with a function", global.name),
            )));
        }
        if !matches!(
            global.ty,
            Type::Int | Type::Float | Type::Bool | Type::Str | Type::Ptr
        ) {
            return Err(located(CompileError::new(
                global.span.line,
                global.span.col,
                format!(
                    "global '{}' must have a scalar type (int, float, bool, str or ptr)",
                    global.name
                ),
            )));
        }
        check_type_defined(&global.ty, pack_names, global.span).map_err(located)?;

        let ok = match (&global.ty, &global.init) {
            (Type::Int, Expr::Int(_)) => true,
            (Type::Float, Expr::Float(_)) => true,
            (Type::Bool, Expr::Bool(_)) => true,
            (Type::Str, Expr::Str(_)) => true,
            (Type::Ptr, Expr::Null) => true,
            _ => false,
        };
        if !ok {
            return Err(located(CompileError::new(
                global.span.line,
                global.span.col,
                format!(
                    "global '{}' must be initialized with a matching literal or null",
                    global.name
                ),
            )));
        }

        globals.insert(global.name.clone(), global.ty.clone());
    }
    Ok(globals)
}

fn collect_packs(program: &Program) -> Result<HashMap<String, PackInfo>, CompileError> {
    let mut names = HashSet::new();
    for pack in &program.packs {
        if !names.insert(pack.name.clone()) {
            return Err(CompileError {
                line: pack.span.line,
                col: pack.span.col,
                message: format!("pack '{}' is already defined", pack.name),
                file: pack.file,
            });
        }
    }

    let mut packs = HashMap::new();
    for pack in &program.packs {
        let mut seen = HashSet::new();
        let mut fields = Vec::new();
        for field in &pack.fields {
            if !seen.insert(field.name.clone()) {
                return Err(CompileError {
                    line: field.span.line,
                    col: field.span.col,
                    message: format!(
                        "field '{}' is already declared in pack '{}'",
                        field.name, pack.name
                    ),
                    file: pack.file,
                });
            }
            check_type_defined(&field.ty, &names, field.span).map_err(|mut e| {
                e.file = pack.file;
                e
            })?;
            fields.push((field.name.clone(), field.ty.clone()));
        }
        packs.insert(pack.name.clone(), PackInfo { fields });
    }
    check_pack_cycles(program)?;
    Ok(packs)
}

fn check_pack_cycles(program: &Program) -> Result<(), CompileError> {
    let mut by_name: HashMap<&str, &crate::ast::PackDef> = HashMap::new();
    for pack in &program.packs {
        by_name.insert(pack.name.as_str(), pack);
    }

    let mut visited: HashSet<&str> = HashSet::new();
    let mut visiting: HashSet<&str> = HashSet::new();

    for pack in &program.packs {
        if !visited.contains(pack.name.as_str()) {
            dfs_pack_cycle(pack.name.as_str(), &by_name, &mut visiting, &mut visited)?;
        }
    }
    Ok(())
}

fn dfs_pack_cycle<'a>(
    name: &'a str,
    by_name: &HashMap<&'a str, &'a crate::ast::PackDef>,
    visiting: &mut HashSet<&'a str>,
    visited: &mut HashSet<&'a str>,
) -> Result<(), CompileError> {
    visiting.insert(name);
    if let Some(pack) = by_name.get(name) {
        for field in &pack.fields {
            if let Type::Pack(ref target) = field.ty {
                if visiting.contains(target.as_str()) {
                    return Err(CompileError {
                        line: field.span.line,
                        col: field.span.col,
                        message: format!("recursive pack type '{}'", target),
                        file: pack.file,
                    });
                }
                if !visited.contains(target.as_str()) {
                    dfs_pack_cycle(target.as_str(), by_name, visiting, visited)?;
                }
            }
        }
    }
    visiting.remove(name);
    visited.insert(name);
    Ok(())
}

fn check_type_defined(
    ty: &Type,
    names: &HashSet<String>,
    span: Span,
) -> Result<(), CompileError> {
    match ty {
        Type::Pack(name) => {
            if !names.contains(name) {
                return Err(CompileError::new(
                    span.line,
                    span.col,
                    format!("undefined type '{}'", name),
                ));
            }
            Ok(())
        }
        Type::List(elem) | Type::Map(elem) => check_type_defined(elem, names, span),
        Type::Int | Type::Float | Type::Bool | Type::Str | Type::Ptr | Type::Void => Ok(()),
    }
}

fn check_type_defined_in_packs(
    ty: &Type,
    packs: &HashMap<String, PackInfo>,
    span: Span,
) -> Result<(), CompileError> {
    match ty {
        Type::Pack(name) => {
            if !packs.contains_key(name) {
                return Err(CompileError::new(
                    span.line,
                    span.col,
                    format!("undefined type '{}'", name),
                ));
            }
            Ok(())
        }
        Type::List(elem) | Type::Map(elem) => check_type_defined_in_packs(elem, packs, span),
        Type::Int | Type::Float | Type::Bool | Type::Str | Type::Ptr | Type::Void => Ok(()),
    }
}

fn effective_return(function: &Function) -> Type {
    if function.name == "main" && function.ret == Type::Void {
        Type::Int
    } else {
        function.ret.clone()
    }
}

fn analyze_function(
    function: &Function,
    signatures: &HashMap<String, FnSig>,
    packs: &HashMap<String, PackInfo>,
    globals: &HashMap<String, Type>,
) -> Result<(), CompileError> {
    // Index 0 is the read-only global scope; locals (including parameters)
    // live in the scopes above it so they can shadow globals as before.
    let mut scopes: Vec<HashMap<String, Type>> = vec![globals.clone(), HashMap::new()];
    {
        let scope = scopes
            .last_mut()
            .expect("scope stack must not be empty");
        for param in &function.params {
            scope.insert(param.name.clone(), param.ty.clone());
        }
    }
    analyze_stmts(&function.body, &mut scopes, signatures, packs, function, 0)
}

fn analyze_stmts(
    stmts: &[Stmt],
    scopes: &mut Vec<HashMap<String, Type>>,
    signatures: &HashMap<String, FnSig>,
    packs: &HashMap<String, PackInfo>,
    function: &Function,
    loop_depth: usize,
) -> Result<(), CompileError> {
    for stmt in stmts {
        analyze_stmt(stmt, scopes, signatures, packs, function, loop_depth)?;
    }
    Ok(())
}

fn analyze_stmt(
    stmt: &Stmt,
    scopes: &mut Vec<HashMap<String, Type>>,
    signatures: &HashMap<String, FnSig>,
    packs: &HashMap<String, PackInfo>,
    function: &Function,
    loop_depth: usize,
) -> Result<(), CompileError> {
    match stmt {
        Stmt::TypedDecl {
            name,
            ty,
            init,
            span,
        } => {
            let current = scopes.last().expect("scope stack must not be empty");
            if current.contains_key(name) {
                return Err(CompileError::new(
                    span.line,
                    span.col,
                    format!("variable '{}' is already declared", name),
                ));
            }
            check_type_defined_in_packs(ty, packs, *span)?;
            let init_ty = analyze_expr_expected(init, Some(ty), scopes, signatures, packs)?;
            if init_ty == Type::Void {
                return Err(CompileError::new(
                    span.line,
                    span.col,
                    "void value cannot be assigned to a variable",
                ));
            }
            if &init_ty != ty {
                return Err(CompileError::new(
                    span.line,
                    span.col,
                    format!(
                        "type mismatch: declared '{}' but initializer is '{}'",
                        type_name(ty),
                        type_name(&init_ty)
                    ),
                ));
            }
            scopes
                .last_mut()
                .expect("scope stack must not be empty")
                .insert(name.clone(), ty.clone());
        }
        Stmt::AssignOrInfer { name, expr, span } => {
            // The initializer/right-hand side is analyzed before a new
            // variable is introduced, so `x = x + 1` cannot see itself.
            let existing = lookup(name, scopes);
            let expr_ty =
                analyze_expr_expected(expr, existing.as_ref(), scopes, signatures, packs)?;
            if expr_ty == Type::Void {
                return Err(CompileError::new(
                    span.line,
                    span.col,
                    "void value cannot be assigned to a variable",
                ));
            }
            if let Some(existing) = existing {
                if existing != expr_ty {
                    return Err(CompileError::new(
                        span.line,
                        span.col,
                        format!(
                            "type mismatch: variable '{}' is '{}' but expression is '{}'",
                            name,
                            type_name(&existing),
                            type_name(&expr_ty)
                        ),
                    ));
                }
            } else {
                scopes
                    .last_mut()
                    .expect("scope stack must not be empty")
                    .insert(name.clone(), expr_ty);
            }
        }
        Stmt::Print { expr, span } => {
            let expr_ty = analyze_expr_expected(expr, None, scopes, signatures, packs)?;
            match expr_ty {
                Type::Int | Type::Float | Type::Bool | Type::Str | Type::Ptr => {}
                other => {
                    return Err(CompileError::new(
                        span.line,
                        span.col,
                        format!("cannot print a value of type '{}'", type_name(&other)),
                    ));
                }
            }
        }
        Stmt::Return { value, span } => {
            let ret = effective_return(function);
            match value {
                Some(expr) => {
                    let expr_ty =
                        analyze_expr_expected(expr, Some(&ret), scopes, signatures, packs)?;
                    if expr_ty == Type::Void {
                        return Err(CompileError::new(
                            span.line,
                            span.col,
                            "void value cannot be returned",
                        ));
                    }
                    if expr_ty != ret {
                        return Err(CompileError::new(
                            span.line,
                            span.col,
                            format!(
                                "return type mismatch: expected '{}' but got '{}'",
                                type_name(&ret),
                                type_name(&expr_ty)
                            ),
                        ));
                    }
                }
                None => {
                    if ret != Type::Void && function.name != "main" {
                        return Err(CompileError::new(
                            span.line,
                            span.col,
                            "return value required",
                        ));
                    }
                }
            }
        }
        Stmt::Block(stmts) => {
            scopes.push(HashMap::new());
            let result = analyze_stmts(stmts, scopes, signatures, packs, function, loop_depth);
            scopes.pop();
            result?;
        }
        Stmt::If {
            cond,
            then_branch,
            else_branch,
            span,
        } => {
            let cond_ty = analyze_expr_expected(cond, Some(&Type::Bool), scopes, signatures, packs)?;
            if cond_ty != Type::Bool {
                return Err(CompileError::new(
                    span.line,
                    span.col,
                    format!(
                        "condition must be bool, but got '{}'",
                        type_name(&cond_ty)
                    ),
                ));
            }
            scopes.push(HashMap::new());
            let result = analyze_stmts(then_branch, scopes, signatures, packs, function, loop_depth);
            scopes.pop();
            result?;
            if let Some(else_branch) = else_branch {
                analyze_stmt(else_branch, scopes, signatures, packs, function, loop_depth)?;
            }
        }
        Stmt::While { cond, body, span } => {
            let cond_ty = analyze_expr_expected(cond, Some(&Type::Bool), scopes, signatures, packs)?;
            if cond_ty != Type::Bool {
                return Err(CompileError::new(
                    span.line,
                    span.col,
                    format!(
                        "condition must be bool, but got '{}'",
                        type_name(&cond_ty)
                    ),
                ));
            }
            scopes.push(HashMap::new());
            let result = analyze_stmts(body, scopes, signatures, packs, function, loop_depth + 1);
            scopes.pop();
            result?;
        }
        Stmt::For {
            name,
            iter,
            body,
            span,
        } => {
            let iter_ty = analyze_expr_expected(iter, None, scopes, signatures, packs)?;
            let elem_ty = match iter_ty {
                Type::List(elem) => *elem,
                other => {
                    return Err(CompileError::new(
                        span.line,
                        span.col,
                        format!(
                            "'for' expects a list, but got '{}'",
                            type_name(&other)
                        ),
                    ));
                }
            };
            scopes.push(HashMap::new());
            scopes
                .last_mut()
                .expect("scope stack must not be empty")
                .insert(name.clone(), elem_ty);
            let result = analyze_stmts(body, scopes, signatures, packs, function, loop_depth + 1);
            scopes.pop();
            result?;
        }
        Stmt::Break { span } => {
            if loop_depth == 0 {
                return Err(CompileError::new(
                    span.line,
                    span.col,
                    "'break' used outside of a loop",
                ));
            }
        }
        Stmt::Continue { span } => {
            if loop_depth == 0 {
                return Err(CompileError::new(
                    span.line,
                    span.col,
                    "'continue' used outside of a loop",
                ));
            }
        }
        Stmt::IndexAssign {
            target,
            index,
            value,
            span,
        } => {
            let target_ty = analyze_expr_expected(target, None, scopes, signatures, packs)?;
            match target_ty {
                Type::List(elem) => {
                    let index_ty =
                        analyze_expr_expected(index, Some(&Type::Int), scopes, signatures, packs)?;
                    if index_ty != Type::Int {
                        return Err(CompileError::new(
                            span.line,
                            span.col,
                            format!(
                                "list index must be int, but got '{}'",
                                type_name(&index_ty)
                            ),
                        ));
                    }
                    let value_ty =
                        analyze_expr_expected(value, Some(&elem), scopes, signatures, packs)?;
                    if value_ty != *elem {
                        return Err(CompileError::new(
                            span.line,
                            span.col,
                            format!(
                                "list element type is '{}', but value is '{}'",
                                type_name(&elem),
                                type_name(&value_ty)
                            ),
                        ));
                    }
                }
                Type::Map(val) => {
                    let index_ty =
                        analyze_expr_expected(index, Some(&Type::Str), scopes, signatures, packs)?;
                    if index_ty != Type::Str {
                        return Err(CompileError::new(
                            span.line,
                            span.col,
                            format!(
                                "map key must be str, but got '{}'",
                                type_name(&index_ty)
                            ),
                        ));
                    }
                    let value_ty =
                        analyze_expr_expected(value, Some(&val), scopes, signatures, packs)?;
                    if value_ty != *val {
                        return Err(CompileError::new(
                            span.line,
                            span.col,
                            format!(
                                "map value type is '{}', but value is '{}'",
                                type_name(&val),
                                type_name(&value_ty)
                            ),
                        ));
                    }
                }
                other => {
                    return Err(CompileError::new(
                        span.line,
                        span.col,
                        format!("cannot index a value of type '{}'", type_name(&other)),
                    ));
                }
            }
        }
        Stmt::FieldAssign {
            target,
            field,
            value,
            span,
        } => {
            let target_ty = analyze_expr_expected(target, None, scopes, signatures, packs)?;
            let Type::Pack(pack_name) = target_ty else {
                return Err(CompileError::new(
                    span.line,
                    span.col,
                    format!(
                        "cannot assign field '{}' on a value of type '{}'",
                        field,
                        type_name(&target_ty)
                    ),
                ));
            };
            let Some(info) = packs.get(&pack_name) else {
                return Err(CompileError::new(
                    span.line,
                    span.col,
                    format!("undefined pack type '{}'", pack_name),
                ));
            };
            let Some((_, field_ty)) = info.fields.iter().find(|(name, _)| name == field) else {
                return Err(CompileError::new(
                    span.line,
                    span.col,
                    format!("pack '{}' has no field '{}'", pack_name, field),
                ));
            };
            let value_ty =
                analyze_expr_expected(value, Some(field_ty), scopes, signatures, packs)?;
            if &value_ty != field_ty {
                return Err(CompileError::new(
                    span.line,
                    span.col,
                    format!(
                        "field '{}' of pack '{}' has type '{}', but value is '{}'",
                        field,
                        pack_name,
                        type_name(field_ty),
                        type_name(&value_ty)
                    ),
                ));
            }
        }
        Stmt::Expr(expr) => {
            analyze_expr_expected(expr, None, scopes, signatures, packs)?;
        }
    }
    Ok(())
}

fn lookup(name: &str, scopes: &[HashMap<String, Type>]) -> Option<Type> {
    scopes
        .iter()
        .rev()
        .find_map(|scope| scope.get(name).cloned())
}

fn type_name(ty: &Type) -> String {
    match ty {
        Type::Int => "int".to_string(),
        Type::Float => "float".to_string(),
        Type::Bool => "bool".to_string(),
        Type::Str => "str".to_string(),
        Type::Ptr => "ptr".to_string(),
        Type::Void => "void".to_string(),
        Type::List(elem) => format!("[{}]", type_name(elem)),
        Type::Map(val) => format!("map[str, {}]", type_name(val)),
        Type::Pack(name) => name.clone(),
    }
}

fn analyze_expr_expected(
    expr: &Expr,
    expected: Option<&Type>,
    scopes: &[HashMap<String, Type>],
    signatures: &HashMap<String, FnSig>,
    packs: &HashMap<String, PackInfo>,
) -> Result<Type, CompileError> {
    match expr {
        Expr::Int(_) => Ok(Type::Int),
        Expr::Float(_) => Ok(Type::Float),
        Expr::Str(_) => Ok(Type::Str),
        Expr::Bool(_) => Ok(Type::Bool),
        Expr::Null => Ok(Type::Ptr),
        Expr::FnPtr { name, span } => {
            if lookup(name, scopes).is_some() {
                return Err(CompileError::new(
                    span.line,
                    span.col,
                    format!("fn_ptr cannot refer to local variable '{}'", name),
                ));
            }
            let Some(sig) = signatures.get(name) else {
                return Err(CompileError::new(
                    span.line,
                    span.col,
                    format!("fn_ptr refers to undefined function '{}'", name),
                ));
            };
            if sig.is_extern {
                return Err(CompileError::new(
                    span.line,
                    span.col,
                    format!("fn_ptr cannot refer to extern function '{}'", name),
                ));
            }
            Ok(Type::Ptr)
        }
        Expr::Var { name, span } => match lookup(name, scopes) {
            Some(ty) => Ok(ty),
            None => Err(CompileError::new(
                span.line,
                span.col,
                format!("use of undeclared variable '{}'", name),
            )),
        },
        Expr::Call { name, args, span } => {
            analyze_call(name, args, *span, scopes, signatures, packs)
        }
        Expr::Unary { op, expr, span } => {
            let ty = analyze_expr_expected(expr, None, scopes, signatures, packs)?;
            match op {
                UnaryOp::Plus | UnaryOp::Minus => {
                    if ty == Type::Int || ty == Type::Float {
                        Ok(ty)
                    } else {
                        Err(CompileError::new(
                            span.line,
                            span.col,
                            format!(
                                "unary '{}' requires int or float, but got '{}'",
                                unary_name(*op),
                                type_name(&ty)
                            ),
                        ))
                    }
                }
                UnaryOp::Not => {
                    if ty != Type::Bool {
                        return Err(CompileError::new(
                            span.line,
                            span.col,
                            format!("'not' requires bool, but got '{}'", type_name(&ty)),
                        ));
                    }
                    Ok(Type::Bool)
                }
            }
        }
        Expr::Binary {
            op,
            lhs,
            rhs,
            span,
        } => {
            let lhs_ty = analyze_expr_expected(lhs, None, scopes, signatures, packs)?;
            let rhs_ty = analyze_expr_expected(rhs, None, scopes, signatures, packs)?;
            analyze_binary(*op, lhs_ty, rhs_ty, *span)
        }
        Expr::ListLit { items, span } => {
            let expected_elem = match expected {
                Some(Type::List(elem)) => Some(elem.as_ref()),
                _ => None,
            };
            if items.is_empty() {
                if let Some(Type::List(elem)) = expected {
                    return Ok(Type::List(elem.clone()));
                }
                return Err(CompileError::new(
                    span.line,
                    span.col,
                    "cannot infer the type of an empty list literal",
                ));
            }
            let mut elem_ty: Option<Type> = None;
            for item in items {
                let item_expected = elem_ty.as_ref().or(expected_elem);
                let item_ty =
                    analyze_expr_expected(item, item_expected, scopes, signatures, packs)?;
                if item_ty == Type::Void {
                    return Err(CompileError::new(
                        span.line,
                        span.col,
                        "void value cannot be a list element",
                    ));
                }
                match &elem_ty {
                    None => elem_ty = Some(item_ty),
                    Some(existing) => {
                        if existing != &item_ty {
                            return Err(CompileError::new(
                                span.line,
                                span.col,
                                format!(
                                    "list elements must all have the same type: '{}' and '{}'",
                                    type_name(existing),
                                    type_name(&item_ty)
                                ),
                            ));
                        }
                    }
                }
            }
            let elem_ty = elem_ty.expect("non-empty list literal has an element type");
            if let Some(expected) = expected {
                let actual = Type::List(Box::new(elem_ty.clone()));
                if &actual != expected {
                    return Err(CompileError::new(
                        span.line,
                        span.col,
                        format!(
                            "type mismatch: expected '{}' but got '{}'",
                            type_name(expected),
                            type_name(&actual)
                        ),
                    ));
                }
            }
            Ok(Type::List(Box::new(elem_ty)))
        }
        Expr::MapLit { entries, span } => {
            let expected_val = match expected {
                Some(Type::Map(val)) => Some(val.as_ref()),
                _ => None,
            };
            if entries.is_empty() {
                if let Some(Type::Map(val)) = expected {
                    return Ok(Type::Map(val.clone()));
                }
                return Err(CompileError::new(
                    span.line,
                    span.col,
                    "cannot infer the type of an empty map literal",
                ));
            }
            let mut val_ty: Option<Type> = None;
            for (key, value) in entries {
                let key_ty =
                    analyze_expr_expected(key, Some(&Type::Str), scopes, signatures, packs)?;
                if key_ty != Type::Str {
                    return Err(CompileError::new(
                        span.line,
                        span.col,
                        format!(
                            "map keys must be str, but got '{}'",
                            type_name(&key_ty)
                        ),
                    ));
                }
                let value_expected = val_ty.as_ref().or(expected_val);
                let value_ty =
                    analyze_expr_expected(value, value_expected, scopes, signatures, packs)?;
                if value_ty == Type::Void {
                    return Err(CompileError::new(
                        span.line,
                        span.col,
                        "void value cannot be a map value",
                    ));
                }
                match &val_ty {
                    None => val_ty = Some(value_ty),
                    Some(existing) => {
                        if existing != &value_ty {
                            return Err(CompileError::new(
                                span.line,
                                span.col,
                                format!(
                                    "map values must all have the same type: '{}' and '{}'",
                                    type_name(existing),
                                    type_name(&value_ty)
                                ),
                            ));
                        }
                    }
                }
            }
            let val_ty = val_ty.expect("non-empty map literal has a value type");
            if let Some(expected) = expected {
                let actual = Type::Map(Box::new(val_ty.clone()));
                if &actual != expected {
                    return Err(CompileError::new(
                        span.line,
                        span.col,
                        format!(
                            "type mismatch: expected '{}' but got '{}'",
                            type_name(expected),
                            type_name(&actual)
                        ),
                    ));
                }
            }
            Ok(Type::Map(Box::new(val_ty)))
        }
        Expr::Field {
            target,
            field,
            span,
        } => {
            let target_ty = analyze_expr_expected(target, None, scopes, signatures, packs)?;
            let Type::Pack(pack_name) = target_ty else {
                return Err(CompileError::new(
                    span.line,
                    span.col,
                    format!(
                        "cannot access field '{}' on a value of type '{}'",
                        field,
                        type_name(&target_ty)
                    ),
                ));
            };
            let Some(info) = packs.get(&pack_name) else {
                return Err(CompileError::new(
                    span.line,
                    span.col,
                    format!("undefined pack type '{}'", pack_name),
                ));
            };
            match info.fields.iter().find(|(name, _)| name == field) {
                Some((_, field_ty)) => Ok(field_ty.clone()),
                None => Err(CompileError::new(
                    span.line,
                    span.col,
                    format!("pack '{}' has no field '{}'", pack_name, field),
                )),
            }
        }
        Expr::PackLit {
            name,
            fields,
            span,
        } => {
            let Some(info) = packs.get(name) else {
                return Err(CompileError::new(
                    span.line,
                    span.col,
                    format!("undefined pack type '{}'", name),
                ));
            };
            let mut provided: HashMap<&str, &Expr> = HashMap::new();
            for (field_name, value) in fields {
                if !info.fields.iter().any(|(name, _)| name == field_name) {
                    return Err(CompileError::new(
                        span.line,
                        span.col,
                        format!("pack '{}' has no field '{}'", name, field_name),
                    ));
                }
                if provided.insert(field_name.as_str(), value).is_some() {
                    return Err(CompileError::new(
                        span.line,
                        span.col,
                        format!("field '{}' is specified more than once", field_name),
                    ));
                }
            }
            for (field_name, field_ty) in &info.fields {
                let Some(value) = provided.get(field_name.as_str()) else {
                    return Err(CompileError::new(
                        span.line,
                        span.col,
                        format!("missing field '{}' for pack '{}'", field_name, name),
                    ));
                };
                let value_ty =
                    analyze_expr_expected(value, Some(field_ty), scopes, signatures, packs)?;
                if &value_ty != field_ty {
                    return Err(CompileError::new(
                        span.line,
                        span.col,
                        format!(
                            "field '{}' of pack '{}' has type '{}', but value is '{}'",
                            field_name,
                            name,
                            type_name(field_ty),
                            type_name(&value_ty)
                        ),
                    ));
                }
            }
            Ok(Type::Pack(name.clone()))
        }
        Expr::Index {
            target,
            index,
            span,
        } => {
            let target_ty = analyze_expr_expected(target, None, scopes, signatures, packs)?;
            match target_ty {
                Type::List(elem) => {
                    let index_ty =
                        analyze_expr_expected(index, Some(&Type::Int), scopes, signatures, packs)?;
                    if index_ty != Type::Int {
                        return Err(CompileError::new(
                            span.line,
                            span.col,
                            format!(
                                "list index must be int, but got '{}'",
                                type_name(&index_ty)
                            ),
                        ));
                    }
                    Ok(*elem)
                }
                Type::Map(val) => {
                    let index_ty =
                        analyze_expr_expected(index, Some(&Type::Str), scopes, signatures, packs)?;
                    if index_ty != Type::Str {
                        return Err(CompileError::new(
                            span.line,
                            span.col,
                            format!(
                                "map key must be str, but got '{}'",
                                type_name(&index_ty)
                            ),
                        ));
                    }
                    Ok(*val)
                }
                other => Err(CompileError::new(
                    span.line,
                    span.col,
                    format!("cannot index a value of type '{}'", type_name(&other)),
                )),
            }
        }
    }
}

fn analyze_call(
    name: &str,
    args: &[Expr],
    span: Span,
    scopes: &[HashMap<String, Type>],
    signatures: &HashMap<String, FnSig>,
    packs: &HashMap<String, PackInfo>,
) -> Result<Type, CompileError> {
    match name {
        "len" => {
            if args.len() != 1 {
                return arity_error(name, 1, args.len(), span);
            }
            let ty = analyze_expr_expected(&args[0], None, scopes, signatures, packs)?;
            match ty {
                Type::Str | Type::List(_) | Type::Map(_) => Ok(Type::Int),
                other => Err(CompileError::new(
                    span.line,
                    span.col,
                    format!(
                        "'len' expects str, list or map, but got '{}'",
                        type_name(&other)
                    ),
                )),
            }
        }
        "contains" => {
            if args.len() != 2 {
                return arity_error(name, 2, args.len(), span);
            }
            for arg in args {
                let ty = analyze_expr_expected(arg, Some(&Type::Str), scopes, signatures, packs)?;
                if ty != Type::Str {
                    return Err(CompileError::new(
                        span.line,
                        span.col,
                        format!(
                            "'contains' expects str arguments, but got '{}'",
                            type_name(&ty)
                        ),
                    ));
                }
            }
            Ok(Type::Bool)
        }
        "to_str" => {
            if args.len() != 1 {
                return arity_error(name, 1, args.len(), span);
            }
            let ty = analyze_expr_expected(&args[0], None, scopes, signatures, packs)?;
            if ty != Type::Int && ty != Type::Float {
                return Err(CompileError::new(
                    span.line,
                    span.col,
                    format!(
                        "'to_str' expects int or float, but got '{}'",
                        type_name(&ty)
                    ),
                ));
            }
            Ok(Type::Str)
        }
        "to_float" => {
            if args.len() != 1 {
                return arity_error(name, 1, args.len(), span);
            }
            let ty = analyze_expr_expected(&args[0], None, scopes, signatures, packs)?;
            if ty != Type::Int && ty != Type::Str {
                return Err(CompileError::new(
                    span.line,
                    span.col,
                    format!(
                        "'to_float' expects int or str, but got '{}'",
                        type_name(&ty)
                    ),
                ));
            }
            Ok(Type::Float)
        }
        "push" => {
            if args.len() != 2 {
                return arity_error(name, 2, args.len(), span);
            }
            let list_ty = analyze_expr_expected(&args[0], None, scopes, signatures, packs)?;
            let Type::List(elem) = list_ty else {
                return Err(CompileError::new(
                    span.line,
                    span.col,
                    format!(
                        "'push' expects a list as first argument, but got '{}'",
                        type_name(&list_ty)
                    ),
                ));
            };
            let value_ty =
                analyze_expr_expected(&args[1], Some(&elem), scopes, signatures, packs)?;
            if value_ty != *elem {
                return Err(CompileError::new(
                    span.line,
                    span.col,
                    format!(
                        "'push' expects an element of type '{}', but got '{}'",
                        type_name(&elem),
                        type_name(&value_ty)
                    ),
                ));
            }
            Ok(Type::Void)
        }
        "pop" => {
            if args.len() != 1 {
                return arity_error(name, 1, args.len(), span);
            }
            let list_ty = analyze_expr_expected(&args[0], None, scopes, signatures, packs)?;
            match list_ty {
                Type::List(elem) => Ok(*elem),
                other => Err(CompileError::new(
                    span.line,
                    span.col,
                    format!(
                        "'pop' expects a list, but got '{}'",
                        type_name(&other)
                    ),
                )),
            }
        }
        "has" => {
            if args.len() != 2 {
                return arity_error(name, 2, args.len(), span);
            }
            let map_ty = analyze_expr_expected(&args[0], None, scopes, signatures, packs)?;
            if !matches!(map_ty, Type::Map(_)) {
                return Err(CompileError::new(
                    span.line,
                    span.col,
                    format!(
                        "'has' expects a map as first argument, but got '{}'",
                        type_name(&map_ty)
                    ),
                ));
            }
            let key_ty = analyze_expr_expected(&args[1], Some(&Type::Str), scopes, signatures, packs)?;
            if key_ty != Type::Str {
                return Err(CompileError::new(
                    span.line,
                    span.col,
                    format!("'has' expects a str key, but got '{}'", type_name(&key_ty)),
                ));
            }
            Ok(Type::Bool)
        }
        "keys" => {
            if args.len() != 1 {
                return arity_error(name, 1, args.len(), span);
            }
            let map_ty = analyze_expr_expected(&args[0], None, scopes, signatures, packs)?;
            match map_ty {
                Type::Map(_) => Ok(Type::List(Box::new(Type::Str))),
                other => Err(CompileError::new(
                    span.line,
                    span.col,
                    format!(
                        "'keys' expects a map, but got '{}'",
                        type_name(&other)
                    ),
                )),
            }
        }
        "split" => {
            if args.len() != 2 {
                return arity_error(name, 2, args.len(), span);
            }
            for arg in args {
                let ty = analyze_expr_expected(arg, Some(&Type::Str), scopes, signatures, packs)?;
                if ty != Type::Str {
                    return Err(CompileError::new(
                        span.line,
                        span.col,
                        format!(
                            "'split' expects str arguments, but got '{}'",
                            type_name(&ty)
                        ),
                    ));
                }
            }
            Ok(Type::List(Box::new(Type::Str)))
        }
        "range" => {
            if args.is_empty() || args.len() > 2 {
                return Err(CompileError::new(
                    span.line,
                    span.col,
                    format!(
                        "function 'range' expects 1 or 2 argument(s), but {} given",
                        args.len()
                    ),
                ));
            }
            for arg in args {
                let ty = analyze_expr_expected(arg, Some(&Type::Int), scopes, signatures, packs)?;
                if ty != Type::Int {
                    return Err(CompileError::new(
                        span.line,
                        span.col,
                        format!("'range' expects int arguments, but got '{}'", type_name(&ty)),
                    ));
                }
            }
            Ok(Type::List(Box::new(Type::Int)))
        }
        "args" => {
            if !args.is_empty() {
                return arity_error(name, 0, args.len(), span);
            }
            Ok(Type::List(Box::new(Type::Str)))
        }
        "read_stdin" => {
            if !args.is_empty() {
                return arity_error(name, 0, args.len(), span);
            }
            Ok(Type::Str)
        }
        "env" => {
            if args.len() != 1 {
                return arity_error(name, 1, args.len(), span);
            }
            let ty = analyze_expr_expected(&args[0], Some(&Type::Str), scopes, signatures, packs)?;
            if ty != Type::Str {
                return Err(CompileError::new(
                    span.line,
                    span.col,
                    format!("'env' expects str, but got '{}'", type_name(&ty)),
                ));
            }
            Ok(Type::Str)
        }
        "exit" => {
            if args.len() != 1 {
                return arity_error(name, 1, args.len(), span);
            }
            let ty = analyze_expr_expected(&args[0], Some(&Type::Int), scopes, signatures, packs)?;
            if ty != Type::Int {
                return Err(CompileError::new(
                    span.line,
                    span.col,
                    format!("'exit' expects int, but got '{}'", type_name(&ty)),
                ));
            }
            Ok(Type::Void)
        }
        "read_file" => {
            if args.len() != 1 {
                return arity_error(name, 1, args.len(), span);
            }
            let ty = analyze_expr_expected(&args[0], Some(&Type::Str), scopes, signatures, packs)?;
            if ty != Type::Str {
                return Err(CompileError::new(
                    span.line,
                    span.col,
                    format!("'read_file' expects str, but got '{}'", type_name(&ty)),
                ));
            }
            Ok(Type::Str)
        }
        "write_file" => {
            if args.len() != 2 {
                return arity_error(name, 2, args.len(), span);
            }
            for arg in args {
                let ty = analyze_expr_expected(arg, Some(&Type::Str), scopes, signatures, packs)?;
                if ty != Type::Str {
                    return Err(CompileError::new(
                        span.line,
                        span.col,
                        format!(
                            "'write_file' expects str arguments, but got '{}'",
                            type_name(&ty)
                        ),
                    ));
                }
            }
            Ok(Type::Void)
        }
        "file_exists" => {
            if args.len() != 1 {
                return arity_error(name, 1, args.len(), span);
            }
            let ty = analyze_expr_expected(&args[0], Some(&Type::Str), scopes, signatures, packs)?;
            if ty != Type::Str {
                return Err(CompileError::new(
                    span.line,
                    span.col,
                    format!("'file_exists' expects str, but got '{}'", type_name(&ty)),
                ));
            }
            Ok(Type::Bool)
        }
        "read_lines" => {
            if args.len() != 1 {
                return arity_error(name, 1, args.len(), span);
            }
            let ty = analyze_expr_expected(&args[0], Some(&Type::Str), scopes, signatures, packs)?;
            if ty != Type::Str {
                return Err(CompileError::new(
                    span.line,
                    span.col,
                    format!("'read_lines' expects str, but got '{}'", type_name(&ty)),
                ));
            }
            Ok(Type::List(Box::new(Type::Str)))
        }
        "eprint" => {
            if args.len() != 1 {
                return arity_error(name, 1, args.len(), span);
            }
            let ty = analyze_expr_expected(&args[0], None, scopes, signatures, packs)?;
            match ty {
                Type::Int | Type::Float | Type::Bool | Type::Str | Type::Ptr => Ok(Type::Void),
                other => Err(CompileError::new(
                    span.line,
                    span.col,
                    format!(
                        "'eprint' cannot print a value of type '{}'",
                        type_name(&other)
                    ),
                )),
            }
        }
        "exec" => {
            if args.len() != 1 {
                return arity_error(name, 1, args.len(), span);
            }
            let ty = analyze_expr_expected(&args[0], Some(&Type::Str), scopes, signatures, packs)?;
            if ty != Type::Str {
                return Err(CompileError::new(
                    span.line,
                    span.col,
                    format!("'exec' expects str, but got '{}'", type_name(&ty)),
                ));
            }
            Ok(Type::Str)
        }
        "exec_code" => {
            if args.len() != 1 {
                return arity_error(name, 1, args.len(), span);
            }
            let ty = analyze_expr_expected(&args[0], Some(&Type::Str), scopes, signatures, packs)?;
            if ty != Type::Str {
                return Err(CompileError::new(
                    span.line,
                    span.col,
                    format!("'exec_code' expects str, but got '{}'", type_name(&ty)),
                ));
            }
            Ok(Type::Int)
        }
        "trim" => {
            if args.len() != 1 {
                return arity_error(name, 1, args.len(), span);
            }
            let ty = analyze_expr_expected(&args[0], Some(&Type::Str), scopes, signatures, packs)?;
            if ty != Type::Str {
                return Err(CompileError::new(
                    span.line,
                    span.col,
                    format!("'trim' expects str, but got '{}'", type_name(&ty)),
                ));
            }
            Ok(Type::Str)
        }
        "starts_with" | "ends_with" => {
            if args.len() != 2 {
                return arity_error(name, 2, args.len(), span);
            }
            for arg in args {
                let ty = analyze_expr_expected(arg, Some(&Type::Str), scopes, signatures, packs)?;
                if ty != Type::Str {
                    return Err(CompileError::new(
                        span.line,
                        span.col,
                        format!(
                            "'{}' expects str arguments, but got '{}'",
                            name,
                            type_name(&ty)
                        ),
                    ));
                }
            }
            Ok(Type::Bool)
        }
        "replace" => {
            if args.len() != 3 {
                return arity_error(name, 3, args.len(), span);
            }
            for arg in args {
                let ty = analyze_expr_expected(arg, Some(&Type::Str), scopes, signatures, packs)?;
                if ty != Type::Str {
                    return Err(CompileError::new(
                        span.line,
                        span.col,
                        format!(
                            "'replace' expects str arguments, but got '{}'",
                            type_name(&ty)
                        ),
                    ));
                }
            }
            Ok(Type::Str)
        }
        "to_int" => {
            if args.len() != 1 {
                return arity_error(name, 1, args.len(), span);
            }
            let ty = analyze_expr_expected(&args[0], None, scopes, signatures, packs)?;
            if ty != Type::Str && ty != Type::Float && ty != Type::Ptr {
                return Err(CompileError::new(
                    span.line,
                    span.col,
                    format!(
                        "'to_int' expects str, float or ptr, but got '{}'",
                        type_name(&ty)
                    ),
                ));
            }
            Ok(Type::Int)
        }
        "to_ptr" => {
            if args.len() != 1 {
                return arity_error(name, 1, args.len(), span);
            }
            let ty = analyze_expr_expected(&args[0], Some(&Type::Int), scopes, signatures, packs)?;
            if ty != Type::Int {
                return Err(CompileError::new(
                    span.line,
                    span.col,
                    format!("'to_ptr' expects int, but got '{}'", type_name(&ty)),
                ));
            }
            Ok(Type::Ptr)
        }
        "load_i32" | "load_i64" | "load_ptr" | "load_u8" | "load_f64" => {
            if args.len() != 1 {
                return arity_error(name, 1, args.len(), span);
            }
            let ty = analyze_expr_expected(&args[0], Some(&Type::Ptr), scopes, signatures, packs)?;
            if ty != Type::Ptr {
                return Err(CompileError::new(
                    span.line,
                    span.col,
                    format!("'{}' expects ptr, but got '{}'", name, type_name(&ty)),
                ));
            }
            Ok(match name {
                "load_ptr" => Type::Ptr,
                "load_f64" => Type::Float,
                _ => Type::Int,
            })
        }
        "store_i32" | "store_i64" | "store_ptr" | "store_u8" | "store_f64" => {
            if args.len() != 2 {
                return arity_error(name, 2, args.len(), span);
            }
            let pointer =
                analyze_expr_expected(&args[0], Some(&Type::Ptr), scopes, signatures, packs)?;
            if pointer != Type::Ptr {
                return Err(CompileError::new(
                    span.line,
                    span.col,
                    format!(
                        "'{}' expects ptr as first argument, but got '{}'",
                        name,
                        type_name(&pointer)
                    ),
                ));
            }
            let value_ty = match name {
                "store_ptr" => Type::Ptr,
                "store_f64" => Type::Float,
                _ => Type::Int,
            };
            let value =
                analyze_expr_expected(&args[1], Some(&value_ty), scopes, signatures, packs)?;
            if value != value_ty {
                return Err(CompileError::new(
                    span.line,
                    span.col,
                    format!(
                        "'{}' expects '{}' as second argument, but got '{}'",
                        name,
                        type_name(&value_ty),
                        type_name(&value)
                    ),
                ));
            }
            Ok(Type::Void)
        }
        "ptr_add" => {
            if args.len() != 2 {
                return arity_error(name, 2, args.len(), span);
            }
            let pointer =
                analyze_expr_expected(&args[0], Some(&Type::Ptr), scopes, signatures, packs)?;
            let offset =
                analyze_expr_expected(&args[1], Some(&Type::Int), scopes, signatures, packs)?;
            if pointer != Type::Ptr || offset != Type::Int {
                return Err(CompileError::new(
                    span.line,
                    span.col,
                    format!(
                        "'ptr_add' expects (ptr, int), but got ('{}', '{}')",
                        type_name(&pointer),
                        type_name(&offset)
                    ),
                ));
            }
            Ok(Type::Ptr)
        }
        "str_as_ptr" => {
            if args.len() != 1 {
                return arity_error(name, 1, args.len(), span);
            }
            let ty = analyze_expr_expected(&args[0], Some(&Type::Str), scopes, signatures, packs)?;
            if ty != Type::Str {
                return Err(CompileError::new(
                    span.line,
                    span.col,
                    format!("'str_as_ptr' expects str, but got '{}'", type_name(&ty)),
                ));
            }
            Ok(Type::Ptr)
        }
        "ptr_as_str" => {
            if args.len() != 1 {
                return arity_error(name, 1, args.len(), span);
            }
            let ty = analyze_expr_expected(&args[0], Some(&Type::Ptr), scopes, signatures, packs)?;
            if ty != Type::Ptr {
                return Err(CompileError::new(
                    span.line,
                    span.col,
                    format!("'ptr_as_str' expects ptr, but got '{}'", type_name(&ty)),
                ));
            }
            Ok(Type::Str)
        }
        "json_get" => {
            if args.len() != 2 {
                return arity_error(name, 2, args.len(), span);
            }
            for arg in args {
                let ty = analyze_expr_expected(arg, Some(&Type::Str), scopes, signatures, packs)?;
                if ty != Type::Str {
                    return Err(CompileError::new(
                        span.line,
                        span.col,
                        format!(
                            "'json_get' expects str arguments, but got '{}'",
                            type_name(&ty)
                        ),
                    ));
                }
            }
            Ok(Type::Str)
        }
        "json_has" => {
            if args.len() != 2 {
                return arity_error(name, 2, args.len(), span);
            }
            for arg in args {
                let ty = analyze_expr_expected(arg, Some(&Type::Str), scopes, signatures, packs)?;
                if ty != Type::Str {
                    return Err(CompileError::new(
                        span.line,
                        span.col,
                        format!(
                            "'json_has' expects str arguments, but got '{}'",
                            type_name(&ty)
                        ),
                    ));
                }
            }
            Ok(Type::Bool)
        }
        "json_array" => {
            if args.len() != 1 {
                return arity_error(name, 1, args.len(), span);
            }
            let ty = analyze_expr_expected(&args[0], Some(&Type::Str), scopes, signatures, packs)?;
            if ty != Type::Str {
                return Err(CompileError::new(
                    span.line,
                    span.col,
                    format!("'json_array' expects str, but got '{}'", type_name(&ty)),
                ));
            }
            Ok(Type::List(Box::new(Type::Str)))
        }
        "json_encode_map" => {
            if args.len() != 1 {
                return arity_error(name, 1, args.len(), span);
            }
            let expected = Type::Map(Box::new(Type::Str));
            let ty =
                analyze_expr_expected(&args[0], Some(&expected), scopes, signatures, packs)?;
            if ty != expected {
                return Err(CompileError::new(
                    span.line,
                    span.col,
                    format!(
                        "'json_encode_map' expects map[str, str], but got '{}'",
                        type_name(&ty)
                    ),
                ));
            }
            Ok(Type::Str)
        }
        "char_at" => {
            if args.len() != 2 {
                return arity_error(name, 2, args.len(), span);
            }
            let text_ty =
                analyze_expr_expected(&args[0], Some(&Type::Str), scopes, signatures, packs)?;
            let index_ty =
                analyze_expr_expected(&args[1], Some(&Type::Int), scopes, signatures, packs)?;
            if text_ty != Type::Str || index_ty != Type::Int {
                return Err(CompileError::new(
                    span.line,
                    span.col,
                    format!(
                        "'char_at' expects (str, int), but got ('{}', '{}')",
                        type_name(&text_ty),
                        type_name(&index_ty)
                    ),
                ));
            }
            Ok(Type::Str)
        }
        "substr" => {
            if args.len() != 3 {
                return arity_error(name, 3, args.len(), span);
            }
            let text_ty =
                analyze_expr_expected(&args[0], Some(&Type::Str), scopes, signatures, packs)?;
            let start_ty =
                analyze_expr_expected(&args[1], Some(&Type::Int), scopes, signatures, packs)?;
            let length_ty =
                analyze_expr_expected(&args[2], Some(&Type::Int), scopes, signatures, packs)?;
            if text_ty != Type::Str || start_ty != Type::Int || length_ty != Type::Int {
                return Err(CompileError::new(
                    span.line,
                    span.col,
                    format!(
                        "'substr' expects (str, int, int), but got ('{}', '{}', '{}')",
                        type_name(&text_ty),
                        type_name(&start_ty),
                        type_name(&length_ty)
                    ),
                ));
            }
            Ok(Type::Str)
        }
        "free_list" => {
            if args.len() != 1 {
                return arity_error(name, 1, args.len(), span);
            }
            let ty = analyze_expr_expected(&args[0], None, scopes, signatures, packs)?;
            if !matches!(ty, Type::List(_)) {
                return Err(CompileError::new(
                    span.line,
                    span.col,
                    format!(
                        "'free_list' expects a list, but got '{}'",
                        type_name(&ty)
                    ),
                ));
            }
            Ok(Type::Void)
        }
        "free_map" => {
            if args.len() != 1 {
                return arity_error(name, 1, args.len(), span);
            }
            let ty = analyze_expr_expected(&args[0], None, scopes, signatures, packs)?;
            if !matches!(ty, Type::Map(_)) {
                return Err(CompileError::new(
                    span.line,
                    span.col,
                    format!(
                        "'free_map' expects a map, but got '{}'",
                        type_name(&ty)
                    ),
                ));
            }
            Ok(Type::Void)
        }
        "free_pack" => {
            if args.len() != 1 {
                return arity_error(name, 1, args.len(), span);
            }
            let ty = analyze_expr_expected(&args[0], None, scopes, signatures, packs)?;
            if !matches!(ty, Type::Pack(_)) {
                return Err(CompileError::new(
                    span.line,
                    span.col,
                    format!(
                        "'free_pack' expects a pack, but got '{}'",
                        type_name(&ty)
                    ),
                ));
            }
            Ok(Type::Void)
        }
        _ => {
            let Some(sig) = signatures.get(name) else {
                return Err(CompileError::new(
                    span.line,
                    span.col,
                    format!("call to undefined function '{}'", name),
                ));
            };
            if sig.params.len() != args.len() {
                return arity_error(name, sig.params.len(), args.len(), span);
            }
            for (index, arg) in args.iter().enumerate() {
                let ty = analyze_expr_expected(
                    arg,
                    Some(&sig.params[index]),
                    scopes,
                    signatures,
                    packs,
                )?;
                if ty != sig.params[index] {
                    return Err(CompileError::new(
                        span.line,
                        span.col,
                        format!(
                            "argument {} of '{}' expects '{}', but got '{}'",
                            index + 1,
                            name,
                            type_name(&sig.params[index]),
                            type_name(&ty)
                        ),
                    ));
                }
            }
            Ok(sig.ret.clone())
        }
    }
}

fn arity_error(
    name: &str,
    expected: usize,
    actual: usize,
    span: Span,
) -> Result<Type, CompileError> {
    Err(CompileError::new(
        span.line,
        span.col,
        format!(
            "function '{}' expects {} argument(s), but {} given",
            name, expected, actual
        ),
    ))
}

fn analyze_binary(
    op: BinaryOp,
    lhs: Type,
    rhs: Type,
    span: Span,
) -> Result<Type, CompileError> {
    let mismatch = || {
        CompileError::new(
            span.line,
            span.col,
            format!(
                "operator '{}' cannot be applied to '{}' and '{}'",
                binary_name(op),
                type_name(&lhs),
                type_name(&rhs)
            ),
        )
    };

    match op {
        BinaryOp::Add => match (&lhs, &rhs) {
            (Type::Int, Type::Int) => Ok(Type::Int),
            (Type::Str, Type::Str) => Ok(Type::Str),
            (Type::Float, Type::Float) => Ok(Type::Float),
            _ => Err(mismatch()),
        },
        BinaryOp::Sub | BinaryOp::Mul | BinaryOp::Div => match (&lhs, &rhs) {
            (Type::Int, Type::Int) => Ok(Type::Int),
            (Type::Float, Type::Float) => Ok(Type::Float),
            _ => Err(mismatch()),
        },
        BinaryOp::Mod
        | BinaryOp::BitAnd
        | BinaryOp::BitOr
        | BinaryOp::BitXor
        | BinaryOp::Shl
        | BinaryOp::Shr => {
            if lhs == Type::Int && rhs == Type::Int {
                Ok(Type::Int)
            } else {
                Err(mismatch())
            }
        }
        BinaryOp::Lt | BinaryOp::Le | BinaryOp::Gt | BinaryOp::Ge => {
            if (lhs == Type::Int && rhs == Type::Int)
                || (lhs == Type::Float && rhs == Type::Float)
            {
                Ok(Type::Bool)
            } else {
                Err(mismatch())
            }
        }
        BinaryOp::Eq | BinaryOp::Ne => {
            if lhs == rhs
                && matches!(
                    lhs,
                    Type::Int | Type::Float | Type::Bool | Type::Str | Type::Ptr
                )
            {
                Ok(Type::Bool)
            } else {
                Err(mismatch())
            }
        }
        BinaryOp::And | BinaryOp::Or => {
            if lhs == Type::Bool && rhs == Type::Bool {
                Ok(Type::Bool)
            } else {
                Err(mismatch())
            }
        }
    }
}

fn unary_name(op: UnaryOp) -> &'static str {
    match op {
        UnaryOp::Plus => "+",
        UnaryOp::Minus => "-",
        UnaryOp::Not => "not",
    }
}

fn binary_name(op: BinaryOp) -> &'static str {
    match op {
        BinaryOp::Add => "+",
        BinaryOp::Sub => "-",
        BinaryOp::Mul => "*",
        BinaryOp::Div => "/",
        BinaryOp::Mod => "%",
        BinaryOp::Eq => "==",
        BinaryOp::Ne => "!=",
        BinaryOp::Lt => "<",
        BinaryOp::Le => "<=",
        BinaryOp::Gt => ">",
        BinaryOp::Ge => ">=",
        BinaryOp::And => "and",
        BinaryOp::Or => "or",
        BinaryOp::BitAnd => "&",
        BinaryOp::BitOr => "|",
        BinaryOp::BitXor => "^",
        BinaryOp::Shl => "<<",
        BinaryOp::Shr => ">>",
    }
}
