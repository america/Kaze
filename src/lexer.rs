#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TokenKind {
    Int(i64),
    Float(u64),
    Str(String),
    Ident(String),
    KwInt,
    KwFloat,
    KwStr,
    KwBool,
    KwTrue,
    KwFalse,
    KwIf,
    KwElse,
    KwWhile,
    KwReturn,
    KwAnd,
    KwOr,
    KwNot,
    KwPrint,
    KwLen,
    KwContains,
    KwToStr,
    KwFor,
    KwIn,
    KwBreak,
    KwContinue,
    KwMap,
    KwPush,
    KwPop,
    KwHas,
    KwKeys,
    KwSplit,
    KwRange,
    KwArgs,
    KwEnv,
    KwExit,
    KwReadFile,
    KwWriteFile,
    KwFileExists,
    KwReadLines,
    KwReadStdin,
    KwEprint,
    KwExec,
    KwExecCode,
    KwTrim,
    KwStartsWith,
    KwEndsWith,
    KwReplace,
    KwToInt,
    KwPack,
    KwUse,
    KwJsonGet,
    KwJsonHas,
    KwJsonArray,
    KwJsonEncodeMap,
    KwCharAt,
    KwSubstr,
    KwExtern,
    KwPtr,
    KwNull,
    KwFnPtr,
    KwToFloat,
    KwFreeList,
    KwFreeMap,
    KwFreePack,
    KwLoadI32,
    KwLoadI64,
    KwLoadPtr,
    KwLoadU8,
    KwLoadF64,
    KwStoreI32,
    KwStoreI64,
    KwStorePtr,
    KwStoreU8,
    KwStoreF64,
    KwPtrAdd,
    KwToPtr,
    Plus,
    Minus,
    Star,
    Slash,
    Percent,
    Eq,
    EqEq,
    Ne,
    Lt,
    Le,
    Gt,
    Ge,
    Shl,
    Shr,
    Amp,
    Pipe,
    Caret,
    LParen,
    RParen,
    LBrace,
    RBrace,
    LBracket,
    RBracket,
    Comma,
    Colon,
    Dot,
    Newline,
    Eof,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Token {
    pub kind: TokenKind,
    pub line: usize,
    pub col: usize,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CompileError {
    pub line: usize,
    pub col: usize,
    pub message: String,
    /// Index into the compiler's source-file table. Zero (the root file) is
    /// used by the lexer/parser, whose callers already know the file name.
    pub file: usize,
}

impl CompileError {
    pub fn new(line: usize, col: usize, message: impl Into<String>) -> Self {
        Self {
            line,
            col,
            message: message.into(),
            file: 0,
        }
    }
}

pub fn tokenize(src: &str) -> Result<Vec<Token>, CompileError> {
    let mut tokens = Vec::new();
    let chars: Vec<char> = src.chars().collect();
    let mut i = 0;
    let mut line = 1usize;
    let mut col = 1usize;
    let mut paren_depth = 0usize;
    let mut bracket_depth = 0usize;

    while i < chars.len() {
        let ch = chars[i];

        if ch == ' ' || ch == '\t' || ch == '\r' {
            i += 1;
            col += 1;
            continue;
        }
        if ch == '\n' {
            // Newlines separate statements, except inside parentheses or
            // brackets where expressions, argument lists and literals may
            // span multiple lines.
            if paren_depth == 0 && bracket_depth == 0 {
                tokens.push(Token {
                    kind: TokenKind::Newline,
                    line,
                    col,
                });
            }
            i += 1;
            line += 1;
            col = 1;
            continue;
        }

        // Line comment: // until newline or EOF
        if ch == '/' && i + 1 < chars.len() && chars[i + 1] == '/' {
            i += 2;
            col += 2;
            while i < chars.len() && chars[i] != '\n' {
                i += 1;
                col += 1;
            }
            continue;
        }

        let start_line = line;
        let start_col = col;

        match ch {
            '+' => {
                tokens.push(Token {
                    kind: TokenKind::Plus,
                    line: start_line,
                    col: start_col,
                });
                i += 1;
                col += 1;
            }
            '-' => {
                tokens.push(Token {
                    kind: TokenKind::Minus,
                    line: start_line,
                    col: start_col,
                });
                i += 1;
                col += 1;
            }
            '*' => {
                tokens.push(Token {
                    kind: TokenKind::Star,
                    line: start_line,
                    col: start_col,
                });
                i += 1;
                col += 1;
            }
            '/' => {
                tokens.push(Token {
                    kind: TokenKind::Slash,
                    line: start_line,
                    col: start_col,
                });
                i += 1;
                col += 1;
            }
            '%' => {
                tokens.push(Token {
                    kind: TokenKind::Percent,
                    line: start_line,
                    col: start_col,
                });
                i += 1;
                col += 1;
            }
            '=' => {
                if i + 1 < chars.len() && chars[i + 1] == '=' {
                    tokens.push(Token {
                        kind: TokenKind::EqEq,
                        line: start_line,
                        col: start_col,
                    });
                    i += 2;
                    col += 2;
                } else {
                    tokens.push(Token {
                        kind: TokenKind::Eq,
                        line: start_line,
                        col: start_col,
                    });
                    i += 1;
                    col += 1;
                }
            }
            '!' => {
                if i + 1 < chars.len() && chars[i + 1] == '=' {
                    tokens.push(Token {
                        kind: TokenKind::Ne,
                        line: start_line,
                        col: start_col,
                    });
                    i += 2;
                    col += 2;
                } else {
                    return Err(CompileError::new(
                        start_line,
                        start_col,
                        "unexpected character '!'",
                    ));
                }
            }
            '<' => {
                if i + 1 < chars.len() && chars[i + 1] == '<' {
                    tokens.push(Token {
                        kind: TokenKind::Shl,
                        line: start_line,
                        col: start_col,
                    });
                    i += 2;
                    col += 2;
                } else if i + 1 < chars.len() && chars[i + 1] == '=' {
                    tokens.push(Token {
                        kind: TokenKind::Le,
                        line: start_line,
                        col: start_col,
                    });
                    i += 2;
                    col += 2;
                } else {
                    tokens.push(Token {
                        kind: TokenKind::Lt,
                        line: start_line,
                        col: start_col,
                    });
                    i += 1;
                    col += 1;
                }
            }
            '>' => {
                if i + 1 < chars.len() && chars[i + 1] == '>' {
                    tokens.push(Token {
                        kind: TokenKind::Shr,
                        line: start_line,
                        col: start_col,
                    });
                    i += 2;
                    col += 2;
                } else if i + 1 < chars.len() && chars[i + 1] == '=' {
                    tokens.push(Token {
                        kind: TokenKind::Ge,
                        line: start_line,
                        col: start_col,
                    });
                    i += 2;
                    col += 2;
                } else {
                    tokens.push(Token {
                        kind: TokenKind::Gt,
                        line: start_line,
                        col: start_col,
                    });
                    i += 1;
                    col += 1;
                }
            }
            '&' => {
                tokens.push(Token {
                    kind: TokenKind::Amp,
                    line: start_line,
                    col: start_col,
                });
                i += 1;
                col += 1;
            }
            '|' => {
                tokens.push(Token {
                    kind: TokenKind::Pipe,
                    line: start_line,
                    col: start_col,
                });
                i += 1;
                col += 1;
            }
            '^' => {
                tokens.push(Token {
                    kind: TokenKind::Caret,
                    line: start_line,
                    col: start_col,
                });
                i += 1;
                col += 1;
            }
            '(' => {
                tokens.push(Token {
                    kind: TokenKind::LParen,
                    line: start_line,
                    col: start_col,
                });
                paren_depth += 1;
                i += 1;
                col += 1;
            }
            ')' => {
                tokens.push(Token {
                    kind: TokenKind::RParen,
                    line: start_line,
                    col: start_col,
                });
                paren_depth = paren_depth.saturating_sub(1);
                i += 1;
                col += 1;
            }
            '{' => {
                tokens.push(Token {
                    kind: TokenKind::LBrace,
                    line: start_line,
                    col: start_col,
                });
                i += 1;
                col += 1;
            }
            '}' => {
                tokens.push(Token {
                    kind: TokenKind::RBrace,
                    line: start_line,
                    col: start_col,
                });
                i += 1;
                col += 1;
            }
            '[' => {
                tokens.push(Token {
                    kind: TokenKind::LBracket,
                    line: start_line,
                    col: start_col,
                });
                bracket_depth += 1;
                i += 1;
                col += 1;
            }
            ']' => {
                tokens.push(Token {
                    kind: TokenKind::RBracket,
                    line: start_line,
                    col: start_col,
                });
                bracket_depth = bracket_depth.saturating_sub(1);
                i += 1;
                col += 1;
            }
            ',' => {
                tokens.push(Token {
                    kind: TokenKind::Comma,
                    line: start_line,
                    col: start_col,
                });
                i += 1;
                col += 1;
            }
            ':' => {
                tokens.push(Token {
                    kind: TokenKind::Colon,
                    line: start_line,
                    col: start_col,
                });
                i += 1;
                col += 1;
            }
            '.' => {
                tokens.push(Token {
                    kind: TokenKind::Dot,
                    line: start_line,
                    col: start_col,
                });
                i += 1;
                col += 1;
            }
            '"' => {
                i += 1;
                col += 1;
                let mut value = String::new();
                loop {
                    if i >= chars.len() {
                        return Err(CompileError::new(
                            start_line,
                            start_col,
                            "unterminated string literal",
                        ));
                    }
                    let c = chars[i];
                    if c == '\n' {
                        return Err(CompileError::new(
                            start_line,
                            start_col,
                            "unterminated string literal",
                        ));
                    }
                    if c == '"' {
                        i += 1;
                        col += 1;
                        break;
                    }
                    if c == '\\' {
                        if i + 1 >= chars.len() {
                            return Err(CompileError::new(
                                start_line,
                                start_col,
                                "unterminated string literal",
                            ));
                        }
                        let escaped = chars[i + 1];
                        match escaped {
                            '"' => value.push('"'),
                            '\\' => value.push('\\'),
                            'n' => value.push('\n'),
                            't' => value.push('\t'),
                            'r' => value.push('\r'),
                            other => {
                                return Err(CompileError::new(
                                    line,
                                    col,
                                    format!("unknown escape sequence '\\{}'", other),
                                ));
                            }
                        }
                        i += 2;
                        col += 2;
                    } else {
                        value.push(c);
                        i += 1;
                        col += 1;
                    }
                }
                tokens.push(Token {
                    kind: TokenKind::Str(value),
                    line: start_line,
                    col: start_col,
                });
            }
            c if c.is_ascii_digit() => {
                let mut num_str = String::new();
                while i < chars.len() && chars[i].is_ascii_digit() {
                    num_str.push(chars[i]);
                    i += 1;
                    col += 1;
                }
                // A float literal requires at least one digit both before and
                // after the decimal point. Otherwise the '.' is a field access.
                if i + 1 < chars.len() && chars[i] == '.' && chars[i + 1].is_ascii_digit() {
                    num_str.push('.');
                    i += 1;
                    col += 1;
                    while i < chars.len() && chars[i].is_ascii_digit() {
                        num_str.push(chars[i]);
                        i += 1;
                        col += 1;
                    }
                    let val = num_str.parse::<f64>().map_err(|_| {
                        CompileError::new(
                            start_line,
                            start_col,
                            format!("invalid float literal: {}", num_str),
                        )
                    })?;
                    tokens.push(Token {
                        kind: TokenKind::Float(val.to_bits()),
                        line: start_line,
                        col: start_col,
                    });
                } else {
                    let val = num_str.parse::<i64>().map_err(|_| {
                        CompileError::new(
                            start_line,
                            start_col,
                            format!("integer literal out of range: {}", num_str),
                        )
                    })?;
                    tokens.push(Token {
                        kind: TokenKind::Int(val),
                        line: start_line,
                        col: start_col,
                    });
                }
            }
            c if c.is_ascii_alphabetic() || c == '_' => {
                let mut ident = String::new();
                while i < chars.len() && (chars[i].is_ascii_alphanumeric() || chars[i] == '_') {
                    ident.push(chars[i]);
                    i += 1;
                    col += 1;
                }
                let kind = match ident.as_str() {
                    "int" => TokenKind::KwInt,
                    "float" => TokenKind::KwFloat,
                    "str" => TokenKind::KwStr,
                    "bool" => TokenKind::KwBool,
                    "true" => TokenKind::KwTrue,
                    "false" => TokenKind::KwFalse,
                    "if" => TokenKind::KwIf,
                    "else" => TokenKind::KwElse,
                    "while" => TokenKind::KwWhile,
                    "return" => TokenKind::KwReturn,
                    "and" => TokenKind::KwAnd,
                    "or" => TokenKind::KwOr,
                    "not" => TokenKind::KwNot,
                    "print" => TokenKind::KwPrint,
                    "len" => TokenKind::KwLen,
                    "contains" => TokenKind::KwContains,
                    "to_str" => TokenKind::KwToStr,
                    "for" => TokenKind::KwFor,
                    "in" => TokenKind::KwIn,
                    "break" => TokenKind::KwBreak,
                    "continue" => TokenKind::KwContinue,
                    "map" => TokenKind::KwMap,
                    "push" => TokenKind::KwPush,
                    "pop" => TokenKind::KwPop,
                    "has" => TokenKind::KwHas,
                    "keys" => TokenKind::KwKeys,
                    "split" => TokenKind::KwSplit,
                    "range" => TokenKind::KwRange,
                    "args" => TokenKind::KwArgs,
                    "env" => TokenKind::KwEnv,
                    "exit" => TokenKind::KwExit,
                    "read_file" => TokenKind::KwReadFile,
                    "write_file" => TokenKind::KwWriteFile,
                    "file_exists" => TokenKind::KwFileExists,
                    "read_lines" => TokenKind::KwReadLines,
                    "read_stdin" => TokenKind::KwReadStdin,
                    "eprint" => TokenKind::KwEprint,
                    "exec" => TokenKind::KwExec,
                    "exec_code" => TokenKind::KwExecCode,
                    "trim" => TokenKind::KwTrim,
                    "starts_with" => TokenKind::KwStartsWith,
                    "ends_with" => TokenKind::KwEndsWith,
                    "replace" => TokenKind::KwReplace,
                    "to_int" => TokenKind::KwToInt,
                    "pack" => TokenKind::KwPack,
                    "use" => TokenKind::KwUse,
                    "json_get" => TokenKind::KwJsonGet,
                    "json_has" => TokenKind::KwJsonHas,
                    "json_array" => TokenKind::KwJsonArray,
                    "json_encode_map" => TokenKind::KwJsonEncodeMap,
                    "char_at" => TokenKind::KwCharAt,
                    "substr" => TokenKind::KwSubstr,
                    "extern" => TokenKind::KwExtern,
                    "ptr" => TokenKind::KwPtr,
                    "null" => TokenKind::KwNull,
                    "fn_ptr" => TokenKind::KwFnPtr,
                    "to_float" => TokenKind::KwToFloat,
                    "free_list" => TokenKind::KwFreeList,
                    "free_map" => TokenKind::KwFreeMap,
                    "free_pack" => TokenKind::KwFreePack,
                    "load_i32" => TokenKind::KwLoadI32,
                    "load_i64" => TokenKind::KwLoadI64,
                    "load_ptr" => TokenKind::KwLoadPtr,
                    "load_u8" => TokenKind::KwLoadU8,
                    "load_f64" => TokenKind::KwLoadF64,
                    "store_i32" => TokenKind::KwStoreI32,
                    "store_i64" => TokenKind::KwStoreI64,
                    "store_ptr" => TokenKind::KwStorePtr,
                    "store_u8" => TokenKind::KwStoreU8,
                    "store_f64" => TokenKind::KwStoreF64,
                    "ptr_add" => TokenKind::KwPtrAdd,
                    "to_ptr" => TokenKind::KwToPtr,
                    _ => TokenKind::Ident(ident),
                };
                tokens.push(Token {
                    kind,
                    line: start_line,
                    col: start_col,
                });
            }
            other => {
                return Err(CompileError::new(
                    start_line,
                    start_col,
                    format!("unexpected character '{}'", other),
                ));
            }
        }
    }

    tokens.push(Token {
        kind: TokenKind::Eof,
        line,
        col,
    });
    Ok(tokens)
}
