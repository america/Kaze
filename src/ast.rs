#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Span {
    pub line: usize,
    pub col: usize,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Type {
    Int,
    Float,
    Bool,
    Str,
    Ptr,
    Void,
    List(Box<Type>),
    Map(Box<Type>),
    Pack(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Program {
    pub functions: Vec<Function>,
    pub externs: Vec<ExternFn>,
    pub packs: Vec<PackDef>,
    pub uses: Vec<UseDecl>,
    pub globals: Vec<Global>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Global {
    pub name: String,
    pub ty: Type,
    /// M15 restricts global initializers to literals and `null`; this is
    /// checked by the semantic analyzer.
    pub init: Expr,
    pub span: Span,
    /// Index into the compiler's source-file table, filled in after parsing.
    pub file: usize,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PackDef {
    pub name: String,
    pub fields: Vec<PackField>,
    pub span: Span,
    /// Index into the compiler's source-file table, filled in after parsing.
    pub file: usize,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PackField {
    pub name: String,
    pub ty: Type,
    pub span: Span,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UseDecl {
    pub path: String,
    pub span: Span,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Function {
    pub name: String,
    pub params: Vec<Param>,
    pub ret: Type,
    pub body: Vec<Stmt>,
    pub span: Span,
    /// Index into the compiler's source-file table, filled in after parsing.
    pub file: usize,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Param {
    pub name: String,
    pub ty: Type,
    pub span: Span,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExternFn {
    /// Name used from Kaze source.
    pub name: String,
    /// Symbol emitted in the generated assembly (may differ via `extern "..."`).
    pub c_symbol: String,
    pub params: Vec<Param>,
    pub ret: Type,
    pub span: Span,
    /// Index into the compiler's source-file table, filled in after parsing.
    pub file: usize,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Stmt {
    TypedDecl {
        name: String,
        ty: Type,
        init: Expr,
        span: Span,
    },
    AssignOrInfer {
        name: String,
        expr: Expr,
        span: Span,
    },
    Print {
        expr: Expr,
        span: Span,
    },
    Return {
        value: Option<Expr>,
        span: Span,
    },
    Block(Vec<Stmt>),
    If {
        cond: Expr,
        then_branch: Vec<Stmt>,
        else_branch: Option<Box<Stmt>>,
        span: Span,
    },
    While {
        cond: Expr,
        body: Vec<Stmt>,
        span: Span,
    },
    For {
        name: String,
        iter: Expr,
        body: Vec<Stmt>,
        span: Span,
    },
    Break {
        span: Span,
    },
    Continue {
        span: Span,
    },
    IndexAssign {
        target: Expr,
        index: Expr,
        value: Expr,
        span: Span,
    },
    FieldAssign {
        target: Expr,
        field: String,
        value: Expr,
        span: Span,
    },
    Expr(Expr),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UnaryOp {
    Plus,
    Minus,
    Not,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BinaryOp {
    Add,
    Sub,
    Mul,
    Div,
    Mod,
    Eq,
    Ne,
    Lt,
    Le,
    Gt,
    Ge,
    And,
    Or,
    BitAnd,
    BitOr,
    BitXor,
    Shl,
    Shr,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Expr {
    Int(i64),
    Float(u64),
    Str(String),
    Bool(bool),
    Null,
    FnPtr {
        name: String,
        span: Span,
    },
    Var {
        name: String,
        span: Span,
    },
    Call {
        name: String,
        args: Vec<Expr>,
        span: Span,
    },
    Unary {
        op: UnaryOp,
        expr: Box<Expr>,
        span: Span,
    },
    Binary {
        op: BinaryOp,
        lhs: Box<Expr>,
        rhs: Box<Expr>,
        span: Span,
    },
    ListLit {
        items: Vec<Expr>,
        span: Span,
    },
    MapLit {
        entries: Vec<(Expr, Expr)>,
        span: Span,
    },
    Index {
        target: Box<Expr>,
        index: Box<Expr>,
        span: Span,
    },
    Field {
        target: Box<Expr>,
        field: String,
        span: Span,
    },
    PackLit {
        name: String,
        fields: Vec<(String, Expr)>,
        span: Span,
    },
}
