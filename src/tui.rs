use crate::config::Config;
use crossterm::{
    event::{self, Event, KeyCode, KeyEventKind},
    execute,
    terminal::{disable_raw_mode, enable_raw_mode, EnterAlternateScreen, LeaveAlternateScreen},
};
use ratatui::{
    backend::CrosstermBackend,
    layout::{Constraint, Direction, Layout},
    style::{Color, Modifier, Style},
    text::{Line, Span},
    widgets::{Block, Borders, Cell, Paragraph, Row, Table, TableState, Wrap},
    Frame, Terminal,
};
use serde_yaml::Value;
use std::{
    collections::HashMap,
    fs,
    io::{self, Stdout},
    path::{Path, PathBuf},
    process::Command,
};

type TuiTerminal = Terminal<CrosstermBackend<Stdout>>;

struct NoteRow {
    path: PathBuf,
    filename: String,
    tags: String,
    fields: HashMap<String, String>,
    contents: String,
    warning: Option<String>,
}

#[derive(Clone, Copy)]
enum FilterBy {
    Filename,
    Filepath,
    Tag,
}

struct App {
    rows: Vec<NoteRow>,
    root: PathBuf,
    columns: Vec<String>,
    filter: String,
    editing_filter: bool,
    filter_by: FilterBy,
    selected: usize,
    reverse: bool,
    message: String,
}

pub fn browse(root: &Path) -> Result<(), Box<dyn std::error::Error>> {
    let config = Config::read()?;
    let browse_config = config.browse.unwrap_or_default();
    if !browse_config.view.eq_ignore_ascii_case("table") {
        return Err(format!(
            "browse view '{}' is not available yet; use view = \"table\"",
            browse_config.view
        )
        .into());
    }

    let mut rows = Vec::new();
    scan_directory(root, &mut rows)?;
    rows.sort_by(|a, b| a.filename.to_lowercase().cmp(&b.filename.to_lowercase()));

    let columns = if browse_config.fields.is_empty() {
        vec!["filename".to_string(), "tags".to_string()]
    } else {
        browse_config.fields
    };

    let mut app = App {
        rows,
        root: root.to_path_buf(),
        columns,
        filter: String::new(),
        editing_filter: false,
        filter_by: FilterBy::Filename,
        selected: 0,
        reverse: false,
        message: format!("Scanning {}", root.display()),
    };

    enable_raw_mode()?;
    let mut stdout = io::stdout();
    execute!(stdout, EnterAlternateScreen)?;
    let mut terminal = Terminal::new(CrosstermBackend::new(stdout))?;

    let result = event_loop(&mut terminal, &mut app);
    restore_terminal(&mut terminal)?;
    result
}

fn event_loop(terminal: &mut TuiTerminal, app: &mut App) -> Result<(), Box<dyn std::error::Error>> {
    loop {
        let visible = visible_rows(app);
        if app.selected >= visible.len() && !visible.is_empty() {
            app.selected = visible.len() - 1;
        }
        terminal.draw(|frame| draw(frame, app, &visible))?;

        if let Event::Key(key) = event::read()? {
            if key.kind == KeyEventKind::Release {
                continue;
            }
            if app.editing_filter {
                match key.code {
                    KeyCode::Esc => {
                        app.filter.clear();
                        app.editing_filter = false;
                        app.selected = 0;
                    }
                    KeyCode::Enter => app.editing_filter = false,
                    KeyCode::Backspace => {
                        app.filter.pop();
                        app.selected = 0;
                    }
                    KeyCode::Tab => {
                        app.filter_by = next_filter_by(app.filter_by);
                        app.selected = 0;
                    }
                    KeyCode::Char(character) => {
                        app.filter.push(character);
                        app.selected = 0;
                    }
                    _ => {}
                }
                continue;
            }

            match key.code {
                KeyCode::Char('q') | KeyCode::Esc => return Ok(()),
                KeyCode::Char('/') => app.editing_filter = true,
                KeyCode::Char('f') => {
                    app.filter_by = next_filter_by(app.filter_by);
                    app.selected = 0;
                }
                KeyCode::Char('s') => {
                    app.reverse = !app.reverse;
                    app.selected = 0;
                }
                KeyCode::Down | KeyCode::Char('j') => {
                    if !visible.is_empty() {
                        app.selected = (app.selected + 1).min(visible.len() - 1);
                    }
                }
                KeyCode::Up | KeyCode::Char('k') => {
                    app.selected = app.selected.saturating_sub(1);
                }
                KeyCode::Enter => {
                    if let Some(index) = visible.get(app.selected) {
                        let path = app.rows[*index].path.clone();
                        suspend_terminal(terminal)?;
                        let open_result = open_in_editor(&path);
                        resume_terminal(terminal)?;
                        match open_result {
                            Ok(()) => app.message = format!("Opened {}", path.display()),
                            Err(error) => app.message = format!("Could not open note: {error}"),
                        }
                    }
                }
                _ => {}
            }
        }
    }
}

fn draw(frame: &mut Frame<'_>, app: &App, visible: &[usize]) {
    let area = frame.size();
    let chunks = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Length(3),
            Constraint::Min(5),
            Constraint::Length(2),
        ])
        .split(area);
    let filter_label = if app.editing_filter {
        format!(
            "Filter by {} (Tab changes, Enter finish, Esc clear): {}▏",
            filter_name(app.filter_by),
            app.filter
        )
    } else if app.filter.is_empty() {
        format!(
            "Filter by {}: / to search, f changes field",
            filter_name(app.filter_by)
        )
    } else {
        format!("Filter by {}: {}", filter_name(app.filter_by), app.filter)
    };
    frame.render_widget(
        Paragraph::new(filter_label).block(Block::default().borders(Borders::ALL).title("Zapnote")),
        chunks[0],
    );

    let panes = Layout::default()
        .direction(Direction::Horizontal)
        .constraints([Constraint::Percentage(68), Constraint::Percentage(32)])
        .split(chunks[1]);
    let header = Row::new(app.columns.iter().map(|field| field_label(field))).style(
        Style::default()
            .fg(Color::Cyan)
            .add_modifier(Modifier::BOLD),
    );
    let rows = visible.iter().map(|index| {
        let item = &app.rows[*index];
        Row::new(app.columns.iter().map(|field| {
            let value = item.field(field, &app.root);
            let value = if field.eq_ignore_ascii_case("filename") && item.warning.is_some() {
                format!("{value} ⚠")
            } else {
                value
            };
            Cell::from(value)
        }))
    });
    let mut table_state = TableState::default();
    if !visible.is_empty() {
        table_state.select(Some(app.selected));
    }
    let column_count = app.columns.len().max(1) as u32;
    let widths = vec![Constraint::Ratio(1, column_count); column_count as usize];
    let table = Table::new(rows, widths)
        .header(header)
        .block(Block::default().borders(Borders::ALL).title(format!(
            "Notes {} / {}  (filename {})",
            visible.len(),
            app.rows.len(),
            if app.reverse {
                "descending"
            } else {
                "ascending"
            }
        )))
        .highlight_style(
            Style::default()
                .bg(Color::DarkGray)
                .add_modifier(Modifier::BOLD),
        )
        .highlight_symbol("▶ ");
    frame.render_stateful_widget(table, panes[0], &mut table_state);

    let preview = visible
        .get(app.selected)
        .map(|index| {
            let item = &app.rows[*index];
            let warning = item
                .warning
                .as_ref()
                .map(|warning| format!("Warning: {warning}\n\n"))
                .unwrap_or_default();
            format!("{}\n\n{warning}{}", item.path.display(), item.contents)
        })
        .unwrap_or_else(|| "No notes match the current filter".to_string());
    frame.render_widget(
        Paragraph::new(preview)
            .wrap(Wrap { trim: false })
            .block(Block::default().borders(Borders::ALL).title("Preview")),
        panes[1],
    );

    let hint = if app.editing_filter {
        "Type to filter  Tab changes field  Enter finish  Esc clear"
    } else {
        "↑/↓ or j/k move  f field  / filter  Tab field  s order  Enter open  q quit"
    };
    frame.render_widget(
        Paragraph::new(Line::from(vec![
            Span::styled(hint, Style::default().fg(Color::Gray)),
            Span::raw(format!("   {}", app.message)),
        ])),
        chunks[2],
    );
}

fn visible_rows(app: &App) -> Vec<usize> {
    let query = app.filter.to_lowercase();
    let mut visible: Vec<_> = app
        .rows
        .iter()
        .enumerate()
        .filter(|(_, row)| {
            query.is_empty()
                || row
                    .filter_value(app.filter_by, &app.root)
                    .to_lowercase()
                    .contains(&query)
        })
        .map(|(index, _)| index)
        .collect();
    visible.sort_by(|left, right| {
        let ordering = app.rows[*left]
            .filename
            .to_lowercase()
            .cmp(&app.rows[*right].filename.to_lowercase());
        if app.reverse {
            ordering.reverse()
        } else {
            ordering
        }
    });
    visible
}

fn scan_directory(root: &Path, rows: &mut Vec<NoteRow>) -> io::Result<()> {
    let entries = fs::read_dir(root)?;
    for entry in entries {
        let entry = entry?;
        let path = entry.path();
        let file_type = entry.file_type()?;
        if file_type.is_dir() {
            let name = entry.file_name();
            let name = name.to_string_lossy();
            if name == ".git" || name == ".obsidian" || name == "target" || name == ".trash" {
                continue;
            }
            scan_directory(&path, rows)?;
        } else if file_type.is_file()
            && path
                .extension()
                .is_some_and(|extension| extension.eq_ignore_ascii_case("md"))
        {
            rows.push(read_note(path));
        }
    }
    Ok(())
}

fn read_note(path: PathBuf) -> NoteRow {
    let filename = path
        .file_name()
        .map(|value| value.to_string_lossy().into_owned())
        .unwrap_or_else(|| "Untitled.md".to_string());
    let contents = match fs::read_to_string(&path) {
        Ok(contents) => contents,
        Err(error) => {
            return NoteRow {
                path,
                filename,
                tags: String::new(),
                fields: HashMap::new(),
                contents: String::new(),
                warning: Some(format!("read error: {error}")),
            }
        }
    };

    let (metadata, warning) = match parse_frontmatter(&contents) {
        Ok(Some(metadata)) => (metadata, None),
        Ok(None) => (Value::Null, Some("no frontmatter".to_string())),
        Err(error) => (Value::Null, Some(format!("invalid frontmatter: {error}"))),
    };

    let fields = metadata
        .as_mapping()
        .into_iter()
        .flat_map(|mapping| mapping.iter())
        .filter_map(|(key, value)| Some((key.as_str()?.to_string(), yaml_value_text(value)?)))
        .collect();
    let tags = field(&metadata, "tags").unwrap_or_default();
    NoteRow {
        path,
        filename,
        tags,
        fields,
        contents,
        warning,
    }
}

fn parse_frontmatter(contents: &str) -> Result<Option<Value>, String> {
    let contents = contents.strip_prefix('\u{feff}').unwrap_or(contents);
    let mut lines = contents.lines();
    if lines.next() != Some("---") {
        return Ok(None);
    }
    let Some(end) = lines.position(|line| line == "---" || line == "...") else {
        return Err("missing closing delimiter".to_string());
    };
    let metadata = contents
        .lines()
        .skip(1)
        .take(end)
        .collect::<Vec<_>>()
        .join("\n");
    serde_yaml::from_str(&metadata)
        .map(Some)
        .map_err(|error| error.to_string())
}

fn field(metadata: &Value, name: &str) -> Option<String> {
    let mapping = metadata.as_mapping()?;
    let value = mapping.get(Value::String(name.to_string()))?;
    yaml_value_text(value)
}

fn yaml_value_text(value: &Value) -> Option<String> {
    let text = match value {
        Value::Null => return None,
        Value::String(value) => value.clone(),
        Value::Number(value) => value.to_string(),
        Value::Bool(value) => value.to_string(),
        Value::Sequence(values) => values
            .iter()
            .filter_map(yaml_scalar)
            .collect::<Vec<_>>()
            .join(", "),
        _ => serde_yaml::to_string(value).ok()?.trim().to_string(),
    };
    (!text.is_empty()).then_some(text)
}

fn yaml_scalar(value: &Value) -> Option<String> {
    match value {
        Value::Null => None,
        Value::String(value) => Some(value.clone()),
        Value::Number(value) => Some(value.to_string()),
        Value::Bool(value) => Some(value.to_string()),
        _ => serde_yaml::to_string(value)
            .ok()
            .map(|value| value.trim().to_string()),
    }
}

fn next_filter_by(filter_by: FilterBy) -> FilterBy {
    match filter_by {
        FilterBy::Filename => FilterBy::Filepath,
        FilterBy::Filepath => FilterBy::Tag,
        FilterBy::Tag => FilterBy::Filename,
    }
}

fn filter_name(filter_by: FilterBy) -> &'static str {
    match filter_by {
        FilterBy::Filename => "filename",
        FilterBy::Filepath => "filepath",
        FilterBy::Tag => "tag",
    }
}

fn field_label(field: &str) -> String {
    match field.to_ascii_lowercase().as_str() {
        "filename" => "Filename".to_string(),
        "filepath" => "Filepath".to_string(),
        "tags" | "tag" => "Tags".to_string(),
        _ => field.to_string(),
    }
}

impl NoteRow {
    fn field(&self, name: &str, root: &Path) -> String {
        match name.to_ascii_lowercase().as_str() {
            "filename" => self.filename.clone(),
            "filepath" => self
                .path
                .strip_prefix(root)
                .unwrap_or(&self.path)
                .to_string_lossy()
                .into_owned(),
            "tag" | "tags" => self.tags.clone(),
            _ => self.fields.get(name).cloned().unwrap_or_default(),
        }
    }

    fn filter_value(&self, filter_by: FilterBy, root: &Path) -> String {
        match filter_by {
            FilterBy::Filename => self.filename.clone(),
            FilterBy::Filepath => self.field("filepath", root),
            FilterBy::Tag => self.tags.clone(),
        }
    }
}

fn open_in_editor(path: &Path) -> Result<(), Box<dyn std::error::Error>> {
    let config = crate::config::Config::read()?;
    let editor = config
        .general
        .editor
        .filter(|value| !value.trim().is_empty())
        .or_else(|| std::env::var("EDITOR").ok())
        .unwrap_or_else(|| "vi".to_string());
    let status = Command::new(&editor).arg(path).status()?;
    if !status.success() {
        return Err(format!("editor exited with status {status}").into());
    }
    Ok(())
}

fn suspend_terminal(terminal: &mut TuiTerminal) -> io::Result<()> {
    disable_raw_mode()?;
    execute!(terminal.backend_mut(), LeaveAlternateScreen)?;
    terminal.show_cursor()
}

fn resume_terminal(terminal: &mut TuiTerminal) -> io::Result<()> {
    enable_raw_mode()?;
    execute!(terminal.backend_mut(), EnterAlternateScreen)?;
    terminal.clear()?;
    terminal.hide_cursor()
}

fn restore_terminal(terminal: &mut TuiTerminal) -> io::Result<()> {
    disable_raw_mode()?;
    execute!(terminal.backend_mut(), LeaveAlternateScreen)?;
    terminal.show_cursor()
}
