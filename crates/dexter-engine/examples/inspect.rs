//! Inspect the document tree of any local HTML file.
//!
//! ```text
//! cargo run --offline --locked -p dexter-engine --example inspect -- [OPTIONS] <FILE|->
//! ```
//!
//! Options:
//!
//! * `--ids`                  show node ids (`#n`) in the tree
//! * `--html`                 also print the document re-serialized as HTML
//! * `--text`                 also print the visible text
//! * `--styles`               also print each `<style>` text
//! * `--scripts`              also print each (inert) `<script>` text
//! * `--no-tree`              do not print the tree
//! * `--max-depth N`          nesting limit (default 512)
//! * `--max-nodes N`          node limit (default 500000)
//! * `--max-attributes N`     attributes kept per tag (default 256)
//! * `--max-input-bytes N`    input size limit (default 16777216)
//! * `--max-diagnostics N`    diagnostics stored (default 1000)
//!
//! `--` ends the options, so a following argument that starts with `--` is
//! a file name. `-` reads standard input. Exit status: 0 parsed (diagnostics may exist),
//! 1 input refused by a limit, 2 usage or I/O error.

use std::io::Read;
use std::path::PathBuf;
use std::process::ExitCode;

use dexter_engine::{DumpOptions, LoadError, ParseOptions, escape_debug};

const USAGE: &str = "usage: inspect [--ids] [--html] [--text] [--styles] [--scripts] [--no-tree]\n\
\x20              [--max-depth N] [--max-nodes N] [--max-attributes N]\n\
\x20              [--max-input-bytes N] [--max-diagnostics N] [--] <FILE|->";

fn usage() -> ExitCode {
    eprintln!("{USAGE}");
    ExitCode::from(2)
}

/// Parsed command line.
#[derive(Debug, PartialEq, Eq)]
struct Config {
    opts: ParseOptions,
    ids: bool,
    html: bool,
    text: bool,
    styles: bool,
    scripts: bool,
    tree: bool,
    input: String,
}

/// Why the command line did not produce a [`Config`].
#[derive(Debug, PartialEq, Eq)]
enum ArgsError {
    /// `-h` / `--help`: print usage, exit 0.
    Help,
    /// Bad command line; the message (if any) goes to standard error.
    Usage(Option<String>),
}

fn parse_args(args: impl IntoIterator<Item = String>) -> Result<Config, ArgsError> {
    let mut cfg = Config {
        opts: ParseOptions::default(),
        ids: false,
        html: false,
        text: false,
        styles: false,
        scripts: false,
        tree: true,
        input: String::new(),
    };
    let mut input: Option<String> = None;
    let mut options_done = false;
    let mut args = args.into_iter();
    while let Some(a) = args.next() {
        // As before, only `--name` and `-h` are options; `-` is standard
        // input and anything else is the file.
        if options_done || (!a.starts_with("--") && a != "-h") {
            if input.replace(a).is_some() {
                return Err(ArgsError::Usage(Some(
                    "only one input file is accepted".into(),
                )));
            }
            continue;
        }
        let mut number = |name: &str| -> Result<usize, ArgsError> {
            let v = args
                .next()
                .ok_or_else(|| ArgsError::Usage(Some(format!("{name} expects a value"))))?;
            v.parse::<usize>().map_err(|_| {
                ArgsError::Usage(Some(format!(
                    "{name} expects a non-negative integer, got {v:?}"
                )))
            })
        };
        match a.as_str() {
            "--" => options_done = true,
            "--ids" => cfg.ids = true,
            "--html" => cfg.html = true,
            "--text" => cfg.text = true,
            "--styles" => cfg.styles = true,
            "--scripts" => cfg.scripts = true,
            "--no-tree" => cfg.tree = false,
            "--max-depth" => cfg.opts.limits.max_depth = number("--max-depth")?,
            "--max-nodes" => cfg.opts.limits.max_nodes = number("--max-nodes")?,
            "--max-attributes" => cfg.opts.limits.max_attributes = number("--max-attributes")?,
            "--max-input-bytes" => {
                cfg.opts.limits.max_input_bytes = number("--max-input-bytes")?;
            }
            "--max-diagnostics" => {
                cfg.opts.limits.max_diagnostics = number("--max-diagnostics")?;
            }
            "-h" | "--help" => return Err(ArgsError::Help),
            s => return Err(ArgsError::Usage(Some(format!("unknown option {s}")))),
        }
    }
    cfg.input = input.ok_or(ArgsError::Usage(None))?;
    Ok(cfg)
}

fn main() -> ExitCode {
    let cfg = match parse_args(std::env::args().skip(1)) {
        Ok(c) => c,
        Err(ArgsError::Help) => {
            println!("{USAGE}");
            return ExitCode::SUCCESS;
        }
        Err(ArgsError::Usage(msg)) => {
            if let Some(m) = msg {
                eprintln!("{m}");
            }
            return usage();
        }
    };
    let Config {
        opts,
        ids,
        html,
        text,
        styles,
        scripts,
        tree,
        input,
    } = cfg;

    let result = if input == "-" {
        let mut buf = Vec::new();
        let cap = (opts.limits.max_input_bytes as u64).saturating_add(1);
        if let Err(e) = std::io::stdin().take(cap).read_to_end(&mut buf) {
            eprintln!("io-error: {e}");
            return ExitCode::from(2);
        }
        dexter_engine::parse_bytes(&buf, &opts).map_err(LoadError::Parse)
    } else {
        dexter_engine::parse_file(&PathBuf::from(&input), &opts)
    };

    let doc = match result {
        Ok(d) => d,
        Err(LoadError::Io(e)) => {
            eprintln!("io-error: {input}: {e}");
            return ExitCode::from(2);
        }
        Err(LoadError::Parse(e)) => {
            println!("status: refused");
            println!("error: {e}");
            return ExitCode::from(1);
        }
    };

    let l = doc.limits();
    println!("dexter-engine {} inspect", dexter_engine::VERSION);
    println!("input: {input} ({} bytes)", doc.input_bytes());
    println!("status: parsed");
    println!(
        "mode: {}{}",
        doc.mode().label(),
        match doc.doctype() {
            Some(d) => format!(" (doctype \"{}\")", escape_debug(&d.name)),
            None => " (no doctype)".to_string(),
        }
    );
    println!(
        "limits: max_depth={} max_nodes={} max_attributes={} max_input_bytes={} max_diagnostics={}",
        l.max_depth, l.max_nodes, l.max_attributes, l.max_input_bytes, l.max_diagnostics
    );
    println!(
        "nodes: {}  tree_depth: {}  max_open_depth: {}  node_limit_reached: {}  depth_limit_reached: {}",
        doc.node_count(),
        doc.tree_depth(),
        doc.max_open_depth(),
        doc.node_limit_reached(),
        doc.depth_limit_reached()
    );
    println!(
        "diagnostics: {} (stored {})",
        doc.diagnostic_total(),
        doc.diagnostics().len()
    );
    for d in doc.diagnostics() {
        println!("  {d}");
    }
    if tree {
        println!("tree:");
        print!("{}", doc.debug_dump_with(&DumpOptions { node_ids: ids }));
    }
    if text {
        let body = doc.body().unwrap_or(doc.root());
        println!(
            "visible-text: \"{}\"",
            escape_debug(&doc.visible_text(body))
        );
    }
    if styles {
        for (id, css) in doc.style_sheets() {
            println!("style {id}: \"{}\"", escape_debug(&css));
        }
    }
    if scripts {
        for (id, js) in doc.scripts() {
            println!("script {id} (inert): \"{}\"", escape_debug(&js));
        }
    }
    if html {
        println!("html:");
        println!("{}", doc.to_html());
    }
    ExitCode::SUCCESS
}

#[cfg(test)]
mod tests {
    use super::{ArgsError, parse_args};

    fn args(list: &[&str]) -> Vec<String> {
        list.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn hq_a001_07_double_dash_ends_options() {
        let c = parse_args(args(&["--", "--dash.html"])).expect("valid");
        assert_eq!(c.input, "--dash.html");
        let c = parse_args(args(&["--text", "--", "--text"])).expect("valid");
        assert!(c.text);
        assert_eq!(c.input, "--text");
        let c = parse_args(args(&["--", "-"])).expect("valid");
        assert_eq!(c.input, "-");
    }

    #[test]
    fn options_values_and_errors() {
        let c = parse_args(args(&["--max-depth", "7", "--no-tree", "page.html"])).expect("valid");
        assert_eq!(c.opts.limits.max_depth, 7);
        assert!(!c.tree);
        assert_eq!(c.input, "page.html");
        assert_eq!(parse_args(args(&["-"])).expect("stdin").input, "-");
        assert_eq!(parse_args(args(&["--help"])), Err(ArgsError::Help));
        assert!(matches!(parse_args(args(&[])), Err(ArgsError::Usage(None))));
        assert!(matches!(
            parse_args(args(&["--bogus", "x"])),
            Err(ArgsError::Usage(Some(_)))
        ));
        assert!(matches!(
            parse_args(args(&["--max-depth", "abc", "x"])),
            Err(ArgsError::Usage(Some(_)))
        ));
        assert!(matches!(
            parse_args(args(&["--max-depth"])),
            Err(ArgsError::Usage(Some(_)))
        ));
        assert!(matches!(
            parse_args(args(&["a", "b"])),
            Err(ArgsError::Usage(Some(_)))
        ));
        assert!(matches!(
            parse_args(args(&["--", "a", "b"])),
            Err(ArgsError::Usage(Some(_)))
        ));
    }
}
