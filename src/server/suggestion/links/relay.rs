//! The relay of a service observed in automatic mode (decision 4,
//! `decisions/0004-automatic-observation-rewrites-the-relayed-addresses.md`): in each response it relays, the addresses
//! that a service of Mimicway reaches as written (`Covers::find`) are replaced by that service's address in Mimicway,
//! so that the application comes through Mimicway for the next step while the backend is still the real one. This is
//! the one place where a relay changes what it relays; manual mode and every other relay never come here.
//!
//! The response comes from a real backend, possibly hostile. The only text written here that the backend did not send
//! is Mimicway's address, built from the request's `Host` as the URL parser writes it (`OwnBase`), and the service's
//! path in Mimicway, held to letters, digits, `-`, `_` and `/` (`safe_prefix`). Nothing is buffered that observation
//! does not buffer already: the body is rewritten only when the relay captured it whole, and the rewritten body is
//! never larger than that capture's bound.
use super::{ADDRESS_HEADERS, Address, Cover, Covers, find_addresses_within};
use axum::http::{HeaderMap, HeaderValue, StatusCode, header};
use std::ops::Range;
use url::Url;

/// Addresses found in one body past which the body is relayed as it came: each one costs a search among the services.
pub const MAX_RELAY_ADDRESSES: usize = 1_000;
/// Longest address replaced, in bytes: a longer one is left as written, unread (its parsing and its routing cost
/// grow with its length).
pub const MAX_RELAY_ADDRESS_LEN: usize = 2_048;
/// Longest authority (host and port) of Mimicway's own address that is written into a response.
const MAX_AUTHORITY: usize = 255;
/// The namespace of XML signatures: a body that declares it may be signed, and a replaced address would break the
/// signature.
const XML_SIGNATURE_NAMESPACE: &str = "http://www.w3.org/2000/09/xmldsig#";
/// Headers that state a digest of the body, which a rewritten body would contradict.
const INTEGRITY_HEADERS: &[&str] = &["content-md5", "digest", "content-digest", "repr-digest"];

/// Mimicway's address as the caller of a relay reached it: `{proto}://{host}`, `host` the request's `Host` as the URL
/// parser writes it, `proto` `https` when `X-Forwarded-Proto` says so (a TLS proxy in front), `http` otherwise.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OwnBase(String);

impl OwnBase {
    /// From the request's headers; `None` without a `Host` that is an authority alone (no user name, path, query or
    /// fragment) of at most `MAX_AUTHORITY` bytes once written by the URL parser, whose host is an IP address or a name
    /// of letters, digits, `.`, `-` and `_`: the URL parser keeps in a name characters such as `"`, `'`, `{` or `,`,
    /// which would end a JSON string or an XML attribute where the address is written.
    pub fn of_request(headers: &HeaderMap) -> Option<Self> {
        let host = headers.get(header::HOST)?.to_str().ok()?;
        let proto = match headers
            .get("x-forwarded-proto")
            .and_then(|v| v.to_str().ok())
        {
            Some(p) if p.trim().eq_ignore_ascii_case("https") => "https",
            _ => "http",
        };
        let url = Url::parse(&format!("{proto}://{host}/")).ok()?;
        if !url.username().is_empty()
            || url.password().is_some()
            || url.path() != "/"
            || url.query().is_some()
            || url.fragment().is_some()
            || url.host_str().is_none_or(str::is_empty)
        {
            return None;
        }
        if let Some(url::Host::Domain(name)) = url.host()
            && !name
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-' | b'_'))
        {
            return None;
        }
        let authority = &url[url::Position::BeforeHost..url::Position::AfterPort];
        (authority.len() <= MAX_AUTHORITY).then(|| Self(format!("{proto}://{authority}")))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// Why a response, or its body, went to the application as the backend sent it, in automatic mode.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub enum LeftAsRelayed {
    /// The request named no `Host` usable as Mimicway's address: nothing was replaced, headers included.
    NoHost,
    /// A `Content-Encoding` other than `identity`: the relay does not decompress.
    Compressed,
    /// A media type other than text, XML or JSON.
    NotText,
    /// A body that is not UTF-8 throughout.
    NotUtf8,
    /// A part of the representation (`206`, `Content-Range`).
    Partial,
    /// A digest of the body in a header, or an XML signature.
    Signed,
    /// More than `MAX_RELAY_ADDRESSES` addresses.
    TooManyAddresses,
    /// Rewritten, the body would be larger than the bound of what observation captures.
    TooLarge,
}

/// What the relay of a service observed in automatic mode did to one response.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, serde::Serialize)]
pub struct Rewrite {
    /// Addresses replaced, in the body and in the address headers.
    pub replaced: usize,
    /// Why the body (for `NoHost`, the whole response) was left as the backend sent it, when it was for another reason
    /// than holding no address to replace. A body the relay did not capture (size unknown or past the bound) has no
    /// reason here: it is streamed, and observation keeps nothing of that call.
    pub left_as_relayed: Option<LeftAsRelayed>,
}

/// One address to replace: where it stands in the text, the service's path in Mimicway, the rest of the address.
struct Replacement<'a> {
    range: Range<usize>,
    prefix: &'a str,
    rest: &'a str,
}

/// Whether a service's path in Mimicway may be written into a relayed response: a group code and a name hold to
/// letters, digits, `-` and `_` when validation saw them; a configuration edited by hand past validation keeps its
/// addresses as written.
fn safe_prefix(prefix: &str) -> bool {
    prefix
        .bytes()
        .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'/'))
}

/// The addresses of `found` that a service reaches as written, with what replaces each.
fn replacements<'a>(found: &[Address<'a>], covers: &'a Covers) -> Vec<Replacement<'a>> {
    found
        .iter()
        .filter_map(|address| {
            let (cover, rest): (&Cover, &str) = covers.find(address)?;
            safe_prefix(&cover.prefix).then(|| Replacement {
                range: address.range.clone(),
                prefix: &cover.prefix,
                rest,
            })
        })
        .collect()
}

/// `text` with each replacement written, built at its exact length.
fn written(text: &str, own: &OwnBase, replacements: &[Replacement<'_>]) -> String {
    let mut out = String::with_capacity(written_len(text, own, replacements));
    let mut copied = 0;
    for r in replacements {
        out.push_str(&text[copied..r.range.start]);
        out.push_str(own.as_str());
        out.push_str(r.prefix);
        out.push_str(r.rest);
        copied = r.range.end;
    }
    out.push_str(&text[copied..]);
    out
}

fn written_len(text: &str, own: &OwnBase, replacements: &[Replacement<'_>]) -> usize {
    replacements.iter().fold(text.len(), |len, r| {
        len - r.range.len() + own.as_str().len() + r.prefix.len() + r.rest.len()
    })
}

/// Whether a media type is text the relay reads: `text/*`, XML (`*/xml`, `*/*+xml`), JSON (`*/json`, `*/*+json`);
/// a response without one is read too.
fn is_text(content_type: Option<&HeaderValue>) -> bool {
    let Some(value) = content_type else {
        return true;
    };
    let Ok(value) = value.to_str() else {
        return false;
    };
    let essence = value
        .split(';')
        .next()
        .unwrap_or_default()
        .trim()
        .to_ascii_lowercase();
    let Some((kind, subtype)) = essence.split_once('/') else {
        return false;
    };
    kind == "text"
        || subtype == "xml"
        || subtype.ends_with("+xml")
        || subtype == "json"
        || subtype.ends_with("+json")
}

/// Why a body may not be rewritten, read from the status and the headers alone.
fn refused_by_head(status: StatusCode, headers: &HeaderMap) -> Option<LeftAsRelayed> {
    if status == StatusCode::PARTIAL_CONTENT || headers.contains_key(header::CONTENT_RANGE) {
        return Some(LeftAsRelayed::Partial);
    }
    let encoded = headers.get_all(header::CONTENT_ENCODING).iter().any(|v| {
        !v.to_str()
            .is_ok_and(|v| v.trim().eq_ignore_ascii_case("identity"))
    });
    if encoded {
        return Some(LeftAsRelayed::Compressed);
    }
    if !is_text(headers.get(header::CONTENT_TYPE)) {
        return Some(LeftAsRelayed::NotText);
    }
    if INTEGRITY_HEADERS.iter().any(|h| headers.contains_key(*h)) {
        return Some(LeftAsRelayed::Signed);
    }
    None
}

/// The body rewritten and the count of addresses replaced, `Ok(None)` when it holds none to replace, or why it is left
/// as it came. `budget` bounds the addresses read, `max_len` the rewritten body.
fn rewrite_body(
    status: StatusCode,
    headers: &HeaderMap,
    body: &[u8],
    covers: &Covers,
    own: &OwnBase,
    budget: usize,
    max_len: usize,
) -> Result<Option<(Vec<u8>, usize)>, LeftAsRelayed> {
    if let Some(reason) = refused_by_head(status, headers) {
        return Err(reason);
    }
    let text = std::str::from_utf8(body).map_err(|_| LeftAsRelayed::NotUtf8)?;
    if text.contains(XML_SIGNATURE_NAMESPACE) {
        return Err(LeftAsRelayed::Signed);
    }
    let found = find_addresses_within(text, budget, MAX_RELAY_ADDRESS_LEN)
        .ok_or(LeftAsRelayed::TooManyAddresses)?;
    let replacements = replacements(&found, covers);
    if replacements.is_empty() {
        return Ok(None);
    }
    if written_len(text, own, &replacements) > max_len {
        return Err(LeftAsRelayed::TooLarge);
    }
    Ok(Some((
        written(text, own, &replacements).into_bytes(),
        replacements.len(),
    )))
}

/// The address headers (`Location`, `Content-Location`, `Link`) with the addresses a service reaches replaced, as one
/// new value per header in the order of `headers` (`None` for a value left as it came), the count of addresses
/// replaced and the count read; `None` when they hold more than `budget` addresses. A value that is not visible ASCII
/// is left as it came.
fn header_rewrites(
    headers: &HeaderMap,
    covers: &Covers,
    own: &OwnBase,
    budget: usize,
) -> Option<(Vec<Option<HeaderValue>>, usize, usize)> {
    let mut values = Vec::new();
    let (mut replaced, mut read) = (0, 0);
    for (name, value) in headers {
        let text = value
            .to_str()
            .ok()
            .filter(|_| ADDRESS_HEADERS.contains(&name.as_str()));
        let Some(text) = text else {
            values.push(None);
            continue;
        };
        let found = find_addresses_within(text, budget - read, MAX_RELAY_ADDRESS_LEN)?;
        read += found.len();
        let replacements = replacements(&found, covers);
        let new = (!replacements.is_empty())
            .then(|| HeaderValue::from_bytes(written(text, own, &replacements).as_bytes()).ok())
            .flatten();
        if new.is_some() {
            replaced += replacements.len();
        }
        values.push(new);
    }
    Some((values, replaced, read))
}

/// Marks a response in which an address was replaced as one no cache keeps (`Cache-Control: no-store`) and none
/// revalidates (no `ETag`, no `Last-Modified`): a cache would keep Mimicway's addresses once automatic mode stops,
/// and a validator would let the backend confirm a copy it never sent, or join its bytes to it (`If-Range`).
fn not_stored(headers: &mut HeaderMap) {
    headers.remove(header::ETAG);
    headers.remove(header::LAST_MODIFIED);
    headers.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
}

/// Rewrites a response relayed by a service observed in automatic mode: its address headers in `headers`, in place,
/// and its body when the relay captured it whole (`captured`), returned when it changed, with the `Content-Length` of
/// its new length set in `headers`. A response in which an address was replaced is not stored (`not_stored`); one in
/// which nothing is replaced keeps every header as it came.
pub fn rewrite_response(
    status: StatusCode,
    headers: &mut HeaderMap,
    captured: Option<&[u8]>,
    covers: &Covers,
    own: Option<&OwnBase>,
    max_len: usize,
) -> (Option<Vec<u8>>, Rewrite) {
    let Some(own) = own else {
        return (
            None,
            Rewrite {
                replaced: 0,
                left_as_relayed: Some(LeftAsRelayed::NoHost),
            },
        );
    };
    // The headers first, then the body, share the addresses one response may hold.
    let Some((values, replaced, read)) = header_rewrites(headers, covers, own, MAX_RELAY_ADDRESSES)
    else {
        return (
            None,
            Rewrite {
                replaced: 0,
                left_as_relayed: Some(LeftAsRelayed::TooManyAddresses),
            },
        );
    };
    for ((_, value), new) in headers.iter_mut().zip(values) {
        if let Some(new) = new {
            *value = new;
        }
    }
    let mut rewrite = Rewrite {
        replaced,
        left_as_relayed: None,
    };
    let new_body = match captured.map(|body| {
        rewrite_body(
            status,
            headers,
            body,
            covers,
            own,
            MAX_RELAY_ADDRESSES - read,
            max_len,
        )
    }) {
        Some(Ok(Some((new_body, replaced)))) => {
            headers.insert(header::CONTENT_LENGTH, HeaderValue::from(new_body.len()));
            rewrite.replaced += replaced;
            Some(new_body)
        }
        Some(Err(reason)) => {
            rewrite.left_as_relayed = Some(reason);
            None
        }
        Some(Ok(None)) | None => None,
    };
    if rewrite.replaced > 0 {
        not_stored(headers);
    }
    (new_body, rewrite)
}

/// The targets of the addresses of a response that no service of `covers` reaches, for automatic mode to create a
/// service in front of each (`server::automatic`), with the segment of the path each would be named after: read where
/// `rewrite_response` reads them (the address headers, then the body when it may be rewritten, within
/// `MAX_RELAY_ADDRESSES` and `MAX_RELAY_ADDRESS_LEN`), Mimicway's own address (`own`) left out, and only the addresses a
/// service in front of that one address reaches as written (`address_target`: never a whole origin). Each target once,
/// in the order found, at most `max`.
pub fn uncovered_targets(
    status: StatusCode,
    headers: &HeaderMap,
    captured: Option<&[u8]>,
    covers: &Covers,
    own: &OwnBase,
    max: usize,
) -> Vec<(String, String)> {
    let host = own.0.split_once("://").map(|(_, authority)| authority);
    let mut targets: Vec<(String, String)> = Vec::new();
    let mut take = |found: Vec<Address<'_>>| {
        for address in found {
            if targets.len() >= max {
                return;
            }
            if super::is_own(&address.url, host) || covers.find(&address).is_some() {
                continue;
            }
            if let Some((target, segment)) = super::address_target(&address)
                && !targets.iter().any(|(t, _)| *t == target)
            {
                targets.push((target, segment));
            }
        }
    };
    let mut read = 0;
    for (name, value) in headers {
        let Some(text) = value
            .to_str()
            .ok()
            .filter(|_| ADDRESS_HEADERS.contains(&name.as_str()))
        else {
            continue;
        };
        let Some(found) =
            find_addresses_within(text, MAX_RELAY_ADDRESSES - read, MAX_RELAY_ADDRESS_LEN)
        else {
            return Vec::new();
        };
        read += found.len();
        take(found);
    }
    if let Some(body) = captured
        && refused_by_head(status, headers).is_none()
        && let Ok(text) = std::str::from_utf8(body)
        && !text.contains(XML_SIGNATURE_NAMESPACE)
        && let Some(found) =
            find_addresses_within(text, MAX_RELAY_ADDRESSES - read, MAX_RELAY_ADDRESS_LEN)
    {
        take(found);
    }
    targets
}

#[cfg(test)]
mod tests;
