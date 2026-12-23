//! Per-vault events. Note associations live in note properties so renames retain them.
use super::ical::{self, Occurrence};
use crate::operation::{ErrorCode, OperationError};
use crate::storage::Storage;
use anyhow::{Context, Result, ensure};
use jiff::civil::Date;
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeMap,
    fs,
    io::Read,
    path::Path,
    sync::{Arc, mpsc},
};

const STORE_LIMIT: usize = 64 * 1024 * 1024;
pub const NOTE_PROPERTY: &str = "calendar-events";

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Collection {
    pub account: String,
    pub url: String,
    pub name: String,
    pub writable: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Remote {
    pub href: String,
    pub etag: String,
    pub source: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Conflict {
    pub remote: Option<Remote>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Resource {
    pub id: String,
    pub source: String,
    pub collection: Option<String>,
    pub remote: Option<Remote>,
    pub deleted: bool,
    pub conflict: Option<Conflict>,
}

impl Resource {
    pub fn new(source: String, collection: Option<String>) -> Self {
        Self {
            id: uuid::Uuid::new_v4().to_string(),
            source,
            collection,
            remote: None,
            deleted: false,
            conflict: None,
        }
    }

    pub fn dirty(&self) -> bool {
        self.deleted || self.remote.as_ref().is_none_or(|r| r.source != self.source)
    }

    pub(crate) fn recurring(&self) -> Result<bool> {
        Ok(ical::parse(&self.source)?
            .components
            .iter()
            .any(|component| {
                component.name == "VEVENT"
                    && component.properties.iter().any(|property| {
                        matches!(
                            property.name.as_str(),
                            "RRULE" | "RDATE" | "EXDATE" | "RECURRENCE-ID"
                        )
                    })
            }))
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Data {
    pub version: u32,
    pub resources: Vec<Resource>,
    pub collections: Vec<Collection>,
}

impl Default for Data {
    fn default() -> Self {
        Self {
            version: 1,
            resources: Vec::new(),
            collections: Vec::new(),
        }
    }
}

impl Data {
    pub(crate) fn import_events(
        &mut self,
        sources: Vec<String>,
        cancelled: &std::sync::atomic::AtomicBool,
    ) -> Result<Vec<String>> {
        let mut known = BTreeMap::new();
        for resource in self
            .resources
            .iter()
            .filter(|resource| !resource.deleted && resource.collection.is_none())
        {
            ensure!(
                !cancelled.load(std::sync::atomic::Ordering::Relaxed),
                OperationError::new(ErrorCode::Interrupted, "Calendar import cancelled")
            );
            let document = ical::parse(&resource.source)?;
            ensure!(
                known
                    .insert(ical::uid(&document)?, document.to_string())
                    .is_none(),
                OperationError::new(
                    ErrorCode::AmbiguousTarget,
                    "Local calendar contains duplicate event UIDs"
                )
            );
        }
        let mut additions = Vec::new();
        for source in sources {
            ensure!(
                !cancelled.load(std::sync::atomic::Ordering::Relaxed),
                OperationError::new(ErrorCode::Interrupted, "Calendar import cancelled")
            );
            let document = ical::parse(&source)?;
            let uid = ical::uid(&document)?;
            let source = document.to_string();
            if let Some(existing) = known.get(&uid) {
                ensure!(
                    *existing == source,
                    OperationError::new(
                        ErrorCode::StaleRevision,
                        format!(
                            "Event UID {uid} already exists with different content; existing event retained"
                        )
                    )
                );
                continue;
            }
            known.insert(uid, source.clone());
            additions.push(Resource::new(source, None));
        }
        let ids = additions
            .iter()
            .map(|resource| resource.id.clone())
            .collect();
        self.resources.extend(additions);
        Ok(ids)
    }

    pub(crate) fn export_events(
        &self,
        cancelled: &std::sync::atomic::AtomicBool,
    ) -> Result<(String, usize)> {
        ensure!(
            !cancelled.load(std::sync::atomic::Ordering::Relaxed),
            OperationError::new(ErrorCode::Interrupted, "Calendar export cancelled")
        );
        let mut out = ical::parse(
            "BEGIN:VCALENDAR\r\nVERSION:2.0\r\nPRODID:-//clin//Calendar//EN\r\nEND:VCALENDAR\r\n",
        )?;
        let mut count = 0;
        let mut zones = BTreeMap::new();
        let mut uids = std::collections::HashSet::new();
        for r in self.resources.iter().filter(|r| !r.deleted) {
            ensure!(
                !cancelled.load(std::sync::atomic::Ordering::Relaxed),
                OperationError::new(ErrorCode::Interrupted, "Calendar export cancelled")
            );
            ensure!(
                uids.insert(ical::uid(&ical::parse(&r.source)?)?),
                OperationError::new(
                    ErrorCode::AmbiguousTarget,
                    "Calendars contain duplicate event UIDs; export would be ambiguous"
                )
            );
            for c in ical::parse(&r.source)?.components {
                if c.name == "VTIMEZONE" {
                    let id = ical::value(&c, "TZID")
                        .context("VTIMEZONE requires TZID")?
                        .to_owned();
                    let source = ical::Document {
                        properties: Vec::new(),
                        components: vec![c.clone()],
                    }
                    .to_string();
                    if let Some(previous) = zones.insert(id, source.clone()) {
                        ensure!(
                            previous == source,
                            OperationError::new(
                                ErrorCode::AmbiguousTarget,
                                "Calendars contain conflicting timezone definitions"
                            )
                        );
                        continue;
                    }
                }
                out.components.push(c);
            }
            count += 1;
        }
        let source = out.to_string();
        ensure!(
            source.len() <= ical::MAX_BYTES,
            "Export exceeds 16 MiB; existing file retained"
        );
        Ok((source, count))
    }

    pub(crate) fn resource(&self, id: &str) -> Result<&Resource> {
        self.resources
            .iter()
            .find(|resource| resource.id == id)
            .ok_or_else(|| {
                OperationError::new(ErrorCode::NotFound, "Event no longer exists").into()
            })
    }

    fn writable_collection(
        &self,
        url: Option<&str>,
        accounts: &[super::dav::Account],
    ) -> Result<()> {
        if let Some(url) = url {
            ensure!(
                self.collections
                    .iter()
                    .any(|collection| collection.url == url
                        && collection.writable
                        && accounts
                            .iter()
                            .any(|account| account.url == collection.account)),
                OperationError::new(
                    ErrorCode::PermissionDenied,
                    "Calendar is read-only or no longer configured"
                )
            );
        }
        Ok(())
    }

    pub(crate) fn editable(
        &self,
        resource: &Resource,
        accounts: &[super::dav::Account],
    ) -> Result<()> {
        ensure!(
            resource.conflict.is_none(),
            OperationError::new(
                ErrorCode::StaleRevision,
                "Resolve this event's sync conflict first (c)"
            )
        );
        self.writable_collection(resource.collection.as_deref(), accounts)
    }

    pub(crate) fn create_event(
        &mut self,
        draft: &ical::Draft,
        collection: Option<String>,
        accounts: &[super::dav::Account],
    ) -> Result<String> {
        self.writable_collection(collection.as_deref(), accounts)?;
        let resource = Resource::new(draft.build(None)?, collection);
        let id = resource.id.clone();
        self.resources.push(resource);
        Ok(id)
    }

    pub(crate) fn update_event(
        &mut self,
        id: &str,
        draft: &ical::Draft,
        accounts: &[super::dav::Account],
    ) -> Result<()> {
        let resource = self.resource(id)?;
        self.editable(resource, accounts)?;
        ensure!(
            !resource.deleted,
            OperationError::new(ErrorCode::InvalidInput, "Event is pending deletion")
        );
        if ical::Draft::from_source(&resource.source)? == *draft {
            return Ok(());
        }
        let source = draft.build(Some(&resource.source))?;
        self.resources
            .iter_mut()
            .find(|resource| resource.id == id)
            .expect("event checked")
            .source = source;
        Ok(())
    }

    pub(crate) fn delete_event(
        &mut self,
        id: &str,
        accounts: &[super::dav::Account],
    ) -> Result<()> {
        let resource = self.resource(id)?;
        self.editable(resource, accounts)?;
        if resource.remote.is_some() {
            self.resources
                .iter_mut()
                .find(|resource| resource.id == id)
                .expect("event checked")
                .deleted = true;
        } else {
            self.resources.retain(|resource| resource.id != id);
        }
        Ok(())
    }

    pub(crate) fn resolve_conflict(&mut self, id: &str, keep_local: bool) -> Result<()> {
        let resource = self
            .resources
            .iter_mut()
            .find(|resource| resource.id == id)
            .ok_or_else(|| OperationError::new(ErrorCode::NotFound, "Event no longer exists"))?;
        if !keep_local
            && let Some(remote) = resource
                .conflict
                .as_ref()
                .and_then(|conflict| conflict.remote.as_ref())
        {
            ical::uid(&ical::parse(&remote.source)?)?;
        }
        let conflict = resource.conflict.take().ok_or_else(|| {
            OperationError::new(ErrorCode::InvalidInput, "No conflict for this event")
        })?;
        if keep_local {
            resource.remote = conflict.remote;
            if resource.deleted && resource.remote.is_none() {
                self.resources.retain(|resource| resource.id != id);
            }
        } else if let Some(remote) = conflict.remote {
            resource.source.clone_from(&remote.source);
            resource.remote = Some(remote);
            resource.deleted = false;
        } else {
            self.resources.retain(|resource| resource.id != id);
        }
        Ok(())
    }
}

pub struct Store {
    pub data: Arc<Data>,
    baseline: Option<Vec<u8>>,
}

fn read_store(storage: &Storage) -> Result<Option<Vec<u8>>> {
    match fs::symlink_metadata(storage.data_dir.join(".clin")) {
        Ok(metadata) => ensure!(
            metadata.is_dir() && !metadata.file_type().is_symlink(),
            crate::operation::OperationError::new(
                crate::operation::ErrorCode::InvalidInput,
                "Calendar support directory must be a real directory",
            )
        ),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error.into()),
    }
    let path = storage.data_dir.join(".clin/calendar.json");
    match fs::symlink_metadata(&path) {
        Ok(metadata) => ensure!(
            metadata.is_file() && !metadata.file_type().is_symlink(),
            "Calendar store must be a regular non-symlink file"
        ),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error.into()),
    }
    let mut bytes = Vec::new();
    fs::File::open(path)?
        .take((STORE_LIMIT + 1) as u64)
        .read_to_end(&mut bytes)?;
    ensure!(bytes.len() <= STORE_LIMIT, "Calendar store exceeds 64 MiB");
    Ok(Some(bytes))
}

impl Store {
    pub(crate) fn source_revision(&self) -> String {
        crate::storage::documents::source_revision(self.baseline.as_deref().unwrap_or_default())
    }

    pub(crate) fn check_revision(&self, expected: &str) -> Result<()> {
        crate::storage::documents::check_source_revision(&self.source_revision(), expected)
    }

    pub(crate) fn check_current(&self, storage: &Storage) -> Result<()> {
        ensure!(
            read_store(storage)? == self.baseline,
            OperationError::new(
                ErrorCode::StaleRevision,
                "Calendar changed on disk; reload before saving"
            )
        );
        Ok(())
    }

    pub fn load(storage: &Storage) -> Result<Self> {
        let baseline = read_store(storage)?;
        let data: Data = baseline
            .as_ref()
            .map(|b| serde_json::from_slice(b))
            .transpose()
            .context("Cannot read calendar store; original retained")?
            .unwrap_or_default();
        ensure!(
            data.version == 1,
            crate::operation::OperationError::new(
                crate::operation::ErrorCode::Unsupported,
                "Unsupported calendar store version; original retained",
            )
        );
        let mut ids = std::collections::HashSet::new();
        for r in &data.resources {
            ensure!(
                ids.insert(&r.id) && uuid::Uuid::parse_str(&r.id).is_ok(),
                "Invalid or duplicate calendar resource ID"
            );
            ical::uid(&ical::parse(&r.source)?)?;
        }
        Ok(Self {
            data: Arc::new(data),
            baseline,
        })
    }

    /// Caller holds calendar_guard through read/modify/write, including a sync's network requests.
    pub fn save_locked(&mut self, storage: &Storage, data: Data) -> Result<()> {
        self.check_current(storage)?;
        if data == *self.data {
            return Ok(());
        }
        let bytes = serde_json::to_vec_pretty(&data)?;
        ensure!(bytes.len() <= STORE_LIMIT, "Calendar store exceeds 64 MiB");
        let publication = crate::fsutil::atomic_write_with_mode(
            &storage.data_dir.join(".clin/calendar.json"),
            &bytes,
            0o600,
        );
        if publication.is_ok()
            || publication.as_ref().err().is_some_and(|error| {
                error.downcast_ref::<OperationError>().is_some_and(|error| {
                    error.code == ErrorCode::PartialCompletion && error.details["published"] == true
                })
            })
        {
            self.data = Arc::new(data);
            self.baseline = Some(bytes);
        }
        publication
    }
}

#[derive(Default)]
pub struct Service {
    pub store: Option<Store>,
    cache: Option<(Date, Date, Vec<Occurrence>, Vec<String>)>,
    job: Option<mpsc::Receiver<Result<String>>>,
    revision: u64,
    event_job: Option<EventJob>,
    event_error: Option<String>,
}

struct EventJob {
    from: Date,
    until: Date,
    revision: u64,
    cancel: std::sync::Arc<std::sync::atomic::AtomicBool>,
    receiver: mpsc::Receiver<Result<EventResult>>,
}

struct EventResult {
    events: Vec<Occurrence>,
    warnings: Vec<String>,
    initial_store: Option<Store>,
}
impl Drop for EventJob {
    fn drop(&mut self) {
        self.cancel
            .store(true, std::sync::atomic::Ordering::Relaxed);
    }
}

impl Service {
    pub fn ensure_loaded(&mut self, storage: &Storage) -> Result<()> {
        if self.store.is_none() {
            self.store = Some(Store::load(storage)?);
            self.event_job = None;
            self.event_error = None;
        }
        Ok(())
    }

    pub fn data(&self) -> &Data {
        &self.store.as_ref().expect("calendar loaded").data
    }

    pub fn reload(&mut self, storage: &Storage) -> Result<()> {
        let store = Store::load(storage)?;
        self.store = Some(store);
        self.cache = None;
        self.revision = self.revision.wrapping_add(1);
        self.event_job = None;
        self.event_error = None;
        Ok(())
    }

    pub fn busy(&self) -> bool {
        self.job.is_some()
    }

    pub fn update<T>(
        &mut self,
        storage: &Storage,
        edit: impl FnOnce(&mut Data) -> Result<T>,
    ) -> Result<T> {
        ensure!(
            !self.busy(),
            OperationError::new(ErrorCode::Busy, "Calendar sync in progress")
        );
        self.ensure_loaded(storage)?;
        let _guard = storage.calendar_guard()?;
        let store = self.store.as_mut().expect("calendar loaded");
        let mut data = (*store.data).clone();
        let result = edit(&mut data)?;
        let publication = store.save_locked(storage, data);
        self.cache = None;
        self.revision = self.revision.wrapping_add(1);
        self.event_job = None;
        self.event_error = None;
        publication?;
        Ok(result)
    }

    pub(crate) fn revision(&self) -> u64 {
        self.revision
    }
    pub(crate) fn render_pending(&self) -> bool {
        self.event_job.is_some()
    }

    pub(crate) fn poll_events(&mut self) -> bool {
        let Some(job) = &self.event_job else {
            return false;
        };
        let result = match job.receiver.try_recv() {
            Ok(result) => result,
            Err(mpsc::TryRecvError::Empty) => return false,
            Err(mpsc::TryRecvError::Disconnected) => {
                Err(anyhow::anyhow!("Calendar rendering worker stopped"))
            }
        };
        let job = self.event_job.take().expect("calendar request exists");
        if job.revision == self.revision {
            match result {
                Ok(result) => {
                    if let Some(store) = result.initial_store {
                        self.store = Some(store);
                    }
                    self.cache = Some((job.from, job.until, result.events, result.warnings))
                }
                Err(error) => self.event_error = Some(format!("{error:#}")),
            }
        }
        true
    }

    pub(crate) fn events_async(
        &mut self,
        storage: &Storage,
        from: Date,
        until: Date,
        pool: &rayon::ThreadPool,
    ) -> Result<Option<(&[Occurrence], &[String])>> {
        let cached = self
            .cache
            .as_ref()
            .is_some_and(|(a, b, _, _)| *a == from && *b == until);
        if !cached {
            if let Some(error) = &self.event_error {
                anyhow::bail!("{error}");
            }
            if self
                .event_job
                .as_ref()
                .is_none_or(|job| job.from != from || job.until != until)
            {
                let (sender, receiver) = mpsc::sync_channel(1);
                let cancel = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
                let token = cancel.clone();
                let storage = storage.clone();
                let data = self.store.as_ref().map(|store| store.data.clone());
                self.event_job = Some(EventJob {
                    from,
                    until,
                    revision: self.revision,
                    cancel,
                    receiver,
                });
                pool.spawn(move || {
                    let result = (|| {
                        anyhow::ensure!(
                            !token.load(std::sync::atomic::Ordering::Relaxed),
                            "Calendar rendering cancelled"
                        );
                        let initial_store = if data.is_none() {
                            Some(Store::load(&storage)?)
                        } else {
                            None
                        };
                        let snapshot = data
                            .as_deref()
                            .or_else(|| initial_store.as_ref().map(|store| store.data.as_ref()))
                            .expect("calendar snapshot loaded");
                        let (events, warnings) = expand_events(snapshot, from, until, &token)?;
                        Ok(EventResult {
                            events,
                            warnings,
                            initial_store,
                        })
                    })();
                    if !token.load(std::sync::atomic::Ordering::Relaxed) {
                        let _ = sender.send(result);
                    }
                });
            }
            return Ok(None);
        }
        let (_, _, events, warnings) = self.cache.as_ref().expect("calendar cache checked");
        Ok(Some((events, warnings)))
    }

    pub fn import(&mut self, storage: &Storage, path: &Path) -> Result<usize> {
<<<<<<< HEAD
        let source = crate::storage::documents::read_bounded_text(path, ical::MAX_BYTES)?;
        let cancelled = std::sync::atomic::AtomicBool::new(false);
        let resources = ical::prepare_import(&source, &cancelled)?;
=======
        let mut source = String::new();
        fs::File::open(path)?
            .take((ical::MAX_BYTES + 1) as u64)
            .read_to_string(&mut source)?;
        let resources = ical::split_import(&source)?;
        // Validate every series before committing any of the import.
        for source in &resources {
            ical::Draft::from_source(source)?;
            let date = jiff::Zoned::now().date();
            ical::occurrences(
                source,
                "import",
                date,
                date.tomorrow().context("Date out of range")?,
            )?;
        }
>>>>>>> origin/main
        self.update(storage, |data| {
            data.import_events(resources, &cancelled)
                .map(|ids| ids.len())
        })
    }

    pub fn export(&mut self, storage: &Storage, path: &Path) -> Result<usize> {
        self.ensure_loaded(storage)?;
<<<<<<< HEAD
        let (source, count) = self
            .data()
            .export_events(&std::sync::atomic::AtomicBool::new(false))?;
=======
        let (source, count) = ical::export(
            self.data()
                .resources
                .iter()
                .filter(|record| !record.deleted)
                .map(|record| record.source.as_str()),
        )?;
        ensure!(
            source.len() <= ical::MAX_BYTES,
            "Export exceeds 16 MiB; existing file retained"
        );
>>>>>>> origin/main
        crate::fsutil::atomic_create(path, source.as_bytes())
            .context("Export requires a new file path; existing files are never overwritten")?;
        Ok(count)
    }

    pub fn sync(&mut self, storage: &Storage, accounts: Vec<super::dav::Account>) -> Result<()> {
        ensure!(!self.busy(), "Calendar sync already running");
        ensure!(
            !accounts.is_empty(),
            "Configure [[calendar.caldav]] first; see docs/CALENDAR.md"
        );
        self.ensure_loaded(storage)?;
        let storage = storage.clone();
        let (tx, rx) = mpsc::channel();
        std::thread::Builder::new()
            .name("calendar-sync".into())
            .spawn(move || {
                let result = (|| {
                    let runtime = tokio::runtime::Builder::new_current_thread()
                        .enable_all()
                        .build()?;
                    runtime.block_on(super::dav::sync(&storage, &accounts))
                })();
                let _ = tx.send(result);
            })?;
        self.job = Some(rx);
        Ok(())
    }

    pub fn poll(&mut self, storage: &Storage) -> Option<Result<String>> {
        let result = match self.job.as_ref()?.try_recv() {
            Ok(result) => result,
            Err(mpsc::TryRecvError::Empty) => return None,
            Err(mpsc::TryRecvError::Disconnected) => {
                Err(anyhow::anyhow!("Calendar sync worker stopped"))
            }
        };
        self.job = None;
        Some(match self.reload(storage) {
            Ok(()) => result,
            Err(error) => Err(error),
        })
    }
}

pub(crate) fn expand_events(
    data: &Data,
    from: Date,
    until: Date,
    cancel: &std::sync::atomic::AtomicBool,
) -> Result<(Vec<Occurrence>, Vec<String>)> {
    let mut events = Vec::new();
    let mut warnings = Vec::new();
    for resource in data.resources.iter().filter(|resource| !resource.deleted) {
        if cancel.load(std::sync::atomic::Ordering::Relaxed) {
            anyhow::bail!("Calendar rendering cancelled");
        }
        match ical::occurrences(&resource.source, &resource.id, from, until) {
            Ok(items) => {
                let remaining = 10_000_usize.saturating_sub(events.len());
                if items.len() > remaining {
                    events.extend(items.into_iter().take(remaining));
                    warnings.push(
                        "Calendar occurrence total exceeded 10000; narrow the date range".into(),
                    );
                    break;
                }
                events.extend(items);
            }
            Err(error) => warnings.push(format!(
                "{}: {error:#} (source retained; export available)",
                resource.id
            )),
        }
    }
    events.sort_by_cached_key(|event| {
        (
            event.start,
            !event.all_day,
            event.title.clone(),
            event.resource.clone(),
        )
    });
    Ok((events, warnings))
}

#[cfg(test)]
pub fn note_links(storage: &Storage) -> Result<BTreeMap<String, Vec<String>>> {
    note_links_cancelled(storage, &std::sync::atomic::AtomicBool::new(false))
}

pub(crate) fn note_links_cancelled(
    storage: &Storage,
    cancel: &std::sync::atomic::AtomicBool,
) -> Result<BTreeMap<String, Vec<String>>> {
    let metadata = storage.load_vault_metadata(cancel)?;
    let mut links: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for file in metadata.files() {
        if let Ok(properties) = file.properties()
            && let Some(ids) = properties
                .get(NOTE_PROPERTY)
                .and_then(serde_yaml_ng::Value::as_sequence)
        {
            for id in ids.iter().filter_map(serde_yaml_ng::Value::as_str) {
                links
                    .entry(id.to_owned())
                    .or_default()
                    .push(file.id.clone());
            }
        }
    }
    Ok(links)
}

pub fn toggle_note_link(storage: &Storage, note: &str, resource: &str) -> Result<()> {
    edit_note_link(storage, note, resource, None)
}

pub fn set_note_link(storage: &Storage, note: &str, resource: &str, linked: bool) -> Result<()> {
    edit_note_link(storage, note, resource, Some(linked))
}

fn edit_note_link(
    storage: &Storage,
    note: &str,
    resource: &str,
    linked: Option<bool>,
) -> Result<()> {
    let baseline = storage.load_document(note)?;
    let ids = note_link_ids(baseline.source())?;
    let linked = linked.unwrap_or_else(|| !ids.iter().any(|id| id == resource));
    storage.save_properties(&baseline, &note_link_changes(ids, resource, linked))?;
    Ok(())
}

pub(crate) fn note_link_ids(source: &str) -> Result<Vec<String>> {
    let parsed = crate::frontmatter::properties::PropertyDocument::parse(source)?;
    let ids = match parsed.properties.get(NOTE_PROPERTY) {
        None => Vec::new(),
        Some(value) => value
            .as_sequence()
            .context("calendar-events must be a list of event IDs")?
            .clone(),
    };
    ensure!(
        ids.iter().all(|v| v.as_str().is_some()),
        "calendar-events must contain strings"
    );
    Ok(ids
        .into_iter()
        .map(|id| id.as_str().expect("string checked").to_owned())
        .collect())
}

pub(crate) fn note_link_changes(
    mut ids: Vec<String>,
    resource: &str,
    linked: bool,
) -> Vec<(String, Option<serde_yaml_ng::Value>)> {
    if ids.iter().any(|id| id == resource) == linked {
        return Vec::new();
    }
    if linked {
        ids.push(resource.to_owned());
    } else {
        ids.retain(|id| id != resource);
    }
    vec![(
        NOTE_PROPERTY.into(),
        (!ids.is_empty()).then(|| {
            serde_yaml_ng::Value::Sequence(
                ids.into_iter().map(serde_yaml_ng::Value::String).collect(),
            )
        }),
    )]
}
