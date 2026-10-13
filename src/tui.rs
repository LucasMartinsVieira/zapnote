use crate::config::{BrowseConfig, Config};
use crossterm::{
    event::{self, Event, KeyCode, KeyEventKind},
    execute,
    terminal::{disable_raw_mode, enable_raw_mode, EnterAlternateScreen, LeaveAlternateScreen},
};
use ratatui::{
    backend::CrosstermBackend,
    layout::{Constraint, Direction, Layout, Rect},
    style::{Color, Modifier, Style},
    text::{Line, Span},
    widgets::{
        Block, Borders, Cell, Clear, List, ListItem, ListState, Paragraph, Row, Table, TableState,
        Wrap,
    },
    Frame, Terminal,
};
use serde_yaml::Value;
use std::{
    collections::{BTreeMap, BTreeSet, HashMap, HashSet},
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

#[derive(Clone, Copy, PartialEq, Eq)]
enum FilterBy {
    Filename,
    Filepath,
    Tag,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum ViewMode {
    Table,
    Kanban,
}

#[derive(Clone)]
struct BrowseView {
    name: String,
    mode: ViewMode,
    fields: Vec<String>,
    group_by: Option<String>,
}

type ParsedBrowseConfig = (Vec<BrowseView>, usize, Vec<FilterBy>);

struct App {
    rows: Vec<NoteRow>,
    root: PathBuf,
    views: Vec<BrowseView>,
    active_view: usize,
    filter: String,
    editing_filter: bool,
    filter_by: FilterBy,
    filter_fields: Vec<FilterBy>,
    selected: usize,
    reverse: bool,
    grouped_tables: HashSet<String>,
    table_group_fields: HashMap<String, String>,
    selecting_group_field: bool,
    selected_group_field: usize,
    message: String,
}

impl App {
    fn active_view(&self) -> &BrowseView {
        &self.views[self.active_view]
    }
}

pub fn browse(root: &Path) -> Result<(), Box<dyn std::error::Error>> {
    let config = Config::read()?;
    let browse_config = config.browse.unwrap_or_default();
    let (views, active_view, filter_fields) = parse_browse_config(browse_config)?;
    let table_group_fields = views
        .iter()
        .filter_map(|view| {
            view.group_by
                .as_ref()
                .map(|field| (view.name.clone(), field.clone()))
        })
        .collect();

    let mut rows = Vec::new();
    scan_directory(root, &mut rows)?;
    rows.sort_by(|a, b| a.filename.to_lowercase().cmp(&b.filename.to_lowercase()));

    let mut app = App {
        rows,
        root: root.to_path_buf(),
        views,
        active_view,
        filter: String::new(),
        editing_filter: false,
        filter_by: filter_fields[0],
        filter_fields,
        selected: 0,
        reverse: false,
        grouped_tables: HashSet::new(),
        table_group_fields,
        selecting_group_field: false,
        selected_group_field: 0,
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
                        app.filter_by = next_filter_by(&app.filter_fields, app.filter_by);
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

            if app.selecting_group_field {
                let fields = grouping_fields(app);
                match key.code {
                    KeyCode::Esc => app.selecting_group_field = false,
                    KeyCode::Up | KeyCode::Char('k') => {
                        app.selected_group_field = app.selected_group_field.saturating_sub(1);
                    }
                    KeyCode::Down | KeyCode::Char('j') => {
                        app.selected_group_field =
                            (app.selected_group_field + 1).min(fields.len().saturating_sub(1));
                    }
                    KeyCode::Enter => {
                        if let Some(field) = fields.get(app.selected_group_field) {
                            let name = app.active_view().name.clone();
                            app.table_group_fields.insert(name.clone(), field.clone());
                            app.grouped_tables.insert(name);
                            app.selected = 0;
                            app.message = format!("Grouped table by {field}");
                        }
                        app.selecting_group_field = false;
                    }
                    _ => {}
                }
                continue;
            }

            match key.code {
                KeyCode::Char('q') | KeyCode::Esc => return Ok(()),
                KeyCode::Char('/') => app.editing_filter = true,
                KeyCode::Char('v') => {
                    app.active_view = (app.active_view + 1) % app.views.len();
                    app.selected = 0;
                }
                KeyCode::Char('f') => {
                    app.filter_by = next_filter_by(&app.filter_fields, app.filter_by);
                    app.selected = 0;
                }
                KeyCode::Char('s') => {
                    app.reverse = !app.reverse;
                    app.selected = 0;
                }
                KeyCode::Char('g') => {
                    if app.active_view().mode == ViewMode::Table {
                        let view_name = app.active_view().name.clone();
                        if app.grouped_tables.remove(&view_name) {
                            app.message = "Table grouping off".into();
                        } else if app.table_group_fields.contains_key(&view_name) {
                            app.grouped_tables.insert(view_name);
                            app.message = "Table grouping on".into();
                        } else {
                            app.selecting_group_field = true;
                            let fields = grouping_fields(app);
                            app.selected_group_field = default_group_field_index(app, &fields);
                        }
                        app.selected = 0;
                    } else {
                        app.message = "Grouping field selection is available in table views".into();
                    }
                }
                KeyCode::Char('G') => {
                    if app.active_view().mode == ViewMode::Table {
                        let fields = grouping_fields(app);
                        let current = app.table_group_fields.get(&app.active_view().name);
                        app.selected_group_field = current
                            .and_then(|field| {
                                fields.iter().position(|candidate| candidate == field)
                            })
                            .unwrap_or_else(|| default_group_field_index(app, &fields));
                        app.selecting_group_field = !fields.is_empty();
                    }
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
        Paragraph::new(filter_label).block(
            Block::default()
                .borders(Borders::ALL)
                .title(format!("Zapnote · {}", app.active_view().name)),
        ),
        chunks[0],
    );

    let panes = Layout::default()
        .direction(Direction::Horizontal)
        .constraints([Constraint::Percentage(68), Constraint::Percentage(32)])
        .split(chunks[1]);
    let mode = app.active_view().mode;
    match mode {
        ViewMode::Table => draw_table(frame, app, visible, panes[0]),
        ViewMode::Kanban => draw_kanban(frame, app, visible, panes[0]),
    }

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
    } else if app.selecting_group_field {
        "Choose grouping field  ↑/k or ↓/j move  Enter select  Esc cancel"
    } else {
        "v view  arrows/j/k move  f field  / filter  Tab field  g group  G choose group field  s order  Enter open  q quit"
    };
    frame.render_widget(
        Paragraph::new(Line::from(vec![
            Span::styled(hint, Style::default().fg(Color::Gray)),
            Span::raw(format!("   {}", app.message)),
        ])),
        chunks[2],
    );
    if app.selecting_group_field {
        draw_group_field_picker(frame, app);
    }
}

fn draw_table(frame: &mut Frame<'_>, app: &App, visible: &[usize], area: Rect) {
    let view = app.active_view();
    let group_field = app.table_group_fields.get(&view.name);
    let grouping_enabled = app.grouped_tables.contains(&view.name) && group_field.is_some();
    let header = Row::new(view.fields.iter().map(|field| field_label(field))).style(
        Style::default()
            .fg(Color::Cyan)
            .add_modifier(Modifier::BOLD),
    );
    let make_note_row = |index: usize| {
        let item = &app.rows[index];
        Row::new(view.fields.iter().map(|field| {
            let value = item.field(field, &app.root);
            let value = if field.eq_ignore_ascii_case("filename") && item.warning.is_some() {
                format!("{value} ⚠")
            } else {
                value
            };
            Cell::from(value)
        }))
    };
    let mut rows = Vec::new();
    let mut selected_row = None;
    if grouping_enabled {
        if let Some(group_field) = group_field.map(String::as_str) {
            let mut groups: BTreeMap<String, Vec<usize>> = BTreeMap::new();
            for (position, row_index) in visible.iter().enumerate() {
                let value = app.rows[*row_index].field(group_field, &app.root);
                groups
                    .entry(if value.is_empty() {
                        "(empty)".into()
                    } else {
                        value
                    })
                    .or_default()
                    .push(position);
            }
            for (value, positions) in groups {
                rows.push(
                    Row::new([Cell::from(format!(
                        "{}: {} ({})",
                        field_label(group_field),
                        value,
                        positions.len()
                    ))])
                    .style(
                        Style::default()
                            .fg(Color::Yellow)
                            .add_modifier(Modifier::BOLD),
                    ),
                );
                for position in positions {
                    if position == app.selected {
                        selected_row = Some(rows.len());
                    }
                    rows.push(make_note_row(visible[position]));
                }
            }
        }
    } else {
        for (position, index) in visible.iter().enumerate() {
            if position == app.selected {
                selected_row = Some(rows.len());
            }
            rows.push(make_note_row(*index));
        }
    }
    let mut state = TableState::default();
    if let Some(selected_row) = selected_row {
        state.select(Some(selected_row));
    }
    let count = view.fields.len().max(1) as u32;
    let widths = vec![Constraint::Ratio(1, count); count as usize];
    let table = Table::new(rows, widths)
        .header(header)
        .block(
            Block::default()
                .borders(Borders::ALL)
                .title(if grouping_enabled {
                    format!(
                        "Notes {} / {} · grouped by {}",
                        visible.len(),
                        app.rows.len(),
                        group_field.unwrap()
                    )
                } else {
                    format!("Notes {} / {}", visible.len(), app.rows.len())
                }),
        )
        .highlight_style(
            Style::default()
                .bg(Color::DarkGray)
                .add_modifier(Modifier::BOLD),
        )
        .highlight_symbol("▶ ");
    frame.render_stateful_widget(table, area, &mut state);
}

fn grouping_fields(app: &App) -> Vec<String> {
    let mut fields = BTreeSet::from([
        "filename".to_string(),
        "filepath".to_string(),
        "tags".to_string(),
    ]);
    fields.extend(app.active_view().fields.iter().cloned());
    for row in &app.rows {
        fields.extend(row.fields.keys().cloned());
    }
    fields.into_iter().collect()
}

fn default_group_field_index(app: &App, fields: &[String]) -> usize {
    app.active_view()
        .fields
        .iter()
        .filter(|field| !matches!(field.to_ascii_lowercase().as_str(), "filename" | "filepath"))
        .find_map(|field| fields.iter().position(|candidate| candidate == field))
        .unwrap_or(0)
}

fn draw_group_field_picker(frame: &mut Frame<'_>, app: &App) {
    let area = frame.size();
    let width = area.width.saturating_sub(4).min(48);
    let height = area.height.saturating_sub(4).min(18);
    let popup = Rect {
        x: area.x + area.width.saturating_sub(width) / 2,
        y: area.y + area.height.saturating_sub(height) / 2,
        width,
        height,
    };
    let fields = grouping_fields(app);
    let items = fields.iter().map(|field| ListItem::new(field.as_str()));
    let mut state = ListState::default();
    if !fields.is_empty() {
        state.select(Some(app.selected_group_field.min(fields.len() - 1)));
    }
    frame.render_widget(Clear, popup);
    frame.render_stateful_widget(
        List::new(items)
            .block(
                Block::default()
                    .borders(Borders::ALL)
                    .title("Group table by field"),
            )
            .highlight_style(
                Style::default()
                    .bg(Color::DarkGray)
                    .add_modifier(Modifier::BOLD),
            )
            .highlight_symbol("▶ "),
        popup,
        &mut state,
    );
}

fn draw_kanban(frame: &mut Frame<'_>, app: &App, visible: &[usize], area: Rect) {
    let view = app.active_view();
    let Some(group_field) = view.group_by.as_deref() else {
        frame.render_widget(Paragraph::new("Set group_by in this view's config"), area);
        return;
    };
    let mut groups: BTreeMap<String, Vec<usize>> = BTreeMap::new();
    for (position, row_index) in visible.iter().enumerate() {
        let value = app.rows[*row_index].field(group_field, &app.root);
        groups
            .entry(if value.is_empty() {
                "(empty)".into()
            } else {
                value
            })
            .or_default()
            .push(position);
    }
    if groups.is_empty() {
        frame.render_widget(Paragraph::new("No matching notes"), area);
        return;
    }
    let groups: Vec<_> = groups.into_iter().collect();
    let lane_count = groups.len().min(area.width.max(1) as usize);
    let lane_width = (area.width / lane_count as u16).max(1);
    for (lane, (name, positions)) in groups.iter().take(lane_count).enumerate() {
        let x = area.x + lane as u16 * lane_width;
        let lane_area = Rect {
            x,
            y: area.y,
            width: if lane + 1 == lane_count {
                area.width.saturating_sub(lane as u16 * lane_width)
            } else {
                lane_width
            },
            height: area.height,
        };
        let block = Block::default()
            .borders(Borders::ALL)
            .title(format!("{name} ({})", positions.len()));
        let inner = block.inner(lane_area);
        frame.render_widget(block, lane_area);
        let items = positions.iter().map(|position| {
            let note = &app.rows[visible[*position]];
            let summary = view
                .fields
                .iter()
                .filter(|f| {
                    !f.eq_ignore_ascii_case("filename") && !f.eq_ignore_ascii_case(group_field)
                })
                .map(|f| format!("{}: {}", field_label(f), note.field(f, &app.root)))
                .collect::<Vec<_>>()
                .join("\n");
            let text = if *position == app.selected {
                format!("▶ {}\n{}", note.filename, summary)
            } else {
                format!("{}\n{}", note.filename, summary)
            };
            ListItem::new(text).style(if *position == app.selected {
                Style::default()
                    .fg(Color::Cyan)
                    .add_modifier(Modifier::BOLD)
            } else {
                Style::default()
            })
        });
        frame.render_widget(List::new(items).block(Block::default()), inner);
    }
}

fn parse_browse_config(
    config: BrowseConfig,
) -> Result<ParsedBrowseConfig, Box<dyn std::error::Error>> {
    let mut filter_fields = Vec::new();
    for field in &config.filter_fields {
        let parsed = match field.to_ascii_lowercase().as_str() {
            "filename" => FilterBy::Filename,
            "filepath" => FilterBy::Filepath,
            "tag" | "tags" => FilterBy::Tag,
            _ => {
                return Err(format!(
                    "unknown browse filter field '{field}' (expected filename, filepath, or tags)"
                )
                .into())
            }
        };
        if !filter_fields.contains(&parsed) {
            filter_fields.push(parsed);
        }
    }
    let filter_fields = if filter_fields.is_empty() {
        vec![FilterBy::Filename, FilterBy::Filepath, FilterBy::Tag]
    } else {
        filter_fields
    };
    let (views, active) = if config.views.is_empty() {
        let mode = parse_view_mode(&config.view)?;
        if mode != ViewMode::Table {
            return Err("legacy browse config supports only view = \"table\"; define named views for Kanban".into());
        }
        let views = vec![BrowseView {
            name: "table".into(),
            mode: ViewMode::Table,
            fields: config.fields,
            group_by: None,
        }];
        (views, 0)
    } else {
        let mut views = Vec::new();
        for view in config.views {
            let mode = parse_view_mode(&view.view_type)?;
            if mode == ViewMode::Kanban && view.group_by.as_deref().unwrap_or("").trim().is_empty()
            {
                return Err(format!("Kanban view '{}' requires group_by", view.name).into());
            }
            if view.name.trim().is_empty() {
                return Err("browse view names cannot be empty".into());
            }
            if views
                .iter()
                .any(|existing: &BrowseView| existing.name == view.name)
            {
                return Err(format!("duplicate browse view name '{}'", view.name).into());
            }
            views.push(BrowseView {
                name: view.name,
                mode,
                fields: view.fields,
                group_by: view.group_by.filter(|f| !f.trim().is_empty()),
            });
        }
        let active = views
            .iter()
            .position(|view| view.name == config.view)
            .ok_or_else(|| {
                format!(
                    "browse.view '{}' does not match a configured view name",
                    config.view
                )
            })?;
        (views, active)
    };
    Ok((views, active, filter_fields))
}

fn parse_view_mode(value: &str) -> Result<ViewMode, Box<dyn std::error::Error>> {
    match value.to_ascii_lowercase().as_str() {
        "table" => Ok(ViewMode::Table),
        "kanban" => Ok(ViewMode::Kanban),
        _ => Err(format!("unknown browse view type '{value}' (expected table or kanban)").into()),
    }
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

fn next_filter_by(fields: &[FilterBy], filter_by: FilterBy) -> FilterBy {
    if fields.len() <= 1 {
        return fields.first().copied().unwrap_or(FilterBy::Filename);
    }
    let current = fields
        .iter()
        .position(|field| *field == filter_by)
        .unwrap_or(0);
    fields[(current + 1) % fields.len()]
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
