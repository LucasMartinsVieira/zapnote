use crate::errors::config::ConfigError;
use directories::ProjectDirs;
use serde::{Deserialize, Serialize};
use std::{
    env,
    fs::{self, File},
    io::{self, Write},
    path::PathBuf,
    process,
};

#[derive(Deserialize)]
pub struct Config {
    pub general: GeneralConfig,
    pub journal: Option<Vec<JournalConfig>>,
    pub media: Option<MediaConfig>,
    pub browse: Option<BrowseConfig>,
}

#[derive(Deserialize)]
pub struct BrowseConfig {
    #[serde(default = "default_browse_view")]
    /// Active view name; also acts as the legacy view type when `views` is empty.
    pub view: String,
    #[serde(default = "default_browse_fields")]
    /// Legacy field list used when no named views are configured.
    pub fields: Vec<String>,
    #[serde(default = "default_filter_fields")]
    pub filter_fields: Vec<String>,
    #[serde(default)]
    pub views: Vec<BrowseViewConfig>,
}

#[derive(Clone, Deserialize)]
pub struct BrowseViewConfig {
    pub name: String,
    #[serde(rename = "type")]
    pub view_type: String,
    #[serde(default = "default_browse_fields")]
    pub fields: Vec<String>,
    pub group_by: Option<String>,
}

impl Default for BrowseConfig {
    fn default() -> Self {
        Self {
            view: default_browse_view(),
            fields: default_browse_fields(),
            filter_fields: default_filter_fields(),
            views: Vec::new(),
        }
    }
}

fn default_browse_view() -> String {
    "table".to_string()
}

fn default_browse_fields() -> Vec<String> {
    vec!["filename".to_string(), "tags".to_string()]
}

fn default_filter_fields() -> Vec<String> {
    vec![
        "filename".to_string(),
        "filepath".to_string(),
        "tags".to_string(),
    ]
}

#[derive(Deserialize)]
pub struct MediaConfig {
    #[serde(default = "default_book_template")]
    pub book_template: String,
    #[serde(default = "default_movie_template")]
    pub movie_template: String,
    pub omdb_api_key: Option<String>,
}

impl Default for MediaConfig {
    fn default() -> Self {
        Self {
            book_template: default_book_template(),
            movie_template: default_movie_template(),
            omdb_api_key: None,
        }
    }
}

fn default_book_template() -> String {
    "book".to_string()
}
fn default_movie_template() -> String {
    "movie".to_string()
}

#[derive(Deserialize)]
pub struct GeneralConfig {
    pub template_folder_path: String,
    pub editor: Option<String>,
    pub note_folder_path: String,
    pub journal_folder_path: String,
    pub note_case_style: Option<CaseStyle>,
}

#[derive(Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum CaseStyle {
    Camel,
    Kebab,
    Pascal,
    Snake,
    Original,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct JournalConfig {
    pub name: String,
    pub format: String,
    pub template: String,
    pub folder_path: String,
}

pub enum Sub {
    Note,
    Journal,
}

impl Config {
    pub fn default_path() -> Option<PathBuf> {
        let dirs = ProjectDirs::from("", "", "zapnote")?;

        let mut path = dirs.config_dir().to_owned();
        path.push("zapnote.toml");

        Some(path)
    }
    pub fn read() -> Result<Config, ConfigError> {
        let path = if let Ok(custom) = env::var("ZAPNOTE_CONFIG_PATH") {
            PathBuf::from(custom)
        } else {
            Self::default_path().ok_or(ConfigError::ConfigPathNotFound)?
        };

        let config_file_contents = fs::read_to_string(path)?;
        let config: Config = toml::from_str(&config_file_contents)?;
        Ok(config)
    }
    pub fn load() -> Option<PathBuf> {
        // Creates config directory if doesn't exist.
        let default_path = Self::default_path()?;
        let default_parent = default_path.parent();

        if let Some(parent) = default_parent {
            if let Err(err) = fs::create_dir_all(parent) {
                eprintln!("error creating config directory: {:?}", err);
                return Some(default_path);
            }
        } else {
            eprintln!("default parent directory not found.");
        }

        // Creates config file if doesn't exist.
        let new_file = File::options()
            .read(true)
            .write(true)
            .create_new(true)
            .open(&default_path);

        match new_file {
            Ok(mut new_file) => {
                let default_file = include_bytes!("../resources/default-zapnote.toml");
                match new_file.write_all(default_file) {
                    Ok(()) => {
                        println!("default configuration file not found");
                        println!("wrote default configuration file at {:?}", &default_path);
                        process::exit(0);
                    }
                    Err(err) => {
                        eprintln!("default configuration file not found");
                        eprintln!("error writting default config file {:?}", err)
                    }
                }
            }
            Err(err) if err.kind() == io::ErrorKind::AlreadyExists => {}
            Err(err) => println!("error creating config file at {:?}: {err:?}", &default_path),
        }

        Some(default_path)
    }
}
