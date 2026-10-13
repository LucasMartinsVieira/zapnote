<div align="center">
    <h1>Zapnote ⚡</h1>
    <p>Lightning-fast template-based note generator</p>
</div>

<img src="./.github/zapnote.webp"></img>

## About

Effective note-taking is essential for productivity and knowledge retention. For individuals with a terminal-based workflow, using a GUI application like [obsidian](https://obsidian.md) can be cumbersome for creating template-based notes. Zapnote adresses this by providing a lightning-fast, template-based note generation system that fits right into your command-line workflow.

## Instalation

The binary name for zapnote is `zn`.

### Cargo

You can install it using `cargo`.

`$ cargo install zapnote`

### Building

You can build yourself from source.

```sh
$ git clone https://github.com/LucasMartinsVieira/zapnote.git
$ cd zapnote
$ cargo build --release
$ ./target/release/zn --version # Copy the binary to your $PATH
```

## Usage

Zapnote has two commands for note creation: `note` (alias `n`) for regular notes, and `journal` (alias `j`) for journal entries.

```sh
$ zn note some_template some_file
$ zn journal day
$ zn journal day --date 2026-04-19
$ zn journal week --date 2026-W1
$ zn journal day --offset -1 day
$ zn media book "Atomic Habits"
$ zn media movie "The Matrix"
$ zn browse
$ zn browse ~/another-vault
```

`zn browse [ROOT]` opens a compact Ratatui browser under `ROOT`, or under `general.note_folder_path` when omitted. It displays a preview pane, and supports table and Kanban profiles. Use `v` to cycle configured profiles. Use `f` or Tab to choose a configured filter field, `/` to enter a query, `s` to reverse filename order, arrow keys or `j`/`k` to move, Enter to open the selected note in the configured editor, and `q` to quit. Notes without valid YAML frontmatter remain visible with a warning.

Define named views under `[[browse.views]]`. The `view` setting selects the initial profile, and `v` cycles through them. `fields` names frontmatter values to show; `filename`, `filepath`, and `tags` are built in. `filter_fields` controls the fields selectable with `f` or Tab. In a table view, `group_by` sets the initial grouping field; grouping starts off, `g` toggles it, and `G` opens an on-screen picker. The picker offers fields from the view and note frontmatter. In a Kanban view, `group_by` splits notes into lanes and is required.

```toml
[browse]
view = "table"
filter_fields = ["filename", "filepath", "tags"]

[[browse.views]]
name = "table"
type = "table"
fields = ["filename", "tags", "bookStatus"]
group_by = "bookStatus" # Optional initial field; press `g` to group or `G` to choose another.

[[browse.views]]
name = "status-board"
type = "kanban"
fields = ["filename", "author"]
group_by = "bookStatus"
```

Profiles are independent, so each can have its own view type, fields, and grouping. Existing configurations using the legacy table setting and one global `fields` list remain supported.

To try the browser without using your usual vault, run this from the repository root:

```sh
cargo run -- --config test-fixtures/browse/zapnote.toml browse
```

The demo config points to sample notes under `test-fixtures/browse/notes` and starts in table view with grouping configured but off. Press `g` to toggle table grouping, then `v` to switch to its Kanban status board. Try `/` with a filename, `f` or Tab to change the filter field, arrow keys to move, and `q` to quit. Pressing Enter opens a sample note in your configured editor.

`zn media book <query...>` searches Open Library; `zn media movie <query...>` searches OMDb. Select a numbered result to create a note in the regular note folder. `--no-editor` prints the resulting path. Movie lookup requires an OMDb API key, set as `OMDB_API_KEY` or `media.omdb_api_key` in the config.

Media templates are ordinary Markdown templates in `general.template_folder_path`. Copy the starter templates from `resources/media-templates/book.md` and `resources/media-templates/movie.md` into that folder, then customize them. Configure alternate template names with `[media] book_template = "..."` and `movie_template = "..."`.

For isolated local use, `test-fixtures/media/zapnote.toml` points to fixture templates and an ignored `test-fixtures/runtime/notes` output folder. Run commands from the repository root with `--config test-fixtures/media/zapnote.toml`; this keeps generated notes out of your configured vault.

Book fields come from Open Library search and selected-edition data; unavailable provider fields render empty. Book files use `Title (author).md` when author is available. Movie files use `Title (year).md`; cast, genres, directors, writers, and studios render as YAML sequences. See [Open Library Search API](https://openlibrary.org/dev/docs/api/search) and [OMDb usage](https://www.omdbapi.com/).

## Templates

Zapnote keeps the `{{placeholder}}` syntax and supports both the original format and the new key/value form.

```md
# {{date format="%A, %-d %B %Y"}}

<< [[{{date offset="-1 day" format="%Y-%m-%d"}}]] | [[{{date offset="+1 day" format="%Y-%m-%d"}}]] >>

Week: [[{{date format="%G-W%V"}}]]
Last Year: [[{{date offset="-1 year" format="%Y-%m-%d"}}]]
Next Year: [[{{date offset="+1 year" format="%Y-%m-%d"}}]]
```

Supported placeholders:

- `{{title}}`
- `{{date}}`
- `{{date:%Y-%m-%d}}`
- `{{date format="..."}}`
- `{{date offset="-1 day" format="..."}}`
- `{{time}}`
- `{{time:%H:%M}}`
- `{{time format="..."}}`

Journal `--date` input is format-independent. The journal config still controls the output filename, but `--date` can use any supported anchor shape:

- `%Y-%m-%d` -> `YYYY-MM-DD`
- `%G-W%V` -> `YYYY-W01` and `YYYY-W1`
- `%Y-Q%Q` -> `YYYY-Q1` through `YYYY-Q4`
- `%Y-%m` -> `YYYY-MM`
- `%Y` -> `YYYY`

`--offset` accepts `day`, `week`, `quarter`, `month`, and `year` units.

## Configuration

To use zapnote, create a `zapnote.toml` config file in `$XDG_CONFIG_HOME/zapnote/` or `$HOME/.config/zapnote`. Run zapnote once to auto-generate or manually create it with the contents of [default-zapnote.toml](./resources/default-zapnote.toml).

```sh
$ zn n . .

# or

$ mkdir -p ~/.config/zapnote/ && touch ~/.config/zapnote/zapnote.toml
```
