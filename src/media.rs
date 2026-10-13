use crate::{
    cli::MediaType,
    config::{Config, Sub},
    utils::{
        casing::convert_case,
        check_note_name, command_folder_path, open_path_in_editor,
        placeholder::TemplateContext,
        template::{check_template, write_template_to_file},
    },
};
use chrono::Local;
use serde::Deserialize;
use std::{
    collections::HashMap,
    env,
    io::{self, Write},
    path::PathBuf,
    time::Duration,
};

const OPEN_LIBRARY: &str = "https://openlibrary.org";
const OMDB: &str = "https://www.omdbapi.com/";

pub fn create_media_note(
    media_type: MediaType,
    query: &str,
) -> Result<String, Box<dyn std::error::Error>> {
    let config = Config::read()?;
    let media_config = config.media.unwrap_or_default();
    let client = reqwest::blocking::Client::builder()
        .user_agent(concat!(
            "zapnote/",
            env!("CARGO_PKG_VERSION"),
            " (https://github.com/LucasMartinsVieira/zapnote)"
        ))
        .timeout(Duration::from_secs(15))
        .build()?;

    let (template, selected) = match media_type {
        MediaType::Book => {
            let matches = search_books(&client, query)?;
            let mut selected = select_result(matches, "book")?;
            hydrate_book(&client, &mut selected)?;
            (media_config.book_template, selected)
        }
        MediaType::Movie => {
            let api_key = media_config
                .omdb_api_key
                .filter(|key| !key.trim().is_empty())
                .or_else(|| {
                    env::var("OMDB_API_KEY")
                        .ok()
                        .filter(|key| !key.trim().is_empty())
                })
                .ok_or(
                    "OMDb API key required: set OMDB_API_KEY or media.omdb_api_key in zapnote.toml",
                )?;
            let matches = search_movies(&client, query, &api_key)?;
            let mut selected = select_result(matches, "movie")?;
            hydrate_movie(&client, &api_key, &mut selected)?;
            (media_config.movie_template, selected)
        }
    };

    check_template(&template)?;
    if selected.title.trim().is_empty() {
        return Err("selected media result has no title".into());
    }
    let filename = match media_type {
        MediaType::Book => {
            let author = match &selected.extra {
                SearchExtra::Book { author, .. } => author.as_str(),
                SearchExtra::Movie(_) => "",
            };
            if author.is_empty() {
                convert_case(&selected.title)
            } else {
                convert_case(format!("{} ({author})", selected.title))
            }
        }
        MediaType::Movie => {
            let year = selected
                .fields
                .get("year")
                .map(String::as_str)
                .unwrap_or_default();
            if year.is_empty() {
                convert_case(&selected.title)
            } else {
                convert_case(format!("{} ({year})", selected.title))
            }
        }
    };
    if let Some(existing) = check_note_name(&filename, Sub::Note)? {
        open_path_in_editor(&existing)?;
        return Ok(existing);
    }

    let path = PathBuf::from(command_folder_path(Sub::Note)?)
        .join(format!("{filename}.md"))
        .to_string_lossy()
        .into_owned();
    let context = TemplateContext::new(selected.title, Local::now().date_naive())
        .with_values(selected.fields);
    write_template_to_file(&path, &template, &context)?;
    Ok(path)
}

struct SearchResult {
    title: String,
    label: String,
    fields: HashMap<String, String>,
    extra: SearchExtra,
}

enum SearchExtra {
    Book {
        edition_key: Option<String>,
        author: String,
    },
    Movie(String),
}

fn select_result(
    mut results: Vec<SearchResult>,
    kind: &str,
) -> Result<SearchResult, Box<dyn std::error::Error>> {
    if results.is_empty() {
        return Err(format!("no {kind} results found").into());
    }
    for (index, result) in results.iter().enumerate() {
        eprintln!("{}. {}", index + 1, result.label);
    }
    eprint!("Select {kind} (1-{}, q to cancel): ", results.len());
    io::stderr().flush()?;
    let mut input = String::new();
    io::stdin().read_line(&mut input)?;
    let input = input.trim();
    if input.eq_ignore_ascii_case("q") {
        return Err("selection cancelled".into());
    }
    let index: usize = input.parse().map_err(|_| "enter a result number or q")?;
    let index = index
        .checked_sub(1)
        .ok_or("result number must be greater than zero")?;
    if index >= results.len() {
        return Err("result number is out of range".into());
    }
    Ok(results.swap_remove(index))
}

#[derive(Deserialize, Default)]
struct OpenLibraryResponse {
    #[serde(default)]
    docs: Vec<OpenLibraryDoc>,
}

#[derive(Deserialize, Default)]
struct OpenLibraryDoc {
    title: Option<String>,
    author_name: Option<Vec<String>>,
    subject: Option<Vec<String>>,
    publisher: Option<Vec<String>>,
    first_publish_year: Option<i32>,
    cover_i: Option<u64>,
    edition_key: Option<Vec<String>>,
    isbn: Option<Vec<String>>,
    number_of_pages_median: Option<u32>,
}

#[derive(Deserialize, Default)]
struct OpenLibraryEdition {
    publish_date: Option<String>,
    publishers: Option<Vec<String>>,
    number_of_pages: Option<u32>,
    isbn_10: Option<Vec<String>>,
    isbn_13: Option<Vec<String>>,
    covers: Option<Vec<u64>>,
}

fn search_books(
    client: &reqwest::blocking::Client,
    query: &str,
) -> Result<Vec<SearchResult>, Box<dyn std::error::Error>> {
    let mut request = client.get(format!("{OPEN_LIBRARY}/search.json"))
        .query(&[("limit", "10"), ("fields", "title,author_name,subject,publisher,first_publish_year,cover_i,edition_key,isbn,number_of_pages_median")]);
    let isbn_query = query
        .chars()
        .all(|c| c.is_ascii_digit() || c == '-' || c == 'X' || c == 'x');
    request = if isbn_query {
        request.query(&[("isbn", query)])
    } else {
        request.query(&[("q", query)])
    };
    let response: OpenLibraryResponse = request.send()?.error_for_status()?.json()?;

    Ok(response
        .docs
        .into_iter()
        .filter_map(|doc| {
            let OpenLibraryDoc {
                title,
                author_name,
                subject,
                publisher,
                first_publish_year,
                cover_i,
                edition_key,
                isbn,
                number_of_pages_median,
            } = doc;
            let title = title?;
            let author = joined(author_name);
            let categories = joined(subject);
            let publisher = publisher
                .and_then(|values| values.into_iter().next())
                .unwrap_or_default();
            let publish_date = first_publish_year
                .map(|year| year.to_string())
                .unwrap_or_default();
            let page_count = number_of_pages_median
                .map(|n| n.to_string())
                .unwrap_or_default();
            let mut isbn10 = String::new();
            let mut isbn13 = String::new();
            for identifier in isbn.unwrap_or_default() {
                if identifier.len() == 10 && isbn10.is_empty() {
                    isbn10 = identifier;
                } else if identifier.len() == 13 && isbn13.is_empty() {
                    isbn13 = identifier;
                }
            }
            let cover_id = cover_i;
            let image = cover_id
                .map(|id| format!("https://covers.openlibrary.org/b/id/{id}-L.jpg?default=false"))
                .unwrap_or_default();
            let mut fields = HashMap::new();
            fields.insert("author".into(), yaml_escape(&author));
            fields.insert("category".into(), yaml_escape(&categories));
            fields.insert("publisher".into(), yaml_escape(&publisher));
            fields.insert("publishDate".into(), yaml_escape(&publish_date));
            fields.insert("totalPage".into(), yaml_escape(&page_count));
            fields.insert("imageUrl".into(), yaml_escape(&image));
            fields.insert("isbn10".into(), yaml_escape(&isbn10));
            fields.insert("isbn13".into(), yaml_escape(&isbn13));
            fields.insert("dataSource".into(), "Open Library".into());
            let label = format!(
                "{}{}{}",
                title,
                suffix(&author, " — "),
                first_publish_year
                    .map(|year| format!(" ({year})"))
                    .unwrap_or_default()
            );
            Some(SearchResult {
                title,
                label,
                fields,
                extra: SearchExtra::Book {
                    edition_key: edition_key.and_then(|keys| keys.into_iter().next()),
                    author,
                },
            })
        })
        .collect())
}

fn hydrate_book(
    client: &reqwest::blocking::Client,
    result: &mut SearchResult,
) -> Result<(), Box<dyn std::error::Error>> {
    let SearchExtra::Book { edition_key, .. } = &result.extra else {
        return Ok(());
    };
    let Some(key) = edition_key else {
        return Ok(());
    };
    let Ok(edition) = fetch_book_edition(client, key) else {
        return Ok(());
    };
    if let Some(value) = edition.publish_date {
        result
            .fields
            .insert("publishDate".into(), yaml_escape(&value));
    }
    if let Some(value) = edition
        .publishers
        .and_then(|values| values.into_iter().next())
    {
        result
            .fields
            .insert("publisher".into(), yaml_escape(&value));
    }
    if let Some(value) = edition.number_of_pages {
        result.fields.insert("totalPage".into(), value.to_string());
    }
    if let Some(value) = edition.isbn_10.and_then(|values| values.into_iter().next()) {
        result.fields.insert("isbn10".into(), yaml_escape(&value));
    }
    if let Some(value) = edition.isbn_13.and_then(|values| values.into_iter().next()) {
        result.fields.insert("isbn13".into(), yaml_escape(&value));
    }
    if let Some(value) = edition.covers.and_then(|values| values.into_iter().next()) {
        result.fields.insert(
            "imageUrl".into(),
            yaml_escape(&format!(
                "https://covers.openlibrary.org/b/id/{value}-L.jpg?default=false"
            )),
        );
    }
    Ok(())
}

fn fetch_book_edition(
    client: &reqwest::blocking::Client,
    key: &str,
) -> Result<OpenLibraryEdition, reqwest::Error> {
    let url = format!(
        "{OPEN_LIBRARY}/books/{}.json",
        key.trim_start_matches("/books/")
    );
    client.get(url).send()?.error_for_status()?.json()
}

#[derive(Deserialize, Default)]
struct OmdbSearchResponse {
    #[serde(rename = "Response")]
    response: Option<String>,
    #[serde(rename = "Error")]
    error: Option<String>,
    #[serde(rename = "Search", default)]
    search: Vec<OmdbSearchItem>,
}
#[derive(Clone, Deserialize, Default)]
struct OmdbSearchItem {
    #[serde(rename = "Title")]
    title: Option<String>,
    #[serde(rename = "Year")]
    year: Option<String>,
    #[serde(rename = "imdbID")]
    imdb_id: Option<String>,
}
#[derive(Deserialize, Default)]
struct OmdbMovie {
    #[serde(rename = "Title")]
    title: Option<String>,
    #[serde(rename = "Year")]
    year: Option<String>,
    #[serde(rename = "Poster")]
    poster: Option<String>,
    #[serde(rename = "Plot")]
    plot: Option<String>,
    #[serde(rename = "Genre")]
    genre: Option<String>,
    #[serde(rename = "Director")]
    director: Option<String>,
    #[serde(rename = "Writer")]
    writer: Option<String>,
    #[serde(rename = "Production")]
    production: Option<String>,
    #[serde(rename = "Runtime")]
    runtime: Option<String>,
    #[serde(rename = "Actors")]
    actors: Option<String>,
    #[serde(rename = "Response")]
    response: Option<String>,
    #[serde(rename = "Error")]
    error: Option<String>,
}

fn search_movies(
    client: &reqwest::blocking::Client,
    query: &str,
    api_key: &str,
) -> Result<Vec<SearchResult>, Box<dyn std::error::Error>> {
    let response: OmdbSearchResponse = client
        .get(OMDB)
        .query(&[("apikey", api_key), ("s", query), ("type", "movie")])
        .send()
        .map_err(|_| "OMDb request failed")?
        .error_for_status()
        .map_err(|_| "OMDb returned an HTTP error")?
        .json()
        .map_err(|_| "could not read OMDb response")?;
    if response.response.as_deref() == Some("False") {
        return Err(response
            .error
            .unwrap_or_else(|| "OMDb search failed".into())
            .into());
    }
    let results = response
        .search
        .into_iter()
        .take(10)
        .filter_map(|item| {
            let id = item.imdb_id?;
            let title = item.title.unwrap_or_default();
            let year = item.year.unwrap_or_default();
            let label = format!("{title} ({year})");
            Some(SearchResult {
                title,
                label,
                fields: HashMap::new(),
                extra: SearchExtra::Movie(id),
            })
        })
        .collect::<Vec<_>>();
    if results.is_empty() {
        return Err("no movie results found".into());
    }
    Ok(results)
}

fn hydrate_movie(
    client: &reqwest::blocking::Client,
    api_key: &str,
    result: &mut SearchResult,
) -> Result<(), Box<dyn std::error::Error>> {
    let SearchExtra::Movie(id) = &result.extra else {
        return Ok(());
    };
    let detail: OmdbMovie = client
        .get(OMDB)
        .query(&[("apikey", api_key), ("i", id.as_str()), ("plot", "full")])
        .send()
        .map_err(|_| "OMDb detail request failed")?
        .error_for_status()
        .map_err(|_| "OMDb returned an HTTP error")?
        .json()
        .map_err(|_| "could not read OMDb response")?;
    if detail.response.as_deref() == Some("False") {
        return Err(detail
            .error
            .unwrap_or_else(|| "OMDb could not load selected movie".into())
            .into());
    }
    let title = valid(detail.title);
    if !title.is_empty() {
        result.title = title;
    }
    let genres = split_names(valid(detail.genre));
    let directors = split_names(valid(detail.director));
    let writers = split_names(valid(detail.writer));
    let studios = split_names(valid(detail.production));
    let actors = split_names(valid(detail.actors));
    let values = [
        ("year", valid(detail.year)),
        ("imageUrl", valid(detail.poster)),
        ("plot", valid(detail.plot)),
        ("duration", valid(detail.runtime)),
        ("dataSource", "OMDb".to_string()),
    ];
    for (key, value) in values {
        result.fields.insert(key.into(), yaml_escape(&value));
    }
    for (field, values) in [
        ("actors", actors),
        ("genres", genres),
        ("director", directors),
        ("writer", writers),
        ("studio", studios),
    ] {
        result
            .fields
            .insert(field.into(), yaml_list_fragment(&values));
    }
    Ok(())
}

fn valid(value: Option<String>) -> String {
    value
        .filter(|value| !value.is_empty() && value != "N/A")
        .unwrap_or_default()
}
fn joined(value: Option<Vec<String>>) -> String {
    value.unwrap_or_default().join(", ")
}
fn suffix(value: &str, prefix: &str) -> String {
    if value.is_empty() {
        String::new()
    } else {
        format!("{prefix}{value}")
    }
}
fn yaml_escape(value: &str) -> String {
    value
        .replace('\\', "\\\\")
        .replace('"', "\\\"")
        .replace('\n', "\\n")
        .replace('\r', "")
}

fn split_names(value: String) -> Vec<String> {
    value
        .split(',')
        .map(str::trim)
        .filter(|name| !name.is_empty())
        .map(ToOwned::to_owned)
        .collect()
}

fn yaml_list_fragment(values: &[String]) -> String {
    values
        .iter()
        .map(|value| format!("\n  - \"{}\"", yaml_escape(value)))
        .collect()
}
