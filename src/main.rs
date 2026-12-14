mod ast;
mod cgen;
mod codegen;
mod lexer;
mod parser;
mod sema;

use std::collections::HashSet;
use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{self, Command};
use std::time::{SystemTime, UNIX_EPOCH};

#[derive(Clone, Copy, PartialEq, Eq)]
enum Backend {
    /// M14 以降の既定: C を生成して `gcc -O3` でビルドする。
    C,
    /// M13 までのアセンブリ方式（`gcc -O2`）。
    Asm,
}

struct CliArgs {
    input: PathBuf,
    output: PathBuf,
    emit_asm: bool,
    emit_c: bool,
    backend: Backend,
    link_libs: Vec<String>,
    c_files: Vec<PathBuf>,
    pkg_configs: Vec<String>,
}

struct TempFileGuard(PathBuf);

impl Drop for TempFileGuard {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.0);
    }
}

fn parse_args<I: IntoIterator<Item = String>>(args: I) -> Result<CliArgs, String> {
    let mut iter = args.into_iter();
    let _program = iter.next();

    let mut input: Option<PathBuf> = None;
    let mut output: Option<PathBuf> = None;
    let mut emit_asm = false;
    let mut emit_c = false;
    let mut backend = Backend::C;
    let mut link_libs: Vec<String> = Vec::new();
    let mut c_files: Vec<PathBuf> = Vec::new();
    let mut pkg_configs: Vec<String> = Vec::new();

    while let Some(arg) = iter.next() {
        match arg.as_str() {
            "-o" => {
                let Some(path) = iter.next() else {
                    return Err("missing output path after '-o'".to_string());
                };
                if path.starts_with('-') {
                    return Err(format!("invalid output path '{}'", path));
                }
                output = Some(PathBuf::from(path));
            }
            "-l" => {
                let Some(lib) = iter.next() else {
                    return Err("missing library name after '-l'".to_string());
                };
                if lib.starts_with('-') || lib.is_empty() {
                    return Err(format!("invalid library name '{}'", lib));
                }
                link_libs.push(lib);
            }
            "--c-file" => {
                let Some(path) = iter.next() else {
                    return Err("missing path after '--c-file'".to_string());
                };
                if path.starts_with('-') || path.is_empty() {
                    return Err(format!("invalid C source path '{}'", path));
                }
                c_files.push(PathBuf::from(path));
            }
            "--pkg-config" => {
                let Some(pkg) = iter.next() else {
                    return Err("missing package name after '--pkg-config'".to_string());
                };
                if pkg.starts_with('-') || pkg.is_empty() {
                    return Err(format!("invalid package name '{}'", pkg));
                }
                pkg_configs.push(pkg);
            }
            "--emit-asm" => {
                emit_asm = true;
            }
            "--emit-c" => {
                emit_c = true;
            }
            "-O0" => {
                backend = Backend::Asm;
            }
            "-O2" => {
                backend = Backend::C;
            }
            other if other.starts_with('-') => {
                return Err(format!("unknown option '{}'", other));
            }
            path => {
                if input.is_some() {
                    return Err(format!("unexpected extra input file '{}'", path));
                }
                input = Some(PathBuf::from(path));
            }
        }
    }

    if emit_asm && emit_c {
        return Err("'--emit-asm' and '--emit-c' cannot be used together".to_string());
    }

    let Some(input) = input else {
        return Err(
            "usage: kaze <input.kz> [-o <output>] [-O0|-O2] [--emit-asm|--emit-c] [-l <lib>] [--c-file <path.c>] [--pkg-config <pkg>]"
                .to_string(),
        );
    };

    Ok(CliArgs {
        input,
        output: output.unwrap_or_else(|| PathBuf::from("a.out")),
        emit_asm,
        emit_c,
        backend,
        link_libs,
        c_files,
        pkg_configs,
    })
}

fn read_error(
    path: &Path,
    origin: Option<(&Path, ast::Span)>,
    error: &std::io::Error,
) -> String {
    match origin {
        Some((file, span)) => format!(
            "{}:{}:{}: cannot read used file '{}': {}",
            file.display(),
            span.line,
            span.col,
            path.display(),
            error
        ),
        None => format!("kaze: {}: {}", path.display(), error),
    }
}

fn load_program(
    path: &Path,
    visited: &mut HashSet<PathBuf>,
    program: &mut ast::Program,
    files: &mut Vec<PathBuf>,
    origin: Option<(&Path, ast::Span)>,
) -> Result<(), String> {
    let canonical = fs::canonicalize(path).map_err(|e| read_error(path, origin, &e))?;
    if !visited.insert(canonical.clone()) {
        return Ok(());
    }

    let src = fs::read_to_string(&canonical)
        .map_err(|e| read_error(&canonical, origin, &e))?;
    let tokens = lexer::tokenize(&src).map_err(|e| {
        format!(
            "{}:{}:{}: {}",
            canonical.display(),
            e.line,
            e.col,
            e.message
        )
    })?;
    let mut parsed = parser::parse(&tokens).map_err(|e| {
        format!(
            "{}:{}:{}: {}",
            canonical.display(),
            e.line,
            e.col,
            e.message
        )
    })?;

    let file_id = files.len();
    files.push(canonical.clone());
    for function in &mut parsed.functions {
        function.file = file_id;
    }
    for extern_fn in &mut parsed.externs {
        extern_fn.file = file_id;
    }
    for pack in &mut parsed.packs {
        pack.file = file_id;
    }
    for global in &mut parsed.globals {
        global.file = file_id;
    }

    let base = canonical.parent().unwrap_or_else(|| Path::new("."));
    for use_decl in &parsed.uses {
        let target = base.join(&use_decl.path);
        load_program(
            &target,
            visited,
            program,
            files,
            Some((&canonical, use_decl.span)),
        )?;
    }

    program.packs.extend(parsed.packs);
    program.functions.extend(parsed.functions);
    program.externs.extend(parsed.externs);
    program.globals.extend(parsed.globals);
    Ok(())
}

fn compile_program(input_path: &Path) -> Result<ast::Program, String> {
    let mut program = ast::Program {
        functions: Vec::new(),
        externs: Vec::new(),
        packs: Vec::new(),
        uses: Vec::new(),
        globals: Vec::new(),
    };
    let mut visited = HashSet::new();
    let mut files: Vec<PathBuf> = Vec::new();
    load_program(input_path, &mut visited, &mut program, &mut files, None)?;

    if let Err(e) = sema::analyze(&program) {
        let path = files.get(e.file).map(PathBuf::as_path).unwrap_or(input_path);
        return Err(format!(
            "{}:{}:{}: {}",
            path.display(),
            e.line,
            e.col,
            e.message
        ));
    }

    Ok(program)
}

const RUNTIME_C: &str = include_str!("runtime.c");

fn make_temp_path(suffix: &str) -> PathBuf {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    env::temp_dir().join(format!(
        "kaze_{}_{}.{}",
        process::id(),
        nanos,
        suffix
    ))
}

fn write_temp_runtime() -> Result<(PathBuf, TempFileGuard), String> {
    let runtime_path = make_temp_path("runtime.c");
    fs::write(&runtime_path, RUNTIME_C)
        .map_err(|e| format!("kaze: failed to write temporary runtime: {}", e))?;
    Ok((runtime_path.clone(), TempFileGuard(runtime_path)))
}

fn pkg_config_flags(packages: &[String]) -> Result<Vec<String>, String> {
    let mut flags = Vec::new();
    for pkg in packages {
        let output = Command::new("pkg-config")
            .arg("--cflags")
            .arg("--libs")
            .arg(pkg)
            .output()
            .map_err(|e| format!("kaze: failed to run pkg-config for '{}': {}", pkg, e))?;
        if !output.status.success() {
            let stderr = String::from_utf8_lossy(&output.stderr);
            return Err(format!(
                "kaze: pkg-config failed for '{}': {}",
                pkg,
                stderr.trim()
            ));
        }
        let stdout = String::from_utf8_lossy(&output.stdout);
        flags.extend(stdout.split_whitespace().map(str::to_string));
    }
    Ok(flags)
}

fn run_gcc(mut command: Command) -> Result<(), String> {
    let output = command
        .output()
        .map_err(|e| format!("kaze: failed to run gcc: {}", e))?;
    if output.status.success() {
        return Ok(());
    }
    let stderr = String::from_utf8_lossy(&output.stderr);
    let stdout = String::from_utf8_lossy(&output.stdout);
    let detail = if !stderr.trim().is_empty() {
        stderr.trim_end().to_string()
    } else if !stdout.trim().is_empty() {
        stdout.trim_end().to_string()
    } else {
        format!("status {}", output.status)
    };
    Err(format!("kaze: gcc failed: {}", detail))
}

fn link_assembly(
    cli: &CliArgs,
    asm: &str,
    pkg_flags: &[String],
) -> Result<(), String> {
    let tmp_path = make_temp_path("s");
    let _asm_guard = TempFileGuard(tmp_path.clone());
    fs::write(&tmp_path, asm)
        .map_err(|e| format!("kaze: failed to write temporary assembly: {}", e))?;
    let (runtime_path, _runtime_guard) = write_temp_runtime()?;

    let mut command = Command::new("gcc");
    command.arg("-O2").arg(&tmp_path).arg(&runtime_path);
    for c_file in &cli.c_files {
        command.arg(c_file);
    }
    for flag in pkg_flags {
        command.arg(flag);
    }
    for lib in &cli.link_libs {
        command.arg(format!("-l{}", lib));
    }
    command.arg("-o").arg(&cli.output);
    run_gcc(command)
}

fn link_c(cli: &CliArgs, source: &str, pkg_flags: &[String]) -> Result<(), String> {
    let tmp_path = make_temp_path("c");
    let _c_guard = TempFileGuard(tmp_path.clone());
    fs::write(&tmp_path, source)
        .map_err(|e| format!("kaze: failed to write temporary C: {}", e))?;
    let (runtime_path, _runtime_guard) = write_temp_runtime()?;

    let mut command = Command::new("gcc");
    command
        .arg("-std=gnu11")
        .arg("-O3")
        .arg("-fwrapv")
        .arg("-fno-strict-aliasing")
        .arg("-ffp-contract=off")
        .arg("-flto")
        .arg(&tmp_path)
        .arg(&runtime_path);
    for c_file in &cli.c_files {
        command.arg(c_file);
    }
    for flag in pkg_flags {
        command.arg(flag);
    }
    for lib in &cli.link_libs {
        command.arg(format!("-l{}", lib));
    }
    command.arg("-o").arg(&cli.output);
    run_gcc(command)
}

fn run() -> Result<(), String> {
    let cli = parse_args(env::args()).map_err(|e| format!("kaze: {}", e))?;
    let program = compile_program(&cli.input)?;

    if cli.emit_asm {
        print!("{}", codegen::generate(&program));
        return Ok(());
    }

    if cli.emit_c {
        print!("{}", cgen::generate(&program));
        return Ok(());
    }

    match cli.backend {
        Backend::Asm => {
            let asm = codegen::generate(&program);
            let pkg_flags = pkg_config_flags(&cli.pkg_configs)?;
            link_assembly(&cli, &asm, &pkg_flags)
        }
        Backend::C => {
            let source = cgen::generate(&program);
            let pkg_flags = pkg_config_flags(&cli.pkg_configs)?;
            link_c(&cli, &source, &pkg_flags)
        }
    }
}

fn main() {
    if let Err(err) = run() {
        eprintln!("{}", err);
        process::exit(1);
    }
}
