use crate::ast::{
    BinaryOp, Expr, ExternFn, Function, Global, PackDef, PackField, Param, Program, Span, Stmt,
    Type, UnaryOp, UseDecl,
};
use crate::lexer::{CompileError, Token, TokenKind};

pub fn parse(tokens: &[Token]) -> Result<Program, CompileError> {
    let mut parser = Parser {
        tokens,
        pos: 0,
        allow_pack_lit: true,
    };
    parser.parse_program()
}

struct Parser<'a> {
    tokens: &'a [Token],
    pos: usize,
    allow_pack_lit: bool,
}

impl<'a> Parser<'a> {
    fn peek(&self) -> &Token {
        &self.tokens[self.pos]
    }

    fn peek_kind(&self, offset: usize) -> &TokenKind {
        match self.tokens.get(self.pos + offset) {
            Some(tok) => &tok.kind,
            None => &self.tokens[self.tokens.len() - 1].kind,
        }
    }

    fn advance(&mut self) -> &Token {
        let tok = &self.tokens[self.pos];
        if self.pos + 1 < self.tokens.len() {
            self.pos += 1;
        }
        tok
    }

    fn expect(&mut self, expected: &TokenKind, label: &str) -> Result<&Token, CompileError> {
        let tok = self.peek();
        if &tok.kind == expected {
            Ok(self.advance())
        } else {
            Err(CompileError::new(
                tok.line,
                tok.col,
                format!("expected {}", label),
            ))
        }
    }

    fn skip_newlines(&mut self) {
        while self.peek().kind == TokenKind::Newline {
            self.advance();
        }
    }

    fn parse_program(&mut self) -> Result<Program, CompileError> {
        self.skip_newlines();

        if self.peek().kind == TokenKind::Eof {
            let tok = self.peek();
            return Err(CompileError::new(
                tok.line,
                tok.col,
                "expected at least one function definition",
            ));
        }

        let mut functions = Vec::new();
        let mut externs = Vec::new();
        let mut packs = Vec::new();
        let mut uses = Vec::new();
        let mut globals = Vec::new();
        while self.peek().kind != TokenKind::Eof {
            if matches!(self.peek().kind, TokenKind::Ident(_))
                && self.peek_kind(1) == &TokenKind::Colon
            {
                globals.push(self.parse_global()?);
            } else {
                match self.peek().kind {
                    TokenKind::KwUse => uses.push(self.parse_use()?),
                    TokenKind::KwPack => packs.push(self.parse_pack()?),
                    TokenKind::KwExtern => externs.push(self.parse_extern()?),
                    _ => functions.push(self.parse_function()?),
                }
            }
            self.skip_newlines();
        }

        Ok(Program {
            functions,
            externs,
            packs,
            uses,
            globals,
        })
    }

    fn parse_global(&mut self) -> Result<Global, CompileError> {
        let name_tok = self.peek().clone();
        let name = match name_tok.kind {
            TokenKind::Ident(ref s) => {
                self.advance();
                s.clone()
            }
            _ => {
                return Err(CompileError::new(
                    name_tok.line,
                    name_tok.col,
                    "expected global variable name",
                ));
            }
        };

        self.expect(&TokenKind::Colon, "':'")?;
        let ty = self.parse_type()?;
        self.expect(&TokenKind::Eq, "'='")?;
        let init = self.parse_expr()?;

        Ok(Global {
            name,
            ty,
            init,
            span: Span {
                line: name_tok.line,
                col: name_tok.col,
            },
            file: 0,
        })
    }

    fn parse_extern(&mut self) -> Result<ExternFn, CompileError> {
        let extern_tok = self.expect(&TokenKind::KwExtern, "'extern'")?.clone();

        let mut c_symbol: Option<String> = None;
        if let TokenKind::Str(ref symbol) = self.peek().kind {
            c_symbol = Some(symbol.clone());
            self.advance();
        }

        let name_tok = self.peek().clone();
        let name = match name_tok.kind {
            TokenKind::Ident(ref s) => {
                self.advance();
                s.clone()
            }
            _ => {
                return Err(CompileError::new(
                    name_tok.line,
                    name_tok.col,
                    "expected extern function name",
                ));
            }
        };
        let c_symbol = c_symbol.unwrap_or_else(|| name.clone());

        self.expect(&TokenKind::LParen, "'('")?;
        let mut params = Vec::new();
        if self.peek().kind != TokenKind::RParen {
            loop {
                let param_tok = self.peek().clone();
                let param_name = match param_tok.kind {
                    TokenKind::Ident(ref s) => {
                        self.advance();
                        s.clone()
                    }
                    _ => {
                        return Err(CompileError::new(
                            param_tok.line,
                            param_tok.col,
                            "expected parameter name",
                        ));
                    }
                };
                self.expect(&TokenKind::Colon, "':'")?;
                let ty = self.parse_type()?;
                params.push(Param {
                    name: param_name,
                    ty,
                    span: Span {
                        line: param_tok.line,
                        col: param_tok.col,
                    },
                });

                if self.peek().kind == TokenKind::Comma {
                    self.advance();
                } else {
                    break;
                }
            }
        }
        self.expect(&TokenKind::RParen, "')'")?;

        let ret = if Self::is_type_start(&self.peek().kind) {
            self.parse_type()?
        } else {
            Type::Void
        };

        Ok(ExternFn {
            name,
            c_symbol,
            params,
            ret,
            span: Span {
                line: extern_tok.line,
                col: extern_tok.col,
            },
            file: 0,
        })
    }

    fn parse_use(&mut self) -> Result<UseDecl, CompileError> {
        let use_tok = self.expect(&TokenKind::KwUse, "'use'")?.clone();
        let path_tok = self.peek().clone();
        let path = match path_tok.kind {
            TokenKind::Str(ref s) => {
                self.advance();
                s.clone()
            }
            _ => {
                return Err(CompileError::new(
                    path_tok.line,
                    path_tok.col,
                    "expected a string path after 'use'",
                ));
            }
        };
        Ok(UseDecl {
            path,
            span: Span {
                line: use_tok.line,
                col: use_tok.col,
            },
        })
    }

    fn parse_pack(&mut self) -> Result<PackDef, CompileError> {
        let pack_tok = self.expect(&TokenKind::KwPack, "'pack'")?.clone();
        let name_tok = self.peek().clone();
        let name = match name_tok.kind {
            TokenKind::Ident(ref s) => {
                self.advance();
                s.clone()
            }
            _ => {
                return Err(CompileError::new(
                    name_tok.line,
                    name_tok.col,
                    "expected pack name",
                ));
            }
        };

        self.expect(&TokenKind::LBrace, "'{'")?;
        self.skip_newlines();
        let mut fields = Vec::new();
        while self.peek().kind != TokenKind::RBrace {
            if self.peek().kind == TokenKind::Eof {
                let tok = self.peek();
                return Err(CompileError::new(
                    tok.line,
                    tok.col,
                    "expected '}' to close pack definition",
                ));
            }
            let field_tok = self.peek().clone();
            let field_name = match field_tok.kind {
                TokenKind::Ident(ref s) => {
                    self.advance();
                    s.clone()
                }
                _ => {
                    return Err(CompileError::new(
                        field_tok.line,
                        field_tok.col,
                        "expected field name",
                    ));
                }
            };
            self.expect(&TokenKind::Colon, "':'")?;
            let ty = self.parse_type()?;
            fields.push(PackField {
                name: field_name,
                ty,
                span: Span {
                    line: field_tok.line,
                    col: field_tok.col,
                },
            });

            // Fields must be separated by a newline or a comma. A trailing
            // separator before `}` is allowed.
            match self.peek().kind {
                TokenKind::RBrace => break,
                TokenKind::Comma => {
                    self.advance();
                    self.skip_newlines();
                }
                TokenKind::Newline => {
                    self.skip_newlines();
                }
                _ => {
                    let tok = self.peek();
                    return Err(CompileError::new(
                        tok.line,
                        tok.col,
                        "expected ',' or a newline between pack fields",
                    ));
                }
            }
        }
        if fields.is_empty() {
            return Err(CompileError::new(
                pack_tok.line,
                pack_tok.col,
                format!("pack '{}' must have at least one field", name),
            ));
        }
        self.expect(&TokenKind::RBrace, "'}'")?;

        Ok(PackDef {
            name,
            fields,
            span: Span {
                line: pack_tok.line,
                col: pack_tok.col,
            },
            file: 0,
        })
    }

    fn parse_type(&mut self) -> Result<Type, CompileError> {
        let tok = self.peek().clone();
        match tok.kind {
            TokenKind::KwInt => {
                self.advance();
                Ok(Type::Int)
            }
            TokenKind::KwFloat => {
                self.advance();
                Ok(Type::Float)
            }
            TokenKind::KwBool => {
                self.advance();
                Ok(Type::Bool)
            }
            TokenKind::KwStr => {
                self.advance();
                Ok(Type::Str)
            }
            TokenKind::KwPtr => {
                self.advance();
                Ok(Type::Ptr)
            }
            TokenKind::LBracket => {
                self.advance();
                let elem = self.parse_type()?;
                self.expect(&TokenKind::RBracket, "']'")?;
                Ok(Type::List(Box::new(elem)))
            }
            TokenKind::KwMap => {
                self.advance();
                self.expect(&TokenKind::LBracket, "'['")?;
                let key_tok = self.peek().clone();
                if key_tok.kind != TokenKind::KwStr {
                    return Err(CompileError::new(
                        key_tok.line,
                        key_tok.col,
                        "map key type must be 'str'",
                    ));
                }
                self.advance();
                self.expect(&TokenKind::Comma, "','")?;
                let value = self.parse_type()?;
                self.expect(&TokenKind::RBracket, "']'")?;
                Ok(Type::Map(Box::new(value)))
            }
            TokenKind::Ident(ref name) => {
                self.advance();
                Ok(Type::Pack(name.clone()))
            }
            _ => Err(CompileError::new(
                tok.line,
                tok.col,
                "expected type ('int', 'bool', 'str', '[...]', 'map[str, ...]' or a pack name)",
            )),
        }
    }

    fn is_type_start(kind: &TokenKind) -> bool {
        matches!(
            kind,
            TokenKind::KwInt
                | TokenKind::KwFloat
                | TokenKind::KwBool
                | TokenKind::KwStr
                | TokenKind::KwPtr
                | TokenKind::LBracket
                | TokenKind::KwMap
                | TokenKind::Ident(_)
        )
    }

    fn parse_function(&mut self) -> Result<Function, CompileError> {
        let name_tok = self.peek().clone();
        let name = match name_tok.kind {
            TokenKind::Ident(ref s) => {
                self.advance();
                s.clone()
            }
            _ => {
                return Err(CompileError::new(
                    name_tok.line,
                    name_tok.col,
                    "expected function name",
                ));
            }
        };

        self.expect(&TokenKind::LParen, "'('")?;

        let mut params = Vec::new();
        if self.peek().kind != TokenKind::RParen {
            loop {
                let param_tok = self.peek().clone();
                let param_name = match param_tok.kind {
                    TokenKind::Ident(ref s) => {
                        self.advance();
                        s.clone()
                    }
                    _ => {
                        return Err(CompileError::new(
                            param_tok.line,
                            param_tok.col,
                            "expected parameter name",
                        ));
                    }
                };
                self.expect(&TokenKind::Colon, "':'")?;
                let ty = self.parse_type()?;
                params.push(Param {
                    name: param_name,
                    ty,
                    span: Span {
                        line: param_tok.line,
                        col: param_tok.col,
                    },
                });

                if self.peek().kind == TokenKind::Comma {
                    self.advance();
                } else {
                    break;
                }
            }
        }

        self.expect(&TokenKind::RParen, "')'")?;

        let ret = if Self::is_type_start(&self.peek().kind) {
            self.parse_type()?
        } else {
            Type::Void
        };

        let body = self.parse_block()?;
        if body.is_empty() {
            return Err(CompileError::new(
                name_tok.line,
                name_tok.col,
                format!("expected at least one statement in '{}'", name),
            ));
        }

        Ok(Function {
            name,
            params,
            ret,
            body,
            span: Span {
                line: name_tok.line,
                col: name_tok.col,
            },
            file: 0,
        })
    }

    fn parse_block(&mut self) -> Result<Vec<Stmt>, CompileError> {
        self.expect(&TokenKind::LBrace, "'{'")?;
        self.skip_newlines();

        let mut stmts = Vec::new();
        if self.peek().kind == TokenKind::RBrace {
            self.advance();
            return Ok(stmts);
        }

        loop {
            if self.peek().kind == TokenKind::Eof {
                let tok = self.peek();
                return Err(CompileError::new(
                    tok.line,
                    tok.col,
                    "expected '}' to close block",
                ));
            }

            stmts.push(self.parse_stmt()?);

            if self.peek().kind == TokenKind::RBrace {
                self.advance();
                break;
            }
            if self.peek().kind == TokenKind::Newline {
                self.skip_newlines();
                if self.peek().kind == TokenKind::RBrace {
                    self.advance();
                    break;
                }
                continue;
            }

            let tok = self.peek();
            return Err(CompileError::new(
                tok.line,
                tok.col,
                "expected a newline between statements",
            ));
        }

        Ok(stmts)
    }

    fn parse_stmt(&mut self) -> Result<Stmt, CompileError> {
        let tok = self.peek().clone();
        match tok.kind {
            TokenKind::KwPrint => self.parse_print(),
            TokenKind::KwReturn => self.parse_return(),
            TokenKind::KwIf => self.parse_if(),
            TokenKind::KwWhile => self.parse_while(),
            TokenKind::KwFor => self.parse_for(),
            TokenKind::KwBreak => {
                self.advance();
                Ok(Stmt::Break {
                    span: Span {
                        line: tok.line,
                        col: tok.col,
                    },
                })
            }
            TokenKind::KwContinue => {
                self.advance();
                Ok(Stmt::Continue {
                    span: Span {
                        line: tok.line,
                        col: tok.col,
                    },
                })
            }
            TokenKind::LBrace => {
                let body = self.parse_block()?;
                Ok(Stmt::Block(body))
            }
            TokenKind::Ident(_) => match self.peek_kind(1) {
                TokenKind::Colon => self.parse_typed_decl(),
                TokenKind::Eq => self.parse_assign_or_infer(),
                _ => self.parse_expr_or_assign(),
            },
            TokenKind::Int(_)
            | TokenKind::Float(_)
            | TokenKind::Str(_)
            | TokenKind::KwTrue
            | TokenKind::KwFalse
            | TokenKind::KwNull
            | TokenKind::KwNot
            | TokenKind::KwFnPtr
            | TokenKind::KwLen
            | TokenKind::KwContains
            | TokenKind::KwToStr
            | TokenKind::KwPush
            | TokenKind::KwPop
            | TokenKind::KwHas
            | TokenKind::KwKeys
            | TokenKind::KwSplit
            | TokenKind::KwRange
            | TokenKind::KwArgs
            | TokenKind::KwEnv
            | TokenKind::KwExit
            | TokenKind::KwReadFile
            | TokenKind::KwWriteFile
            | TokenKind::KwFileExists
            | TokenKind::KwReadLines
            | TokenKind::KwReadStdin
            | TokenKind::KwEprint
            | TokenKind::KwExec
            | TokenKind::KwExecCode
            | TokenKind::KwTrim
            | TokenKind::KwStartsWith
            | TokenKind::KwEndsWith
            | TokenKind::KwReplace
            | TokenKind::KwToInt
            | TokenKind::KwJsonGet
            | TokenKind::KwJsonHas
            | TokenKind::KwJsonArray
            | TokenKind::KwJsonEncodeMap
            | TokenKind::KwCharAt
            | TokenKind::KwSubstr
            | TokenKind::KwToFloat
            | TokenKind::KwFreeList
            | TokenKind::KwFreeMap
            | TokenKind::KwFreePack
            | TokenKind::KwLoadI32
            | TokenKind::KwLoadI64
            | TokenKind::KwLoadPtr
            | TokenKind::KwLoadU8
            | TokenKind::KwLoadF64
            | TokenKind::KwStoreI32
            | TokenKind::KwStoreI64
            | TokenKind::KwStorePtr
            | TokenKind::KwStoreU8
            | TokenKind::KwStoreF64
            | TokenKind::KwPtrAdd
            | TokenKind::KwToPtr
            | TokenKind::LBracket
            | TokenKind::LParen
            | TokenKind::Plus
            | TokenKind::Minus => self.parse_expr_or_assign(),
            _ => Err(CompileError::new(
                tok.line,
                tok.col,
                "expected statement",
            )),
        }
    }

    fn parse_if(&mut self) -> Result<Stmt, CompileError> {
        let if_tok = self.expect(&TokenKind::KwIf, "'if'")?.clone();
        let cond = self.parse_expr_no_pack()?;
        let then_branch = self.parse_block()?;

        // Allow `else` either on the same line as the closing brace or on a
        // following line, but do not swallow the newline when there is no else.
        let saved = self.pos;
        self.skip_newlines();
        let else_branch = if self.peek().kind == TokenKind::KwElse {
            self.advance();
            self.skip_newlines();
            if self.peek().kind == TokenKind::KwIf {
                Some(Box::new(self.parse_if()?))
            } else {
                let body = self.parse_block()?;
                Some(Box::new(Stmt::Block(body)))
            }
        } else {
            self.pos = saved;
            None
        };

        Ok(Stmt::If {
            cond,
            then_branch,
            else_branch,
            span: Span {
                line: if_tok.line,
                col: if_tok.col,
            },
        })
    }

    fn parse_while(&mut self) -> Result<Stmt, CompileError> {
        let while_tok = self.expect(&TokenKind::KwWhile, "'while'")?.clone();
        let cond = self.parse_expr_no_pack()?;
        let body = self.parse_block()?;
        Ok(Stmt::While {
            cond,
            body,
            span: Span {
                line: while_tok.line,
                col: while_tok.col,
            },
        })
    }

    fn parse_for(&mut self) -> Result<Stmt, CompileError> {
        let for_tok = self.expect(&TokenKind::KwFor, "'for'")?.clone();
        let name_tok = self.peek().clone();
        let name = match name_tok.kind {
            TokenKind::Ident(ref s) => {
                self.advance();
                s.clone()
            }
            _ => {
                return Err(CompileError::new(
                    name_tok.line,
                    name_tok.col,
                    "expected loop variable name",
                ));
            }
        };
        self.expect(&TokenKind::KwIn, "'in'")?;
        let iter = self.parse_expr_no_pack()?;
        let body = self.parse_block()?;
        Ok(Stmt::For {
            name,
            iter,
            body,
            span: Span {
                line: for_tok.line,
                col: for_tok.col,
            },
        })
    }

    fn parse_typed_decl(&mut self) -> Result<Stmt, CompileError> {
        let name_tok = self.peek().clone();
        let name = match name_tok.kind {
            TokenKind::Ident(ref s) => {
                self.advance();
                s.clone()
            }
            _ => unreachable!("parse_typed_decl is only called for identifiers"),
        };

        self.expect(&TokenKind::Colon, "':'")?;
        let ty = self.parse_type()?;
        self.expect(&TokenKind::Eq, "'='")?;
        let init = self.parse_expr()?;

        Ok(Stmt::TypedDecl {
            name,
            ty,
            init,
            span: Span {
                line: name_tok.line,
                col: name_tok.col,
            },
        })
    }

    fn parse_assign_or_infer(&mut self) -> Result<Stmt, CompileError> {
        let name_tok = self.peek().clone();
        let name = match name_tok.kind {
            TokenKind::Ident(ref s) => {
                self.advance();
                s.clone()
            }
            _ => unreachable!("parse_assign_or_infer is only called for identifiers"),
        };

        self.expect(&TokenKind::Eq, "'='")?;
        let expr = self.parse_expr()?;

        Ok(Stmt::AssignOrInfer {
            name,
            expr,
            span: Span {
                line: name_tok.line,
                col: name_tok.col,
            },
        })
    }

    fn parse_expr_or_assign(&mut self) -> Result<Stmt, CompileError> {
        let expr = self.parse_expr()?;
        if self.peek().kind != TokenKind::Eq {
            return Ok(Stmt::Expr(expr));
        }

        self.advance();
        match expr {
            Expr::Var { name, span } => {
                let value = self.parse_expr()?;
                Ok(Stmt::AssignOrInfer {
                    name,
                    expr: value,
                    span,
                })
            }
            Expr::Index {
                target,
                index,
                span,
            } => {
                let value = self.parse_expr()?;
                Ok(Stmt::IndexAssign {
                    target: *target,
                    index: *index,
                    value,
                    span,
                })
            }
            Expr::Field {
                target,
                field,
                span,
            } => {
                let value = self.parse_expr()?;
                Ok(Stmt::FieldAssign {
                    target: *target,
                    field,
                    value,
                    span,
                })
            }
            _ => {
                let tok = self.peek();
                Err(CompileError::new(
                    tok.line,
                    tok.col,
                    "invalid assignment target",
                ))
            }
        }
    }

    fn parse_print(&mut self) -> Result<Stmt, CompileError> {
        let print_tok = self.expect(&TokenKind::KwPrint, "'print'")?.clone();
        self.expect(&TokenKind::LParen, "'('")?;
        let expr = self.parse_expr()?;
        self.expect(&TokenKind::RParen, "')'")?;
        Ok(Stmt::Print {
            expr,
            span: Span {
                line: print_tok.line,
                col: print_tok.col,
            },
        })
    }

    fn parse_return(&mut self) -> Result<Stmt, CompileError> {
        let return_tok = self.expect(&TokenKind::KwReturn, "'return'")?.clone();
        let value = match self.peek().kind {
            TokenKind::Newline | TokenKind::RBrace | TokenKind::Eof => None,
            _ => Some(self.parse_expr()?),
        };
        Ok(Stmt::Return {
            value,
            span: Span {
                line: return_tok.line,
                col: return_tok.col,
            },
        })
    }

    fn parse_expr(&mut self) -> Result<Expr, CompileError> {
        self.parse_logic_or()
    }

    fn parse_expr_no_pack(&mut self) -> Result<Expr, CompileError> {
        // In a control-flow header the `{` after the condition starts a block,
        // so pack literals are not recognised there.
        let saved = self.allow_pack_lit;
        self.allow_pack_lit = false;
        let result = self.parse_expr();
        self.allow_pack_lit = saved;
        result
    }

    fn parse_logic_or(&mut self) -> Result<Expr, CompileError> {
        let mut node = self.parse_logic_and()?;
        while self.peek().kind == TokenKind::KwOr {
            let op_tok = self.advance().clone();
            let rhs = self.parse_logic_and()?;
            node = Expr::Binary {
                op: BinaryOp::Or,
                lhs: Box::new(node),
                rhs: Box::new(rhs),
                span: Span {
                    line: op_tok.line,
                    col: op_tok.col,
                },
            };
        }
        Ok(node)
    }

    fn parse_logic_and(&mut self) -> Result<Expr, CompileError> {
        let mut node = self.parse_logic_not()?;
        while self.peek().kind == TokenKind::KwAnd {
            let op_tok = self.advance().clone();
            let rhs = self.parse_logic_not()?;
            node = Expr::Binary {
                op: BinaryOp::And,
                lhs: Box::new(node),
                rhs: Box::new(rhs),
                span: Span {
                    line: op_tok.line,
                    col: op_tok.col,
                },
            };
        }
        Ok(node)
    }

    fn parse_logic_not(&mut self) -> Result<Expr, CompileError> {
        if self.peek().kind == TokenKind::KwNot {
            let op_tok = self.advance().clone();
            let expr = self.parse_logic_not()?;
            Ok(Expr::Unary {
                op: UnaryOp::Not,
                expr: Box::new(expr),
                span: Span {
                    line: op_tok.line,
                    col: op_tok.col,
                },
            })
        } else {
            self.parse_equality()
        }
    }

    fn parse_equality(&mut self) -> Result<Expr, CompileError> {
        let mut node = self.parse_relational()?;
        loop {
            let op = match self.peek().kind {
                TokenKind::EqEq => BinaryOp::Eq,
                TokenKind::Ne => BinaryOp::Ne,
                _ => break,
            };
            let op_tok = self.advance().clone();
            let rhs = self.parse_relational()?;
            node = Expr::Binary {
                op,
                lhs: Box::new(node),
                rhs: Box::new(rhs),
                span: Span {
                    line: op_tok.line,
                    col: op_tok.col,
                },
            };
        }
        Ok(node)
    }

    fn parse_relational(&mut self) -> Result<Expr, CompileError> {
        let mut node = self.parse_bit_or()?;
        loop {
            let op = match self.peek().kind {
                TokenKind::Lt => BinaryOp::Lt,
                TokenKind::Le => BinaryOp::Le,
                TokenKind::Gt => BinaryOp::Gt,
                TokenKind::Ge => BinaryOp::Ge,
                _ => break,
            };
            let op_tok = self.advance().clone();
            let rhs = self.parse_bit_or()?;
            node = Expr::Binary {
                op,
                lhs: Box::new(node),
                rhs: Box::new(rhs),
                span: Span {
                    line: op_tok.line,
                    col: op_tok.col,
                },
            };
        }
        Ok(node)
    }

    fn parse_bit_or(&mut self) -> Result<Expr, CompileError> {
        let mut node = self.parse_bit_xor()?;
        while self.peek().kind == TokenKind::Pipe {
            let op_tok = self.advance().clone();
            let rhs = self.parse_bit_xor()?;
            node = Expr::Binary {
                op: BinaryOp::BitOr,
                lhs: Box::new(node),
                rhs: Box::new(rhs),
                span: Span {
                    line: op_tok.line,
                    col: op_tok.col,
                },
            };
        }
        Ok(node)
    }

    fn parse_bit_xor(&mut self) -> Result<Expr, CompileError> {
        let mut node = self.parse_bit_and()?;
        while self.peek().kind == TokenKind::Caret {
            let op_tok = self.advance().clone();
            let rhs = self.parse_bit_and()?;
            node = Expr::Binary {
                op: BinaryOp::BitXor,
                lhs: Box::new(node),
                rhs: Box::new(rhs),
                span: Span {
                    line: op_tok.line,
                    col: op_tok.col,
                },
            };
        }
        Ok(node)
    }

    fn parse_bit_and(&mut self) -> Result<Expr, CompileError> {
        let mut node = self.parse_shift()?;
        while self.peek().kind == TokenKind::Amp {
            let op_tok = self.advance().clone();
            let rhs = self.parse_shift()?;
            node = Expr::Binary {
                op: BinaryOp::BitAnd,
                lhs: Box::new(node),
                rhs: Box::new(rhs),
                span: Span {
                    line: op_tok.line,
                    col: op_tok.col,
                },
            };
        }
        Ok(node)
    }

    fn parse_shift(&mut self) -> Result<Expr, CompileError> {
        let mut node = self.parse_add()?;
        loop {
            let op = match self.peek().kind {
                TokenKind::Shl => BinaryOp::Shl,
                TokenKind::Shr => BinaryOp::Shr,
                _ => break,
            };
            let op_tok = self.advance().clone();
            let rhs = self.parse_add()?;
            node = Expr::Binary {
                op,
                lhs: Box::new(node),
                rhs: Box::new(rhs),
                span: Span {
                    line: op_tok.line,
                    col: op_tok.col,
                },
            };
        }
        Ok(node)
    }

    fn parse_add(&mut self) -> Result<Expr, CompileError> {
        let mut node = self.parse_mul()?;
        loop {
            let op = match self.peek().kind {
                TokenKind::Plus => BinaryOp::Add,
                TokenKind::Minus => BinaryOp::Sub,
                _ => break,
            };
            let op_tok = self.advance().clone();
            let rhs = self.parse_mul()?;
            node = Expr::Binary {
                op,
                lhs: Box::new(node),
                rhs: Box::new(rhs),
                span: Span {
                    line: op_tok.line,
                    col: op_tok.col,
                },
            };
        }
        Ok(node)
    }

    fn parse_mul(&mut self) -> Result<Expr, CompileError> {
        let mut node = self.parse_unary()?;
        loop {
            let op = match self.peek().kind {
                TokenKind::Star => BinaryOp::Mul,
                TokenKind::Slash => BinaryOp::Div,
                TokenKind::Percent => BinaryOp::Mod,
                _ => break,
            };
            let op_tok = self.advance().clone();
            let rhs = self.parse_unary()?;
            node = Expr::Binary {
                op,
                lhs: Box::new(node),
                rhs: Box::new(rhs),
                span: Span {
                    line: op_tok.line,
                    col: op_tok.col,
                },
            };
        }
        Ok(node)
    }

    fn parse_unary(&mut self) -> Result<Expr, CompileError> {
        let tok = self.peek().clone();
        let op = match tok.kind {
            TokenKind::Plus => UnaryOp::Plus,
            TokenKind::Minus => UnaryOp::Minus,
            _ => return self.parse_postfix(),
        };
        self.advance();
        let expr = self.parse_unary()?;
        Ok(Expr::Unary {
            op,
            expr: Box::new(expr),
            span: Span {
                line: tok.line,
                col: tok.col,
            },
        })
    }

    fn parse_postfix(&mut self) -> Result<Expr, CompileError> {
        let mut node = self.parse_primary()?;
        loop {
            match self.peek().kind {
                TokenKind::LBracket => {
                    let bracket_tok = self.advance().clone();
                    let index = self.parse_expr()?;
                    self.expect(&TokenKind::RBracket, "']'")?;
                    node = Expr::Index {
                        target: Box::new(node),
                        index: Box::new(index),
                        span: Span {
                            line: bracket_tok.line,
                            col: bracket_tok.col,
                        },
                    };
                }
                TokenKind::Dot => {
                    let dot_tok = self.advance().clone();
                    let field_tok = self.peek().clone();
                    let field = match field_tok.kind {
                        TokenKind::Ident(ref name) => {
                            self.advance();
                            name.clone()
                        }
                        _ => {
                            return Err(CompileError::new(
                                field_tok.line,
                                field_tok.col,
                                "expected a field name after '.'",
                            ));
                        }
                    };
                    node = Expr::Field {
                        target: Box::new(node),
                        field,
                        span: Span {
                            line: dot_tok.line,
                            col: dot_tok.col,
                        },
                    };
                }
                _ => break,
            }
        }
        Ok(node)
    }

    fn parse_args(&mut self) -> Result<Vec<Expr>, CompileError> {
        let mut args = Vec::new();
        if self.peek().kind != TokenKind::RParen {
            loop {
                args.push(self.parse_expr()?);
                if self.peek().kind == TokenKind::Comma {
                    self.advance();
                } else {
                    break;
                }
            }
        }
        Ok(args)
    }

    fn parse_list_lit(&mut self) -> Result<Expr, CompileError> {
        let open_tok = self.expect(&TokenKind::LBracket, "'['")?.clone();
        let mut items = Vec::new();
        if self.peek().kind != TokenKind::RBracket {
            loop {
                items.push(self.parse_expr()?);
                if self.peek().kind == TokenKind::Comma {
                    self.advance();
                    if self.peek().kind == TokenKind::RBracket {
                        break;
                    }
                } else {
                    break;
                }
            }
        }
        self.expect(&TokenKind::RBracket, "']'")?;
        Ok(Expr::ListLit {
            items,
            span: Span {
                line: open_tok.line,
                col: open_tok.col,
            },
        })
    }

    fn parse_map_lit(&mut self) -> Result<Expr, CompileError> {
        let open_tok = self.expect(&TokenKind::LBrace, "'{'")?.clone();
        self.skip_newlines();
        let mut entries = Vec::new();
        if self.peek().kind != TokenKind::RBrace {
            loop {
                let key = self.parse_expr()?;
                self.expect(&TokenKind::Colon, "':'")?;
                let value = self.parse_expr()?;
                entries.push((key, value));
                self.skip_newlines();
                if self.peek().kind == TokenKind::Comma {
                    self.advance();
                    self.skip_newlines();
                    if self.peek().kind == TokenKind::RBrace {
                        break;
                    }
                } else {
                    break;
                }
            }
            self.skip_newlines();
        }
        self.expect(&TokenKind::RBrace, "'}'")?;
        Ok(Expr::MapLit {
            entries,
            span: Span {
                line: open_tok.line,
                col: open_tok.col,
            },
        })
    }

    fn is_pack_lit_ahead(&self) -> bool {
        // The current token is the '{'. A pack literal starts with
        // `{ Newline* IDENT ":"`.
        let mut index = self.pos + 1;
        while matches!(
            self.tokens.get(index).map(|tok| &tok.kind),
            Some(TokenKind::Newline)
        ) {
            index += 1;
        }
        matches!(
            (
                self.tokens.get(index).map(|tok| &tok.kind),
                self.tokens.get(index + 1).map(|tok| &tok.kind),
            ),
            (Some(TokenKind::Ident(_)), Some(TokenKind::Colon))
        )
    }

    fn parse_pack_lit(&mut self, name: String, span: Span) -> Result<Expr, CompileError> {
        self.expect(&TokenKind::LBrace, "'{'")?;
        self.skip_newlines();
        let mut fields = Vec::new();
        if self.peek().kind != TokenKind::RBrace {
            loop {
                let field_tok = self.peek().clone();
                let field_name = match field_tok.kind {
                    TokenKind::Ident(ref s) => {
                        self.advance();
                        s.clone()
                    }
                    _ => {
                        return Err(CompileError::new(
                            field_tok.line,
                            field_tok.col,
                            "expected field name",
                        ));
                    }
                };
                self.expect(&TokenKind::Colon, "':'")?;
                let value = self.parse_expr()?;
                fields.push((field_name, value));
                self.skip_newlines();
                if self.peek().kind == TokenKind::Comma {
                    self.advance();
                    self.skip_newlines();
                    if self.peek().kind == TokenKind::RBrace {
                        break;
                    }
                } else {
                    break;
                }
            }
            self.skip_newlines();
        }
        self.expect(&TokenKind::RBrace, "'}'")?;
        Ok(Expr::PackLit {
            name,
            fields,
            span,
        })
    }

    fn parse_primary(&mut self) -> Result<Expr, CompileError> {
        let tok = self.peek().clone();
        match tok.kind {
            TokenKind::Int(v) => {
                self.advance();
                Ok(Expr::Int(v))
            }
            TokenKind::Float(bits) => {
                self.advance();
                Ok(Expr::Float(bits))
            }
            TokenKind::KwFnPtr => {
                self.advance();
                self.expect(&TokenKind::LParen, "'('")?;
                let name_tok = self.peek().clone();
                let name = match name_tok.kind {
                    TokenKind::Ident(ref s) => {
                        self.advance();
                        s.clone()
                    }
                    _ => {
                        return Err(CompileError::new(
                            name_tok.line,
                            name_tok.col,
                            "expected a user-defined function name in 'fn_ptr'",
                        ));
                    }
                };
                self.expect(&TokenKind::RParen, "')'")?;
                Ok(Expr::FnPtr {
                    name,
                    span: Span {
                        line: tok.line,
                        col: tok.col,
                    },
                })
            }
            TokenKind::Str(ref s) => {
                self.advance();
                Ok(Expr::Str(s.clone()))
            }
            TokenKind::KwTrue => {
                self.advance();
                Ok(Expr::Bool(true))
            }
            TokenKind::KwFalse => {
                self.advance();
                Ok(Expr::Bool(false))
            }
            TokenKind::KwNull => {
                self.advance();
                Ok(Expr::Null)
            }
            TokenKind::LBracket => self.parse_list_lit(),
            TokenKind::LBrace => self.parse_map_lit(),
            TokenKind::KwLen
            | TokenKind::KwContains
            | TokenKind::KwToStr
            | TokenKind::KwPush
            | TokenKind::KwPop
            | TokenKind::KwHas
            | TokenKind::KwKeys
            | TokenKind::KwSplit
            | TokenKind::KwRange
            | TokenKind::KwArgs
            | TokenKind::KwEnv
            | TokenKind::KwExit
            | TokenKind::KwReadFile
            | TokenKind::KwWriteFile
            | TokenKind::KwFileExists
            | TokenKind::KwReadLines
            | TokenKind::KwReadStdin
            | TokenKind::KwEprint
            | TokenKind::KwExec
            | TokenKind::KwExecCode
            | TokenKind::KwTrim
            | TokenKind::KwStartsWith
            | TokenKind::KwEndsWith
            | TokenKind::KwReplace
            | TokenKind::KwToInt
            | TokenKind::KwJsonGet
            | TokenKind::KwJsonHas
            | TokenKind::KwJsonArray
            | TokenKind::KwJsonEncodeMap
            | TokenKind::KwCharAt
            | TokenKind::KwSubstr
            | TokenKind::KwToFloat
            | TokenKind::KwFreeList
            | TokenKind::KwFreeMap
            | TokenKind::KwFreePack
            | TokenKind::KwLoadI32
            | TokenKind::KwLoadI64
            | TokenKind::KwLoadPtr
            | TokenKind::KwLoadU8
            | TokenKind::KwLoadF64
            | TokenKind::KwStoreI32
            | TokenKind::KwStoreI64
            | TokenKind::KwStorePtr
            | TokenKind::KwStoreU8
            | TokenKind::KwStoreF64
            | TokenKind::KwPtrAdd
            | TokenKind::KwToPtr => {
                let name = match tok.kind {
                    TokenKind::KwLen => "len",
                    TokenKind::KwContains => "contains",
                    TokenKind::KwToStr => "to_str",
                    TokenKind::KwPush => "push",
                    TokenKind::KwPop => "pop",
                    TokenKind::KwHas => "has",
                    TokenKind::KwKeys => "keys",
                    TokenKind::KwSplit => "split",
                    TokenKind::KwRange => "range",
                    TokenKind::KwArgs => "args",
                    TokenKind::KwEnv => "env",
                    TokenKind::KwExit => "exit",
                    TokenKind::KwReadFile => "read_file",
                    TokenKind::KwWriteFile => "write_file",
                    TokenKind::KwFileExists => "file_exists",
                    TokenKind::KwReadLines => "read_lines",
                    TokenKind::KwReadStdin => "read_stdin",
                    TokenKind::KwEprint => "eprint",
                    TokenKind::KwExec => "exec",
                    TokenKind::KwExecCode => "exec_code",
                    TokenKind::KwTrim => "trim",
                    TokenKind::KwStartsWith => "starts_with",
                    TokenKind::KwEndsWith => "ends_with",
                    TokenKind::KwReplace => "replace",
                    TokenKind::KwJsonGet => "json_get",
                    TokenKind::KwJsonHas => "json_has",
                    TokenKind::KwJsonArray => "json_array",
                    TokenKind::KwJsonEncodeMap => "json_encode_map",
                    TokenKind::KwCharAt => "char_at",
                    TokenKind::KwSubstr => "substr",
                    TokenKind::KwToFloat => "to_float",
                    TokenKind::KwFreeList => "free_list",
                    TokenKind::KwFreeMap => "free_map",
                    TokenKind::KwFreePack => "free_pack",
                    TokenKind::KwLoadI32 => "load_i32",
                    TokenKind::KwLoadI64 => "load_i64",
                    TokenKind::KwLoadPtr => "load_ptr",
                    TokenKind::KwLoadU8 => "load_u8",
                    TokenKind::KwLoadF64 => "load_f64",
                    TokenKind::KwStoreI32 => "store_i32",
                    TokenKind::KwStoreI64 => "store_i64",
                    TokenKind::KwStorePtr => "store_ptr",
                    TokenKind::KwStoreU8 => "store_u8",
                    TokenKind::KwStoreF64 => "store_f64",
                    TokenKind::KwPtrAdd => "ptr_add",
                    TokenKind::KwToPtr => "to_ptr",
                    _ => "to_int",
                }
                .to_string();
                self.advance();
                self.expect(&TokenKind::LParen, "'('")?;
                let args = self.parse_args()?;
                self.expect(&TokenKind::RParen, "')'")?;
                Ok(Expr::Call {
                    name,
                    args,
                    span: Span {
                        line: tok.line,
                        col: tok.col,
                    },
                })
            }
            TokenKind::Ident(ref name) => {
                self.advance();
                if self.peek().kind == TokenKind::LParen {
                    self.advance();
                    let args = self.parse_args()?;
                    self.expect(&TokenKind::RParen, "')'")?;
                    Ok(Expr::Call {
                        name: name.clone(),
                        args,
                        span: Span {
                            line: tok.line,
                            col: tok.col,
                        },
                    })
                } else if self.allow_pack_lit
                    && self.peek().kind == TokenKind::LBrace
                    && self.is_pack_lit_ahead()
                {
                    self.parse_pack_lit(
                        name.clone(),
                        Span {
                            line: tok.line,
                            col: tok.col,
                        },
                    )
                } else {
                    Ok(Expr::Var {
                        name: name.clone(),
                        span: Span {
                            line: tok.line,
                            col: tok.col,
                        },
                    })
                }
            }
            TokenKind::LParen => {
                self.advance();
                let expr = self.parse_expr()?;
                self.expect(&TokenKind::RParen, "')'")?;
                Ok(expr)
            }
            _ => Err(CompileError::new(
                tok.line,
                tok.col,
                "expected expression",
            )),
        }
    }
}
