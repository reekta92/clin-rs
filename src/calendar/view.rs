use super::{
    ical::{Draft, Occurrence},
    store::{self, Resource},
};
use crate::{
    app::{App, ViewMode},
    app_theme::AppThemeColors,
    config::WeekStart,
    overlay::{OverlayResult, OverlayView},
};
use anyhow::{Context, Result, ensure};
use crossterm::event::{
    Event, KeyCode, KeyEvent, KeyEventKind, KeyModifiers, MouseButton, MouseEventKind,
};
use jiff::{ToSpan, Zoned, civil::Date};
use ratatui::{prelude::*, widgets::*};
use ratatui_textarea::TextArea;
use std::collections::BTreeMap;

const HELP: &str = "m/w/d/A  Month / Week / Day / Agenda\nhjkl / Arrows  Navigate dates/events    PgUp/PgDn  Previous/next period\nt  Today    J/K  Select event    Tab  Next view\nn  New event    e  Edit series    Delete  Delete series\na  Manage note events (add/edit/delete/link)\no / Enter  Open linked note    c  Resolve sync conflict\ny  Copy inline date/event reference\ni  Import .ics    E  Export .ics (new file only)\ns  Sync CalDAV    r  Reload from disk\nEsc  Return to Notes    ?  This help\n\nDate input: YYYY-MM-DD (all day; end date exclusive)\nTime input: YYYY-MM-DDTHH:MM (local), or RFC3339 with offset.\nRepeat: RFC 5545 RRULE, e.g. FREQ=WEEKLY;BYDAY=MO,WE\nEdits and deletes apply to the entire series.\nTimes display in your system timezone. Note links remain local.";

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Display {
    #[default]
    Month,
    Week,
    Day,
    Agenda,
}

impl Display {
    fn label(self) -> &'static str {
        match self {
            Self::Month => "Month",
            Self::Week => "Week",
            Self::Day => "Day",
            Self::Agenda => "Agenda",
        }
    }
    fn next(self) -> Self {
        match self {
            Self::Month => Self::Week,
            Self::Week => Self::Day,
            Self::Day => Self::Agenda,
            Self::Agenda => Self::Month,
        }
    }
}

struct LinksJob {
    revision: u64,
    cancel: std::sync::Arc<std::sync::atomic::AtomicBool>,
    receiver: std::sync::mpsc::Receiver<Result<BTreeMap<String, Vec<String>>>>,
}
impl Drop for LinksJob {
    fn drop(&mut self) {
        self.cancel
            .store(true, std::sync::atomic::Ordering::Relaxed);
    }
}

pub struct View {
    pub date: Date,
    pub display: Display,
    pub dialog: Option<Dialog>,
    dialog_scroll: usize,
    selected: usize,
    events: Vec<Occurrence>,
    visible: Vec<usize>,
    cells: Vec<(Rect, Date)>,
    rows: Vec<(Rect, usize)>,
    links: BTreeMap<String, Vec<String>>,
    links_revision: Option<u64>,
    links_job: Option<LinksJob>,
    events_key: Option<(Date, Date, u64)>,
    visible_key: Option<(Date, Display)>,
    pending_resource: Option<String>,
    pub error: Option<String>,
    hour_scroll: u32,
}

pub enum Dialog {
    Form(Box<Form>),
    Path {
        import: bool,
        input: TextArea<'static>,
    },
    Notes {
        popup: crate::ui::quick_search::QuickSearch<(String, String)>,
        resource: Option<String>,
        open: bool,
    },
    NoteEvents(Box<NoteEventsDialog>),
    Delete {
        id: String,
        return_to: Option<NoteEventsReturn>,
    },
    Conflict(String),
    Help,
}

pub struct NoteEventsDialog {
    pub note: String,
    current_resource: Option<String>,
    items: Vec<NoteEventItem>,
    selected: usize,
    scroll_offset: usize,
    rects: Vec<(Rect, usize)>,
}

struct NoteEventItem {
    id: String,
    title: String,
    when: String,
    sort_key: (bool, String, String, String),
    calendar: String,
    recurring: bool,
    conflict: bool,
    readonly: bool,
    missing: bool,
}

pub struct NoteEventsReturn {
    note: String,
    current_resource: Option<String>,
    select_resource: Option<String>,
}

pub struct Form {
    id: Option<String>,
    inputs: Vec<TextArea<'static>>,
    focus: usize,
    collection: usize,
    choices: Vec<(Option<String>, String)>,
    note: Option<String>,
    return_to: Option<NoteEventsReturn>,
    rects: Vec<(Rect, usize)>,
}

pub fn month_start(date: Date) -> Date {
    date.first_of_month()
}

pub fn week_start(date: Date, start: WeekStart) -> Date {
    let day = match start {
        WeekStart::Sunday => date.weekday().to_sunday_zero_offset(),
        WeekStart::Monday => date.weekday().to_monday_zero_offset(),
    };
    date.checked_sub(i64::from(day).days()).unwrap_or(date)
}

pub fn shift_month(date: Date, months: i32) -> Date {
    jiff::Span::new()
        .try_months(months)
        .and_then(|span| date.checked_add(span))
        .unwrap_or(date)
}

pub fn month_cells(area: Rect, date: Date, start: WeekStart) -> Vec<(Rect, Date)> {
    let first = week_start(month_start(date), start);
    (0..42u16)
        .filter_map(|index| {
            let col = index % 7;
            let row = index / 7;
            let left = u32::from(area.width) * u32::from(col) / 7;
            let right = u32::from(area.width) * u32::from(col + 1) / 7;
            let top = u32::from(area.height) * u32::from(row) / 6;
            let bottom = u32::from(area.height) * u32::from(row + 1) / 6;
            Some((
                Rect::new(
                    area.x + left as u16,
                    area.y + top as u16,
                    (right - left) as u16,
                    (bottom - top) as u16,
                ),
                first.checked_add(i64::from(index).days()).ok()?,
            ))
        })
        .collect()
}

impl View {
    pub fn new(date: Date) -> Self {
        Self {
            date,
            display: Display::Month,
            dialog: None,
            dialog_scroll: 0,
            selected: 0,
            events: Vec::new(),
            visible: Vec::new(),
            cells: Vec::new(),
            rows: Vec::new(),
            links: BTreeMap::new(),
            links_revision: None,
            links_job: None,
            events_key: None,
            visible_key: None,
            pending_resource: None,
            error: None,
            hour_scroll: 7,
        }
    }

    pub fn palette_input_available(&self) -> bool {
        self.dialog.is_none()
    }

    pub fn select_resource(&mut self, app: &mut App, id: &str) {
        self.pending_resource = Some(id.to_owned());
        self.refresh(app);
        if let Some(index) = self
            .visible
            .iter()
            .position(|index| self.events[*index].resource == id)
        {
            self.selected = index;
        }
    }

    pub(crate) fn render_pending(&self) -> bool {
        self.links_job.is_some()
    }

    pub(crate) fn suspend(&mut self) {
        self.links_job = None;
    }

    pub(crate) fn refresh(&mut self, app: &mut App) -> bool {
        let mut changed = false;
        let from = week_start(month_start(self.date), app.list.week_start);
        let until = from.checked_add(75.days()).unwrap_or(self.date);
        let key = (from, until, app.calendar.revision());
        if self.events_key != Some(key) {
            match app
                .calendar
                .events_async(&app.storage, from, until, &app.notes_worker_pool)
            {
                Ok(Some((events, warnings))) => {
                    self.events = events.to_vec();
                    if !warnings.is_empty() {
                        self.error = Some(warnings.join("; "));
                    }
                    self.events_key = Some(key);
                    self.visible_key = None;
                    changed = true;
                }
                Ok(None) => {
                    if !self.events.is_empty() {
                        self.events.clear();
                        self.visible.clear();
                        self.rows.clear();
                        self.visible_key = None;
                        changed = true;
                    }
                }
                Err(error) => {
                    self.error = Some(format!("{error:#}"));
                    self.events.clear();
                    self.visible.clear();
                    self.rows.clear();
                    self.events_key = Some(key);
                    changed = true;
                }
            }
        }
        if self.visible_key != Some((self.date, self.display)) {
            self.visible = self
                .events
                .iter()
                .enumerate()
                .filter(|(_, event)| {
                    if self.display == Display::Agenda {
                        event.start.date() >= self.date
                            && event.start.date()
                                < self.date.checked_add(30.days()).unwrap_or(Date::MAX)
                    } else {
                        event.on_date(self.date)
                    }
                })
                .map(|(i, _)| i)
                .collect();
            self.selected = self.selected.min(self.visible.len().saturating_sub(1));
            self.visible_key = Some((self.date, self.display));
        }
        if let Some(id) = &self.pending_resource
            && self.events_key == Some(key)
        {
            if let Some(index) = self
                .visible
                .iter()
                .position(|index| self.events[*index].resource == *id)
            {
                self.selected = index;
            }
            self.pending_resource = None;
        }
        if self.links_revision != Some(app.notes_revision) {
            if self
                .links_job
                .as_ref()
                .is_none_or(|job| job.revision != app.notes_revision)
            {
                let (sender, receiver) = std::sync::mpsc::sync_channel(1);
                let cancel = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
                let token = cancel.clone();
                let storage = app.storage.clone();
                self.links_job = Some(LinksJob {
                    revision: app.notes_revision,
                    cancel,
                    receiver,
                });
                app.notes_worker_pool.spawn(move || {
                    let result = store::note_links_cancelled(&storage, &token);
                    if !token.load(std::sync::atomic::Ordering::Relaxed) {
                        let _ = sender.send(result);
                    }
                });
            }
            if let Some(result) =
                self.links_job
                    .as_ref()
                    .and_then(|job| match job.receiver.try_recv() {
                        Ok(result) => Some(result),
                        Err(std::sync::mpsc::TryRecvError::Empty) => None,
                        Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                            Some(Err(anyhow::anyhow!("Calendar note-link worker stopped")))
                        }
                    })
            {
                match result {
                    Ok(links) => self.links = links,
                    Err(error) => self.error = Some(format!("Cannot load note links: {error:#}")),
                }
                self.links_revision = Some(app.notes_revision);
                self.links_job = None;
                changed = true;
            }
        }
        changed
    }

    fn selected_event(&self) -> Option<&Occurrence> {
        self.visible
            .get(self.selected)
            .and_then(|i| self.events.get(*i))
    }

    fn editable(app: &App, resource: &Resource) -> Result<()> {
        ensure!(!app.calendar.busy(), "Calendar sync in progress");
        app.calendar
            .data()
            .editable(resource, &app.config.calendar.caldav)
    }

    pub fn begin_form(&mut self, app: &App, id: Option<&str>, note: Option<String>) -> Result<()> {
        self.begin_form_with_return(app, id, note, None)
    }

    fn begin_form_with_return(
        &mut self,
        app: &App,
        id: Option<&str>,
        note: Option<String>,
        return_to: Option<NoteEventsReturn>,
    ) -> Result<()> {
        let resource = id.and_then(|id| app.calendar.data().resources.iter().find(|r| r.id == id));
        if let Some(resource) = resource {
            Self::editable(app, resource)?;
        }
        let mut draft = resource
            .map(|r| Draft::from_source(&r.source))
            .transpose()?
            .unwrap_or_else(|| Draft::new(self.date));
        if let Some(note) = &note
            && let Some(summary) = app.notes.iter().find(|n| &n.id == note)
        {
            draft.title.clone_from(&summary.title);
        }
        let values = [
            draft.title,
            draft.start,
            draft.end,
            draft.location,
            draft.description,
            draft.repeat,
        ];
        let inputs = values
            .into_iter()
            .map(|value| {
                let mut input = crate::ui::make_popup_textarea(&app.app_theme, "");
                input.insert_str(&value);
                input.move_cursor(ratatui_textarea::CursorMove::Head);
                input
            })
            .collect();
        let mut choices = vec![(None, "Local".into())];
        choices.extend(
            app.calendar
                .data()
                .collections
                .iter()
                .filter(|c| {
                    c.writable
                        && app
                            .config
                            .calendar
                            .caldav
                            .iter()
                            .any(|account| account.url == c.account)
                })
                .map(|c| (Some(c.url.clone()), c.name.clone())),
        );
        let collection = resource
            .and_then(|r| choices.iter().position(|(url, _)| *url == r.collection))
            .unwrap_or(0);
        self.dialog = Some(Dialog::Form(Box::new(Form {
            id: id.map(str::to_owned),
            inputs,
            focus: 0,
            collection,
            choices,
            note,
            return_to,
            rects: Vec::new(),
        })));
        self.error = None;
        Ok(())
    }

    pub fn begin_note_events(
        &mut self,
        app: &App,
        note: String,
        current_resource: Option<String>,
        select_resource: Option<&str>,
    ) -> Result<()> {
        let items = load_note_event_items(app, &note)?;
        let current_resource = active_resource(app, current_resource);
        let selected = select_resource
            .or(current_resource.as_deref())
            .and_then(|target| items.iter().position(|item| item.id == target))
            .unwrap_or(0);
        self.dialog = Some(Dialog::NoteEvents(Box::new(NoteEventsDialog {
            note,
            current_resource,
            items,
            selected,
            scroll_offset: 0,
            rects: Vec::new(),
        })));
        self.error = None;
        Ok(())
    }

    fn reopen_note_events(&mut self, app: &App, ret: NoteEventsReturn) -> Result<()> {
        self.begin_note_events(
            app,
            ret.note,
            ret.current_resource,
            ret.select_resource.as_deref(),
        )
    }

    pub fn begin_path(&mut self, app: &App, import: bool) {
        let mut input = crate::ui::make_popup_textarea(&app.app_theme, "Path to .ics file");
        if !import {
            input.insert_str(
                app.storage
                    .notes_dir
                    .join(format!(
                        "calendar-{}.ics",
                        Zoned::now().strftime("%Y%m%d-%H%M%S")
                    ))
                    .to_string_lossy(),
            );
        }
        self.dialog = Some(Dialog::Path { import, input });
        self.error = None;
    }

    fn begin_notes(&mut self, app: &App, open: bool) {
        let resource = self.selected_event().map(|e| e.resource.clone());
        if open && resource.is_none() {
            return;
        }
        let mut popup = crate::ui::quick_search::QuickSearch::new(
            if open {
                "Open linked note"
            } else {
                "Note events"
            },
            &app.app_theme,
        );
        self.filter_notes(app, &mut popup, resource.as_deref(), open);
        self.dialog = Some(Dialog::Notes {
            popup,
            resource,
            open,
        });
    }

    fn filter_notes(
        &self,
        app: &App,
        popup: &mut crate::ui::quick_search::QuickSearch<(String, String)>,
        resource: Option<&str>,
        open: bool,
    ) {
        let query = popup.query().to_lowercase();
        let linked = resource.and_then(|id| self.links.get(id));
        popup.results = app
            .notes
            .iter()
            .filter(|n| {
                n.id.ends_with(".md")
                    && (!open || linked.is_some_and(|ids| ids.contains(&n.id)))
                    && format!("{} {}", n.title, n.id)
                        .to_lowercase()
                        .contains(&query)
            })
            .map(|n| (n.id.clone(), n.title.clone()))
            .collect();
        popup.results.sort_by(|a, b| a.0.cmp(&b.0));
        popup.selected = popup.selected.min(popup.results.len().saturating_sub(1));
    }

    fn save_form(&mut self, app: &mut App, form: &mut Form) -> Result<()> {
        let values: Vec<_> = form.inputs.iter().map(|i| i.lines().join("\n")).collect();
        let draft = Draft {
            title: values[0].clone(),
            start: values[1].clone(),
            end: values[2].clone(),
            location: values[3].clone(),
            description: values[4].clone(),
            repeat: values[5].clone(),
        };
        if let Some(id) = &form.id {
            let resource = app
                .calendar
                .data()
                .resources
                .iter()
                .find(|r| &r.id == id)
                .context("Event no longer exists")?;
            Self::editable(app, resource)?;
        }
        let mut saved_id = None;
        let result = app.calendar.update(&app.storage, |data| {
            let id = if let Some(id) = &form.id {
                data.update_event(id, &draft, &app.config.calendar.caldav)?;
                id.clone()
            } else {
                data.create_event(
                    &draft,
                    form.choices[form.collection].0.clone(),
                    &app.config.calendar.caldav,
                )?
            };
            saved_id = Some(id.clone());
            Ok(id)
        });
        if result.as_ref().err().is_some_and(|error| {
            error
                .downcast_ref::<crate::operation::OperationError>()
                .is_some_and(|error| {
                    error.code == crate::operation::ErrorCode::PartialCompletion
                        && error.details["published"] == true
                })
        }) {
            form.id = saved_id;
        }
        let id = result?;
        form.id = Some(id.clone());
        if let Some(note) = &form.note {
            store::set_note_link(&app.storage, note, &id, true)
                .context("Event saved; could not link note")?;
            app.refresh_note_single(None, note);
            form.note = None;
            self.links_revision = None;
        }
        Ok(())
    }

    fn delete(&mut self, app: &mut App, id: &str) -> Result<()> {
        let resource = app
            .calendar
            .data()
            .resources
            .iter()
            .find(|r| r.id == id)
            .context("Event no longer exists")?;
        Self::editable(app, resource)?;
        app.calendar.update(&app.storage, |data| {
            data.delete_event(id, &app.config.calendar.caldav)
        })
    }

    fn resolve_conflict(&mut self, app: &mut App, id: &str, keep_local: bool) -> Result<()> {
        app.calendar
            .update(&app.storage, |data| data.resolve_conflict(id, keep_local))
    }

    fn unlink_in_note_events(
        &mut self,
        app: &mut App,
        state: &mut NoteEventsDialog,
        id: &str,
    ) -> Result<()> {
        store::set_note_link(&app.storage, &state.note, id, false)?;
        app.refresh_note_single(None, &state.note);
        self.links_revision = None;
        state.items = load_note_event_items(app, &state.note)?;
        state.selected = state.selected.min(state.items.len().saturating_sub(1));
        self.error = None;
        Ok(())
    }

    fn finish_form_save(&mut self, app: &mut App, form: &mut Form) -> Result<bool> {
        self.save_form(app, form)?;
        if let Some(mut ret) = form.return_to.take() {
            ret.select_resource = form.id.clone().or(ret.select_resource);
            if let Err(error) = self.reopen_note_events(app, ret) {
                self.error = Some(format!("{error:#}"));
                return Ok(true);
            }
        }
        Ok(false)
    }

    fn dialog_event(
        &mut self,
        app: &mut App,
        event: Event,
        dialog: &mut Dialog,
    ) -> Result<(OverlayResult, bool)> {
        if matches!(
            dialog,
            Dialog::Help | Dialog::Conflict(_) | Dialog::Delete { .. }
        ) {
            let delta = match &event {
                Event::Key(key) => match key.code {
                    KeyCode::Up => Some(-1),
                    KeyCode::Down => Some(1),
                    KeyCode::PageUp => Some(-5),
                    KeyCode::PageDown => Some(5),
                    KeyCode::Home => {
                        self.dialog_scroll = 0;
                        Some(0)
                    }
                    KeyCode::End => {
                        self.dialog_scroll = usize::MAX;
                        Some(0)
                    }
                    _ => None,
                },
                Event::Mouse(mouse) => match mouse.kind {
                    MouseEventKind::ScrollUp => Some(-3),
                    MouseEventKind::ScrollDown => Some(3),
                    _ => None,
                },
                _ => None,
            };
            if let Some(delta) = delta {
                self.dialog_scroll = self.dialog_scroll.saturating_add_signed(delta);
                return Ok((OverlayResult::Continue, false));
            }
        }
        let mut close = false;
        let mut keep_error = false;
        let mut result = OverlayResult::Continue;
        if let Event::Key(key) = &event
            && key.code == KeyCode::Esc
        {
            self.error = None;
            let return_to = match dialog {
                Dialog::Form(form) => form.return_to.take(),
                Dialog::Delete { return_to, .. } => return_to.take(),
                _ => None,
            };
            if let Some(ret) = return_to
                && let Err(error) = self.reopen_note_events(app, ret)
            {
                self.error = Some(format!("{error:#}"));
            }
            return Ok((result, true));
        }
        match dialog {
            Dialog::Form(form) => match event {
                Event::Key(key)
                    if key.code == KeyCode::Char('s')
                        && key.modifiers.contains(KeyModifiers::CONTROL) =>
                {
                    keep_error = self.finish_form_save(app, form)?;
                    close = true;
                }
                Event::Key(key) => match key.code {
                    KeyCode::Tab => form.focus = (form.focus + 1) % 7,
                    KeyCode::BackTab => form.focus = (form.focus + 6) % 7,
                    KeyCode::Enter if form.focus == 6 => {
                        keep_error = self.finish_form_save(app, form)?;
                        close = true;
                    }
                    KeyCode::Enter => form.focus += 1,
                    KeyCode::Left | KeyCode::Right | KeyCode::Char(' ')
                        if form.focus == 6 && form.id.is_none() =>
                    {
                        let len = form.choices.len();
                        form.collection = if key.code == KeyCode::Left {
                            (form.collection + len - 1) % len
                        } else {
                            (form.collection + 1) % len
                        };
                    }
                    _ if form.focus < 6 => {
                        crate::events::handle_popup_text_input(
                            key,
                            &mut form.inputs[form.focus],
                            &app.keybinds,
                        );
                    }
                    _ => {}
                },
                Event::Paste(text) if form.focus < 6 => {
                    form.inputs[form.focus].insert_str(&text);
                }
                Event::Mouse(mouse) if mouse.kind == MouseEventKind::Down(MouseButton::Left) => {
                    if let Some((_, index)) = form
                        .rects
                        .iter()
                        .find(|(rect, _)| rect.contains(Position::new(mouse.column, mouse.row)))
                    {
                        form.focus = *index;
                    }
                }
                _ => {}
            },
            Dialog::Path { import, input } => match event {
                Event::Key(key) if key.code == KeyCode::Enter => {
                    let path = crate::config::expand_path(input.lines().join("").trim());
                    let count = if *import {
                        app.calendar.import(&app.storage, &path)?
                    } else {
                        app.calendar.export(&app.storage, &path)?
                    };
                    app.set_temporary_status(&format!(
                        "{} {count} event series",
                        if *import { "Imported" } else { "Exported" }
                    ));
                    close = true;
                }
                Event::Key(key) => {
                    crate::events::handle_popup_text_input(key, input, &app.keybinds);
                }
                Event::Paste(text) => {
                    input.insert_str(text.replace(['\r', '\n'], ""));
                }
                _ => {}
            },
            Dialog::Notes {
                popup,
                resource,
                open,
            } => {
                if let Event::Key(key) = event {
                    use crate::ui::quick_search::QuickSearchAction;
                    match crate::ui::quick_search::handle_quick_search_keys(
                        popup,
                        key,
                        &app.keybinds,
                        12,
                    ) {
                        QuickSearchAction::Cancel => close = true,
                        QuickSearchAction::Submit => {
                            if let Some((id, _)) = popup.results.get(popup.selected).cloned() {
                                if *open {
                                    result = OverlayResult::NoteOpened(id);
                                } else {
                                    self.begin_note_events(app, id, resource.clone(), None)?;
                                }
                                close = true;
                            }
                        }
                        QuickSearchAction::Edited => {
                            self.filter_notes(app, popup, resource.as_deref(), *open);
                            popup.scroll_offset = 0;
                        }
                        _ => {}
                    }
                } else if let Event::Paste(text) = event {
                    popup.input.insert_str(text.replace(['\r', '\n'], ""));
                    self.filter_notes(app, popup, resource.as_deref(), *open);
                }
            }
            Dialog::NoteEvents(state) => match event {
                Event::Key(key) => match key.code {
                    KeyCode::Up | KeyCode::Char('k') => {
                        state.selected = state.selected.saturating_sub(1);
                        self.error = None;
                    }
                    KeyCode::Down | KeyCode::Char('j') => {
                        state.selected =
                            (state.selected + 1).min(state.items.len().saturating_sub(1));
                        self.error = None;
                    }
                    KeyCode::PageUp => {
                        state.selected = state.selected.saturating_sub(5);
                        self.error = None;
                    }
                    KeyCode::PageDown => {
                        state.selected =
                            (state.selected + 5).min(state.items.len().saturating_sub(1));
                        self.error = None;
                    }
                    KeyCode::Home => {
                        state.selected = 0;
                        self.error = None;
                    }
                    KeyCode::End => {
                        state.selected = state.items.len().saturating_sub(1);
                        self.error = None;
                    }
                    KeyCode::Char('a' | 'n') => {
                        let ret = NoteEventsReturn {
                            note: state.note.clone(),
                            current_resource: state.current_resource.clone(),
                            select_resource: None,
                        };
                        self.begin_form_with_return(
                            app,
                            None,
                            Some(state.note.clone()),
                            Some(ret),
                        )?;
                        close = true;
                    }
                    KeyCode::Char('e' | 'r') | KeyCode::Enter => {
                        if let Some(item) = state.items.get(state.selected) {
                            ensure!(
                                !item.missing,
                                "Event no longer exists; press u or d to remove the link"
                            );
                            let id = item.id.clone();
                            let ret = NoteEventsReturn {
                                note: state.note.clone(),
                                current_resource: state.current_resource.clone(),
                                select_resource: Some(id.clone()),
                            };
                            self.begin_form_with_return(app, Some(&id), None, Some(ret))?;
                            close = true;
                        }
                    }
                    KeyCode::Char('d' | 'x') | KeyCode::Delete => {
                        if let Some(item) = state.items.get(state.selected) {
                            let id = item.id.clone();
                            if item.missing {
                                self.unlink_in_note_events(app, state, &id)?;
                            } else {
                                let resource = app
                                    .calendar
                                    .data()
                                    .resources
                                    .iter()
                                    .find(|r| r.id == id && !r.deleted)
                                    .context("Event no longer exists")?;
                                Self::editable(app, resource)?;
                                self.dialog = Some(Dialog::Delete {
                                    id: id.clone(),
                                    return_to: Some(NoteEventsReturn {
                                        note: state.note.clone(),
                                        current_resource: state.current_resource.clone(),
                                        select_resource: Some(id),
                                    }),
                                });
                                close = true;
                            }
                        }
                    }
                    KeyCode::Char('u') => {
                        if let Some(item) = state.items.get(state.selected) {
                            let id = item.id.clone();
                            self.unlink_in_note_events(app, state, &id)?;
                        }
                    }
                    KeyCode::Char('l') => {
                        if let Some(current) = active_resource(app, state.current_resource.clone())
                        {
                            store::toggle_note_link(&app.storage, &state.note, &current)?;
                            app.refresh_note_single(None, &state.note);
                            self.links_revision = None;
                            state.items = load_note_event_items(app, &state.note)?;
                            if let Some(index) =
                                state.items.iter().position(|item| item.id == current)
                            {
                                state.selected = index;
                            } else {
                                state.selected =
                                    state.selected.min(state.items.len().saturating_sub(1));
                            }
                            self.error = None;
                        }
                    }
                    _ => {}
                },
                Event::Mouse(mouse) => {
                    match mouse.kind {
                        MouseEventKind::Down(MouseButton::Left) => {
                            if let Some((_, index)) = state.rects.iter().find(|(rect, _)| {
                                rect.contains(Position::new(mouse.column, mouse.row))
                            }) {
                                state.selected = *index;
                                self.error = None;
                            }
                        }
                        MouseEventKind::ScrollUp => {
                            state.selected = state.selected.saturating_sub(1);
                        }
                        MouseEventKind::ScrollDown => {
                            state.selected =
                                (state.selected + 1).min(state.items.len().saturating_sub(1));
                        }
                        _ => {}
                    }
                }
                _ => {}
            },
            Dialog::Delete { id, return_to } => {
                if let Event::Key(key) = event
                    && key.code == KeyCode::Char('y')
                {
                    self.delete(app, id)?;
                    let mut unlink_error = None;
                    if let Some(ret) = return_to.as_ref() {
                        match store::set_note_link(&app.storage, &ret.note, id, false) {
                            Ok(()) => {
                                app.refresh_note_single(None, &ret.note);
                                self.links_revision = None;
                            }
                            Err(error) => {
                                unlink_error = Some(format!(
                                    "Event deleted; could not unlink note: {error:#}"
                                ));
                            }
                        }
                    }
                    if let Some(mut ret) = return_to.take() {
                        ret.select_resource = None;
                        if let Err(error) = self.reopen_note_events(app, ret) {
                            self.error = Some(format!("{error:#}"));
                            keep_error = true;
                        }
                    }
                    if let Some(error) = unlink_error {
                        self.error = Some(error);
                        keep_error = true;
                    }
                    close = true;
                }
            }
            Dialog::Conflict(id) => {
                if let Event::Key(key) = event {
                    match key.code {
                        KeyCode::Char('l') => {
                            self.resolve_conflict(app, id, true)?;
                            close = true;
                        }
                        KeyCode::Char('r') => {
                            self.resolve_conflict(app, id, false)?;
                            close = true;
                        }
                        _ => {}
                    }
                }
            }
            Dialog::Help => {
                if matches!(event, Event::Key(_)) {
                    close = true;
                }
            }
        }
        if close && !keep_error {
            self.error = None;
        }
        Ok((result, close))
    }

    fn key(&mut self, app: &mut App, key: KeyEvent) -> Result<OverlayResult> {
        let mut days = 0;
        match key.code {
            KeyCode::Esc | KeyCode::Char('q') => return Ok(OverlayResult::Exit),
            KeyCode::Char('m') => self.display = Display::Month,
            KeyCode::Char('w') => self.display = Display::Week,
            KeyCode::Char('d') => self.display = Display::Day,
            KeyCode::Char('A') => self.display = Display::Agenda,
            KeyCode::Tab => self.display = self.display.next(),
            KeyCode::Left | KeyCode::Char('h') => days = -1,
            KeyCode::Right | KeyCode::Char('l') => days = 1,
            KeyCode::Up | KeyCode::Char('k')
                if matches!(self.display, Display::Month | Display::Week) =>
            {
                days = -7
            }
            KeyCode::Down | KeyCode::Char('j')
                if matches!(self.display, Display::Month | Display::Week) =>
            {
                days = 7
            }
            KeyCode::Up | KeyCode::Char('k' | 'K') => {
                self.selected = self.selected.saturating_sub(1)
            }
            KeyCode::Down | KeyCode::Char('j' | 'J') => {
                self.selected = (self.selected + 1).min(self.visible.len().saturating_sub(1))
            }
            KeyCode::PageUp | KeyCode::PageDown => {
                let step = if key.code == KeyCode::PageUp { -1 } else { 1 };
                if self.display == Display::Month {
                    self.date = shift_month(self.date, step);
                } else {
                    days = i64::from(step)
                        * match self.display {
                            Display::Week => 7,
                            Display::Agenda => 30,
                            _ => 1,
                        };
                }
            }
            KeyCode::Char('t') => {
                self.date = Zoned::now().date();
                self.selected = 0;
            }
            KeyCode::Char('n') => self.begin_form(app, None, None)?,
            KeyCode::Char('e') => {
                if let Some(id) = self.selected_event().map(|e| e.resource.clone()) {
                    self.begin_form(app, Some(&id), None)?;
                }
            }
            KeyCode::Delete | KeyCode::Char('x') => {
                if let Some(id) = self.selected_event().map(|e| e.resource.clone()) {
                    self.dialog = Some(Dialog::Delete {
                        id,
                        return_to: None,
                    });
                }
            }
            KeyCode::Char('a') => self.begin_notes(app, false),
            KeyCode::Char('o') | KeyCode::Enter => self.begin_notes(app, true),
            KeyCode::Char('y') => {
                let target = self.selected_event().map_or_else(
                    || self.date.to_string(),
                    |event| {
                        format!(
                            "{}@{}",
                            event.resource,
                            if event.on_date(self.date) {
                                self.date
                            } else {
                                event.start.date()
                            }
                        )
                    },
                );
                let result =
                    crate::text_edit::write_system_clipboard(&format!("[[calendar:{target}]]"));
                app.set_temporary_status(crate::text_edit::clipboard_notice(result));
            }
            KeyCode::Char('i') => self.begin_path(app, true),
            KeyCode::Char('E') => self.begin_path(app, false),
            KeyCode::Char('s') => app
                .calendar
                .sync(&app.storage, app.config.calendar.caldav.clone())?,
            KeyCode::Char('r') => {
                ensure!(!app.calendar.busy(), "Sync in progress");
                app.calendar.reload(&app.storage)?;
                self.links_revision = None;
                self.error = None;
            }
            KeyCode::Char('c') => {
                let id = self
                    .selected_event()
                    .map(|e| e.resource.clone())
                    .filter(|id| {
                        app.calendar
                            .data()
                            .resources
                            .iter()
                            .any(|r| &r.id == id && r.conflict.is_some())
                    })
                    .or_else(|| {
                        app.calendar
                            .data()
                            .resources
                            .iter()
                            .find(|r| r.conflict.is_some())
                            .map(|r| r.id.clone())
                    });
                if let Some(id) = id {
                    self.dialog = Some(Dialog::Conflict(id));
                }
            }
            KeyCode::Char('?') | KeyCode::F(1) => self.dialog = Some(Dialog::Help),
            _ => {}
        }
        if days != 0 {
            self.date = self.date.checked_add(days.days()).unwrap_or(self.date);
            self.selected = 0;
        }
        Ok(OverlayResult::Continue)
    }
}

impl OverlayView for View {
    fn overlay_render(&mut self, frame: &mut Frame, area: Rect, app: &mut App) {
        self.refresh(app);
        self.render(frame, area, app);
    }

    fn overlay_handle_event(
        &mut self,
        event: Event,
        app: &mut App,
        _area: Rect,
    ) -> Result<OverlayResult> {
        if matches!(&event, Event::Key(key) if key.kind == KeyEventKind::Release) {
            return Ok(OverlayResult::Continue);
        }
        self.refresh(app);
        if let Some(mut dialog) = self.dialog.take() {
            return match self.dialog_event(app, event, &mut dialog) {
                Ok((result, close)) => {
                    if !close {
                        self.dialog = Some(dialog);
                    } else {
                        self.dialog_scroll = 0;
                    }
                    Ok(result)
                }
                Err(error) => {
                    self.dialog = Some(dialog);
                    self.error = Some(format!("{error:#}"));
                    Ok(OverlayResult::Continue)
                }
            };
        }
        let result = match event {
            Event::Key(key) => self.key(app, key),
            Event::Mouse(mouse) => {
                if mouse.kind == MouseEventKind::Down(MouseButton::Left) {
                    let position = Position::new(mouse.column, mouse.row);
                    if (app.status.trim().is_empty() || app.status == "Ready")
                        && let Some((_, index)) = app
                            .header_tabs
                            .iter()
                            .find(|(rect, _)| rect.contains(position))
                        && let Some(display) =
                            [Display::Month, Display::Week, Display::Day, Display::Agenda]
                                .get(*index)
                    {
                        self.display = *display;
                    } else if let Some((_, date)) =
                        self.cells.iter().find(|(rect, _)| rect.contains(position))
                    {
                        self.date = *date;
                        self.selected = 0;
                    } else if let Some((_, index)) =
                        self.rows.iter().find(|(rect, _)| rect.contains(position))
                    {
                        self.selected = *index;
                    }
                } else if mouse.kind == MouseEventKind::ScrollDown {
                    if self.display == Display::Day {
                        self.hour_scroll = (self.hour_scroll + 1).min(23);
                    } else {
                        self.selected =
                            (self.selected + 1).min(self.visible.len().saturating_sub(1));
                    }
                } else if mouse.kind == MouseEventKind::ScrollUp {
                    if self.display == Display::Day {
                        self.hour_scroll = self.hour_scroll.saturating_sub(1);
                    } else {
                        self.selected = self.selected.saturating_sub(1);
                    }
                }
                Ok(OverlayResult::Continue)
            }
            _ => Ok(OverlayResult::Continue),
        };
        match result {
            Ok(result) => Ok(result),
            Err(error) => {
                self.error = Some(format!("{error:#}"));
                Ok(OverlayResult::Continue)
            }
        }
    }
}

fn event_time(e: &Occurrence) -> String {
    if e.all_day {
        "All day".into()
    } else {
        e.start.strftime("%H:%M").to_string()
    }
}

impl View {
    pub(crate) fn footer_detail(&self, app: &App) -> (String, bool) {
        if let Some(error) = &self.error {
            return (
                crate::fsutil::sanitize_for_terminal(error).into_owned(),
                true,
            );
        }
        let conflicts = app
            .calendar
            .data()
            .resources
            .iter()
            .filter(|r| r.conflict.is_some())
            .count();
        let mut details = Vec::new();
        if conflicts > 0 {
            details.push(format!("{conflicts} sync conflict(s): c to resolve"));
        }
        if app.calendar.busy() {
            details.push("Syncing…".into());
        }
        (details.join(" | "), conflicts > 0)
    }

    fn render(&mut self, frame: &mut Frame, area: Rect, app: &mut App) {
        let theme = &app.app_theme;
        let [header, content] = crate::ui::chrome::content_rows(area);
        frame.render_widget(Block::default().style(theme.bg_style()), content);
        self.cells.clear();
        self.rows.clear();
        let mut ctx = crate::statusline::StatuslineContext::for_view(app, ViewMode::Calendar);
        ctx.calendar = Some(self);
        ctx.area = Some(header);
        let (left, right) = crate::statusline::render_header(
            &ctx,
            &app.config.statusline,
            ViewMode::Calendar,
            theme,
        );
        let displays = [Display::Month, Display::Week, Display::Day, Display::Agenda];
        let tabs: Vec<_> = displays
            .iter()
            .map(|display| (display.label(), None))
            .collect();
        let active = displays
            .iter()
            .position(|display| *display == self.display)
            .unwrap_or(0);
        app.header_tabs = crate::ui::draw_header_tabs(
            frame,
            header,
            theme,
            left,
            crate::ui::build_tab_spans(&tabs, active, None, theme, false, app.config.ui.icon_mode),
            active,
            right,
            Some(app.status.as_ref()),
            app.load_spinner_tick,
            app.mouse_pos,
        );
        if area.width < 28 || content.height < 5 {
            frame.render_widget(
                Paragraph::new("Calendar needs 28 columns × 7 rows; Esc returns.")
                    .style(theme.bg_style()),
                content,
            );
        } else {
            let (body, divider) = if area.width >= 76 {
                let [main, divider, sidebar] = Layout::horizontal([
                    Constraint::Percentage(65),
                    Constraint::Length(1),
                    Constraint::Min(0),
                ])
                .areas(content);
                ([main, sidebar], Some(divider))
            } else {
                (
                    Layout::vertical([Constraint::Percentage(55), Constraint::Percentage(45)])
                        .areas(content),
                    None,
                )
            };
            match self.display {
                Display::Month => self.render_month(frame, body[0], app),
                Display::Week => self.render_week(frame, body[0], app),
                Display::Day => self.render_day(frame, body[0], app),
                Display::Agenda => self.render_agenda(frame, body[0], theme, true, false),
            }
            self.render_inspector(frame, body[1], app);
            if let Some(divider) = divider {
                crate::ui::draw_dim_vline(frame, divider, theme.muted);
            }
        }
        if let Some(dialog) = &mut self.dialog {
            render_dialog(
                frame,
                area,
                dialog,
                self.error.as_deref(),
                &self.links,
                app,
                &mut self.dialog_scroll,
            );
        }
    }

    fn event_color(&self, event: &Occurrence, theme: &AppThemeColors) -> Color {
        if self
            .links
            .get(&event.resource)
            .is_some_and(|notes| !notes.is_empty())
        {
            theme.subnote
        } else {
            theme.accent
        }
    }

    fn linked_note_lines(&self, event: &Occurrence, theme: &AppThemeColors) -> Vec<Line<'static>> {
        self.links
            .get(&event.resource)
            .into_iter()
            .flatten()
            .map(|note| {
                Line::styled(
                    format!("  {}", note_label(note)),
                    Style::default().fg(theme.subnote),
                )
            })
            .collect()
    }

    fn event_lines<'a>(
        &self,
        events: impl Iterator<Item = &'a Occurrence>,
        theme: &AppThemeColors,
        timed: bool,
    ) -> Vec<Line<'static>> {
        let mut lines = Vec::new();
        for event in events {
            let title = if timed {
                format!("{} {}", event.start.strftime("%H:%M"), event.title)
            } else {
                event.title.clone()
            };
            lines.push(Line::styled(
                title,
                Style::default().fg(self.event_color(event, theme)),
            ));
            lines.extend(self.linked_note_lines(event, theme));
        }
        lines
    }

    fn note_summary(&self, date: Date) -> Option<[String; 2]> {
        let mut notes = std::collections::BTreeSet::new();
        for note in self
            .events
            .iter()
            .filter(|event| event.on_date(date))
            .flat_map(|event| self.links.get(&event.resource).into_iter().flatten())
        {
            notes.insert(note);
        }
        if notes.len() < 2 {
            return None;
        }
        let first = notes.first()?;
        Some([note_label(first), format!("+{} notes", notes.len() - 1)])
    }

    fn render_month(&mut self, frame: &mut Frame, area: Rect, app: &App) {
        let theme = &app.app_theme;
        let inner = calendar_pane(
            frame,
            area,
            &self.date.strftime("%B %Y").to_string(),
            theme,
            theme.bg_style(),
        );
        if inner.height < 2 {
            return;
        }
        weekday_header(
            frame,
            Rect::new(inner.x, inner.y, inner.width, 1),
            app.list.week_start,
            theme,
        );
        let grid = Rect::new(inner.x, inner.y + 1, inner.width, inner.height - 1);
        self.cells = month_cells(grid, self.date, app.list.week_start);
        for (index, (rect, date)) in self.cells.iter().enumerate() {
            let current_month =
                date.month() == self.date.month() && date.year() == self.date.year();
            let items: Vec<_> = self.events.iter().filter(|e| e.on_date(*date)).collect();
            let mut lines = vec![Line::from(format!(
                "{:>2}{}",
                date.day(),
                if items.is_empty() {
                    "".into()
                } else {
                    format!(" ·{}", items.len())
                }
            ))];
            let capacity = rect.height.saturating_sub(1) as usize;
            let summary = self.note_summary(*date);
            let collapse_notes = summary.is_some();
            let note_color = if current_month {
                theme.subnote
            } else {
                crate::app_theme::mix_colors(theme.subnote, theme.muted, 0.65)
            };
            lines.extend(
                summary
                    .into_iter()
                    .flatten()
                    .take(capacity)
                    .map(|text| Line::styled(text, Style::default().fg(note_color))),
            );
            let mut plain_events = items.iter().filter(|event| {
                self.links
                    .get(&event.resource)
                    .is_none_or(|notes| notes.is_empty())
            });
            let first_event = plain_events.next();
            let additional_events = plain_events.count();
            let collapse_events = additional_events > 0;
            if let Some(event) = first_event
                && collapse_events
            {
                let color = if current_month {
                    theme.accent
                } else {
                    crate::app_theme::mix_colors(theme.accent, theme.muted, 0.65)
                };
                for text in [
                    if event.all_day {
                        event.title.clone()
                    } else {
                        format!("{} {}", event_time(event), event.title)
                    },
                    format!("+{additional_events} events"),
                ] {
                    lines.push(Line::styled(text, Style::default().fg(color)));
                }
            }
            let remaining = capacity.saturating_sub(lines.len() - 1);
            for e in items
                .iter()
                .filter(|event| {
                    let plain = self
                        .links
                        .get(&event.resource)
                        .is_none_or(|notes| notes.is_empty());
                    (!collapse_notes || plain) && (!collapse_events || !plain)
                })
                .take(remaining)
            {
                let color = self.event_color(e, theme);
                let color = if current_month {
                    color
                } else {
                    crate::app_theme::mix_colors(color, theme.muted, 0.65)
                };
                lines.push(Line::styled(
                    format!(
                        "{} {}",
                        if e.all_day {
                            "·".into()
                        } else {
                            e.start.strftime("%H:%M").to_string()
                        },
                        e.title
                    ),
                    Style::default().fg(color),
                ));
            }
            lines.truncate(capacity + 1);
            let mut style = if current_month {
                calendar_section_style(theme, (index / 7 + index % 7) % 2 != 0, false)
                    .fg(theme.text)
            } else {
                let mut style = theme.preview_bg_style().fg(theme.muted);
                if let Some(bg) = theme.bg
                    && theme.preview_bg() == Some(bg)
                {
                    style = style.bg(crate::app_theme::mix_colors(bg, theme.muted, 0.12));
                }
                style
            };
            if *date == Zoned::now().date() {
                style = style.fg(theme.success).add_modifier(Modifier::BOLD);
            }
            if *date == self.date {
                style = style.bg(theme.highlight_bg).fg(theme.highlight_fg);
            }
            frame.render_widget(Block::default().style(style), *rect);
            frame.render_widget(
                Paragraph::new(lines).style(style),
                Rect {
                    width: rect.width.saturating_sub(1),
                    ..*rect
                },
            );
        }
    }

    fn render_week(&mut self, frame: &mut Frame, area: Rect, app: &App) {
        let start = week_start(self.date, app.list.week_start);
        for col in 0..7u16 {
            let x = u32::from(area.width) * u32::from(col) / 7;
            let end = u32::from(area.width) * u32::from(col + 1) / 7;
            let rect = Rect::new(area.x + x as u16, area.y, (end - x) as u16, area.height);
            let date = start.checked_add(i64::from(col).days()).unwrap_or(start);
            self.cells.push((rect, date));
            let inner = calendar_pane(
                frame,
                rect,
                &date.strftime("%a %d").to_string(),
                &app.app_theme,
                calendar_section_style(&app.app_theme, col % 2 != 0, false),
            );
            if date == self.date {
                frame.render_widget(
                    Paragraph::new(date.strftime("%a %d").to_string()).style(
                        Style::default()
                            .fg(app.app_theme.accent)
                            .add_modifier(Modifier::BOLD),
                    ),
                    Rect::new(
                        rect.x + u16::from(rect.width > 0),
                        rect.y,
                        rect.width.saturating_sub(2),
                        rect.height.min(1),
                    ),
                );
            }
            let lines: Vec<_> = self
                .events
                .iter()
                .filter(|e| e.on_date(date))
                .flat_map(|event| {
                    let mut lines = vec![Line::styled(
                        event_time(event),
                        Style::default().fg(app.app_theme.muted),
                    )];
                    lines.extend(self.event_lines(std::iter::once(event), &app.app_theme, false));
                    lines.push(Line::from(""));
                    lines
                })
                .collect();
            frame.render_widget(
                Paragraph::new(lines).style(
                    calendar_section_style(&app.app_theme, col % 2 != 0, false)
                        .fg(app.app_theme.text),
                ),
                inner,
            );
        }
    }

    fn render_day(&mut self, frame: &mut Frame, area: Rect, app: &App) {
        let inner = calendar_pane(
            frame,
            area,
            &format!("{} · local time", self.date.strftime("%a %d %b")),
            &app.app_theme,
            app.app_theme.bg_style(),
        );
        let mut lines = vec![Line::from("All day")];
        lines.extend(
            self.event_lines(
                self.events
                    .iter()
                    .filter(|event| event.on_date(self.date) && event.all_day),
                &app.app_theme,
                false,
            ),
        );
        for hour in self.hour_scroll..24 {
            let mut events = self
                .events
                .iter()
                .filter(|e| {
                    !e.all_day
                        && e.on_date(self.date)
                        && (e.start.date() < self.date && hour == 0
                            || e.start.date() == self.date
                                && u32::try_from(e.start.hour()).ok() == Some(hour))
                })
                .peekable();
            if events.peek().is_none() {
                lines.push(Line::from(format!("{hour:02}:00")));
            } else {
                lines.extend(self.event_lines(events, &app.app_theme, true));
            }
        }
        for (index, line) in lines.into_iter().take(inner.height as usize).enumerate() {
            frame.render_widget(
                Paragraph::new(line).style(
                    calendar_section_style(&app.app_theme, index % 2 != 0, false)
                        .fg(app.app_theme.text),
                ),
                Rect::new(inner.x, inner.y + index as u16, inner.width, 1),
            );
        }
    }

    fn render_agenda(
        &mut self,
        frame: &mut Frame,
        area: Rect,
        theme: &AppThemeColors,
        dates: bool,
        sidebar: bool,
    ) {
        let title = if dates {
            "Agenda · next 30 days".to_owned()
        } else {
            self.date.strftime("%a %d %b").to_string()
        };
        let inner = calendar_pane(
            frame,
            area,
            &title,
            theme,
            calendar_section_style(theme, false, sidebar),
        );
        let height = inner.height as usize;
        let event_height = |index: usize| {
            1 + self
                .links
                .get(&self.events[index].resource)
                .map_or(0, Vec::len)
        };
        let selected_row: usize = self
            .visible
            .iter()
            .take(self.selected)
            .map(|index| event_height(*index))
            .sum();
        let selected_height = self
            .visible
            .get(self.selected)
            .map_or(1, |index| event_height(*index));
        let offset =
            selected_row.saturating_sub(height.saturating_sub(selected_height.min(height)));
        let entries = self.visible.iter().enumerate().flat_map(|(index, event)| {
            let event = &self.events[*event];
            let prefix = if dates {
                format!("{} ", event.start.strftime("%m-%d"))
            } else {
                String::new()
            };
            let line = Line::from(vec![
                Span::raw(format!("{prefix}{} ", event_time(event))),
                Span::styled(
                    event.title.clone(),
                    Style::default().fg(self.event_color(event, theme)),
                ),
                Span::styled(
                    if self
                        .links
                        .get(&event.resource)
                        .is_some_and(|notes| !notes.is_empty())
                    {
                        " [notes]"
                    } else {
                        ""
                    },
                    Style::default().fg(theme.subnote),
                ),
            ]);
            std::iter::once((index, line)).chain(
                self.linked_note_lines(event, theme)
                    .into_iter()
                    .map(move |line| (index, line)),
            )
        });
        let mut hits = Vec::with_capacity(height);
        for (row, (index, line)) in entries.skip(offset).take(height).enumerate() {
            let rect = Rect::new(inner.x, inner.y + row as u16, inner.width, 1);
            frame.render_widget(
                Paragraph::new(line).style(if index == self.selected {
                    Style::default()
                        .bg(theme.highlight_bg)
                        .fg(theme.highlight_fg)
                } else {
                    calendar_section_style(theme, index % 2 != 0, sidebar).fg(theme.text)
                }),
                rect,
            );
            hits.push((rect, index));
        }
        self.rows.extend(hits);
        if self.visible.is_empty() {
            frame.render_widget(
                Paragraph::new("No events. n: new · a: note events")
                    .style(Style::default().fg(theme.muted)),
                inner,
            );
        }
    }

    fn render_inspector(&mut self, frame: &mut Frame, area: Rect, app: &App) {
        let chunks =
            Layout::vertical([Constraint::Percentage(42), Constraint::Percentage(58)]).split(area);
        self.render_agenda(
            frame,
            chunks[0],
            &app.app_theme,
            self.display == Display::Agenda,
            true,
        );
        let detail_style = calendar_section_style(&app.app_theme, true, true);
        let inner = calendar_pane(
            frame,
            chunks[1],
            "Event / notes",
            &app.app_theme,
            detail_style,
        );
        let lines = if let Some(event) = self.selected_event() {
            let resource = app
                .calendar
                .data()
                .resources
                .iter()
                .find(|r| r.id == event.resource);
            let calendar = resource
                .and_then(|r| r.collection.as_ref())
                .and_then(|url| {
                    app.calendar
                        .data()
                        .collections
                        .iter()
                        .find(|c| &c.url == url)
                })
                .map_or("Local", |c| c.name.as_str());
            let mut lines = vec![
                Line::from(Span::styled(
                    event.title.clone(),
                    Style::default()
                        .fg(self.event_color(event, &app.app_theme))
                        .add_modifier(Modifier::BOLD),
                )),
                Line::from(calendar.to_owned()),
                Line::from(if event.all_day {
                    format!("{} to {} (exclusive)", event.start.date(), event.end.date())
                } else {
                    format!(
                        "{} to {}",
                        event.start.strftime("%Y-%m-%d %H:%M"),
                        event.end.strftime("%Y-%m-%d %H:%M")
                    )
                }),
            ];
            if event.recurring {
                lines.push(Line::from("Recurring series · e edits whole series"));
            }
            if resource.is_some_and(|r| r.conflict.is_some()) {
                lines.push(Line::from(Span::styled(
                    "Sync conflict · c to resolve",
                    Style::default().fg(app.app_theme.warning),
                )));
            }
            if !event.location.is_empty() {
                lines.push(Line::from(format!("Location: {}", event.location)));
            }
            if !event.description.is_empty() {
                lines.push(Line::from(event.description.clone()));
            }
            lines.push(Line::from(""));
            lines.push(Line::from("Linked notes (a: note events · o: open):"));
            for note in self.links.get(&event.resource).into_iter().flatten() {
                lines.push(Line::styled(
                    note.clone(),
                    Style::default().fg(app.app_theme.subnote),
                ));
            }
            lines
        } else {
            vec![
                Line::from("Select a date or event."),
                Line::from("n: create event · a: note events"),
            ]
        };
        frame.render_widget(
            Paragraph::new(lines)
                .wrap(Wrap { trim: false })
                .style(detail_style.fg(app.app_theme.text)),
            inner,
        );
    }
}

fn active_resource(app: &App, id: Option<String>) -> Option<String> {
    let id = id?;
    app.calendar
        .store
        .as_ref()?
        .data
        .resources
        .iter()
        .any(|r| r.id == id && !r.deleted)
        .then_some(id)
}

fn format_event_when(draft: &Draft) -> String {
    if let Ok(start) = jiff::civil::Date::strptime("%Y-%m-%d", &draft.start) {
        if let Ok(end) = jiff::civil::Date::strptime("%Y-%m-%d", &draft.end)
            && end > start.tomorrow().unwrap_or(start)
        {
            return format!("{}..{}", draft.start, draft.end);
        }
        return draft.start.clone();
    }
    draft
        .start
        .get(..16)
        .map_or_else(|| draft.start.clone(), |s| s.replace('T', " "))
}

fn load_note_event_items(app: &App, note: &str) -> Result<Vec<NoteEventItem>> {
    let baseline = app.storage.load_document(note)?;
    let ids = store::note_link_ids(baseline.source())?;
    let data = app.calendar.data();
    let mut seen = std::collections::HashSet::new();
    let mut items = Vec::with_capacity(ids.len());
    for id in ids {
        if !seen.insert(id.clone()) {
            continue;
        }
        let item = if let Some(resource) = data.resources.iter().find(|r| r.id == id && !r.deleted)
        {
            let calendar = resource
                .collection
                .as_ref()
                .and_then(|url| data.collections.iter().find(|c| &c.url == url))
                .map_or_else(|| "Local".to_owned(), |c| c.name.clone());
            let conflict = resource.conflict.is_some();
            let readonly = !conflict
                && data
                    .editable(resource, &app.config.calendar.caldav)
                    .is_err();
            match Draft::from_source(&resource.source) {
                Ok(draft) => {
                    let when = format_event_when(&draft);
                    let recurring = resource.recurring().unwrap_or(false);
                    NoteEventItem {
                        sort_key: (false, draft.start, draft.title.clone(), id.clone()),
                        id,
                        title: draft.title,
                        when,
                        calendar,
                        recurring,
                        conflict,
                        readonly,
                        missing: false,
                    }
                }
                Err(_) => NoteEventItem {
                    sort_key: (false, String::new(), id.clone(), id.clone()),
                    title: format!("{id} (uneditable source)"),
                    when: String::new(),
                    id,
                    calendar,
                    recurring: false,
                    conflict,
                    readonly: true,
                    missing: false,
                },
            }
        } else {
            NoteEventItem {
                sort_key: (true, String::new(), id.clone(), id.clone()),
                title: format!("Missing event · {id}"),
                when: String::new(),
                id,
                calendar: String::new(),
                recurring: false,
                conflict: false,
                readonly: false,
                missing: true,
            }
        };
        items.push(item);
    }
    items.sort_by(|a, b| a.sort_key.cmp(&b.sort_key));
    Ok(items)
}

fn note_label(note: &str) -> String {
    let name = std::path::Path::new(note)
        .file_stem()
        .and_then(|name| name.to_str())
        .unwrap_or(note);
    crate::fsutil::sanitize_for_terminal(name).into_owned()
}

fn calendar_section_style(theme: &AppThemeColors, alternate: bool, sidebar: bool) -> Style {
    let base = if sidebar {
        theme.preview_bg()
    } else {
        theme.bg
    };
    base.map_or_else(Style::default, |bg| {
        Style::default().bg(if alternate {
            crate::app_theme::mix_colors(bg, theme.text, 0.04)
        } else {
            bg
        })
    })
}

fn calendar_pane(
    frame: &mut Frame,
    area: Rect,
    title: &str,
    theme: &AppThemeColors,
    style: Style,
) -> Rect {
    let block = Block::default()
        .style(style)
        .padding(Padding::new(1, 1, 1, 0));
    let inner = block.inner(area);
    frame.render_widget(block, area);
    frame.render_widget(
        Paragraph::new(title.to_owned()).style(style.fg(theme.muted).add_modifier(Modifier::BOLD)),
        Rect::new(
            area.x + u16::from(area.width > 0),
            area.y,
            area.width.saturating_sub(2),
            area.height.min(1),
        ),
    );
    inner
}

fn weekday_header(frame: &mut Frame, area: Rect, start: WeekStart, theme: &AppThemeColors) {
    let days = match start {
        WeekStart::Sunday => ["Su", "Mo", "Tu", "We", "Th", "Fr", "Sa"],
        WeekStart::Monday => ["Mo", "Tu", "We", "Th", "Fr", "Sa", "Su"],
    };
    for (col, day) in days.iter().enumerate() {
        let x = u32::from(area.width) * col as u32 / 7;
        let end = u32::from(area.width) * (col + 1) as u32 / 7;
        frame.render_widget(
            Paragraph::new(*day).style(Style::default().fg(theme.muted)),
            Rect::new(area.x + x as u16, area.y, (end - x) as u16, area.height),
        );
    }
}

fn render_dialog(
    frame: &mut Frame,
    area: Rect,
    dialog: &mut Dialog,
    error: Option<&str>,
    links: &BTreeMap<String, Vec<String>>,
    app: &App,
    scroll: &mut usize,
) {
    if let Dialog::Notes {
        popup,
        resource,
        open,
    } = dialog
    {
        let current_links = resource
            .as_ref()
            .and_then(|id| links.get(id))
            .cloned()
            .unwrap_or_default();
        let active_ids: std::collections::HashSet<&str> = app
            .calendar
            .store
            .as_ref()
            .map(|s| s.data.resources.as_slice())
            .unwrap_or(&[])
            .iter()
            .filter(|r| !r.deleted)
            .map(|r| r.id.as_str())
            .collect();
        let mut counts: std::collections::HashMap<&str, usize> = std::collections::HashMap::new();
        for (event_id, notes) in links {
            if active_ids.contains(event_id.as_str()) {
                for note in notes {
                    *counts.entry(note.as_str()).or_insert(0) += 1;
                }
            }
        }
        let has_current = resource.is_some();
        let open = *open;
        crate::ui::quick_search::draw_quick_search(
            frame,
            area,
            popup,
            &app.app_theme,
            12,
            |(id, title), _, _| {
                let prefix = if has_current {
                    if current_links.contains(id) {
                        "[linked] "
                    } else {
                        "[ ] "
                    }
                } else {
                    ""
                };
                let count = if open {
                    String::new()
                } else {
                    match counts.get(id.as_str()).copied().unwrap_or(0) {
                        0 => String::new(),
                        1 => " · 1 event".into(),
                        n => format!(" · {n} events"),
                    }
                };
                Line::from(format!("{prefix}{title} · {id}{count}"))
            },
            app.config.ui.icon_mode,
        );
        return;
    }
    let size = match dialog {
        Dialog::Path { .. } => crate::ui::PopupSize::Content(6),
        Dialog::Delete { .. } => crate::ui::PopupSize::Confirm,
        _ => crate::ui::PopupSize::Large,
    };
    let title: String = match dialog {
        Dialog::Form(form) => {
            if form.id.is_some() {
                "Edit event series".into()
            } else {
                "New event".into()
            }
        }
        Dialog::Path { import, .. } => {
            if *import {
                "Import iCalendar".into()
            } else {
                "Export iCalendar".into()
            }
        }
        Dialog::NoteEvents(state) => format!(
            "Note events · {}",
            crate::fsutil::sanitize_for_terminal(&state.note)
        ),
        Dialog::Delete { .. } => "Delete event series?".into(),
        Dialog::Conflict(_) => "Resolve CalDAV conflict".into(),
        Dialog::Help => "Calendar help".into(),
        Dialog::Notes { .. } => unreachable!(),
    };
    let hints: Vec<(String, &str)> = match dialog {
        Dialog::Form(_) => vec![
            ("Ctrl+S".into(), "save"),
            ("Esc".into(), "cancel"),
            ("Tab".into(), "next field"),
        ],
        Dialog::Path { .. } => vec![("Enter".into(), "confirm"), ("Esc".into(), "cancel")],
        Dialog::NoteEvents(state) => {
            let mut hints = vec![
                ("a".into(), "add"),
                ("e".into(), "edit"),
                ("d".into(), "delete"),
                ("u".into(), "unlink"),
            ];
            if let Some(current) = &state.current_resource {
                let linked = state.items.iter().any(|item| &item.id == current);
                hints.push((
                    "l".into(),
                    if linked {
                        "unlink current"
                    } else {
                        "link current"
                    },
                ));
            }
            hints.push(("Esc".into(), "close"));
            hints
        }
        Dialog::Delete { .. } => vec![
            ("y".into(), "delete series"),
            ("Esc".into(), "cancel"),
            ("↑/↓".into(), "scroll"),
        ],
        Dialog::Conflict(_) => vec![
            ("l".into(), "keep local"),
            ("r".into(), "use remote"),
            ("Esc".into(), "cancel"),
            ("↑/↓".into(), "scroll"),
        ],
        _ => vec![("Enter/Esc".into(), "close"), ("↑/↓".into(), "scroll")],
    };
    let inner = crate::ui::draw_confirm_popup_frame(
        frame,
        area,
        &title,
        size,
        matches!(dialog, Dialog::Delete { .. } | Dialog::Conflict(_)),
        Some(crate::ui::PopupHints::Keybinds(&hints)),
        &app.app_theme,
    );
    let error_height = error.map_or(0, |error| {
        Paragraph::new(error)
            .wrap(Wrap { trim: false })
            .line_count(inner.width.max(1))
            .min((inner.height / 2).max(1) as usize) as u16
    });
    let parts =
        Layout::vertical([Constraint::Min(0), Constraint::Length(error_height)]).split(inner);
    if let Some(error) = error {
        frame.render_widget(
            Paragraph::new(error)
                .wrap(Wrap { trim: false })
                .style(Style::default().fg(app.app_theme.destructive)),
            parts[1],
        );
    }
    match dialog {
        Dialog::Form(form) => {
            let labels = [
                "Title",
                "Start (date or local date-time)",
                "End (all-day end exclusive)",
                "Location",
                "Description",
                "Repeat (RRULE, blank = once)",
                "Calendar (Left/Right; Enter saves)",
            ];
            form.rects.clear();
            let capacity = (parts[0].height / 2).max(1) as usize;
            let offset = form.focus.saturating_sub(capacity.saturating_sub(1));
            for (row, index) in (offset..7).take(capacity).enumerate() {
                let rect = Rect::new(
                    parts[0].x,
                    parts[0].y + row as u16 * 2,
                    parts[0].width,
                    2.min(
                        parts[0]
                            .bottom()
                            .saturating_sub(parts[0].y + row as u16 * 2),
                    ),
                );
                form.rects.push((rect, index));
                frame.render_widget(
                    Paragraph::new(labels[index]).style(Style::default().fg(
                        if form.focus == index {
                            app.app_theme.heading
                        } else {
                            app.app_theme.muted
                        },
                    )),
                    Rect::new(rect.x, rect.y, rect.width, 1),
                );
                let input_rect = Rect::new(
                    rect.x,
                    rect.y + 1,
                    rect.width,
                    rect.height.saturating_sub(1),
                );
                if index < 6 {
                    let input = &mut form.inputs[index];
                    input.set_style(app.app_theme.bg_style());
                    input.set_cursor_style(if form.focus == index {
                        app.app_theme.selected_style()
                    } else {
                        app.app_theme.bg_style()
                    });
                    frame.render_widget(&*input, input_rect);
                } else {
                    frame.render_widget(
                        Paragraph::new(form.choices[form.collection].1.clone())
                            .style(Style::default().fg(app.app_theme.text)),
                        input_rect,
                    );
                }
            }
        }
        Dialog::Path { input, .. } => frame.render_widget(&*input, parts[0]),
        Dialog::NoteEvents(state) => render_note_events_dialog(frame, parts[0], state, app),
        Dialog::Delete { id, return_to } => {
            let text = if let Some(ret) = return_to {
                let others = links
                    .get(id)
                    .map_or(0, |notes| notes.iter().filter(|n| **n != ret.note).count());
                let note = crate::fsutil::sanitize_for_terminal(&ret.note);
                if others > 0 {
                    format!(
                        "Delete every occurrence of this event and unlink it from {note}? Also linked to {others} other note(s) (use u in Note events to unlink only). A synced deletion reaches the server on the next sync."
                    )
                } else {
                    format!(
                        "Delete every occurrence of this event and unlink it from {note}? Note content remains intact. A synced deletion reaches the server on the next sync."
                    )
                }
            } else {
                "Delete every occurrence of this event? Notes remain intact. A synced deletion reaches the server on the next sync.".into()
            };
            render_dialog_text(frame, parts[0], &text, scroll, &app.app_theme);
        }
        Dialog::Conflict(id) => {
            let text = app.calendar.data().resources.iter().find(|r| &r.id == id).map_or_else(|| "Event unavailable".into(), |r| {
                let local = Draft::from_source(&r.source).map_or_else(|_| r.id.clone(), |d| format!("{} · {} to {}", d.title, d.start, d.end));
                let remote = r.conflict.as_ref().and_then(|c| c.remote.as_ref()).map_or_else(|| "Deleted remotely".into(), |r| Draft::from_source(&r.source).map_or_else(|_| "Remote source retained".into(), |d| format!("{} · {} to {}", d.title, d.start, d.end)));
                format!("Local{}: {local}\n\nRemote: {remote}\n\nKeep local queues its version for the next sync. Use remote replaces the local event. Note links remain local.", if r.deleted { " (pending deletion)" } else { "" })
            });
            render_dialog_text(frame, parts[0], &text, scroll, &app.app_theme);
        }
        Dialog::Help => render_dialog_text(frame, parts[0], HELP, scroll, &app.app_theme),
        Dialog::Notes { .. } => {}
    }
}

fn render_note_events_dialog(
    frame: &mut Frame,
    area: Rect,
    state: &mut NoteEventsDialog,
    app: &App,
) {
    let theme = &app.app_theme;
    state.rects.clear();
    if area.height == 0 || area.width == 0 {
        return;
    }
    let list_area = if let Some(current_id) = &state.current_resource
        && area.height >= 3
    {
        let linked = state.items.iter().any(|item| &item.id == current_id);
        let summary = app
            .calendar
            .store
            .as_ref()
            .map(|s| s.data.resources.as_slice())
            .unwrap_or(&[])
            .iter()
            .find(|r| &r.id == current_id && !r.deleted)
            .and_then(|r| Draft::from_source(&r.source).ok())
            .map(|d| {
                format!(
                    "{} ({})",
                    crate::fsutil::sanitize_for_terminal(&d.title),
                    format_event_when(&d)
                )
            })
            .unwrap_or_else(|| current_id.clone());
        let banner = Line::from(vec![
            Span::styled("Selected: ", Style::default().fg(theme.muted)),
            Span::styled(
                summary,
                Style::default().fg(if linked { theme.subnote } else { theme.accent }),
            ),
            Span::styled(
                if linked {
                    " [linked · l to unlink]"
                } else {
                    " [l to link]"
                },
                Style::default().fg(theme.muted),
            ),
        ]);
        frame.render_widget(
            Paragraph::new(banner).style(theme.bg_style()),
            Rect::new(area.x, area.y, area.width, 1),
        );
        Rect::new(
            area.x,
            area.y + 2,
            area.width,
            area.height.saturating_sub(2),
        )
    } else {
        area
    };
    if state.items.is_empty() {
        let message = if state.current_resource.is_some() {
            "No events in this note. Press a to add an event, or l to link the selected event."
        } else {
            "No events in this note. Press a to add an event."
        };
        frame.render_widget(
            Paragraph::new(message)
                .wrap(Wrap { trim: false })
                .style(theme.bg_style().fg(theme.muted)),
            list_area,
        );
        return;
    }
    let viewport = list_area.height as usize;
    if viewport == 0 {
        return;
    }
    state.selected = state.selected.min(state.items.len() - 1);
    if state.selected < state.scroll_offset {
        state.scroll_offset = state.selected;
    } else if state.selected >= state.scroll_offset + viewport {
        state.scroll_offset = state.selected + 1 - viewport;
    }
    state.scroll_offset = state
        .scroll_offset
        .min(state.items.len().saturating_sub(viewport));
    let content_w = list_area.width.saturating_sub(1).max(1);
    for (row, (index, item)) in state
        .items
        .iter()
        .enumerate()
        .skip(state.scroll_offset)
        .take(viewport)
        .enumerate()
    {
        let rect = Rect::new(list_area.x, list_area.y + row as u16, content_w, 1);
        state.rects.push((rect, index));
        let selected = index == state.selected;
        let row_style = if selected {
            Style::default()
                .bg(theme.highlight_bg)
                .fg(theme.highlight_fg)
                .add_modifier(Modifier::BOLD)
        } else {
            calendar_section_style(theme, index % 2 != 0, false).fg(theme.text)
        };
        let mut spans = Vec::new();
        if !item.when.is_empty() {
            let when_style = if selected {
                row_style
            } else {
                Style::default().fg(theme.muted)
            };
            spans.push(Span::styled(format!("{}  ", item.when), when_style));
        }
        let title_style = if selected {
            row_style
        } else if item.missing || item.conflict {
            Style::default().fg(theme.warning)
        } else if item.readonly {
            Style::default().fg(theme.muted)
        } else {
            Style::default().fg(theme.subnote)
        };
        spans.push(Span::styled(
            crate::fsutil::sanitize_for_terminal(&item.title).into_owned(),
            title_style,
        ));
        let mut badges = Vec::new();
        if state.current_resource.as_deref() == Some(item.id.as_str()) {
            badges.push("[current]");
        }
        if item.recurring {
            badges.push("[repeat]");
        }
        if item.conflict {
            badges.push("[conflict]");
        }
        if item.readonly {
            badges.push("[read-only]");
        }
        if !item.calendar.is_empty() && item.calendar != "Local" {
            let badge_style = if selected {
                row_style
            } else {
                Style::default().fg(theme.muted)
            };
            spans.push(Span::styled(
                format!(
                    "  · {}",
                    crate::fsutil::sanitize_for_terminal(&item.calendar)
                ),
                badge_style,
            ));
        }
        if !badges.is_empty() {
            let badge_style = if selected {
                row_style
            } else {
                Style::default().fg(theme.muted)
            };
            spans.push(Span::styled(format!("  {}", badges.join(" ")), badge_style));
        }
        frame.render_widget(Paragraph::new(Line::from(spans)).style(row_style), rect);
    }
    crate::ui::scrollbar::draw_scrollbar(
        frame,
        crate::ui::scrollbar::track_rect(list_area),
        state.items.len(),
        viewport,
        state.scroll_offset,
        state.items.len().saturating_sub(viewport),
        theme,
    );
}

fn render_dialog_text(
    frame: &mut Frame,
    area: Rect,
    text: &str,
    scroll: &mut usize,
    theme: &AppThemeColors,
) {
    let content = Rect::new(area.x, area.y, area.width.saturating_sub(1), area.height);
    let paragraph = Paragraph::new(text)
        .wrap(Wrap { trim: false })
        .style(theme.bg_style().fg(theme.text));
    let length = paragraph
        .line_count(content.width.max(1))
        .min(u16::MAX as usize);
    *scroll = (*scroll).min(length.saturating_sub(content.height as usize));
    frame.render_widget(paragraph.scroll((*scroll as u16, 0)), content);
    crate::ui::scrollbar::draw_scrollbar(
        frame,
        crate::ui::scrollbar::track_rect(area),
        length,
        content.height as usize,
        *scroll,
        length.saturating_sub(content.height as usize),
        theme,
    );
}

pub fn draw_widget(frame: &mut Frame, rect: Rect, app: &mut App, bottom_border: bool, strip: Rect) {
    let area = crate::ui::widget_strip_area(frame, rect, strip, bottom_border, &app.app_theme);
    if area.width < 14 || area.height < 8 {
        return;
    }
    let date = Zoned::now().date();
    let width = area.width.min(35);
    let area = Rect::new(
        area.x + (area.width - width) / 2,
        area.y + (area.height - 8) / 2,
        width,
        8,
    );
    frame.render_widget(
        Paragraph::new(format!("{} · Calendar", date.strftime("%B %Y")))
            .style(Style::default().fg(app.app_theme.accent)),
        Rect::new(area.x, area.y, area.width, 1),
    );
    weekday_header(
        frame,
        Rect::new(area.x, area.y + 1, area.width, 1),
        app.list.week_start,
        &app.app_theme,
    );
    let from = week_start(month_start(date), app.list.week_start);
    let until = from + 42.days();
    let (events, error) =
        match app
            .calendar
            .events_async(&app.storage, from, until, &app.notes_worker_pool)
        {
            Ok(Some((events, _))) => (events, false),
            Ok(None) => (&[][..], false),
            Err(_) => (&[][..], true),
        };
    for (cell, day) in month_cells(
        Rect::new(area.x, area.y + 2, area.width, 6),
        date,
        app.list.week_start,
    ) {
        let mut style = Style::default().fg(if day.month() == date.month() {
            app.app_theme.text
        } else {
            app.app_theme.muted
        });
        if events.iter().any(|e| e.on_date(day)) {
            style = style.fg(app.app_theme.accent).add_modifier(Modifier::BOLD);
        }
        if day == date {
            style = style
                .fg(app.app_theme.highlight_fg)
                .bg(app.app_theme.accent);
        }
        frame.render_widget(
            Paragraph::new(format!(
                "{:>2}{}",
                day.day(),
                if events.iter().any(|e| e.on_date(day)) {
                    "·"
                } else {
                    " "
                }
            ))
            .style(style),
            cell,
        );
    }
    if error {
        frame.render_widget(
            Paragraph::new("Calendar unavailable; open to inspect")
                .style(Style::default().fg(app.app_theme.warning)),
            Rect::new(area.x, area.y, area.width, 1),
        );
    }
}

pub fn widget_date(
    rect: Rect,
    strip: Rect,
    bottom_border: bool,
    col: u16,
    row: u16,
    start: WeekStart,
) -> Date {
    let date = Zoned::now().date();
    let area = crate::ui::widget_strip_content_area(rect, strip, bottom_border);
    if area.width < 14 || area.height < 8 {
        return date;
    }
    let width = area.width.min(35);
    let grid = Rect::new(
        area.x + (area.width - width) / 2,
        area.y + (area.height - 8) / 2 + 2,
        width,
        6,
    );
    month_cells(grid, date, start)
        .into_iter()
        .find(|(r, _)| r.contains(Position::new(col, row)))
        .map_or(date, |(_, d)| d)
}
