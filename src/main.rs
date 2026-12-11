#![forbid(unsafe_code)]

use std::env;
use std::fs;
use std::path::PathBuf;
use std::process;

use simbox::Program;
use simbox::RunOptions;
use simbox::Step;

fn help_text() -> String {
    format!(
        "simbox {}\n\
         Interpret a bounded arm64 instruction subset from a thin Mach-O executable.\n\
         \n\
         Usage: simbox [OPTIONS] <FILE>\n\
         \n\
         Options:\n\
         \x20 -t, --trace          print each executed instruction\n\
         \x20     --max-steps <N>  instruction budget (default {})\n\
         \x20 -h, --help           print this help\n",
        env!("CARGO_PKG_VERSION"),
        RunOptions::DEFAULT_MAX_STEPS,
    )
}

struct Cli {
    path: PathBuf,
    trace: bool,
    max_steps: u64,
}

fn main() {
    match parse_args() {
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

fn parse_args() -> Result<Option<Cli>, String> {
    let mut args = env::args_os().skip(1);
    let mut trace = false;
    let mut max_steps = RunOptions::DEFAULT_MAX_STEPS;
    let mut path = None;

    while let Some(arg) = args.next() {
        if arg == "--trace" || arg == "-t" {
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
            max_steps = text
                .parse::<u64>()
                .map_err(|_| format!("invalid --max-steps value `{text}`"))?;
            if max_steps == 0 {
                return Err("--max-steps must be greater than zero".to_string());
            }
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

    let path = path.ok_or_else(|| "missing Mach-O file argument".to_string())?;
    Ok(Some(Cli {
        path,
        trace,
        max_steps,
    }))
}

fn run(cli: Cli) -> Result<(), String> {
    let bytes = fs::read(&cli.path)
        .map_err(|error| format!("cannot read `{}`: {error}", cli.path.display()))?;
    let program = Program::load(&bytes)
        .map_err(|error| format!("cannot load `{}`: {error}", cli.path.display()))?;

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

    let trace = cli.trace;
    let execution = program
        .execute_with(
            RunOptions {
                max_steps: cli.max_steps,
            },
            |step: Step| {
                if trace {
                    println!("  0x{:x}  {}", step.offset, step.instruction);
                }
            },
        )
        .map_err(|error| error.to_string())?;

    println!(
        "{} steps; x0 = {} (0x{:x})",
        execution.steps, execution.return_value, execution.return_value
    );
    Ok(())
}
