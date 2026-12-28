//! The collections of a service (`Service::collections`): items created, read, changed and deleted by the calls, with no
//! rule written. Held in memory alone, from the examples of the configuration; never written back to it.
//!
//! For a collection at `/orders/{id}`, whose items hold their identifier in the field `id`:
//!
//! | Call | The item exists | It does not |
//! |---|---|---|
//! | `GET`, `HEAD /orders` | 200, every item, in the order of their creation | 200, `[]` |
//! | `POST /orders`, with an `id` | 409 | 201, the item and its `Location` |
//! | `POST /orders`, without one | | 201, with a new `id` |
//! | `GET`, `HEAD /orders/7` | 200, the item | 404 |
//! | `PUT /orders/7` | 200, the item replaced, its `id` kept | 404 |
//! | `PATCH /orders/7` | 200, the item merged with the body (RFC 7396), its `id` kept | 404 |
//! | `DELETE /orders/7` | 204 | 404 |
//! | any other method on these paths | 405, with `Allow` | 405 |
//!
//! A body that is no JSON object is refused (400), an item or a collection past its bound too (413, 507): nothing is
//! changed then. A new identifier is the number after the highest one the collection ever held; once an item has a text
//! for identifier, it is a UUID. An example without one is given one the same way.
//!
//! **The rules first.** A collection answers the calls that no rule of the service does: a rule gives the error that a
//! test needs on one of them.
//!
//! **What an answer holds.** An answer on its way to a client that reads slowly keeps its bytes, which the next call may
//! have replaced in the collection: the answers of every collection hold `MAX_SENT_BYTES` together. Past that, a call is
//! answered 503 and changes nothing. The lists sent of a collection that did not change are one.
//!
//! **Back to the examples.** A change of the service, of its name or of its group, a configuration replaced
//! (`MockStore::on_change`), a restart, and the reset of the API. A call read before its service changed finds the
//! examples it was read with, and keeps nothing.
use crate::engine::matcher::{PatternSegment, pattern_segments};
use crate::models::{Collection, Service};
use crate::store::ConfigChange;
use axum::body::Bytes;
use axum::http::StatusCode;
use serde_json::{Map, Value};
use std::collections::{BTreeMap, HashMap};
use std::sync::{Arc, Mutex, MutexGuard, Weak};
use tokio::sync::{OwnedSemaphorePermit, Semaphore};

/// The most one item weighs, as JSON.
pub const MAX_ITEM_BYTES: usize = 1024 * 1024;
/// The most items of a collection, and what they weigh together.
pub const MAX_ITEMS: usize = 10_000;
pub const MAX_BYTES: usize = 10 * 1024 * 1024;
/// What the collections of every service weigh together, `ITEM_OVERHEAD` for each item included.
pub const MAX_ALL_BYTES: usize = 128 * 1024 * 1024;
/// About what an item takes in memory beside its JSON: its identifier twice, and its places.
const ITEM_OVERHEAD: usize = 256;
/// What the answers on their way to the clients weigh together.
const MAX_SENT_BYTES: usize = 32 * 1024 * 1024;
/// The longest identifier: it is a segment of a path.
const MAX_ID_CHARS: usize = 200;

const ON_THE_COLLECTION: &str = "GET, HEAD, POST";
const ON_AN_ITEM: &str = "GET, HEAD, PUT, PATCH, DELETE";

/// What a call did, for the request log.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
pub enum Act {
    Listed,
    Read,
    Created,
    Replaced,
    Changed,
    Deleted,
    NotFound,
    Refused,
}

/// What a call did to a collection: its path as the configuration writes it, and the item when there is one.
#[derive(Debug, Clone, PartialEq, serde::Serialize)]
pub struct Done {
    pub collection: String,
    pub act: Act,
    pub id: Option<String>,
}

#[derive(Debug)]
pub struct Answer {
    pub status: StatusCode,
    /// JSON.
    pub body: Option<Bytes>,
    /// The path of the item created, under the one of the collection.
    pub created: Option<String>,
    pub allow: Option<&'static str>,
    pub act: Act,
    pub id: Option<String>,
}

impl Answer {
    fn with(status: StatusCode, act: Act, id: Option<&str>, body: Option<Bytes>) -> Self {
        Self {
            status,
            body,
            created: None,
            allow: None,
            act,
            id: id.map(str::to_string),
        }
    }

    fn refused(status: StatusCode, why: &str) -> Self {
        let body = serde_json::json!({ "error": why }).to_string();
        Self::with(status, Act::Refused, None, Some(body.into()))
    }

    fn not_found(id: &str) -> Self {
        let body = serde_json::json!({ "error": "No item has this identifier." }).to_string();
        let body = Some(body.into());
        Self::with(StatusCode::NOT_FOUND, Act::NotFound, Some(id), body)
    }

    fn too_large() -> Self {
        Self::refused(
            StatusCode::PAYLOAD_TOO_LARGE,
            "An item of this collection is at most 1 MiB of JSON.",
        )
    }
}

/// What an answer holds until it is sent, and its share of `MAX_SENT_BYTES`.
struct Sent {
    json: Bytes,
    _share: OwnedSemaphorePermit,
}

impl AsRef<[u8]> for Sent {
    fn as_ref(&self) -> &[u8] {
        &self.json
    }
}

/// The same bytes for several answers, whose share is given back with the last one.
struct Shared(Arc<Sent>);

impl AsRef<[u8]> for Shared {
    fn as_ref(&self) -> &[u8] {
        &self.0.json
    }
}

/// `MAX_SENT_BYTES`, less what the answers on their way hold.
#[derive(Clone)]
struct Sending(Arc<Semaphore>);

impl Default for Sending {
    fn default() -> Self {
        Self(Arc::new(Semaphore::new(MAX_SENT_BYTES)))
    }
}

impl Sending {
    fn share(&self, bytes: usize) -> Result<OwnedSemaphorePermit, Answer> {
        let share = u32::try_from(bytes).ok();
        share
            .and_then(|bytes| self.0.clone().try_acquire_many_owned(bytes).ok())
            .ok_or_else(|| {
                Answer::refused(
                    StatusCode::SERVICE_UNAVAILABLE,
                    "Too many answers of the collections are being sent: retry in a moment.",
                )
            })
    }

    fn item(&self, json: &Bytes) -> Result<Bytes, Answer> {
        let sent = Sent {
            json: json.clone(),
            _share: self.share(json.len())?,
        };
        Ok(Bytes::from_owner(sent))
    }
}

/// What is written, without the room a text grows by.
fn json_of(item: Value) -> Bytes {
    item.to_string().into_bytes().into_boxed_slice().into()
}

/// The segments of the path of a collection, and the field that holds its identifiers: `["orders"]` and `id` for
/// `/orders/{id}`. `None` when the path does not end with its only parameter.
pub fn parts_of(path: &str) -> Option<(Vec<String>, String)> {
    let mut segments = pattern_segments(path);
    let Some(PatternSegment::Param(field)) = segments.pop() else {
        return None;
    };
    let literals = segments.into_iter().map(|segment| match segment {
        PatternSegment::Literal(text) => Some(text),
        _ => None,
    });
    Some((literals.collect::<Option<_>>()?, field)).filter(|(_, field)| !field.is_empty())
}

/// An identifier as a path writes it: a whole number, or a text that is one segment of a path.
pub fn id_text(id: &Value) -> Option<String> {
    let text = match id {
        Value::Number(number) if number.is_i64() || number.is_u64() => number.to_string(),
        Value::String(text) => text.clone(),
        _ => return None,
    };
    let is_one = !matches!(text.as_str(), "" | "." | "..") && text.chars().count() <= MAX_ID_CHARS;
    (is_one && !text.contains(|c: char| c == '/' || c.is_control())).then_some(text)
}

/// Changes `target` as a merge patch says (RFC 7396).
fn merge(target: &mut Value, patch: Value) {
    let Value::Object(patch) = patch else {
        *target = patch;
        return;
    };
    if !target.is_object() {
        *target = Value::Object(Map::new());
    }
    let Value::Object(target) = target else {
        return;
    };
    for (name, value) in patch {
        match value {
            Value::Null => {
                target.remove(&name);
            }
            value => merge(target.entry(name).or_insert(Value::Null), value),
        }
    }
}

/// The items of a collection, each as the JSON it is answered with.
#[derive(Default)]
struct Items {
    by_place: BTreeMap<u64, (String, Bytes)>,
    places: HashMap<String, u64>,
    next_place: u64,
    bytes: usize,
    /// The highest number an item ever had for identifier.
    highest: u64,
    /// An item had a text for identifier: the next ones are given one.
    texts: bool,
    /// The list of them all, while an answer holds it.
    listed: Weak<Sent>,
}

impl Items {
    fn from_examples(collection: &Collection, field: &str) -> Self {
        let mut items = Self::default();
        // Before any of them is given one.
        for id in collection
            .items
            .iter()
            .filter_map(|example| example.get(field))
        {
            items.has_seen(id);
        }
        for example in &collection.items {
            let mut example = example.clone();
            let id = match example.get(field) {
                None | Some(Value::Null) => items.new_id(),
                Some(id) => id.clone(),
            };
            match id_text(&id).filter(|text| !items.places.contains_key(text)) {
                Some(text) => {
                    example.insert(field.to_string(), id.clone());
                    items.insert(&id, text, json_of(Value::Object(example)));
                }
                // `validate_service` refuses it; a file edited by hand may hold it.
                None => tracing::warn!(
                    collection = %collection.path,
                    "an item of the start is left out: its identifier is not valid, or another one has it"
                ),
            }
        }
        items
    }

    fn has_seen(&mut self, id: &Value) {
        self.highest = self.highest.max(id.as_u64().unwrap_or(0));
        self.texts |= id.is_string();
    }

    /// What they take of `MAX_ALL_BYTES`.
    fn weight(&self) -> usize {
        self.bytes + self.by_place.len() * ITEM_OVERHEAD
    }

    fn insert(&mut self, id: &Value, text: String, json: Bytes) {
        self.listed = Weak::new();
        self.has_seen(id);
        self.bytes += json.len();
        self.places.insert(text.clone(), self.next_place);
        self.by_place.insert(self.next_place, (text, json));
        self.next_place += 1;
    }

    fn get(&self, id: &str) -> Option<&Bytes> {
        let (_, json) = self.by_place.get(self.places.get(id)?)?;
        Some(json)
    }

    fn set(&mut self, id: &str, json: Bytes) {
        self.listed = Weak::new();
        let place = self.places.get(id).copied();
        if let Some((_, kept)) = place.and_then(|place| self.by_place.get_mut(&place)) {
            self.bytes = self.bytes + json.len() - kept.len();
            *kept = json;
        }
    }

    fn remove(&mut self, id: &str) -> bool {
        self.listed = Weak::new();
        let place = self.places.remove(id);
        let removed = place.and_then(|place| self.by_place.remove(&place));
        self.bytes -= removed.as_ref().map_or(0, |(_, json)| json.len());
        removed.is_some()
    }

    fn new_id(&self) -> Value {
        match self.highest.checked_add(1) {
            Some(next) if !self.texts => next.into(),
            _ => uuid::Uuid::new_v4().to_string().into(),
        }
    }

    fn list(&mut self, sending: &Sending) -> Result<Bytes, Answer> {
        if let Some(listed) = self.listed.upgrade() {
            return Ok(Bytes::from_owner(Shared(listed)));
        }
        let most = self.bytes + self.by_place.len() + 2;
        let share = sending.share(most)?;
        let mut all = Vec::with_capacity(most);
        all.push(b'[');
        for (at, (_, json)) in self.by_place.values().enumerate() {
            if at > 0 {
                all.push(b',');
            }
            all.extend_from_slice(json);
        }
        all.push(b']');
        let listed = Arc::new(Sent {
            json: all.into(),
            _share: share,
        });
        self.listed = Arc::downgrade(&listed);
        Ok(Bytes::from_owner(Shared(listed)))
    }
}

/// A call to a collection, read before any lock is taken.
struct Asked<'a> {
    collection: &'a Collection,
    at: usize,
    field: String,
    method: &'a str,
    /// The item asked for; `None` for the collection itself.
    id: Option<String>,
    body: Result<Map<String, Value>, Answer>,
}

/// The call that a collection of the service answers, `None` when it has none at this path.
pub struct Call<'a>(Asked<'a>);

impl<'a> Call<'a> {
    /// `path`: decoded, under the listen path of the service.
    pub fn of(service: &'a Service, method: &'a str, path: &str, body: &[u8]) -> Option<Self> {
        if service.collections.is_empty() {
            return None;
        }
        let path: Vec<String> = path
            .split('/')
            .filter(|s| !s.is_empty())
            .map(str::to_string)
            .collect();
        let places: Vec<_> = service
            .collections
            .iter()
            .map(|c| parts_of(&c.path))
            .collect();
        let places = || {
            places
                .iter()
                .enumerate()
                .filter_map(|(at, p)| Some((at, p.as_ref()?)))
        };
        // A collection before an item of another one: `/shop/orders/{id}` beside `/shop/{id}`.
        let on_it = places().find(|(_, (base, _))| *base == path);
        let (at, field, id) = match on_it {
            Some((at, (_, field))) => (at, field.clone(), None),
            None => places().find_map(|(at, (base, field))| {
                match path.strip_prefix(base.as_slice())? {
                    [id] => Some((at, field.clone(), Some(id.clone()))),
                    _ => None,
                }
            })?,
        };
        let writes = match id {
            None => method == "POST",
            Some(_) => method == "PUT" || method == "PATCH",
        };
        let body = match writes {
            true => read(body),
            false => Ok(Map::new()),
        };
        Some(Self(Asked {
            collection: &service.collections[at],
            at,
            field,
            method,
            id,
            body,
        }))
    }

    /// The path of the collection, as the configuration writes it.
    pub fn collection(&self) -> &str {
        &self.0.collection.path
    }
}

fn read(body: &[u8]) -> Result<Map<String, Value>, Answer> {
    if body.len() > MAX_ITEM_BYTES {
        return Err(Answer::too_large());
    }
    serde_json::from_slice(body).map_err(|_| {
        Answer::refused(
            StatusCode::BAD_REQUEST,
            "The body of this request is not a JSON object.",
        )
    })
}

/// Answers a call on these items, or says why it is refused. `room`: what the collections may still take together.
fn answer(
    items: &mut Items,
    asked: Asked,
    room: usize,
    sending: &Sending,
) -> Result<Answer, Answer> {
    let Asked {
        field,
        method,
        id,
        body,
        ..
    } = asked;
    let not_allowed = |allow| Answer {
        allow: Some(allow),
        ..Answer::refused(
            StatusCode::METHOD_NOT_ALLOWED,
            "This collection does not answer this method.",
        )
    };
    let full = |why| Answer::refused(StatusCode::INSUFFICIENT_STORAGE, why);
    const FULL: &str = "This collection is full: delete items, or reset it.";
    // An item written again may be longer than the body it came from (`1e15`), and a merge adds to it.
    let fits = |items: &Items, added: usize, removed: usize| {
        if added > MAX_ITEM_BYTES {
            return Err(Answer::too_large());
        }
        if items.bytes + added > MAX_BYTES + removed {
            return Err(full(FULL));
        }
        let overhead = if removed == 0 { ITEM_OVERHEAD } else { 0 };
        if added + overhead > room + removed {
            return Err(full(
                "The collections of all the services are full together: reset one of them.",
            ));
        }
        Ok(())
    };
    let Some(id) = id else {
        return match method {
            "GET" | "HEAD" => {
                let all = items.list(sending)?;
                Ok(Answer::with(StatusCode::OK, Act::Listed, None, Some(all)))
            }
            "POST" => {
                let mut item = body?;
                let id = match item.get(&field) {
                    None | Some(Value::Null) => items.new_id(),
                    Some(id) => id.clone(),
                };
                let Some(text) = id_text(&id) else {
                    return Err(Answer::refused(
                        StatusCode::BAD_REQUEST,
                        "The identifier of an item is a whole number, or a text of 200 characters at most without a slash.",
                    ));
                };
                if items.places.contains_key(&text) {
                    return Err(Answer {
                        id: Some(text),
                        ..Answer::refused(
                            StatusCode::CONFLICT,
                            "An item has this identifier already.",
                        )
                    });
                }
                item.insert(field, id.clone());
                let json = json_of(Value::Object(item));
                if items.by_place.len() >= MAX_ITEMS {
                    return Err(full(FULL));
                }
                fits(items, json.len(), 0)?;
                let sent = sending.item(&json)?;
                items.insert(&id, text.clone(), json);
                Ok(Answer {
                    created: Some(text.clone()),
                    ..Answer::with(StatusCode::CREATED, Act::Created, Some(&text), Some(sent))
                })
            }
            _ => Err(not_allowed(ON_THE_COLLECTION)),
        };
    };
    if !ON_AN_ITEM.split(", ").any(|allowed| allowed == method) {
        return Err(not_allowed(ON_AN_ITEM));
    }
    let Some(kept) = items.get(&id) else {
        return Err(Answer::not_found(&id));
    };
    let act = match method {
        "DELETE" => {
            items.remove(&id);
            return Ok(Answer::with(
                StatusCode::NO_CONTENT,
                Act::Deleted,
                Some(&id),
                None,
            ));
        }
        "PUT" => Act::Replaced,
        "PATCH" => Act::Changed,
        _ => {
            let sent = Some(sending.item(kept)?);
            return Ok(Answer::with(StatusCode::OK, Act::Read, Some(&id), sent));
        }
    };
    let body = body?;
    // What is kept was written by this module.
    let before: Value = serde_json::from_slice(kept).unwrap_or_default();
    let own = before.get(&field).cloned().unwrap_or_default();
    let mut item = match act {
        Act::Changed => {
            let mut merged = before;
            merge(&mut merged, Value::Object(body));
            merged
        }
        _ => Value::Object(body),
    };
    item[&field] = own;
    let json = json_of(item);
    fits(items, json.len(), kept.len())?;
    let sent = sending.item(&json)?;
    items.set(&id, json);
    Ok(Answer::with(StatusCode::OK, act, Some(&id), Some(sent)))
}

/// By group, then by name: what identifies a service. One that is not there holds its examples.
type ByService = HashMap<Option<String>, HashMap<String, Vec<Items>>>;

fn examples_of(service: &Service) -> Vec<Items> {
    let of = |collection: &Collection| match parts_of(&collection.path) {
        Some((_, field)) => Items::from_examples(collection, &field),
        None => Items::default(),
    };
    service.collections.iter().map(of).collect()
}

#[derive(Default)]
struct Held {
    services: ByService,
    bytes: usize,
}

#[derive(Clone, Default)]
pub struct Collections {
    held: Arc<Mutex<Held>>,
    sending: Sending,
}

impl Collections {
    fn lock(&self) -> MutexGuard<'_, Held> {
        self.held.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Answers a call read on `service`. `kept`: whether the service is still the one the call was read from.
    pub fn answer(&self, service: &Service, call: Call, kept: bool) -> Answer {
        let Call(asked) = call;
        let mut held = self.lock();
        if !kept {
            drop(held);
            let mut examples = examples_of(service);
            let items = &mut examples[asked.at];
            return answer(items, asked, MAX_ALL_BYTES, &self.sending).unwrap_or_else(|no| no);
        }
        let Held { services, bytes } = &mut *held;
        let of_group = services.entry(service.group_name.clone()).or_default();
        let of_service = of_group.entry(service.name.clone()).or_insert_with(|| {
            let examples = examples_of(service);
            *bytes += examples.iter().map(Items::weight).sum::<usize>();
            examples
        });
        let items = &mut of_service[asked.at];
        let before = items.weight();
        let room = MAX_ALL_BYTES.saturating_sub(*bytes);
        let answered = answer(items, asked, room, &self.sending);
        *bytes = *bytes + items.weight() - before;
        answered.unwrap_or_else(|refused| refused)
    }

    /// How many items each collection of a service holds, in their order.
    pub fn counts(&self, service: &Service) -> Vec<usize> {
        let held = self.lock();
        let of_group = held.services.get(&service.group_name);
        match of_group.and_then(|of_group| of_group.get(&service.name)) {
            Some(collections) => collections.iter().map(|i| i.by_place.len()).collect(),
            None => {
                drop(held);
                let examples = examples_of(service);
                examples.iter().map(|i| i.by_place.len()).collect()
            }
        }
    }

    /// Puts a service back to its examples.
    pub fn reset(&self, service: &Service) {
        let mut held = self.lock();
        if let Some(of_group) = held.services.get_mut(&service.group_name) {
            of_group.remove(&service.name);
        }
        held.count_again();
    }

    /// Follows a change of the configuration (`MockStore::on_change`).
    pub fn follow(&self, change: &ConfigChange<'_>) {
        let mut held = self.lock();
        change.forget_changed_services(&mut held.services);
        held.count_again();
    }
}

impl Held {
    fn count_again(&mut self) {
        let all = self.services.values().flat_map(|group| group.values());
        self.bytes = all.flatten().map(Items::weight).sum();
    }
}

#[cfg(test)]
mod tests;
