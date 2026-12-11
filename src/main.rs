#![forbid(unsafe_code)]

use std::env;
use std::fs;
use std::path::PathBuf;
use std::process;

use simbox::Program;
use simbox::RunOptions;
use simbox::Step;

#[cfg(target_os = "linux")]
mod build_test;
#[cfg(unix)]
mod bundle;
mod capture;

fn help_text() -> String {
    format!(
        "simbox {}\n\
         Interpret a bounded arm64 instruction subset from a thin Mach-O executable\n\
         or a flat iOS Simulator .app bundle on Unix.\n\
         \n\
         Usage: simbox [OPTIONS] <FILE>\n\
         \x20      simbox capture [OPTIONS] --output <PNG> <APP>\n\
         \n\
         On Unix: simbox test [--list | [--max-steps N] [--env KEY=VALUE]...] <Suite.xctest>\n{}
         \n\
         Options:\n\
         \x20 -t, --trace          print each executed instruction\n\
         \x20     --list           list test methods without executing them (test only)\n\
         \x20     --env KEY=VALUE    supply a guest environment entry (test only)\n\
         \x20     --max-steps <N>  instruction budget (default {})\n\
         \x20 -h, --help           print this help\n\
         \n\
         Run simbox capture --help for legacy iOS window capture on Linux.\n",
        env!("CARGO_PKG_VERSION"),
        if cfg!(target_os = "linux") {
            "On Linux: simbox build-test <SOURCE.m> --output <New.xctest> [-DNAME[=VALUE] ...]\n\
             On Linux: simbox test --app <MACHO> --profile WxH@S <Suite.xctest>\n\
             On Linux: simbox render --profile WxH@S --output <NEW-DIR> [--tap X,Y ...] <MACHO>\n"
        } else {
            ""
        },
        RunOptions::DEFAULT_MAX_STEPS,
    )
}

struct Cli {
    #[cfg(target_os = "linux")]
    application: Option<(PathBuf, capture::render::Profile)>,
    #[cfg(unix)]
    list: bool,
    #[cfg(unix)]
    env: simbox::xctest::Environment,
    path: PathBuf,
    trace: bool,
    max_steps: u64,
}

fn main() {
    let mut args = env::args_os().skip(1).peekable();
    if args.next_if(|arg| arg == "capture").is_some() {
        process::exit(capture::main(args));
    }
    #[cfg(target_os = "linux")]
    if args.next_if(|arg| arg == "render").is_some() {
        process::exit(capture::render::main(args));
    }
    #[cfg(target_os = "linux")]
    if args.next_if(|arg| arg == "build-test").is_some() {
        process::exit(build_test::main(args));
    }
    let test = cfg!(unix) && args.next_if(|arg| arg == "test").is_some();
    match parse_args(args, test) {
        #[cfg(unix)]
        Ok(Some(cli)) if test => match run_tests(cli) {
            Ok(status) => process::exit(i32::from(status)),
            Err(message) => {
                eprintln!("UNSUPPORTED bundle: {}", message.escape_debug());
                process::exit(2);
            }
        },
        Ok(Some(cli)) => {
            if let Err(message) = run(cli) {
                eprintln!("simbox: {message}");
                process::exit(1);
            }
        }
        Ok(None) => {}
        Err(message) => {
            eprintln!("simbox: {message}\n\n{}", help_text());
            process::exit(2);
        }
    }
}

fn parse_args(
    mut args: impl Iterator<Item = std::ffi::OsString>,
    test: bool,
) -> Result<Option<Cli>, String> {
    #[cfg(unix)]
    let mut env = simbox::xctest::Environment::default();
    #[cfg(target_os = "linux")]
    let (mut app, mut profile) = (None, None);
    let mut list = false;
    let mut trace = false;
    let mut max_steps = None;
    let mut path = None;

    while let Some(arg) = args.next() {
        #[cfg(target_os = "linux")]
        if test && arg == "--app" {
            let value = args.next().ok_or("--app requires an executable")?;
            if app.replace(PathBuf::from(value)).is_some() {
                return Err("repeated --app".into());
            }
            continue;
        }
        #[cfg(target_os = "linux")]
        if test && arg == "--profile" {
            let value = args.next().ok_or("--profile requires WxH@S")?;
            if profile
                .replace(capture::render::Profile::parse(&value)?)
                .is_some()
            {
                return Err("repeated --profile".into());
            }
            continue;
        }
        #[cfg(unix)]
        if test && arg == "--env" {
            let entry = args.next().ok_or("--env requires KEY=VALUE")?;
            let (key, value) = entry
                .to_str()
                .and_then(|s| s.split_once('='))
                .ok_or("--env requires KEY=VALUE")?;
            env.insert(key, value)?;
            continue;
        }
        if test && arg == "--list" {
            list = true;
        } else if arg == "--trace" || arg == "-t" {
            trace = true;
        } else if arg == "--help" || arg == "-h" {
            print!("{}", help_text());
            return Ok(None);
        } else if arg == "--max-steps" {
            let value = args
                .next()
                .ok_or_else(|| "--max-steps requires a value".to_string())?;
            let text = value
                .to_str()
                .ok_or_else(|| "--max-steps must be valid UTF-8".to_string())?;
            let steps = text
                .parse::<u64>()
                .map_err(|_| format!("invalid --max-steps value `{text}`"))?;
            if steps == 0 {
                return Err("--max-steps must be greater than zero".to_string());
            }
            max_steps = Some(steps);
        } else if let Some(text) = arg.to_str() {
            if text.starts_with('-') && text != "-" {
                return Err(format!("unknown option `{text}`"));
            }
            if path.is_some() {
                return Err("more than one input file supplied".to_string());
            }
            path = Some(PathBuf::from(arg));
        } else {
            if path.is_some() {
                return Err("more than one input file supplied".to_string());
            }
            path = Some(PathBuf::from(arg));
        }
    }

    let path = path.ok_or_else(|| "missing input path".to_string())?;
    if list && (trace || max_steps.is_some()) {
        return Err("--list cannot be combined with execution options".into());
    }
    #[cfg(unix)]
    if list && !env.is_empty() {
        return Err("--list cannot be combined with execution options".into());
    }
    Ok(Some(Cli {
        #[cfg(target_os = "linux")]
        application: match (app, profile) {
            (None, None) => None,
            (Some(_), Some(_)) if list => {
                return Err("--list cannot be combined with execution options".into())
            }
            (Some(path), Some(profile)) => Some((path, profile)),
            _ => return Err("--app and --profile must be supplied together".into()),
        },
        #[cfg(unix)]
        env,
        #[cfg(unix)]
        list,
        path,
        trace,
        max_steps: max_steps.unwrap_or(RunOptions::DEFAULT_MAX_STEPS),
    }))
}

fn run(cli: Cli) -> Result<(), String> {
    let (bytes, require_simulator) = match cli.path.as_path() {
        #[cfg(unix)]
        path if path.extension().is_some_and(|ext| ext == "app") && path.is_dir() => {
            (bundle::read(path, false)?, true)
        }
        path => (
            fs::read(path).map_err(|error| format!("cannot read `{}`: {error}", path.display()))?,
            false,
        ),
    };
    let load_error = |error| format!("cannot load `{}`: {error}", cli.path.display());
    let program = Program::load(&bytes).map_err(|error| load_error(error.to_string()))?;
    if require_simulator {
        program
            .require_ios_simulator()
            .map_err(|error| load_error(error.to_string()))?;
    }

    let location = match program.section_name() {
        Some(section) => format!("{},{}", program.segment_name(), section),
        None => program.segment_name().to_string(),
    };
    println!(
        "entry 0x{:x} in {} (text ends 0x{:x})",
        program.entry_offset(),
        location,
        program.text_end()
    );

    let options = RunOptions {
        max_steps: cli.max_steps,
    };
    let execution = if cli.trace {
        program.execute_with(options, |step: Step| {
            println!("  0x{:x}  {}", step.offset, step.instruction);
        })
    } else {
        program.execute_with(options, |_| {})
    }
    .map_err(|error| error.to_string())?;

    println!(
        "{} steps; x0 = {} (0x{:x})",
        execution.steps, execution.return_value, execution.return_value
    );
    Ok(())
}

#[cfg(unix)]
fn run_tests(cli: Cli) -> Result<u8, String> {
    if cli.trace {
        return Err("instruction tracing is unavailable for test bundles".into());
    }
    if !cli.path.extension().is_some_and(|ext| ext == "xctest") {
        return Err("expected an .xctest directory".into());
    }
    let image = bundle::read(&cli.path, true)?;
    if cli.list {
        simbox::xctest::list(&image, &mut std::io::stdout().lock())?;
        return Ok(0);
    }
    #[cfg(target_os = "linux")]
    if let Some((path, profile)) = cli.application {
        let app = capture::ui::NativeApp::new(&path, profile).map_err(|e| e.to_string())?;
        return simbox::xctest::run_suite(
            &image,
            cli.max_steps,
            &cli.env,
            Some(&app),
            &mut std::io::stdout().lock(),
        );
    }
    simbox::xctest::run_with_env(
        &image,
        cli.max_steps,
        &cli.env,
        &mut std::io::stdout().lock(),
    )
}
