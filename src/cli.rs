#[cfg(test)]
mod action_coverage;
mod attachments;
mod bases;
mod batch;
mod calendar;
mod canvas;
mod configuration;
pub(crate) mod context;

fn match_mode() -> impl clap::builder::TypedValueParser<Value = crate::search::MatchMode> {
    use crate::search::MatchMode;
    use clap::builder::{PossibleValuesParser, TypedValueParser};
    PossibleValuesParser::new(["literal", "fuzzy"]).map(|s| match s.as_str() {
        "literal" => MatchMode::Literal,
        _ => MatchMode::Fuzzy,
    })
}

fn conflict_policy()
-> impl clap::builder::TypedValueParser<Value = crate::migration::ConflictPolicy> {
    use crate::migration::ConflictPolicy;
    use clap::builder::{PossibleValuesParser, TypedValueParser};
    PossibleValuesParser::new(["error", "skip", "overwrite"]).map(|s| match s.as_str() {
        "skip" => ConflictPolicy::Skip,
        "overwrite" => ConflictPolicy::Overwrite,
        _ => ConflictPolicy::Error,
    })
}
pub(crate) mod execute;
pub use execute::entrypoint;
mod discovery;
mod draw;
mod folders;
mod goals;
mod graph;
mod imports;
mod input;
mod keybindings;
mod maintenance;
mod management;
mod notes;
mod output;
mod subnotes;
mod tasks;
mod templates;
mod trash;
mod vaults;
mod visual;
pub use canvas::CanvasCmd;
pub use draw::{DrawCmd, DrawItemsCmd};
pub use input::ContentInput;

use std::path::PathBuf;

use clap::{Args, Parser, Subcommand};

#[derive(Parser, Debug)]
#[command(
    name = "clin",
    version,
    about = "Feature-packed terminal note management app inspired by Obsidian"
)]
pub struct Cli {
    /// Override the config file location for this run.
    #[arg(long, global = true)]
    pub config: Option<PathBuf>,

    /// Override the storage/vault path for this run (~ and $VAR expanded).
    #[arg(long, global = true)]
    pub vault: Option<PathBuf>,

    /// Emit a versioned JSON result or error envelope.
    #[arg(long, global = true)]
    pub json: bool,

    /// Force the first-run setup wizard, even if config already exists.
    #[arg(long, global = true)]
    pub setup: bool,

    #[command(subcommand)]
    pub command: Option<Command>,
}

#[derive(Subcommand, Debug)]
pub enum Command {
    /// Launch the interactive terminal application explicitly.
    Tui {
        /// Open this public vault-relative document path.
        #[arg(long)]
        open: Option<String>,
    },
    /// List the implemented command surface without opening a vault.
    Capabilities,
    /// Explicit initialization of a new vault.
    Vaults {
        #[command(subcommand)]
        action: VaultsCmd,
    },
    /// Inspect or recover saved document recovery records explicitly.
    Maintenance {
        #[command(subcommand)]
        action: MaintenanceCmd,
    },
    /// Note operations.
    Notes {
        #[command(subcommand)]
        action: NotesCmd,
    },
    /// Manage saved subnotes by exact parent path and stable subnote ID.
    Subnotes {
        #[command(subcommand)]
        action: SubnotesCmd,
    },
    /// Manage the selected vault's todo.txt using physical lines and file revisions.
    Tasks {
        #[command(subcommand)]
        action: TasksCmd,
    },
    /// Inspect global daily progress, set targets, or explicitly reset progress.
    Goals {
        #[command(subcommand)]
        action: GoalsCmd,
    },
    /// Inspect, author, query, and export saved public Bases documents.
    Bases {
        #[command(subcommand)]
        action: BasesCmd,
    },
    /// Manage saved calendar resources and bounded occurrence ranges.
    Calendar {
        #[command(subcommand)]
        action: CalendarCmd,
    },
    /// Inspect and export the saved public-vault link graph.
    Graph {
        #[command(subcommand)]
        action: GraphCmd,
    },
    /// Inspect and edit saved Canvas documents without starting the UI.
    Canvas {
        #[command(subcommand)]
        action: CanvasCmd,
    },
    /// Inspect and edit saved drawing documents in world coordinates.
    Draw {
        #[command(subcommand)]
        action: DrawCmd,
    },
    /// Inspect and recover public items in this vault's system trash.
    Trash {
        #[command(subcommand)]
        action: TrashCmd,
    },
    /// Search saved note titles/paths, with optional body and metadata filters.
    Search(SearchArgs),
    /// Inspect public file metadata, including attachments and visual documents.
    Files {
        #[command(subcommand)]
        action: FilesCmd,
    },
    /// Copy and inspect files in the configured public attachment folder.
    Attachments {
        #[command(subcommand)]
        action: AttachmentsCmd,
    },
    /// Convert a file, URL, or explicit clipboard text into an exact note destination.
    Import {
        #[command(subcommand)]
        action: ImportCmd,
    },
    /// Manage public folders at exact vault-relative paths.
    Folders {
        #[command(subcommand)]
        action: FoldersCmd,
    },
    /// List outbound links and embeds using the shared vault metadata resolver.
    Links {
        path: String,
        #[command(flatten)]
        page: Pagination,
    },
    /// List public files linking to this exact path.
    Backlinks {
        path: String,
        #[command(flatten)]
        page: Pagination,
    },
    /// Inspect Markdown structure with one-based body-relative line numbers.
    Outline {
        path: String,
        #[command(flatten)]
        page: Pagination,
    },
    /// Storage / vault path management.
    Storage {
        #[command(subcommand)]
        action: StorageCmd,
    },
    /// Keybind management.
    Keybinds {
        /// Inspect or change this preset without changing the active preset.
        #[arg(long, global = true)]
        preset: Option<crate::config::KeybindPreset>,
        #[command(subcommand)]
        action: KeybindsCmd,
    },
    /// Template management.
    Templates {
        #[command(subcommand)]
        action: TemplatesCmd,
    },
    /// Config management.
    Config {
        #[command(subcommand)]
        action: ConfigCmd,
    },
    /// Cached data management.
    Cache {
        #[command(subcommand)]
        action: CacheCmd,
    },
}

#[derive(Subcommand, Debug)]
pub enum GraphCmd {
    /// List every public file as a graph node, including attachments.
    Nodes {
        #[command(flatten)]
        page: Pagination,
    },
    /// List resolved and unresolved saved links and embeds.
    Edges {
        #[command(flatten)]
        page: Pagination,
    },
    /// List incoming and outgoing neighbors of an exact public file path.
    Neighbors {
        path: String,
        #[command(flatten)]
        page: Pagination,
    },
    /// Export the complete, unpaginated graph as JSON.
    Export {
        #[arg(long)]
        output: PathBuf,
        #[arg(long)]
        overwrite: bool,
    },
}

#[derive(Subcommand, Debug)]
pub enum TrashCmd {
    List {
        #[command(flatten)]
        page: Pagination,
    },
    Restore {
        id: String,
        #[arg(long)]
        if_match: String,
    },
    Purge {
        id: String,
        #[arg(long)]
        if_match: String,
        #[arg(long)]
        yes: bool,
    },
}

#[derive(Args, Debug)]
pub struct SearchArgs {
    /// Title/path query. Supports the TUI's f:, g:, p:, and t: filters.
    #[arg(default_value = "")]
    pub query: String,
    /// Require a matching body line in addition to the title/path query.
    #[arg(long)]
    pub body: Option<String>,
    /// Match this folder and its descendants; an empty value selects the root.
    #[arg(long)]
    pub folder: Option<String>,
    /// Require any supplied frontmatter tag (case-insensitive; repeatable).
    #[arg(long)]
    pub tag: Vec<String>,
    /// Require a pinned note.
    #[arg(long)]
    pub pinned: bool,
    /// Matching mode for title/path and body text.
    #[arg(long = "match", value_parser = match_mode(), default_value = "literal")]
    pub mode: crate::search::MatchMode,
    #[command(flatten)]
    pub page: Pagination,
}

#[derive(Subcommand, Debug)]
pub enum GoalsCmd {
    /// Inspect today's global progress and effective targets without writing state.
    Get,
    /// Update supplied targets; zero disables the corresponding target.
    Set {
        #[arg(long, required_unless_present = "notes")]
        words: Option<usize>,
        #[arg(long, required_unless_present = "words")]
        notes: Option<usize>,
    },
    /// Clear today's global progress while retaining targets and unrelated state.
    Reset {
        #[arg(long)]
        yes: bool,
    },
}

#[derive(Subcommand, Debug)]
pub enum TasksCmd {
    /// List all nonempty task lines, including completed and unprioritized tasks.
    List {
        #[command(flatten)]
        page: Pagination,
    },
    /// Append one task line; create todo.txt explicitly if absent.
    Add {
        #[arg(long)]
        if_match: Option<String>,
        #[command(flatten)]
        content: ContentInput,
    },
    /// Replace exactly one task line.
    Update {
        #[command(flatten)]
        target: TaskTarget,
        #[command(flatten)]
        content: ContentInput,
    },
    /// Mark one task complete, adding today's local completion date.
    Complete {
        #[command(flatten)]
        target: TaskTarget,
    },
    /// Remove one task's completion marker and parsed completion date.
    Reopen {
        #[command(flatten)]
        target: TaskTarget,
    },
    /// Permanently remove one physical task line, with explicit confirmation.
    Delete {
        #[command(flatten)]
        target: TaskTarget,
        #[arg(long)]
        yes: bool,
    },
}

#[derive(Args, Debug)]
pub struct TaskTarget {
    /// One-based physical line number, including blank lines in the count.
    #[arg(value_parser = clap::value_parser!(u32).range(1..))]
    pub line: u32,
    /// Revision of the complete saved todo.txt source.
    #[arg(long)]
    pub if_match: String,
}

#[derive(Subcommand, Debug)]
pub enum SubnotesCmd {
    /// List one parent's subnotes in stable ID order.
    List {
        parent: String,
        #[command(flatten)]
        page: Pagination,
    },
    /// Read one stable ID; --raw writes only its body bytes.
    Get {
        parent: String,
        id: String,
        #[arg(long, conflicts_with = "json")]
        raw: bool,
    },
    /// Create a subnote with a generated stable ID, returning its collection revision.
    Create {
        parent: String,
        #[arg(long)]
        title: String,
        #[arg(long)]
        if_match: Option<String>,
        #[command(flatten)]
        content: ContentInput,
    },
    /// Replace title and body, preserving the stable ID.
    Replace {
        parent: String,
        id: String,
        #[arg(long)]
        title: String,
        #[arg(long)]
        if_match: String,
        #[command(flatten)]
        content: ContentInput,
    },
    /// Delete one stable ID with explicit confirmation.
    Delete {
        parent: String,
        id: String,
        #[arg(long)]
        if_match: Option<String>,
        #[arg(long)]
        yes: bool,
    },
    /// Search saved subnote titles and bodies, optionally within one parent.
    Search {
        query: String,
        #[arg(long)]
        parent: Option<String>,
        #[arg(long = "match", value_parser = match_mode(), default_value = "literal")]
        mode: crate::search::MatchMode,
        #[command(flatten)]
        page: Pagination,
    },
}

#[derive(Subcommand, Debug)]
pub enum CalendarCmd {
    /// Synchronize configured CalDAV accounts within a total time limit.
    Sync {
        #[arg(long)]
        account: Option<String>,
        #[arg(long, default_value_t = 60, value_parser = clap::value_parser!(u64).range(1..=3600))]
        timeout: u64,
    },
    Events {
        #[command(subcommand)]
        action: CalendarEventsCmd,
    },
    /// Expand saved event series in an explicit half-open local-date range.
    Occurrences {
        #[arg(long)]
        from: jiff::civil::Date,
        #[arg(long)]
        until: jiff::civil::Date,
        #[command(flatten)]
        page: Pagination,
    },
    /// List discovered calendar collections without contacting the server.
    Collections {
        #[command(flatten)]
        page: Pagination,
    },
    /// List saved synchronization conflicts without contacting the server.
    Conflicts {
        #[command(subcommand)]
        action: CalendarConflictsCmd,
    },
    /// Import validated iCalendar series as local events; conflicting UIDs fail.
    Import {
        source: PathBuf,
        #[arg(long)]
        if_match: Option<String>,
    },
    /// Export all active events to an explicit filesystem output.
    Export {
        #[arg(long)]
        output: PathBuf,
        #[arg(long)]
        overwrite: bool,
    },
    Links {
        #[command(subcommand)]
        action: CalendarLinksCmd,
    },
}

#[derive(Args, Debug)]
pub struct CalendarLinkTarget {
    pub id: String,
    pub note: String,
    /// Optional revision of the note, not the Calendar store.
    #[arg(long)]
    pub if_match: Option<String>,
}

#[derive(Subcommand, Debug)]
pub enum CalendarLinksCmd {
    Add {
        #[command(flatten)]
        target: CalendarLinkTarget,
    },
    Remove {
        #[command(flatten)]
        target: CalendarLinkTarget,
    },
}

#[derive(Subcommand, Debug)]
pub enum CalendarConflictsCmd {
    List {
        #[command(flatten)]
        page: Pagination,
    },
    Resolve {
        id: String,
        #[arg(long)]
        if_match: String,
        /// Explicitly keep local changes or adopt the saved remote version/deletion.
        #[arg(long, value_enum)]
        choice: CalendarConflictChoice,
    },
}

#[derive(clap::ValueEnum, Clone, Copy, Debug)]
pub enum CalendarConflictChoice {
    Local,
    Remote,
}

#[derive(clap::ValueEnum, Clone, Copy, Debug)]
pub enum CalendarScope {
    Series,
}

#[derive(Args, Debug)]
pub struct CalendarEventTarget {
    pub id: String,
    #[arg(long)]
    pub if_match: String,
    #[arg(long, value_enum)]
    pub scope: Option<CalendarScope>,
}

#[derive(Subcommand, Debug)]
pub enum CalendarEventsCmd {
    List {
        /// Include pending remote deletions.
        #[arg(long)]
        deleted: bool,
        #[command(flatten)]
        page: Pagination,
    },
    Get {
        id: String,
        /// Write the saved iCalendar source without an envelope.
        #[arg(long, conflicts_with = "json")]
        raw: bool,
    },
    /// Create an event from JSON title/start/end and optional location/description/repeat.
    Create {
        #[command(flatten)]
        content: ContentInput,
        /// Exact discovered writable collection URL; omit for a local-only event.
        #[arg(long)]
        collection: Option<String>,
    },
    /// Apply JSON field changes while retaining unowned iCalendar properties.
    Update {
        #[command(flatten)]
        target: CalendarEventTarget,
        #[command(flatten)]
        content: ContentInput,
    },
    Delete {
        #[command(flatten)]
        target: CalendarEventTarget,
        #[arg(long)]
        yes: bool,
    },
}

#[derive(Subcommand, Debug)]
pub enum BasesCmd {
    List {
        #[command(flatten)]
        page: Pagination,
    },
    Get {
        path: String,
        #[arg(long, conflicts_with = "json")]
        raw: bool,
    },
    Create {
        path: String,
        #[command(flatten)]
        content: ContentInput,
    },
    Replace {
        path: String,
        #[arg(long)]
        if_match: String,
        #[command(flatten)]
        content: ContentInput,
    },
    Validate {
        path: String,
    },
    Query {
        #[command(flatten)]
        query: BasesQuery,
        #[command(flatten)]
        page: Pagination,
    },
    Export {
        #[command(flatten)]
        query: BasesQuery,
        #[arg(long, value_enum)]
        format: BasesExportFormat,
        /// Explicit filesystem output; its parent directory must already exist.
        #[arg(long)]
        output: PathBuf,
        #[arg(long)]
        overwrite: bool,
    },
    Views {
        #[command(subcommand)]
        action: BasesViewsCmd,
    },
    Formulas {
        #[command(subcommand)]
        action: BasesFormulasCmd,
    },
    Fields {
        #[command(subcommand)]
        action: BasesFieldsCmd,
    },
    Properties {
        #[command(subcommand)]
        action: BasesPropertiesCmd,
    },
}

#[derive(Args, Debug)]
pub struct BaseMutation {
    pub path: String,
    #[arg(long)]
    pub if_match: Option<String>,
}

#[derive(Subcommand, Debug)]
pub enum BasesViewsCmd {
    List {
        path: String,
    },
    Add {
        #[command(flatten)]
        target: BaseMutation,
        name: String,
        #[arg(long, value_parser = ["table", "list", "cards", "kanban"])]
        layout: String,
    },
    Set {
        #[command(flatten)]
        target: BaseMutation,
        view: String,
        key: String,
        /// JSON value for the saved view field.
        #[arg(long)]
        value: String,
    },
    Unset {
        #[command(flatten)]
        target: BaseMutation,
        view: String,
        key: String,
    },
    Remove {
        #[command(flatten)]
        target: BaseMutation,
        view: String,
        #[arg(long)]
        yes: bool,
    },
}

#[derive(Subcommand, Debug)]
pub enum BasesFormulasCmd {
    List {
        path: String,
    },
    Set {
        #[command(flatten)]
        target: BaseMutation,
        name: String,
        expression: String,
    },
    Remove {
        #[command(flatten)]
        target: BaseMutation,
        name: String,
    },
}

#[derive(Subcommand, Debug)]
pub enum BasesFieldsCmd {
    Set {
        #[command(flatten)]
        target: BaseMutation,
        #[arg(value_parser = ["filters", "properties", "summaries"])]
        key: String,
        #[arg(long)]
        value: String,
    },
    Unset {
        #[command(flatten)]
        target: BaseMutation,
        #[arg(value_parser = ["filters", "properties", "summaries"])]
        key: String,
    },
}

#[derive(Subcommand, Debug)]
pub enum BasesPropertiesCmd {
    /// Atomically apply JSON set/remove operations to explicit paths and revisions.
    Apply {
        #[command(flatten)]
        content: ContentInput,
    },
}

#[derive(Args, Debug)]
pub struct BasesQuery {
    pub path: String,
    /// Exact saved view name; omitted selects the first saved view.
    #[arg(long)]
    pub view: Option<String>,
    /// Search displayed values using the same matching as the Bases Find bar.
    #[arg(long)]
    pub search: Option<String>,
}

#[derive(clap::ValueEnum, Clone, Copy, Debug)]
pub enum BasesExportFormat {
    Csv,
    Markdown,
}

#[derive(Subcommand, Debug)]
pub enum ImportCmd {
    /// Extract English text from an image with Tesseract.
    Ocr {
        source: PathBuf,
        #[command(flatten)]
        target: ImportDestination,
    },
    File {
        source: PathBuf,
        #[command(flatten)]
        target: ImportDestination,
    },
    Url {
        url: String,
        #[command(flatten)]
        target: ImportDestination,
    },
    Clipboard {
        #[command(flatten)]
        target: ImportDestination,
    },
}

#[derive(Args, Debug)]
pub struct ImportDestination {
    /// Exact public .md or .txt destination; creation never replaces an existing file.
    pub destination: String,
    /// Append converted content with a blank-line separator to an existing note.
    #[arg(long)]
    pub append: bool,
    /// Optional precondition for append; the captured baseline is checked after conversion too.
    #[arg(long, requires = "append")]
    pub if_match: Option<String>,
    /// Literal title override during creation.
    #[arg(long, conflicts_with = "append")]
    pub title: Option<String>,
}

#[derive(Subcommand, Debug)]
pub enum AttachmentsCmd {
    /// List public files under image.attachments_subdir without creating it.
    List {
        #[command(flatten)]
        page: Pagination,
    },
    /// Copy a local file using a generated non-overwriting filename.
    Add { source: PathBuf },
}

#[derive(Subcommand, Debug)]
pub enum FilesCmd {
    List {
        #[command(flatten)]
        page: Pagination,
    },
    Get {
        path: String,
    },
}

#[derive(Subcommand, Debug)]
pub enum FoldersCmd {
    List {
        #[command(flatten)]
        page: Pagination,
    },
    Create {
        path: String,
    },
    Rename {
        path: String,
        destination: String,
    },
    Move {
        path: String,
        destination: String,
    },
    Copy {
        path: String,
        destination: String,
    },
    Trash {
        #[arg(required = true, num_args = 1..)]
        paths: Vec<String>,
        #[arg(long)]
        yes: bool,
    },
}

#[derive(Args, Debug)]
pub struct Pagination {
    /// Maximum items to return (1–1000).
    #[arg(long, default_value_t = 200, value_parser = clap::value_parser!(u16).range(1..=1000))]
    pub limit: u16,
    /// Skip this many items in the command's documented deterministic order.
    #[arg(long, default_value_t = 0)]
    pub offset: usize,
}

#[derive(Args, Debug)]
#[group(required = true, multiple = false)]
pub struct NoteTarget {
    /// Public vault-relative path, including the extension.
    pub path: Option<String>,
    /// Explicit case-insensitive title lookup; ambiguous matches fail.
    #[arg(long)]
    pub title: Option<String>,
}

#[derive(Subcommand, Debug)]
pub enum NotesCmd {
    /// List saved Markdown/text notes in path order without initializing the vault.
    List {
        #[command(flatten)]
        page: Pagination,
    },
    /// Read a note and its source revision.
    Get {
        #[command(flatten)]
        target: NoteTarget,
        /// Include complete source instead of only the body.
        #[arg(long)]
        source: bool,
        /// Write content bytes only, without a result envelope.
        #[arg(long, conflicts_with = "json")]
        raw: bool,
    },
    /// Create a note and exit. An existing destination is always a conflict.
    Create {
        /// Optional explicit destination, including .md or .txt.
        path: Option<String>,
        /// Literal title (overrides the template title).
        #[arg(long)]
        title: Option<String>,
        /// Destination folder when no explicit path is supplied.
        #[arg(long, default_value = "", conflicts_with = "path")]
        folder: String,
        /// Render this template by display name.
        #[arg(short, long)]
        template: Option<String>,
        #[command(flatten)]
        content: ContentInput,
        /// Input is complete source; do not generate frontmatter.
        #[arg(long, conflicts_with_all = ["title", "template"])]
        source: bool,
    },
    /// Replace body or complete source only if the persisted revision still matches.
    Replace {
        path: String,
        #[arg(long)]
        if_match: String,
        #[command(flatten)]
        content: ContentInput,
        #[arg(long)]
        source: bool,
    },
    /// Append literal content to the body of a saved note.
    Append {
        path: String,
        #[arg(long)]
        if_match: Option<String>,
        #[command(flatten)]
        content: ContentInput,
    },
    /// Open an external editor intentionally, then publish against the captured baseline.
    Edit { path: String },
    /// Normalize note-body spacing while preserving frontmatter and fenced code.
    Rasterize {
        path: String,
        #[arg(long)]
        if_match: Option<String>,
    },
    /// Change a filename without rewriting wikilinks or the note title.
    Rename { path: String, destination: String },
    /// Move a note to an exact destination without rewriting references.
    Move { path: String, destination: String },
    /// Copy a note to an exact destination without replacing existing data.
    Copy { path: String, destination: String },
    /// Move a note to the operating-system trash.
    Trash {
        #[arg(required = true, num_args = 1..)]
        paths: Vec<String>,
        #[arg(long)]
        yes: bool,
    },
    /// Inspect or edit typed frontmatter properties.
    Properties {
        #[command(subcommand)]
        action: PropertiesCmd,
    },
    /// Inspect or set frontmatter tags explicitly.
    Tags {
        #[command(subcommand)]
        action: TagsCmd,
    },
    /// Set pinned state explicitly.
    Pin {
        #[command(subcommand)]
        action: PinCmd,
    },
}

#[derive(Subcommand, Debug)]
pub enum PropertiesCmd {
    Get {
        path: String,
    },
    Set {
        path: String,
        key: String,
        /// A JSON value, including quoted JSON for strings.
        #[arg(long)]
        value: String,
        #[arg(long)]
        if_match: Option<String>,
    },
    Remove {
        path: String,
        key: String,
        #[arg(long)]
        if_match: Option<String>,
    },
}

#[derive(Subcommand, Debug)]
pub enum TagsCmd {
    List { path: String },
    Add { path: String, tags: Vec<String> },
    Remove { path: String, tags: Vec<String> },
    Set { path: String, tags: Vec<String> },
}

#[derive(Subcommand, Debug)]
pub enum PinCmd {
    Set {
        path: String,
        #[arg(value_parser = clap::value_parser!(bool), action = clap::ArgAction::Set)]
        pinned: bool,
    },
}

#[derive(Subcommand, Debug)]
pub enum StorageCmd {
    /// Show the current storage path.
    Show,
    /// Set a custom (absolute) storage path.
    Set { path: PathBuf },
    /// Reset to the default storage path.
    Reset,
}

#[derive(Subcommand, Debug)]
pub enum KeybindsCmd {
    /// Show current keybindings.
    Get {
        scope: Option<String>,
        #[arg(requires = "scope")]
        action: Option<String>,
    },
    /// Export keybinds as TOML.
    Export,
    /// Reset keybinds to defaults.
    Reset {
        #[arg(long)]
        yes: bool,
    },
    /// Replace the bindings for one action; omit keys to unbind it explicitly.
    Set {
        scope: String,
        action: String,
        keys: Vec<String>,
    },
}

#[derive(Subcommand, Debug)]
pub enum TemplatesCmd {
    /// List available templates.
    List {
        #[command(flatten)]
        page: Pagination,
    },
    /// Create example templates.
    Init,
    /// Inspect one exact .toml filename; --raw writes its complete source.
    Get {
        filename: String,
        #[arg(long, conflicts_with = "json")]
        raw: bool,
    },
    /// Create one exact .toml filename from a complete TOML source.
    Create {
        filename: String,
        #[command(flatten)]
        content: ContentInput,
    },
    /// Replace complete template source while retaining its filename.
    Replace {
        filename: String,
        #[arg(long)]
        if_match: String,
        #[command(flatten)]
        content: ContentInput,
    },
    /// Delete one template, with explicit confirmation.
    Delete {
        filename: String,
        #[arg(long)]
        if_match: Option<String>,
        #[arg(long)]
        yes: bool,
    },
    /// Validate one saved template without changing it.
    Validate { filename: String },
    /// Render using inherited folder variables without creating a note.
    Render {
        filename: String,
        #[arg(long, default_value = "")]
        folder: String,
        #[arg(long, conflicts_with = "json")]
        raw: bool,
    },
    /// Inspect, publish, or remove a folder's local variable configuration.
    Variables {
        #[command(subcommand)]
        action: TemplateVariablesCmd,
    },
}

#[derive(Subcommand, Debug)]
pub enum TemplateVariablesCmd {
    /// Inspect local source and effective inherited variables; empty folder selects root.
    Get {
        #[arg(default_value = "")]
        folder: String,
    },
    /// Publish complete local TOML; existing files require --if-match.
    Set {
        folder: String,
        #[arg(long)]
        if_match: Option<String>,
        #[command(flatten)]
        content: ContentInput,
    },
    /// Remove the entire local variable file; inherited variables remain available.
    Remove {
        folder: String,
        #[arg(long)]
        if_match: Option<String>,
        #[arg(long)]
        yes: bool,
    },
}

#[derive(Subcommand, Debug)]
pub enum ConfigCmd {
    /// Print the config file path without reading the file.
    Path,
    /// Read all effective settings or one dotted key.
    Get { key: Option<String> },
    /// Set a dotted key to a JSON value, preserving unrelated settings and comments.
    Set {
        key: String,
        #[arg(long)]
        value: String,
    },
    /// Remove an explicit key so its typed default applies.
    Unset { key: String },
    /// Validate configuration without modifying it.
    Validate,
    /// Edit a private temporary copy and publish against its captured baseline.
    Edit,
    /// Replace configuration with canonical defaults; preserve vault data and local state.
    Reset {
        #[arg(long)]
        yes: bool,
    },
}

#[derive(Subcommand, Debug)]
pub enum CacheCmd {
    /// Inspect the selected vault's scoped note-summary cache.
    Status,
    /// Delete only the selected vault's scoped note-summary cache. It rebuilds on next launch.
    Reset,
}

#[derive(Subcommand, Debug)]
pub enum VaultsCmd {
    /// List the selected vault followed by registered vaults without changing the filesystem.
    List {
        #[command(flatten)]
        page: Pagination,
    },
    /// Register an absolute path without creating or selecting its directory.
    Add { path: PathBuf },
    /// Remove a registration and its aliases; preserve vault files.
    Remove { path: PathBuf },
    /// Set a display name for a registered vault; an empty name clears the alias.
    Rename { path: PathBuf, name: String },
    /// Create the selected vault directory without migrating or recovering existing data.
    Init,
}

#[derive(Subcommand, Debug)]
pub enum MaintenanceCmd {
    /// Copy a vault explicitly, preserving its source and reporting per-file outcomes.
    Migrate(MigrationArgs),
    /// Inspect recovery status without changing the vault.
    Inspect,
    /// Replay supported recovery records; retain conflicts and editor-only drafts.
    Recover {
        #[arg(long)]
        yes: bool,
    },
}

#[derive(Args, Debug)]
pub struct MigrationArgs {
    /// Existing source vault. No source is guessed from local state.
    #[arg(long)]
    pub from: PathBuf,
    /// Destination; defaults to the selected --vault or configured storage path.
    #[arg(long)]
    pub to: Option<PathBuf>,
    #[arg(long, value_parser = conflict_policy(), default_value = "error")]
    pub conflict: crate::migration::ConflictPolicy,
    /// Convert notes/ to the root and templates/ to .clin/templates/.
    #[arg(long)]
    pub legacy_layout: bool,
    #[arg(long)]
    pub yes: bool,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_cache_reset() {
        let cli = Cli::try_parse_from(["clin", "cache", "reset"]).unwrap();
        let command = cli.command.unwrap();
        assert!(
            matches!(
                command,
                Command::Cache {
                    action: CacheCmd::Reset
                }
            ),
            "expected Cache::Reset, got {command:?}"
        );
    }
}
