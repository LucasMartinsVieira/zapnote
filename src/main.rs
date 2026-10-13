use crate::cli::{
    init_config_path_env_from_args, parse_cli, print_completion_registration, ListTarget,
    SubCommand,
};
use crate::journal::*;
use crate::note::*;
use clap_complete::CompleteEnv;
use config::Config;
use std::{env, process};
use utils::casing::convert_case;
use utils::template::{journal_entries, note_template_entries};

mod cli;
mod config;
mod errors;
mod journal;
mod media;
mod note;
mod tui;
mod utils;

fn main() {
    let exit_code = match run() {
        Ok(()) => 0,
        Err(err) => {
            eprintln!("{err}");
            1
        }
    };

    process::exit(exit_code);
}

fn run() -> Result<(), Box<dyn std::error::Error>> {
    init_config_path_env_from_args();
    CompleteEnv::with_factory(cli::build_cli).complete();

    let cli = match parse_cli() {
        Ok(cli) => cli,
        Err(err) => err.exit(),
    };

    if let Some(config_path) = &cli.config {
        if !config_path.exists() {
            return Err(format!("config file not found: {}", config_path.display()).into());
        }
        env::set_var("ZAPNOTE_CONFIG_PATH", config_path);
    } else {
        Config::load();
    }

    if cli.no_editor {
        env::set_var("ZAPNOTE_NO_EDITOR", String::from("true"));
    } else {
        env::set_var("ZAPNOTE_NO_EDITOR", String::from("false"));
    }

    match &cli.subcommand {
        SubCommand::Note(args) => {
            let note_name = args.name.join(" ");
            let case_converted_title = convert_case(note_name);

            let path = handle_note_command(&args.template, case_converted_title)?;
            if cli.no_editor {
                println!("{path}");
            }
        }
        SubCommand::Journal(args) => {
            let offset = args.offset_value();
            let path = handle_journal_command(&args.name, args.date.as_deref(), offset.as_deref())?;
            if cli.no_editor {
                println!("{path}");
            }
        }
        SubCommand::Media(args) => {
            let query = args.query.join(" ");
            let path = media::create_media_note(args.media_type, &query)?;
            if cli.no_editor {
                println!("{path}");
            }
        }
        SubCommand::Browse(args) => {
            let root = match &args.root {
                Some(root) => root.clone(),
                None => std::path::PathBuf::from(utils::command_folder_path(config::Sub::Note)?),
            };
            tui::browse(&root)?;
        }
        SubCommand::Completion(args) => {
            print_completion_registration(args.shell)?;
        }
        SubCommand::List(args) => match &args.target {
            ListTarget::Templates(output) => {
                let templates = note_template_entries()?;
                if output.json {
                    println!("{}", serde_json::to_string_pretty(&templates)?);
                } else {
                    templates
                        .iter()
                        .for_each(|entry| println!("{}", entry.name));
                }
            }
            ListTarget::Journals(output) => {
                let journals = journal_entries()?;
                if output.json {
                    println!("{}", serde_json::to_string_pretty(&journals)?);
                } else {
                    journals.iter().for_each(|entry| println!("{}", entry.name));
                }
            }
        },
    }

    Ok(())
}
