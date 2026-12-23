//! RFC 4791 discovery and manual, conditional CalDAV synchronization.
use super::{
    ical,
    store::{Collection, Conflict, Remote, Resource, Store},
};
use crate::{
    operation::{ErrorCode, OperationError},
    storage::Storage,
};
use anyhow::{Context, Result, bail, ensure};
use quick_xml::{NsReader, events::Event, name::ResolveResult};
use reqwest::{Client, Method, StatusCode, Url};
use serde::Serialize;
use std::{
    collections::{BTreeMap, HashSet},
    time::Duration,
};

const DAV: &str = "DAV:";
const CAL: &str = "urn:ietf:params:xml:ns:caldav";
const PROPERTIES: &str = r#"<?xml version="1.0" encoding="utf-8"?><d:propfind xmlns:d="DAV:" xmlns:c="urn:ietf:params:xml:ns:caldav"><d:prop><d:resourcetype/><d:displayname/><d:current-user-principal/><c:calendar-home-set/><d:current-user-privilege-set/><c:supported-calendar-component-set/></d:prop></d:propfind>"#;
const QUERY: &str = r#"<?xml version="1.0" encoding="utf-8"?><c:calendar-query xmlns:d="DAV:" xmlns:c="urn:ietf:params:xml:ns:caldav"><d:prop><d:getetag/><c:calendar-data/></d:prop><c:filter><c:comp-filter name="VCALENDAR"><c:comp-filter name="VEVENT"/></c:comp-filter></c:filter></c:calendar-query>"#;

pub use crate::config::CalDavAccount as Account;

pub fn validate_url(text: &str) -> Result<Url> {
    let url = Url::parse(text).context("Invalid CalDAV URL")?;
    let local = matches!(
        url.host_str(),
        Some("localhost" | "127.0.0.1" | "[::1]" | "::1")
    );
    ensure!(
        url.scheme() == "https" || (url.scheme() == "http" && local),
        "CalDAV requires HTTPS (HTTP allowed only on localhost)"
    );
    ensure!(
        url.username().is_empty()
            && url.password().is_none()
            && url.fragment().is_none()
            && url.query().is_none(),
        "CalDAV URL cannot contain credentials, query, or fragment"
    );
    Ok(url)
}

impl Account {
    pub fn validate(&self) -> Result<()> {
        validate_url(&self.url)?;
        ensure!(
            self.username.is_empty() == self.password_env.is_empty(),
            "CalDAV username and password_env must be configured together"
        );
        ensure!(
            self.password_env.is_empty()
                || self
                    .password_env
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || c == '_'),
            "Invalid CalDAV password_env name"
        );
        Ok(())
    }
}

#[derive(Clone, Debug, Default)]
struct Node {
    ns: String,
    name: String,
    text: String,
    attributes: BTreeMap<String, String>,
    children: Vec<Node>,
}

impl Node {
    fn child(&self, ns: &str, name: &str) -> Option<&Self> {
        self.children.iter().find(|c| c.ns == ns && c.name == name)
    }
    fn descendants<'a>(
        &'a self,
        ns: &'a str,
        name: &'a str,
    ) -> Box<dyn Iterator<Item = &'a Self> + 'a> {
        Box::new(self.children.iter().flat_map(move |c| {
            std::iter::once(c)
                .filter(move |c| c.ns == ns && c.name == name)
                .chain(c.descendants(ns, name))
        }))
    }
}

fn xml(source: &str) -> Result<Node> {
    ensure!(
        source.len() <= ical::MAX_BYTES,
        "CalDAV response exceeds 16 MiB"
    );
    let mut reader = NsReader::from_str(source);
    let mut version = quick_xml::XmlVersion::Implicit1_0;
    let mut stack = vec![Node::default()];
    loop {
        let (ns, event) = reader.read_resolved_event()?;
        let empty = matches!(&event, Event::Empty(_));
        match event {
            Event::Start(e) | Event::Empty(e) => {
                let namespace = match ns {
                    ResolveResult::Bound(ns) => String::from_utf8(ns.as_ref().to_vec())?,
                    ResolveResult::Unbound => String::new(),
                    ResolveResult::Unknown(_) => bail!("Undeclared XML namespace"),
                };
                let mut node = Node {
                    ns: namespace,
                    name: String::from_utf8(e.local_name().as_ref().to_vec())?,
                    ..Node::default()
                };
                for attr in e.attributes() {
                    let attr = attr?;
                    node.attributes.insert(
                        String::from_utf8(attr.key.local_name().as_ref().to_vec())?,
                        attr.decoded_and_normalized_value(version, reader.decoder())?
                            .into_owned(),
                    );
                }
                if empty {
                    stack.last_mut().context("Invalid XML")?.children.push(node);
                } else {
                    stack.push(node);
                    ensure!(stack.len() <= 32, "CalDAV XML nesting exceeds safety limit");
                }
            }
            Event::End(_) => {
                ensure!(stack.len() > 1, "Unbalanced CalDAV XML");
                let node = stack.pop().context("Invalid XML")?;
                stack.last_mut().context("Invalid XML")?.children.push(node);
            }
            Event::Text(e) => stack
                .last_mut()
                .context("Invalid XML")?
                .text
                .push_str(&e.xml_content(version)?),
            Event::CData(e) => stack
                .last_mut()
                .context("Invalid XML")?
                .text
                .push_str(&e.decode()?),
            Event::GeneralRef(e) => {
                let escaped = format!("&{};", e.decode()?);
                stack
                    .last_mut()
                    .context("Invalid XML")?
                    .text
                    .push_str(&quick_xml::escape::unescape(&escaped)?);
            }
            Event::DocType(_) => bail!("CalDAV XML document types are not allowed"),
            Event::Decl(e) => version = e.xml_version()?,
            Event::Eof => break,
            _ => {}
        }
    }
    ensure!(stack.len() == 1, "Incomplete CalDAV XML");
    let mut root = stack.pop().context("Invalid XML")?;
    ensure!(root.children.len() == 1, "Expected one CalDAV XML document");
    let root = root.children.remove(0);
    ensure!(
        root.ns == DAV && root.name == "multistatus",
        "Expected DAV:multistatus"
    );
    Ok(root)
}

struct Response {
    href: String,
    properties: Node,
}

fn responses(source: &str) -> Result<Vec<Response>> {
    let root = xml(source)?;
    ensure!(
        root.descendants(DAV, "error").next().is_none()
            && root
                .children
                .iter()
                .all(|n| n.ns == DAV
                    && matches!(n.name.as_str(), "response" | "responsedescription")),
        "Unexpected CalDAV multistatus content; no deletions applied"
    );
    let mut output = Vec::new();
    for response in root
        .children
        .iter()
        .filter(|r| r.ns == DAV && r.name == "response")
    {
        if let Some(status) = response.child(DAV, "status") {
            ensure!(
                status.text.split_whitespace().nth(1) == Some("200"),
                "CalDAV response contains a failed resource"
            );
        }
        let mut properties = Node::default();
        for propstat in response
            .children
            .iter()
            .filter(|p| p.ns == DAV && p.name == "propstat")
        {
            let status = propstat
                .child(DAV, "status")
                .context("Missing CalDAV property status")?;
            if status.text.split_whitespace().nth(1) == Some("200") {
                properties.children.extend(
                    propstat
                        .child(DAV, "prop")
                        .context("Missing CalDAV properties")?
                        .children
                        .clone(),
                );
            }
        }
        output.push(Response {
            href: response
                .child(DAV, "href")
                .context("Missing CalDAV href")?
                .text
                .trim()
                .into(),
            properties,
        });
    }
    Ok(output)
}

fn supports_events(item: &Response) -> bool {
    item.properties
        .child(CAL, "supported-calendar-component-set")
        .is_none_or(|set| {
            set.children.iter().any(|c| {
                c.ns == CAL
                    && c.name == "comp"
                    && c.attributes
                        .get("name")
                        .is_some_and(|name| name == "VEVENT")
            })
        })
}

fn report_resources(collection: &Url, source: &str) -> Result<BTreeMap<String, Remote>> {
    let mut output = BTreeMap::new();
    let mut uids = HashSet::new();
    for item in responses(source)? {
        let href = resource_url(collection, &item.href)?.to_string();
        let source = item
            .properties
            .child(CAL, "calendar-data")
            .context("Incomplete calendar-query: missing calendar-data; no deletions applied")?
            .text
            .clone();
        let etag = item
            .properties
            .child(DAV, "getetag")
            .context("Incomplete calendar-query: missing ETag; no deletions applied")?
            .text
            .trim()
            .to_owned();
        validate_etag(&etag)?;
        ensure!(
            uids.insert(ical::uid(&ical::parse(&source)?)?),
            "Duplicate CalDAV event UID; no deletions applied"
        );
        ensure!(
            output
                .insert(href.clone(), Remote { href, source, etag })
                .is_none(),
            "Duplicate CalDAV href"
        );
    }
    Ok(output)
}

fn resolve(origin: &Url, base: &Url, href: &str) -> Result<Url> {
    let url = base.join(href).context("Invalid CalDAV href")?;
    validate_url(url.as_str())?;
    ensure!(
        url.origin() == origin.origin(),
        "Cross-origin CalDAV href rejected; credentials were not sent"
    );
    Ok(url)
}

fn resource_url(collection: &Url, href: &str) -> Result<Url> {
    let url = resolve(collection, collection, href)?;
    ensure!(
        url.path().starts_with(collection.path()) && url.path() != collection.path(),
        "CalDAV event is outside its calendar collection"
    );
    Ok(url)
}

struct Connection {
    client: Client,
    origin: Url,
    username: String,
    password: Option<String>,
}

fn transport_failure(error: &reqwest::Error) -> OperationError {
    let mut failure = OperationError::new(
        if error.is_timeout() {
            ErrorCode::Timeout
        } else {
            ErrorCode::Internal
        },
        "CalDAV transport failed; pending local changes retained",
    );
    failure.details = serde_json::json!({"kind": if error.is_timeout() {
        "timeout"
    } else {
        "transport"
    }});
    failure
}

fn status_failure(operation: &str, status: StatusCode) -> OperationError {
    let authentication = matches!(status, StatusCode::UNAUTHORIZED | StatusCode::FORBIDDEN);
    let mut failure = OperationError::new(
        if authentication {
            ErrorCode::PermissionDenied
        } else {
            ErrorCode::Internal
        },
        format!(
            "CalDAV {operation} returned HTTP {}; pending local changes retained",
            status.as_u16()
        ),
    );
    failure.details = serde_json::json!({"http_status": status.as_u16(), "kind":
        if authentication { "authentication" } else if status.is_server_error() { "server" } else { "protocol" }});
    failure
}

impl Connection {
    fn new(account: &Account) -> Result<Self> {
        account.validate()?;
        let password = if account.password_env.is_empty() {
            None
        } else {
            let value = std::env::var(&account.password_env).map_err(|_| {
                OperationError::new(
                    ErrorCode::PermissionDenied,
                    format!(
                        "Set the {} environment variable before starting clin",
                        account.password_env
                    ),
                )
            })?;
            ensure!(
                !value.is_empty(),
                OperationError::new(
                    ErrorCode::PermissionDenied,
                    "CalDAV password environment variable is empty"
                )
            );
            Some(value)
        };
        Ok(Self {
            client: Client::builder()
                .redirect(reqwest::redirect::Policy::none())
                .retry(reqwest::retry::never())
                .connect_timeout(Duration::from_secs(10))
                .timeout(Duration::from_secs(30))
                .user_agent("clin-calendar")
                .build()?,
            origin: validate_url(&account.url)?,
            username: account.username.clone(),
            password,
        })
    }

    fn request(&self, method: &str, url: &Url) -> Result<reqwest::RequestBuilder> {
        resolve(&self.origin, url, url.as_str())?;
        let request = self
            .client
            .request(Method::from_bytes(method.as_bytes())?, url.clone());
        Ok(if let Some(password) = &self.password {
            request.basic_auth(&self.username, Some(password))
        } else {
            request
        })
    }

    async fn text(response: reqwest::Response) -> Result<String> {
        let bytes = crate::http::read_bounded(response, ical::MAX_BYTES)
            .await
            .map_err(|error| {
                if let Some(network) = error.downcast_ref::<reqwest::Error>() {
                    transport_failure(network).into()
                } else {
                    error
                }
            })?;
        String::from_utf8(bytes).context("CalDAV response is not UTF-8")
    }

    async fn propfind(&self, url: &Url, depth: &str) -> Result<Vec<Response>> {
        let response = self
            .request("PROPFIND", url)?
            .header("Depth", depth)
            .header("Content-Type", "application/xml; charset=utf-8")
            .body(PROPERTIES)
            .send()
            .await
            .map_err(|error| transport_failure(&error))?;
        ensure!(
            response.status().as_u16() == 207,
            status_failure("discovery", response.status())
        );
        responses(&Self::text(response).await?)
    }

    async fn discover(&self, account: &Account) -> Result<Vec<Collection>> {
        let initial = self.propfind(&self.origin, "0").await?;
        let first = initial
            .first()
            .context("CalDAV discovery returned no resources")?;
        if first
            .properties
            .child(DAV, "resourcetype")
            .is_some_and(|r| r.child(CAL, "calendar").is_some())
        {
            ensure!(
                supports_events(first),
                "This calendar does not support VEVENT"
            );
            return Ok(vec![self.collection(account, &self.origin, first)?]);
        }
        let mut home_base = self.origin.clone();
        let mut home = first
            .properties
            .child(CAL, "calendar-home-set")
            .and_then(|n| n.child(DAV, "href"))
            .map(|n| n.text.clone());
        if home.is_none()
            && let Some(principal) = first
                .properties
                .child(DAV, "current-user-principal")
                .and_then(|n| n.child(DAV, "href"))
        {
            let url = resolve(&self.origin, &self.origin, principal.text.trim())?;
            let principal = self.propfind(&url, "0").await?;
            home_base = url;
            home = principal.iter().find_map(|r| {
                r.properties
                    .child(CAL, "calendar-home-set")
                    .and_then(|n| n.child(DAV, "href"))
                    .map(|n| n.text.clone())
            });
        }
        let home = home.map_or_else(
            || Ok(self.origin.clone()),
            |href| resolve(&self.origin, &home_base, href.trim()),
        )?;
        let listing = self.propfind(&home, "1").await?;
        let mut calendars = Vec::new();
        for item in listing {
            if item
                .properties
                .child(DAV, "resourcetype")
                .is_some_and(|r| r.child(CAL, "calendar").is_some())
                && supports_events(&item)
            {
                calendars.push(self.collection(account, &home, &item)?);
            }
        }
        ensure!(
            !calendars.is_empty(),
            "No VEVENT calendars discovered; configure a calendar collection URL"
        );
        calendars.sort_by(|a, b| a.url.cmp(&b.url));
        calendars.dedup_by(|a, b| a.url == b.url);
        Ok(calendars)
    }

    fn collection(&self, account: &Account, base: &Url, item: &Response) -> Result<Collection> {
        let mut url = resolve(&self.origin, base, &item.href)?;
        if !url.path().ends_with('/') {
            url.set_path(&format!("{}/", url.path()));
        }
        let privileges = item.properties.child(DAV, "current-user-privilege-set");
        let writable = privileges.is_none_or(|p| {
            p.descendants(DAV, "write").next().is_some()
                || p.descendants(DAV, "all").next().is_some()
        });
        let name = item
            .properties
            .child(DAV, "displayname")
            .map_or_else(|| url.path().to_owned(), |n| n.text.clone());
        Ok(Collection {
            account: account.url.clone(),
            url: url.to_string(),
            name: if account.name.is_empty() {
                name
            } else {
                format!("{} / {name}", account.name)
            },
            writable,
        })
    }

    async fn report(&self, collection: &Url) -> Result<BTreeMap<String, Remote>> {
        let response = self
            .request("REPORT", collection)?
            .header("Depth", "1")
            .header("Content-Type", "application/xml; charset=utf-8")
            .body(QUERY)
            .send()
            .await
            .map_err(|error| transport_failure(&error))?;
        ensure!(
            response.status().as_u16() == 207,
            status_failure("calendar-query", response.status())
        );
        report_resources(collection, &Self::text(response).await?)
    }

    async fn get(&self, href: &Url) -> Result<Remote> {
        let response = self
            .request("GET", href)?
            .send()
            .await
            .map_err(|error| transport_failure(&error))?;
        ensure!(
            response.status() == StatusCode::OK,
            status_failure("GET", response.status())
        );
        let etag = response
            .headers()
            .get("ETag")
            .context("CalDAV GET omitted ETag")?
            .to_str()?
            .to_owned();
        validate_etag(&etag)?;
        let source = Self::text(response).await?;
        ical::uid(&ical::parse(&source)?)?;
        Ok(Remote {
            href: href.to_string(),
            source,
            etag,
        })
    }
}

fn validate_etag(etag: &str) -> Result<()> {
    ensure!(
        etag.starts_with('"')
            && etag.ends_with('"')
            && etag.len() >= 2
            && !etag.contains(['\r', '\n']),
        "CalDAV requires a strong ETag for safe writes"
    );
    Ok(())
}

#[derive(Default, Serialize)]
pub(crate) struct SyncProgress {
    pub revision: Option<String>,
    pub changed: bool,
    pub collections: usize,
    pub conflicts: usize,
    pub remote_writes: usize,
    pub remote_outcome_uncertain: bool,
    pub pending_resource: Option<String>,
}

impl SyncProgress {
    fn observe(&mut self, store: &Store) {
        let revision = store.source_revision();
        self.changed |= self.revision.as_ref().is_some_and(|old| old != &revision);
        self.revision = Some(revision);
        self.conflicts = store
            .data
            .resources
            .iter()
            .filter(|r| r.conflict.is_some())
            .count();
    }

    fn checkpoint(
        &mut self,
        storage: &Storage,
        store: &mut Store,
        data: super::store::Data,
    ) -> Result<()> {
        let publication = store.save_locked(storage, data);
        self.observe(store);
        publication
    }
}

/// Pull first, preserve conflicts, then conditionally publish each local edit with a durable checkpoint.
pub(crate) async fn sync_with_progress(
    storage: &Storage,
    accounts: &[Account],
    progress: &mut SyncProgress,
) -> Result<()> {
    let _guard = storage.calendar_guard()?;
    let mut store = Store::load(storage)?;
    progress.observe(&store);
    for account in accounts {
        let connection = Connection::new(account)?;
        for collection in connection.discover(account).await? {
            let url = validate_url(&collection.url)?;
            let mut remote = connection.report(&url).await?;
            let mut data = (*store.data).clone();
            data.collections.retain(|c| c.url != collection.url);
            data.collections.push(collection.clone());
            let mut remove = HashSet::new();
            for r in data
                .resources
                .iter_mut()
                .filter(|r| r.collection.as_deref() == Some(&collection.url))
            {
                tokio::task::yield_now().await;
                let incoming = if let Some(baseline) = &r.remote {
                    remote.remove(&baseline.href)
                } else {
                    let uid = ical::uid(&ical::parse(&r.source)?)?;
                    let href = remote.iter().find_map(|(href, item)| {
                        (ical::uid(&ical::parse(&item.source).ok()?).ok()? == uid)
                            .then(|| href.clone())
                    });
                    href.and_then(|href| remote.remove(&href))
                };
                match (&r.remote, incoming) {
                    (Some(old), Some(new)) if old.etag == new.etag => {
                        r.conflict = None;
                    }
                    (_, Some(new)) => {
                        if r.dirty()
                            && ical::parse(&r.source)?.to_string()
                                != ical::parse(&new.source)?.to_string()
                        {
                            r.conflict = Some(Conflict { remote: Some(new) });
                        } else {
                            r.source.clone_from(&new.source);
                            r.remote = Some(new);
                            r.conflict = None;
                        }
                    }
                    (Some(_), None) if !r.dirty() || r.deleted => {
                        remove.insert(r.id.clone());
                    }
                    (Some(_), None) => {
                        r.conflict = Some(Conflict { remote: None });
                    }
                    (None, None) => {}
                }
            }
            data.resources.retain(|r| !remove.contains(&r.id));
            for incoming in remote.into_values() {
                tokio::task::yield_now().await;
                let mut r = Resource::new(incoming.source.clone(), Some(collection.url.clone()));
                r.remote = Some(incoming);
                data.resources.push(r);
            }
            tokio::task::yield_now().await;
            progress.checkpoint(storage, &mut store, data)?;
            if collection.writable {
                let pending: Vec<_> = store
                    .data
                    .resources
                    .iter()
                    .filter(|r| {
                        r.collection.as_deref() == Some(&collection.url)
                            && r.dirty()
                            && r.conflict.is_none()
                    })
                    .cloned()
                    .collect();
                for r in pending {
                    let href = if let Some(remote) = &r.remote {
                        resource_url(&url, &remote.href)?
                    } else {
                        url.join(&format!("{}.ics", r.id))?
                    };
                    let mut request =
                        connection.request(if r.deleted { "DELETE" } else { "PUT" }, &href)?;
                    if let Some(remote) = &r.remote {
                        request = request.header("If-Match", &remote.etag);
                    } else {
                        request = request.header("If-None-Match", "*");
                    }
                    if !r.deleted {
                        request = request
                            .header("Content-Type", "text/calendar; charset=utf-8")
                            .body(r.source.clone());
                    }
                    // A dropped request future cannot establish whether the server applied the write.
                    progress.remote_outcome_uncertain = true;
                    progress.pending_resource = Some(r.id.clone());
                    let response = request
                        .send()
                        .await
                        .map_err(|error| transport_failure(&error))?;
                    let status = response.status();
                    if status.is_client_error() && status != StatusCode::REQUEST_TIMEOUT {
                        progress.remote_outcome_uncertain = false;
                        progress.pending_resource = None;
                    }
                    if status.is_success() {
                        progress.remote_writes += 1;
                    }
                    let mut data = (*store.data).clone();
                    if status == StatusCode::PRECONDITION_FAILED {
                        let incoming = connection.get(&href).await?;
                        data.resources
                            .iter_mut()
                            .find(|item| item.id == r.id)
                            .context("Missing sync resource")?
                            .conflict = Some(Conflict {
                            remote: Some(incoming),
                        });
                    } else if r.deleted
                        && (status.is_success()
                            || matches!(status, StatusCode::NOT_FOUND | StatusCode::GONE))
                    {
                        data.resources.retain(|item| item.id != r.id);
                    } else {
                        ensure!(
                            status.is_success(),
                            status_failure(if r.deleted { "DELETE" } else { "PUT" }, status)
                        );
                        let incoming = connection.get(&href).await?;
                        let saved = data
                            .resources
                            .iter_mut()
                            .find(|item| item.id == r.id)
                            .context("Missing sync resource")?;
                        saved.source.clone_from(&incoming.source);
                        saved.remote = Some(incoming);
                    }
                    tokio::task::yield_now().await;
                    let previous = progress.revision.clone();
                    let publication = progress.checkpoint(storage, &mut store, data);
                    if publication.is_ok() || previous != progress.revision {
                        progress.remote_outcome_uncertain = false;
                        progress.pending_resource = None;
                    }
                    publication?;
                }
            }
            progress.collections += 1;
        }
    }
    Ok(())
}

pub async fn sync(storage: &Storage, accounts: &[Account]) -> Result<String> {
    let mut progress = SyncProgress::default();
    sync_with_progress(storage, accounts, &mut progress).await?;
    Ok(if progress.conflicts == 0 {
        format!("Synced {} calendar(s)", progress.collections)
    } else {
        format!(
            "Synced {} calendar(s); {} conflict(s) retained. Select event and press c to resolve.",
            progress.collections, progress.conflicts
        )
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn remote_status_failures_distinguish_authentication_server_and_protocol_errors() {
        for (status, code, kind) in [
            (
                StatusCode::UNAUTHORIZED,
                ErrorCode::PermissionDenied,
                "authentication",
            ),
            (
                StatusCode::FORBIDDEN,
                ErrorCode::PermissionDenied,
                "authentication",
            ),
            (
                StatusCode::SERVICE_UNAVAILABLE,
                ErrorCode::Internal,
                "server",
            ),
            (StatusCode::FOUND, ErrorCode::Internal, "protocol"),
        ] {
            let failure = status_failure("discovery", status);
            assert_eq!(failure.code, code);
            assert_eq!(failure.details["kind"], kind);
            assert_eq!(failure.details["http_status"], status.as_u16());
            assert!(!failure.retryable);
        }
    }

    #[test]
    fn sync_progress_tracks_published_checkpoints_and_retains_state_on_stale_writes() {
        let root = tempfile::tempdir().unwrap();
        let storage = crate::calendar::tests::storage(root.path());
        let _guard = storage.calendar_guard().unwrap();
        let mut store = Store::load(&storage).unwrap();
        let mut progress = SyncProgress::default();
        progress.observe(&store);
        let initial = progress.revision.clone();
        let mut data = (*store.data).clone();
        data.resources.push(Resource::new(
            "BEGIN:VCALENDAR\r\nVERSION:2.0\r\nBEGIN:VEVENT\r\nUID:test\r\nDTSTART;VALUE=DATE:20261106\r\nDTEND;VALUE=DATE:20261107\r\nEND:VEVENT\r\nEND:VCALENDAR\r\n".into(), None,
        ));
        data.resources[0].conflict = Some(Conflict { remote: None });
        progress.checkpoint(&storage, &mut store, data).unwrap();
        assert!(progress.changed);
        assert_ne!(progress.revision, initial);
        assert_eq!(progress.conflicts, 1);
        let published = progress.revision.clone();
        let unchanged = (*store.data).clone();
        progress
            .checkpoint(&storage, &mut store, unchanged)
            .unwrap();
        assert_eq!(progress.revision, published);
        std::fs::write(root.path().join(".clin/calendar.json"), "external content").unwrap();
        let error = progress
            .checkpoint(&storage, &mut store, super::super::store::Data::default())
            .unwrap_err();
        assert_eq!(
            crate::operation::error_code(&error),
            ErrorCode::StaleRevision
        );
        assert_eq!(progress.revision, published);
        assert_eq!(progress.conflicts, 1);
        assert_eq!(
            std::fs::read_to_string(root.path().join(".clin/calendar.json")).unwrap(),
            "external content"
        );
    }

    fn multistatus(body: &str) -> String {
        format!(
            r#"<d:multistatus xmlns:d="DAV:" xmlns:c="urn:ietf:params:xml:ns:caldav">{body}</d:multistatus>"#
        )
    }

    fn response(href: &str, props: &str) -> String {
        format!(
            "<d:response><d:href>{href}</d:href><d:propstat><d:prop>{props}</d:prop><d:status>HTTP/1.1 200 OK</d:status></d:propstat></d:response>"
        )
    }

    #[test]
    fn parses_namespaces_entities_cdata_and_component_capabilities() {
        let items = responses(&multistatus(&response("/calendar/", r#"<d:displayname>Work &amp; Home</d:displayname><c:calendar-data><![CDATA[raw & text]]></c:calendar-data><c:supported-calendar-component-set><c:comp name="VTODO"/></c:supported-calendar-component-set>"#))).unwrap();
        assert_eq!(
            items[0].properties.child(DAV, "displayname").unwrap().text,
            "Work & Home"
        );
        assert_eq!(
            items[0]
                .properties
                .child(CAL, "calendar-data")
                .unwrap()
                .text,
            "raw & text"
        );
        assert!(!supports_events(&items[0]));
        let events = responses(&multistatus(&response("/calendar/", r#"<c:supported-calendar-component-set><c:comp name="VEVENT"/></c:supported-calendar-component-set>"#))).unwrap();
        assert!(supports_events(&events[0]));
    }

    #[test]
    fn incomplete_or_failed_reports_never_look_like_remote_deletions() {
        let url = validate_url("https://example.org/calendar/").unwrap();
        for source in [
            multistatus("<d:error><c:valid-filter/></d:error>"),
            multistatus("<d:unexpected/>"),
            multistatus(&response(
                "/calendar/a.ics",
                "<d:getetag>&quot;v1&quot;</d:getetag>",
            )),
            multistatus(
                "<d:response><d:href>/calendar/a.ics</d:href><d:status>HTTP/1.1 403 Forbidden</d:status></d:response>",
            ),
            "<!DOCTYPE xml><d:multistatus xmlns:d=\"DAV:\"/>".into(),
            "<d:multistatus xmlns:d=\"DAV:\">".into(),
        ] {
            assert!(report_resources(&url, &source).is_err(), "{source}");
        }
        assert!(report_resources(&url, &multistatus("")).unwrap().is_empty());
        let props = "<d:getetag>&quot;v1&quot;</d:getetag><c:calendar-data><![CDATA[BEGIN:VCALENDAR\r\nVERSION:2.0\r\nBEGIN:VEVENT\r\nUID:duplicate\r\nDTSTART:20261023T090000Z\r\nEND:VEVENT\r\nEND:VCALENDAR\r\n]]></c:calendar-data>";
        let duplicate = multistatus(&format!(
            "{}{}",
            response("a.ics", props),
            response("b.ics", props)
        ));
        assert!(report_resources(&url, &duplicate).is_err());
    }

    #[test]
    fn hrefs_and_etags_cannot_escape_write_boundaries() {
        let url = validate_url("https://example.org/calendar/").unwrap();
        assert!(resource_url(&url, "a.ics").is_ok());
        for href in [
            "https://elsewhere.org/calendar/a.ics",
            "../a.ics",
            "/calendar-other/a.ics",
            "?secret",
            "https://user:password@example.org/calendar/a.ics",
        ] {
            assert!(resource_url(&url, href).is_err(), "{href}");
        }
        for etag in ["W/\"weak\"", "unquoted", "\"bad\r\nvalue\""] {
            assert!(validate_etag(etag).is_err());
        }
    }
}
