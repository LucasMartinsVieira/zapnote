use std::{
    env, fs,
    path::{Path, PathBuf},
};

use clap::{Arg, ArgAction, Command};
use clap_complete::{
    generate_to,
    shells::{Bash, Fish, Zsh},
};

fn main() {
    let out_dir = completions_dir();
    fs::create_dir_all(&out_dir).expect("failed to create completion output directory");

    let mut bash = build_cli();
    generate_to(Bash, &mut bash, "zn", &out_dir).expect("failed to generate bash completion");

    let mut fish = build_cli();
    generate_to(Fish, &mut fish, "zn", &out_dir).expect("failed to generate fish completion");

    let mut zsh = build_cli();
    generate_to(Zsh, &mut zsh, "zn", &out_dir).expect("failed to generate zsh completion");

    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=src/cli.rs");
}

fn completions_dir() -> PathBuf {
    Path::new(&env::var("CARGO_MANIFEST_DIR").expect("missing CARGO_MANIFEST_DIR"))
        .join("target")
        .join("completions")
}

fn build_cli() -> Command {
    Command::new("zn")
        .about("Lightning-fast template-based note generator")
        .version(env!("CARGO_PKG_VERSION"))
        .arg(
            Arg::new("no_editor")
                .short('n')
                .long("no-editor")
                .global(true)
                .action(ArgAction::SetTrue)
                .help("Only create the note and not run the editor"),
        )
        .arg(
            Arg::new("config")
                .short('c')
                .long("config")
                .global(true)
                .value_name("PATH")
                .help("Path to a custom config file"),
        )
        .subcommand(
            Command::new("note")
                .alias("n")
                .about("Create a regular note")
                .arg(Arg::new("template").required(true))
                .arg(Arg::new("name").required(true).num_args(1..)),
        )
        .subcommand(
            Command::new("journal")
                .alias("j")
                .about("Create a journal note")
                .arg(Arg::new("name").required(true))
                .arg(Arg::new("date").long("date"))
                .arg(
                    Arg::new("offset")
                        .long("offset")
                        .num_args(1..=2)
                        .allow_hyphen_values(true),
                ),
        )
        .subcommand(
            Command::new("completion")
                .about("Generate shell completion scripts")
                .arg(Arg::new("shell").required(true)),
        )
        .subcommand(
            Command::new("list")
                .about("List metadata for templates and journals")
                .subcommand(
                    Command::new("templates")
                        .about("List available note templates")
                        .arg(Arg::new("json").long("json").action(ArgAction::SetTrue)),
                )
                .subcommand(
                    Command::new("journals")
                        .about("List configured journal definitions")
                        .arg(Arg::new("json").long("json").action(ArgAction::SetTrue)),
                ),
        )
}
