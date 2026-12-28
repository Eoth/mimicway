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
//! have replaced in the collection: the answers of a service hold `MAX_SENT_OF_SERVICE` together, those of all of them
//! `MAX_SENT_BYTES`. Past that, a call is answered 503 and changes nothing: the clients of one service do not take the
//! answers of the others. The same item or list sent to several clients is counted once until it changes.
//!
//! **Back to the examples.** A change of the service, of its name or of its group, a configuration replaced
//! (`MockStore::on_change`), a restart, and the reset of the API. A call read before its service changed finds the
//! examples it was read with, and keeps nothing.
use crate::engine::matcher::{PatternSegment, pattern_segments};
use crate::models::{Collection, MockConfig, Service, TablesInReach};
use crate::store::ConfigChange;
use axum::body::Bytes;
use axum::http::StatusCode;
use serde_json::{Map, Value};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::{Arc, Mutex, MutexGuard, Weak};
use tokio::sync::{OwnedSemaphorePermit, Semaphore};

/// The most one item weighs, as JSON.
pub const MAX_ITEM_BYTES: usize = 1024 * 1024;
/// The most items of a collection, and what they weigh together.
pub const MAX_ITEMS: usize = 10_000;
pub const MAX_BYTES: usize = 10 * 1024 * 1024;
/// What the collections of every service weigh together, `ITEM_OVERHEAD` for each item included.
pub const MAX_ALL_BYTES: usize = 128 * 1024 * 1024;
/// What the collections of one service start from weighs together, the same way: a service does not take the place of
/// the others by its configuration alone.
const MAX_START_BYTES: usize = 20 * 1024 * 1024;
/// About what an item takes in memory beside its JSON: its identifier twice, and its places.
const ITEM_OVERHEAD: usize = 256;
/// What the answers on their way to the clients weigh together, and those of one service: two lists at least.
const MAX_SENT_BYTES: usize = 48 * 1024 * 1024;
const MAX_SENT_OF_SERVICE: usize = 24 * 1024 * 1024;
/// The longest path of a collection, in bytes: every item holds the name of its field.
pub const MAX_PATH_BYTES: usize = 200;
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

/// What the answers hold until the last of them is sent, and their share of both bounds.
struct Sent {
    json: Bytes,
    _shares: [OwnedSemaphorePermit; 2],
}

struct Shared(Arc<Sent>);

impl AsRef<[u8]> for Shared {
    fn as_ref(&self) -> &[u8] {
        &self.0.json
    }
}

/// What the answers on their way leave of the two bounds: for a service, then for all of them.
struct Sending([Arc<Semaphore>; 2]);

impl Sending {
    /// `bytes`: what `json` weighs at most, checked before it is written.
    fn send(
        &self,
        last: &mut Weak<Sent>,
        bytes: usize,
        json: impl FnOnce() -> Bytes,
    ) -> Result<Bytes, Answer> {
        if let Some(sent) = last.upgrade() {
            return Ok(Bytes::from_owner(Shared(sent)));
        }
        let share = |of: &Arc<Semaphore>| {
            let bytes = u32::try_from(bytes).ok()?;
            of.clone().try_acquire_many_owned(bytes).ok()
        };
        let [own, all] = &self.0;
        let (Some(own), Some(all)) = (share(own), share(all)) else {
            return Err(Answer::refused(
                StatusCode::SERVICE_UNAVAILABLE,
                "Too many answers of the collections are being sent: retry in a moment.",
            ));
        };
        let sent = Arc::new(Sent {
            json: json(),
            _shares: [own, all],
        });
        *last = Arc::downgrade(&sent);
        Ok(Bytes::from_owner(Shared(sent)))
    }
}

/// An item, as the JSON it is answered with.
struct Item {
    id: String,
    json: Bytes,
    /// Those bytes, while an answer holds them.
    sent: Weak<Sent>,
}

impl Item {
    fn new(id: String, json: Bytes) -> Self {
        let sent = Weak::new();
        Self { id, json, sent }
    }

    fn send(&mut self, sending: &Sending) -> Result<Bytes, Answer> {
        sending.send(&mut self.sent, self.json.len(), || self.json.clone())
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

/// The items of a collection.
#[derive(Default)]
struct Items {
    by_place: BTreeMap<u64, Item>,
    places: HashMap<String, u64>,
    next_place: u64,
    bytes: usize,
    /// The highest number an item ever had for identifier.
    highest: u64,
    /// An item had a text for identifier: the next ones are given one.
    texts: bool,
    /// Items of the start that are not there: their identifier is not valid or taken, or they do not fit.
    left_out: usize,
    /// The list of them all, while an answer holds it.
    listed: Weak<Sent>,
}

impl Items {
    /// The rows of the table it starts from, then its own items, whose place and identifiers are kept from the rows: a
    /// row says the names of its columns again, so that a small table may start a large collection.
    fn from_examples(
        collection: &Collection,
        field: &str,
        tables: &TablesInReach,
        room: &mut Room,
    ) -> Self {
        let mut items = Self::default();
        let named = collection.table.as_deref();
        let table = named.and_then(|name| tables.named(name));
        let own = &collection.items;
        // Before any of them is given one.
        let mut of_own = HashSet::new();
        for id in own.iter().filter_map(|example| example.get(field)) {
            items.has_seen(id);
            of_own.extend(id_text(id));
        }
        let mut said = table.into_iter().flat_map(|table| table.rows_from(field));
        items.texts |= said.any(|(id, _)| id.is_some());
        let mut left_out = 0;
        if let Some(table) = table {
            let own_bytes: usize = own.iter().map(|item| json_with_id(item, field)).sum();
            for (at, (id, row)) in table.rows_from(field).enumerate() {
                let id = id.map_or_else(|| items.new_id(), Value::from);
                // Its item is made once its identifier is known to be free.
                let Some(text) = items.free(&id).filter(|text| !of_own.contains(text)) else {
                    left_out += 1;
                    continue;
                };
                let mut item = row.object();
                item.insert(field.to_string(), id.clone());
                let json = json_of(Value::Object(item));
                let bytes = items.bytes + json.len();
                let fits = json.len() <= MAX_ITEM_BYTES
                    && items.by_place.len() + own.len() < MAX_ITEMS
                    && bytes + own_bytes <= MAX_BYTES
                    && bytes + (items.by_place.len() + 1) * ITEM_OVERHEAD <= room.rows;
                if !fits {
                    left_out += table.rows.len() - at;
                    break;
                }
                items.insert(&id, Item::new(text, json));
            }
        }
        room.rows = room.rows.saturating_sub(items.weight());
        for item in own {
            let said = item.get(field).filter(|id| !id.is_null()).cloned();
            let id = said.unwrap_or_else(|| items.new_id());
            let Some(text) = items.free(&id) else {
                left_out += 1;
                continue;
            };
            let mut item = item.clone();
            item.insert(field.to_string(), id.clone());
            let json = json_of(Value::Object(item));
            let weight = json.len() + ITEM_OVERHEAD;
            let fits = json.len() <= MAX_ITEM_BYTES
                && items.by_place.len() < MAX_ITEMS
                && items.bytes + json.len() <= MAX_BYTES
                && weight <= room.own;
            if !fits {
                left_out += 1;
                continue;
            }
            room.own -= weight;
            items.insert(&id, Item::new(text, json));
        }
        items.left_out = left_out;
        if left_out > 0 {
            tracing::warn!(
                collection = %collection.path, left_out,
                "items of the start are left out: past the bounds, or their identifier is not valid or taken"
            );
        }
        items
    }

    /// The text of an identifier that no item has yet; `None` when one has it, or when no call could name it.
    fn free(&self, id: &Value) -> Option<String> {
        id_text(id).filter(|text| !self.places.contains_key(text))
    }

    fn has_seen(&mut self, id: &Value) {
        self.highest = self.highest.max(id.as_u64().unwrap_or(0));
        self.texts |= id.is_string();
    }

    /// What they take of `MAX_ALL_BYTES`.
    fn weight(&self) -> usize {
        self.bytes + self.by_place.len() * ITEM_OVERHEAD
    }

    fn insert(&mut self, id: &Value, item: Item) {
        self.listed = Weak::new();
        self.has_seen(id);
        self.bytes += item.json.len();
        self.places.insert(item.id.clone(), self.next_place);
        self.by_place.insert(self.next_place, item);
        self.next_place += 1;
    }

    fn get(&mut self, id: &str) -> Option<&mut Item> {
        self.by_place.get_mut(self.places.get(id)?)
    }

    fn set(&mut self, item: Item) {
        self.listed = Weak::new();
        if let Some(kept) = self.get(&item.id) {
            let (added, removed) = (item.json.len(), kept.json.len());
            *kept = item;
            self.bytes = self.bytes + added - removed;
        }
    }

    fn remove(&mut self, id: &str) -> bool {
        self.listed = Weak::new();
        let place = self.places.remove(id);
        let removed = place.and_then(|place| self.by_place.remove(&place));
        self.bytes -= removed.as_ref().map_or(0, |item| item.json.len());
        removed.is_some()
    }

    fn new_id(&self) -> Value {
        match self.highest.checked_add(1) {
            Some(next) if !self.texts => next.into(),
            _ => uuid::Uuid::new_v4().to_string().into(),
        }
    }

    fn list(&mut self, sending: &Sending) -> Result<Bytes, Answer> {
        let most = self.bytes + self.by_place.len() + 2;
        let items = &self.by_place;
        sending.send(&mut self.listed, most, || {
            let mut all = Vec::with_capacity(most);
            all.push(b'[');
            for (at, item) in items.values().enumerate() {
                if at > 0 {
                    all.push(b',');
                }
                all.extend_from_slice(&item.json);
            }
            all.push(b']');
            all.into()
        })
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
                let mut item = Item::new(text.clone(), json);
                let sent = item.send(sending)?;
                items.insert(&id, item);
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
            let sent = Some(kept.send(sending)?);
            return Ok(Answer::with(StatusCode::OK, Act::Read, Some(&id), sent));
        }
    };
    let body = body?;
    // What is kept was written by this module.
    let before: Value = serde_json::from_slice(&kept.json).unwrap_or_default();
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
    let removed = kept.json.len();
    fits(items, json.len(), removed)?;
    let mut item = Item::new(id.clone(), json);
    let sent = item.send(sending)?;
    items.set(item);
    Ok(Answer::with(StatusCode::OK, act, Some(&id), Some(sent)))
}

/// By group, then by name: what identifies a service. One that is not there holds its examples.
type ByService = HashMap<Option<String>, HashMap<String, OfService>>;

struct OfService {
    collections: Vec<Items>,
    sending: Sending,
}

/// The JSON of an example, its identifier included: at most what its item weighs, or a few bytes more.
pub fn json_with_id(item: &Map<String, Value>, field: &str) -> usize {
    let json = serde_json::to_string(item).map_or(0, |json| json.len());
    match item.get(field).filter(|id| !id.is_null()) {
        Some(_) => json,
        // A comma, the quotes and the colon, then a UUID between quotes.
        None => json + field.len() + 42,
    }
}

/// What the collections of one service may still start from, `ITEM_OVERHEAD` for each item included: its own items,
/// and the rows of its tables, which take what those leave.
struct Room {
    own: usize,
    rows: usize,
}

impl Room {
    /// `held`: what the collections of the instance weigh already. Only the rows give way to them: an item written in the
    /// configuration is there whatever the others do.
    fn of(service: &Service, held: usize) -> Self {
        let weight = |collection: &Collection| {
            let (_, field) = parts_of(&collection.path)?;
            let items = collection.items.iter();
            let of_items: usize = items
                .map(|one| json_with_id(one, &field) + ITEM_OVERHEAD)
                .sum();
            Some(of_items)
        };
        let own: usize = service.collections.iter().filter_map(weight).sum();
        let all = MAX_START_BYTES.min(MAX_ALL_BYTES.saturating_sub(held));
        Self {
            own: MAX_START_BYTES,
            rows: all.saturating_sub(own),
        }
    }
}

/// What a collection of a service starts from.
fn start_of(collection: &Collection, tables: &TablesInReach, room: &mut Room) -> Items {
    match parts_of(&collection.path) {
        Some((_, field)) => Items::from_examples(collection, &field, tables, room),
        None => Items::default(),
    }
}

/// What every collection of a service starts from, when those of the instance weigh `held` already.
fn start_of_all(service: &Service, tables: &TablesInReach, held: usize) -> Vec<Items> {
    let mut room = Room::of(service, held);
    let start = |collection| start_of(collection, tables, &mut room);
    service.collections.iter().map(start).collect()
}

/// How many items a collection holds, and how many of its start it left out.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Count {
    pub items: usize,
    pub left_out: usize,
}

impl From<&Items> for Count {
    fn from(items: &Items) -> Self {
        Self {
            items: items.by_place.len(),
            left_out: items.left_out,
        }
    }
}

type Bounds = HashMap<(Option<String>, String), Weak<Semaphore>>;

#[derive(Default)]
struct Held {
    services: ByService,
    bytes: usize,
    /// The bound of each service, for as long as one of its answers is on its way: put back to its examples, or
    /// changed, a service has not sent them for all that.
    bounds: Bounds,
}

/// What bounds the answers of a service, `all` being the bound of those of every service.
fn sending_of(service: &Service, bounds: &mut Bounds, all: &Arc<Semaphore>) -> Sending {
    let bound = (bounds.entry((service.group_name.clone(), service.name.clone()))).or_default();
    let own = bound.upgrade().unwrap_or_else(|| {
        let new = Arc::new(Semaphore::new(MAX_SENT_OF_SERVICE));
        *bound = Arc::downgrade(&new);
        new
    });
    Sending([own, all.clone()])
}

#[derive(Clone)]
pub struct Collections {
    held: Arc<Mutex<Held>>,
    all: Arc<Semaphore>,
}

impl Default for Collections {
    fn default() -> Self {
        Self {
            held: Arc::default(),
            all: Arc::new(Semaphore::new(MAX_SENT_BYTES)),
        }
    }
}

impl Collections {
    fn lock(&self) -> MutexGuard<'_, Held> {
        self.held.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Answers a call read on `service`. `kept`: whether the service is still the one the call was read from.
    pub fn answer(
        &self,
        service: &Service,
        tables: &TablesInReach,
        call: Call,
        kept: bool,
    ) -> Answer {
        let Call(asked) = call;
        let mut held = self.lock();
        if !kept {
            let sending = sending_of(service, &mut held.bounds, &self.all);
            drop(held);
            let mut items = start_of(asked.collection, tables, &mut Room::of(service, 0));
            return answer(&mut items, asked, MAX_ALL_BYTES, &sending).unwrap_or_else(|no| no);
        }
        let Held {
            services,
            bytes,
            bounds,
        } = &mut *held;
        let of_group = services.entry(service.group_name.clone()).or_default();
        let of_service = of_group.entry(service.name.clone()).or_insert_with(|| {
            let started = start_of_all(service, tables, *bytes);
            *bytes += started.iter().map(Items::weight).sum::<usize>();
            OfService {
                collections: started,
                sending: sending_of(service, bounds, &self.all),
            }
        });
        let items = &mut of_service.collections[asked.at];
        let before = items.weight();
        let room = MAX_ALL_BYTES.saturating_sub(*bytes);
        let answered = answer(items, asked, room, &of_service.sending);
        *bytes = *bytes + items.weight() - before;
        answered.unwrap_or_else(|refused| refused)
    }

    /// What each collection of a service holds, in their order.
    pub fn counts(&self, service: &Service, tables: &TablesInReach) -> Vec<Count> {
        let held = self.lock();
        let of_group = held.services.get(&service.group_name);
        match of_group.and_then(|of_group| of_group.get(&service.name)) {
            Some(held) => held.collections.iter().map(Count::from).collect(),
            None => {
                let bytes = held.bytes;
                drop(held);
                let start = start_of_all(service, tables, bytes);
                start.iter().map(Count::from).collect()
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
        if let ConfigChange::Edited { before, after } = change {
            forget_changed_tables(&mut held.services, before, after);
        }
        held.count_again();
    }
}

/// Whether every collection of the service would start from the same rows in another configuration.
pub fn starts_alike(service: &Service, was: &TablesInReach, config: &MockConfig) -> bool {
    let mut names = service
        .collections
        .iter()
        .filter_map(|c| c.table.as_deref());
    names.all(|name| was.is_still(name, service, config))
}

/// Forgets the services with a collection whose table changed in their group.
fn forget_changed_tables(held: &mut ByService, before: &MockConfig, after: &MockConfig) {
    for service in after.services.iter() {
        let Some(of_group) = held.get_mut(&service.group_name) else {
            continue;
        };
        if !starts_alike(service, &TablesInReach::of(service, before), after) {
            of_group.remove(&service.name);
        }
    }
}

impl Held {
    fn count_again(&mut self) {
        let all = self.services.values().flat_map(|group| group.values());
        let all = all.flat_map(|of_service| &of_service.collections);
        self.bytes = all.map(Items::weight).sum();
        self.bounds.retain(|_, bound| bound.strong_count() > 0);
    }
}

#[cfg(test)]
mod tests;
