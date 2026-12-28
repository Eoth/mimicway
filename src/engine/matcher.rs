use crate::engine::shadowing::{RuleShape, hides};
use crate::models::{
    Condition, ConditionGroup, ConditionSource, Operator, Row, Rule, START, TablesInReach,
};
use serde::Serialize;
use std::collections::HashMap;

pub struct MatchEngine;

/// How deep an element of an XML body may be nested (the root at 1) for the readers of XPath conditions,
/// `{{xpath.…}}` variables and `parse_xml_items`. Every reader of quick-xml keeps the name of each open element and an
/// 8-byte index to check end tags, whatever its configuration, so a 10 MiB body of `<a>` alone held about 28 MB of
/// indexes on top of the names (counted). Decision: the reading stops at the first element nested deeper, self-closing
/// or not; a condition or a variable then finds nothing it has not found before, as after a syntax error, and
/// `parse_xml_items` stops the script with an error naming the limit. The value costs no memory of its own below about 100,000 (8
/// bytes an element; the names never hold more than the body): it is chosen so that no real document is refused,
/// four times the default limit of libxml2 (256, which the SOAP stacks built on it apply) and half of its "huge"
/// mode (2,048). To raise when a real document is refused; the memory test of `tests/script_budget.rs` sends bodies
/// nested from 1 to one element per three bytes deep, and fails without a limit (+31 MiB for a condition).
pub(crate) const XML_DEPTH_LIMIT: usize = 1024;

#[derive(Debug, Clone, Default)]
pub struct RequestData {
    pub query_params: HashMap<String, String>,
    pub headers: HashMap<String, String>,
    pub body: Vec<u8>,
    pub content_type: Option<String>,
    pub path_params: HashMap<String, String>,
    pub method: String,
    pub remaining_path: String,
    /// The state the service is in (`server::states`), `None` for `START`.
    pub state: Option<String>,
    /// The tables of the service.
    pub tables: TablesInReach,
}

/// How one condition was judged, for the rule tester only; the production path (`matches_group`) stays a plain
/// boolean so as not to weigh on every request. Holds the value found (or its absence) and, when the condition
/// fails, a hint when the same key exists in another source of the request (a path parameter typed as a query
/// parameter, for instance).
#[derive(Debug, Clone, Serialize)]
pub struct ConditionEvaluation {
    pub condition: Condition,
    pub matched: bool,
    pub found_value: Option<String>,
    pub hint: Option<String>,
}

/// How a `ConditionGroup` (all_of and any_of) was judged: the detailed twin of `MatchEngine::matches_group` (see
/// `evaluate_group` for why the all/any glue is written twice).
#[derive(Debug, Clone, Serialize)]
pub struct GroupEvaluation {
    pub all_of: Vec<ConditionEvaluation>,
    pub any_of: Vec<ConditionEvaluation>,
    pub matched: bool,
}

/// Input of the rule tester: the rule being edited, saved or not, tested against a captured request.
pub struct RuleTestInput<'a> {
    pub method: &'a str,
    pub sub_path: &'a Option<String>,
    pub conditions: &'a ConditionGroup,
    /// The one state the rule answers in.
    pub only_in: Option<&'a str>,
}

/// Result of the rule tester: method, sub-path and conditions, each with its own verdict, and the detail of each
/// condition.
#[derive(Debug, Clone, Serialize)]
pub struct RuleTestOutcome {
    pub method_matches: bool,
    pub sub_path_matches: bool,
    pub path_params: HashMap<String, String>,
    pub group: GroupEvaluation,
    pub state_matches: bool,
    pub overall_matched: bool,
}

/// The rule about to be saved (created or edited), for conflict detection (`find_rule_conflicts`). Same shape as
/// `RuleTestInput`, a separate type because it serves another purpose.
pub struct RuleConflictDraft<'a> {
    pub method: &'a str,
    pub sub_path: &'a Option<String>,
    pub conditions: &'a ConditionGroup,
    /// The one state the rule answers in.
    pub only_in: Option<&'a str>,
}

/// Another rule of the same service, as stored; its position is its index in the slice given to
/// `find_rule_conflicts`.
pub struct OtherRuleConflictInput<'a> {
    pub name: &'a str,
    pub method: &'a str,
    pub sub_path: &'a Option<String>,
    pub conditions: &'a ConditionGroup,
    /// The one state the rule answers in.
    pub only_in: Option<&'a str>,
}

/// Which of two overlapping rules would really apply, given the current order (first match wins). Informative
/// only: it explains, it changes nothing.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum ConflictWinner {
    /// The rule being saved comes first: the other rule would be hidden for the requests concerned.
    Draft,
    /// The other rule, already stored before it, comes first: the rule being saved would never trigger for these
    /// requests.
    Other,
}

#[derive(Debug, Clone, Serialize)]
pub struct RuleConflict {
    pub other_rule_name: String,
    pub winner: ConflictWinner,
}

impl MatchEngine {
    pub fn first_match<'a>(
        rules: &'a [Rule],
        req: &RequestData,
    ) -> Option<(&'a Rule, HashMap<String, String>)> {
        rules.iter().find_map(|rule| {
            if !Self::matches_state(rule.only_in(), req) {
                return None;
            }
            Some((rule, Self::matches_in_some_state(rule, req)?))
        })
    }

    /// The parameters of its sub-path when a rule answers this request, in the state it asks for if it asks for one.
    pub(crate) fn matches_in_some_state(
        rule: &Rule,
        req: &RequestData,
    ) -> Option<HashMap<String, String>> {
        if !Self::matches_method(&rule.method, &req.method) {
            return None;
        }
        let sub_params = Self::matches_sub_path(&rule.sub_path, &req.remaining_path)?;
        Self::matches_group(&rule.conditions, req, Some(&sub_params)).then_some(sub_params)
    }

    /// Whether a rule that answers in this state only does so in the one of the service. Shared like `matches_method`.
    pub(crate) fn matches_state(only_in: Option<&str>, req: &RequestData) -> bool {
        only_in.is_none_or(|state| state == req.state.as_deref().unwrap_or(START))
    }

    /// Shared by the production path (`first_match`) and the rule tester (`evaluate_rule_test`).
    pub(crate) fn matches_method(rule_method: &str, request_method: &str) -> bool {
        rule_method.eq_ignore_ascii_case(request_method)
    }

    /// Shared with the rule tester as well. No sub-path accepts any path, and `/` the root of the service alone.
    pub(crate) fn matches_sub_path(
        sub_path: &Option<String>,
        remaining: &str,
    ) -> Option<HashMap<String, String>> {
        match sub_path {
            None => Some(HashMap::new()),
            Some(pattern) => {
                let (pattern, remaining) = (pattern_segments(pattern), path_segments(remaining));
                if pattern.is_empty() {
                    return remaining.is_empty().then(HashMap::new);
                }
                match_segments(&pattern, &remaining).map(|(params, _)| params)
            }
        }
    }

    /// Also used by `messaging::matcher` to match a Kafka message against a rule's conditions, without the HTTP-only
    /// method and sub-path (`sub_params` is then `None`).
    ///
    /// `sub_params` holds what the rule's own sub-path pattern captured (`/orders/{id}`): a path parameter condition
    /// reads it first, then the service's listen path parameters, the precedence the rendered response and the rule
    /// tester (`evaluate_rule_test`) follow. Passed by reference so that the request is never copied per rule.
    pub(crate) fn matches_group(
        group: &ConditionGroup,
        req: &RequestData,
        sub_params: Option<&HashMap<String, String>>,
    ) -> bool {
        let eval = |c: &Condition| Self::eval(c, req, sub_params);
        let all_ok = group.all_of.is_empty() || group.all_of.iter().all(eval);
        let any_ok = group.any_of.is_empty() || group.any_of.iter().any(eval);
        all_ok && any_ok
    }

    fn eval(
        condition: &Condition,
        req: &RequestData,
        sub_params: Option<&HashMap<String, String>>,
    ) -> bool {
        let extracted = Self::extract(&condition.source, req, sub_params);
        Self::holds(&condition.operator, extracted.as_deref(), req)
    }

    fn holds(op: &Operator, value: Option<&str>, req: &RequestData) -> bool {
        match op {
            Operator::InTable { table, column } => Self::row(table, column, value, req).is_some(),
            _ => Self::apply_op(op, value),
        }
    }

    fn row<'r>(
        table: &str,
        column: &str,
        value: Option<&str>,
        req: &'r RequestData,
    ) -> Option<Row<'r>> {
        req.tables.named(table)?.row(column, value?)
    }

    /// The row a rule that takes this request answers with: that of its first condition on a table that holds.
    pub(crate) fn row_of<'r>(
        group: &ConditionGroup,
        req: &'r RequestData,
        path_params: &HashMap<String, String>,
    ) -> Option<Row<'r>> {
        let mut conditions = group.all_of.iter().chain(&group.any_of);
        conditions.find_map(|condition| {
            let Operator::InTable { table, column } = &condition.operator else {
                return None;
            };
            let value = Self::extract(&condition.source, req, Some(path_params));
            Self::row(table, column, value.as_deref(), req)
        })
    }

    /// The detailed version of `matches_group`, for the rule tester only. It uses the same primitives (`extract`,
    /// `apply_op`), so no matching logic is duplicated; only the all/any glue below is.
    ///
    /// `matches_group` does not delegate to it because production calls `matches_group` on every request, and building
    /// the detail (cloned conditions, hints, strings) only to drop it would slow that path for nothing. A test
    /// (`evaluate_group_matches_agree_with_matches_group`) keeps the two in agreement instead.
    pub fn evaluate_group(group: &ConditionGroup, req: &RequestData) -> GroupEvaluation {
        let all_of: Vec<ConditionEvaluation> = group
            .all_of
            .iter()
            .map(|c| Self::eval_detailed(c, req))
            .collect();
        let any_of: Vec<ConditionEvaluation> = group
            .any_of
            .iter()
            .map(|c| Self::eval_detailed(c, req))
            .collect();
        let all_ok = all_of.is_empty() || all_of.iter().all(|e| e.matched);
        let any_ok = any_of.is_empty() || any_of.iter().any(|e| e.matched);
        GroupEvaluation {
            all_of,
            any_of,
            matched: all_ok && any_ok,
        }
    }

    fn eval_detailed(condition: &Condition, req: &RequestData) -> ConditionEvaluation {
        let found_value = Self::extract(&condition.source, req, None);
        let matched = Self::holds(&condition.operator, found_value.as_deref(), req);
        let hint = if matched {
            None
        } else {
            Self::cross_source_hint(&condition.source, req)
        };
        ConditionEvaluation {
            condition: condition.clone(),
            matched,
            found_value,
            hint,
        }
    }

    /// When a condition on a named key (query parameter, header, path parameter, form field) fails, looks for the same
    /// key in another source of the captured request, to point at a probably wrong source choice. JSON pointers, XPath
    /// and the raw body are paths or whole bodies, not names that compare across sources: no hint for them.
    fn cross_source_hint(source: &ConditionSource, req: &RequestData) -> Option<String> {
        let query = || crate::i18n::tr("query parameter", &[]);
        let header = || crate::i18n::tr("header", &[]);
        let path = || crate::i18n::tr("path parameter", &[]);
        let form = || crate::i18n::tr("form field", &[]);
        let (key, current_label) = match source {
            ConditionSource::QueryParam(k) => (k, query()),
            ConditionSource::Header(k) => (k, header()),
            ConditionSource::PathParam(k) => (k, path()),
            ConditionSource::FormField(k) => (k, form()),
            _ => return None,
        };

        let mut found_in = Vec::new();
        if !matches!(source, ConditionSource::PathParam(_)) && req.path_params.contains_key(key) {
            found_in.push(path());
        }
        if !matches!(source, ConditionSource::QueryParam(_)) && req.query_params.contains_key(key) {
            found_in.push(query());
        }
        if !matches!(source, ConditionSource::Header(_))
            && req.headers.keys().any(|h| h.eq_ignore_ascii_case(key))
        {
            found_in.push(header());
        }

        if found_in.is_empty() {
            None
        } else {
            Some(crate::i18n::tr(
                "'{0}' was not found as a {1}, but it is present as a {2} in this request",
                &[key, &current_label, &found_in.join(", ")],
            ))
        }
    }

    /// The rule tester (`POST /api/rule-test`): evaluates method, sub-path and conditions of the rule being edited
    /// against a captured request, with no change and no network call, through the same `matches_method`,
    /// `matches_sub_path` and `evaluate_group` as `first_match`.
    pub fn evaluate_rule_test(input: RuleTestInput, req: &RequestData) -> RuleTestOutcome {
        let method_matches = Self::matches_method(input.method, &req.method);
        let state_matches = Self::matches_state(input.only_in, req);
        let sub_params = Self::matches_sub_path(input.sub_path, &req.remaining_path);
        let sub_path_matches = sub_params.is_some();

        let mut path_params = req.path_params.clone();
        if let Some(p) = sub_params {
            path_params.extend(p);
        }

        let merged_req = RequestData {
            path_params: path_params.clone(),
            ..req.clone()
        };
        let group = Self::evaluate_group(input.conditions, &merged_req);

        RuleTestOutcome {
            method_matches,
            sub_path_matches,
            state_matches,
            overall_matched: state_matches && method_matches && sub_path_matches && group.matched,
            path_params,
            group,
        }
    }

    /// Conflict detection when a rule is saved (`POST /api/rule-conflicts`, stateless); never called on the
    /// production path. Rules are tried in order and the first match wins, so sharing requests is no conflict by
    /// itself (a specific rule before a general fallback is the usual way to write one): a conflict is a rule that
    /// never triggers because a rule before it takes every request it accepts (`shadowing::hides`, exact for every
    /// operator but real regular expressions, where it stays silent rather than wrong).
    ///
    /// `other_rules` are the service's other rules in their current order (the one being edited left out by the
    /// caller). `draft_position` is where the saved rule will sit: its index for an edit in place, or
    /// `other_rules.len()` for a new rule (the UI appends it). A rule before that position may hide the draft
    /// (`winner: Other`), a rule after it may be hidden by the draft (`winner: Draft`).
    pub fn find_rule_conflicts(
        draft: &RuleConflictDraft,
        other_rules: &[OtherRuleConflictInput],
        draft_position: usize,
    ) -> Vec<RuleConflict> {
        let draft_shape = RuleShape {
            method: draft.method,
            sub_path: draft.sub_path,
            conditions: draft.conditions,
            only_in: draft.only_in,
        };
        other_rules
            .iter()
            .enumerate()
            .filter_map(|(i, other)| {
                let other_shape = RuleShape {
                    method: other.method,
                    sub_path: other.sub_path,
                    conditions: other.conditions,
                    only_in: other.only_in,
                };
                let winner = if i < draft_position {
                    hides(&other_shape, &draft_shape).then_some(ConflictWinner::Other)
                } else {
                    hides(&draft_shape, &other_shape).then_some(ConflictWinner::Draft)
                }?;
                Some(RuleConflict {
                    other_rule_name: other.name.to_string(),
                    winner,
                })
            })
            .collect()
    }

    pub(crate) fn extract(
        source: &ConditionSource,
        req: &RequestData,
        sub_params: Option<&HashMap<String, String>>,
    ) -> Option<String> {
        match source {
            ConditionSource::QueryParam(key) => req.query_params.get(key).cloned(),
            ConditionSource::Header(key) => {
                let lower = key.to_ascii_lowercase();
                req.headers
                    .iter()
                    .find(|(k, _)| k.to_ascii_lowercase() == lower)
                    .map(|(_, v)| v.clone())
            }
            ConditionSource::JsonPointer(pointer) => Self::extract_json_pointer(&req.body, pointer),
            ConditionSource::XPath(path) => Self::extract_xpath(&req.body, path),
            ConditionSource::FormField(field) => Self::extract_form_field(&req.body, field),
            ConditionSource::PathParam(key) => sub_params
                .and_then(|p| p.get(key))
                .or_else(|| req.path_params.get(key))
                .cloned(),
            ConditionSource::BodyRaw => String::from_utf8(req.body.clone()).ok(),
        }
    }

    fn extract_json_pointer(body: &[u8], pointer: &str) -> Option<String> {
        match crate::engine::json_pointer::value_at(body, pointer)? {
            serde_json::Value::String(s) => Some(s),
            other => Some(other.to_string()),
        }
    }

    // Also used by `engine::template::resolve_variable` for {{xpath.path}}, so XML is parsed in one place.
    pub(crate) fn extract_xpath(body: &[u8], path: &str) -> Option<String> {
        let text = std::str::from_utf8(body).ok()?;
        let segments: Vec<&str> = path.split('/').filter(|s| !s.is_empty()).collect();
        Self::walk_xml(text, &segments)
    }

    // Follows the path with two counters standing for the stack of open elements, whatever its depth: `depth`
    // elements are open, and the first `on_path` of them, from the root, are the first segments. A flat depth counter
    // alone broke as soon as an unrelated sibling element (an empty <Header></Header> written in full before <Body>)
    // closed between two matched segments. The value is the text from the start of the first element at the path to
    // the first end tag after it. The reading stops, finding nothing, at the first malformed part of the text and
    // at the first element nested deeper than `XML_DEPTH_LIMIT`.
    fn walk_xml(xml: &str, segments: &[&str]) -> Option<String> {
        use quick_xml::events::Event;
        use quick_xml::reader::Reader;

        let mut reader = Reader::from_str(xml);
        let (mut depth, mut on_path) = (0usize, 0usize);
        let mut capture = false;
        let mut result = String::new();
        // The element at depth `depth` (0 for the root) continues the path when every element above it does.
        let continues_path = |depth: usize, on_path: usize, local: &str| {
            on_path == depth && segments.get(depth) == Some(&local)
        };

        loop {
            match reader.read_event() {
                Ok(Event::Start(e)) => {
                    // A self-closing element below counts the same: no element deeper than the limit is read.
                    if depth >= XML_DEPTH_LIMIT {
                        break;
                    }
                    // Once the value is being captured, `depth` is past the last segment: nothing continues
                    // the path.
                    if continues_path(depth, on_path, Self::local_name_ref(&e)) {
                        on_path += 1;
                        capture = on_path == segments.len();
                    }
                    depth += 1;
                }
                Ok(Event::Empty(e)) => {
                    // A self-closing element (`<tag/>`): no separate text or end event follows.
                    if depth >= XML_DEPTH_LIMIT {
                        break;
                    }
                    if depth + 1 == segments.len()
                        && continues_path(depth, on_path, Self::local_name_ref(&e))
                    {
                        return Some(result);
                    }
                }
                Ok(event @ (Event::Text(_) | Event::CData(_) | Event::GeneralRef(_))) => {
                    if capture && let Some(text) = Self::xml_text(&event) {
                        result.push_str(&text);
                    }
                }
                Ok(Event::End(_)) => {
                    if capture {
                        return Some(result);
                    }
                    // The reader, as configured by default (`allow_unmatched_ends` off), refuses an end tag that
                    // closes no open element: `depth` is never 0 here.
                    depth -= 1;
                    on_path = on_path.min(depth);
                }
                Ok(Event::Eof) => break,
                Err(_) => break,
                _ => {}
            }
        }
        None
    }

    // The name of an element without its namespace prefix (`soap:Body` -> `Body`), borrowed from the event: an element
    // name may be as long as the body, and a copy of each one would hold it once more. Also used by the
    // parse_xml_items script function, so prefixes are dropped in one place.
    pub(crate) fn local_name_ref<'a>(e: &'a quick_xml::events::BytesStart<'_>) -> &'a str {
        let full = e.name().into_inner();
        full.rsplit(':').next().unwrap_or(full)
    }

    /// The text a text, CDATA or reference event stands for. The reader reports `&amp;`, `&#233;`... as reference
    /// events of their own: the five predefined entities and character references are resolved, any other
    /// reference is dropped (no DTD is ever read, so it cannot be defined). A CDATA section is text as written
    /// (`<![CDATA[a &amp; <b>]]>` gives `a &amp; <b>`), and a text may come in several pieces of each kind. A text
    /// is borrowed from the body unless its line breaks are rewritten, which copies it whole: a reader that bounds
    /// what it keeps reads `xml_text_len` first.
    pub(crate) fn xml_text<'i>(
        event: &quick_xml::events::Event<'i>,
    ) -> Option<std::borrow::Cow<'i, str>> {
        use quick_xml::events::Event;
        use std::borrow::Cow;
        match event {
            Event::Text(text) => Some(text.xml10_content()),
            Event::CData(text) => Some(text.xml10_content()),
            Event::GeneralRef(reference) => match reference.resolve_char_ref() {
                Ok(Some(c)) => Some(Cow::Owned(c.to_string())),
                Ok(None) => quick_xml::escape::resolve_xml_entity(&reference.xml10_content())
                    .map(Cow::Borrowed),
                Err(_) => None,
            },
            _ => None,
        }
    }

    /// The length of what `xml_text` gives for an event, without copying a text. XML 1.0 reads `\r\n` and a lone
    /// `\r` as one `\n`, so a text loses one byte for each `\r\n` it holds.
    pub(crate) fn xml_text_len(event: &quick_xml::events::Event<'_>) -> usize {
        use quick_xml::events::Event;
        let normalized = |raw: &str| raw.len() - raw.matches("\r\n").count();
        match event {
            Event::Text(text) => normalized(text),
            Event::CData(text) => normalized(text),
            Event::GeneralRef(_) => Self::xml_text(event).map_or(0, |text| text.len()),
            _ => 0,
        }
    }

    fn extract_form_field(body: &[u8], field: &str) -> Option<String> {
        let text = std::str::from_utf8(body).ok()?;
        url::form_urlencoded::parse(text.as_bytes())
            .find(|(k, _)| k == field)
            .map(|(_, v)| v.into_owned())
    }

    pub(crate) fn apply_op(op: &Operator, value: Option<&str>) -> bool {
        match op {
            Operator::Exists => value.is_some(),
            // Told by the tables of the service alone (`holds`).
            Operator::InTable { .. } => false,
            Operator::Eq(expected) => value == Some(expected.as_str()),
            Operator::Contains(sub) => value.is_some_and(|v| v.contains(sub.as_str())),
            Operator::Regex(pattern) => {
                let Some(v) = value else { return false };
                crate::engine::regex_cache::text(pattern).is_some_and(|re| re.is_match(v))
            }
        }
    }
}

/// Percent-decodes `s` into UTF-8 (an invalid sequence becomes U+FFFD): `%C3%A9` is `é`, in any script. Decoding
/// byte by byte into chars read every escaped byte as Latin-1, so non-ASCII path parameters came out garbled.
pub(crate) fn url_decode(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut decoded = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%'
            && i + 2 < bytes.len()
            && let (Some(high), Some(low)) = (hex_digit(bytes[i + 1]), hex_digit(bytes[i + 2]))
        {
            decoded.push(high << 4 | low);
            i += 3;
            continue;
        }
        decoded.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&decoded).into_owned()
}

fn hex_digit(byte: u8) -> Option<u8> {
    (byte as char).to_digit(16).map(|d| d as u8)
}

pub(crate) fn match_path(
    listen_path: &str,
    request_path: &str,
) -> Option<(HashMap<String, String>, String)> {
    let decoded_pat = pattern_segments(listen_path);
    let decoded_req = path_segments(request_path);
    let (params, matched_count) = match_segments(&decoded_pat, &decoded_req)?;

    let remaining = if matched_count < decoded_req.len() {
        format!("/{}", decoded_req[matched_count..].join("/"))
    } else {
        String::new()
    };

    Some((params, remaining))
}

/// The segments of a path, decoded, as `match_path` reads a request: empty segments left out.
pub(crate) fn path_segments(path: &str) -> Vec<String> {
    path.split('/')
        .filter(|s| !s.is_empty())
        .map(url_decode)
        .collect()
}

/// A segment of a pattern. What makes a parameter or a wildcard is read before the decoding: `%7Bid%7D`, `%3Aid` and
/// `%2A` are the way to write a segment that is `{id}`, `:id` or `*` itself.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum PatternSegment {
    /// `*`: any rest, none included. What follows it is never read.
    Any,
    /// `{name}` or `:name`.
    Param(String),
    Literal(String),
}

impl PatternSegment {
    pub(crate) fn read(raw: &str) -> Self {
        let braced = |raw: &str| raw.strip_prefix('{')?.strip_suffix('}').map(url_decode);
        if raw == "*" {
            Self::Any
        } else if let Some(name) = raw.strip_prefix(':') {
            Self::Param(url_decode(name))
        } else if let Some(name) = braced(raw) {
            Self::Param(name)
        } else {
            Self::Literal(url_decode(raw))
        }
    }
}

/// The segments of a pattern, as `match_path` reads it: empty ones left out.
pub(crate) fn pattern_segments(pattern: &str) -> Vec<PatternSegment> {
    pattern
        .split('/')
        .filter(|s| !s.is_empty())
        .map(PatternSegment::read)
        .collect()
}

/// Whether a pattern's segments accept a request's (both from `pattern_segments` and `path_segments`), as
/// `match_path` decides, without building what it returns: for a caller that tries many patterns against one path.
pub(crate) fn segments_match(pattern: &[PatternSegment], request: &[String]) -> bool {
    match_segments(pattern, request).is_some()
}

/// Whether some path is accepted by both patterns (both from `pattern_segments`).
pub(crate) fn patterns_meet(one: &[PatternSegment], other: &[PatternSegment]) -> bool {
    if one.is_empty() || other.is_empty() {
        return false;
    }
    let (mut one, mut other) = (one.iter(), other.iter());
    loop {
        match (one.next(), other.next()) {
            (Some(PatternSegment::Any), _) | (_, Some(PatternSegment::Any)) | (None, None) => {
                return true;
            }
            (Some(PatternSegment::Literal(a)), Some(PatternSegment::Literal(b))) if a != b => {
                return false;
            }
            (Some(_), Some(_)) => {}
            (None, _) | (_, None) => return false,
        }
    }
}

/// The parameters a pattern captures from a request and the number of request segments it matched, `None` when it
/// does not match.
fn match_segments(
    pattern_segs: &[PatternSegment],
    request_segs: &[String],
) -> Option<(HashMap<String, String>, usize)> {
    if pattern_segs.is_empty() {
        return None;
    }

    let mut params = HashMap::new();
    let mut has_wildcard = false;
    let mut matched_count = 0;

    for (i, pat) in pattern_segs.iter().enumerate() {
        if *pat == PatternSegment::Any {
            has_wildcard = true;
            matched_count = i;
            break;
        }
        let segment = request_segs.get(i)?;
        match pat {
            PatternSegment::Param(name) => {
                params.insert(name.clone(), segment.clone());
            }
            PatternSegment::Literal(text) if text == segment => {}
            _ => return None,
        }
        matched_count = i + 1;
    }

    if !has_wildcard && request_segs.len() != pattern_segs.len() {
        return None;
    }
    Some((params, matched_count))
}

#[cfg(test)]
mod conflict_judge;

#[cfg(test)]
mod tests {
    // Equivalent mutants (cargo-mutants, excluded in .cargo/mutants.toml):
    // - `|` replaced by `^` in `url_decode`: `high << 4` has its four low bits at zero and `low` is below 16, so both
    //   operators give the same byte.

    use super::*;
    use crate::models::*;

    fn make_req(
        query: &[(&str, &str)],
        headers: &[(&str, &str)],
        body: &[u8],
        ct: Option<&str>,
    ) -> RequestData {
        RequestData {
            tables: Default::default(),
            state: None,
            query_params: query
                .iter()
                .map(|(k, v)| (k.to_string(), v.to_string()))
                .collect(),
            headers: headers
                .iter()
                .map(|(k, v)| (k.to_string(), v.to_string()))
                .collect(),
            body: body.to_vec(),
            content_type: ct.map(String::from),
            path_params: HashMap::new(),
            method: "GET".into(),
            remaining_path: String::new(),
        }
    }

    fn simple_rule(name: &str, conditions: ConditionGroup) -> Rule {
        Rule {
            state: None,
            name: name.into(),
            method: "GET".into(),
            sub_path: None,
            action: RuleAction::default(),
            script: None,
            response_mode: None,
            conditions,
            response: MockResponse {
                status: 200,
                headers: vec![],
                body: vec![BodyFragment::Literal { value: name.into() }],
                chaos: None,
                events: None,
                file: None,
                callbacks: Vec::new(),
            },
            automatic: None,
            scenarios: Vec::new(),
        }
    }

    #[test]
    fn first_match_returns_first_matching_rule() {
        let rules = vec![
            simple_rule(
                "r1",
                ConditionGroup {
                    all_of: vec![Condition {
                        source: ConditionSource::Header("x-env".into()),
                        operator: Operator::Eq("prod".into()),
                    }],
                    any_of: vec![],
                },
            ),
            simple_rule(
                "r2",
                ConditionGroup {
                    all_of: vec![Condition {
                        source: ConditionSource::Header("x-env".into()),
                        operator: Operator::Eq("staging".into()),
                    }],
                    any_of: vec![],
                },
            ),
        ];
        let req = make_req(&[], &[("x-env", "staging")], b"", None);
        let (matched, _) = MatchEngine::first_match(&rules, &req).unwrap();
        assert_eq!(matched.name, "r2");
    }

    #[test]
    fn no_match_returns_none() {
        let rules = vec![simple_rule(
            "r1",
            ConditionGroup {
                all_of: vec![Condition {
                    source: ConditionSource::Header("x-env".into()),
                    operator: Operator::Eq("prod".into()),
                }],
                any_of: vec![],
            },
        )];
        let req = make_req(&[], &[("x-env", "dev")], b"", None);
        assert!(MatchEngine::first_match(&rules, &req).is_none());
    }

    #[test]
    fn empty_conditions_always_match() {
        let rules = vec![simple_rule("catch-all", ConditionGroup::default())];
        let req = make_req(&[], &[], b"", None);
        let (matched, _) = MatchEngine::first_match(&rules, &req).unwrap();
        assert_eq!(matched.name, "catch-all");
    }

    #[test]
    fn query_param_eq() {
        let rules = vec![simple_rule(
            "qp",
            ConditionGroup {
                all_of: vec![Condition {
                    source: ConditionSource::QueryParam("id".into()),
                    operator: Operator::Eq("42".into()),
                }],
                any_of: vec![],
            },
        )];
        let req = make_req(&[("id", "42")], &[], b"", None);
        assert!(MatchEngine::first_match(&rules, &req).is_some());
    }

    #[test]
    fn header_case_insensitive() {
        let rules = vec![simple_rule(
            "hdr",
            ConditionGroup {
                all_of: vec![Condition {
                    source: ConditionSource::Header("Content-Type".into()),
                    operator: Operator::Contains("json".into()),
                }],
                any_of: vec![],
            },
        )];
        let req = make_req(&[], &[("content-type", "application/json")], b"", None);
        assert!(MatchEngine::first_match(&rules, &req).is_some());
    }

    #[test]
    fn json_pointer_extraction() {
        let body = br#"{"user":{"role":"admin","id":5}}"#;
        let rules = vec![simple_rule(
            "jp",
            ConditionGroup {
                all_of: vec![
                    Condition {
                        source: ConditionSource::JsonPointer("/user/role".into()),
                        operator: Operator::Eq("admin".into()),
                    },
                    Condition {
                        source: ConditionSource::JsonPointer("/user/id".into()),
                        operator: Operator::Eq("5".into()),
                    },
                ],
                any_of: vec![],
            },
        )];
        let req = make_req(&[], &[], body, Some("application/json"));
        assert!(MatchEngine::first_match(&rules, &req).is_some());
    }

    #[test]
    fn xpath_extraction() {
        let body = br#"<Envelope><Body><id>123</id></Body></Envelope>"#;
        let rules = vec![simple_rule(
            "xp",
            ConditionGroup {
                all_of: vec![Condition {
                    source: ConditionSource::XPath("Envelope/Body/id".into()),
                    operator: Operator::Eq("123".into()),
                }],
                any_of: vec![],
            },
        )];
        let req = make_req(&[], &[], body, Some("text/xml"));
        assert!(MatchEngine::first_match(&rules, &req).is_some());
    }

    #[test]
    fn xpath_condition_reads_a_cdata_section_as_text() {
        let body = b"<Envelope><Body><Siret><![CDATA[123]]></Siret></Body></Envelope>";
        let rules = vec![simple_rule(
            "cdata",
            ConditionGroup {
                all_of: vec![Condition {
                    source: ConditionSource::XPath("Envelope/Body/Siret".into()),
                    operator: Operator::Eq("123".into()),
                }],
                any_of: vec![],
            },
        )];
        let req = make_req(&[], &[], body, Some("text/xml"));
        assert!(MatchEngine::first_match(&rules, &req).is_some());
    }

    #[test]
    fn xpath_with_namespace() {
        let body = br#"<soap:Envelope><soap:Body><ns:id>abc</ns:id></soap:Body></soap:Envelope>"#;
        let rules = vec![simple_rule(
            "xpns",
            ConditionGroup {
                all_of: vec![Condition {
                    source: ConditionSource::XPath("Envelope/Body/id".into()),
                    operator: Operator::Eq("abc".into()),
                }],
                any_of: vec![],
            },
        )];
        let req = make_req(&[], &[], body, Some("text/xml"));
        assert!(MatchEngine::first_match(&rules, &req).is_some());
    }

    #[test]
    fn xpath_soap_with_header_sibling_before_body() {
        // An empty <Header></Header> written in full next to <Body> must not break the match of an ancestor already
        // matched (Envelope).
        let body = br#"<SOAP:Envelope><SOAP-ENV:Header></SOAP-ENV:Header><SOAP-ENV:Body><ns3:recherche><ns3:Siret>12345678901234</ns3:Siret></ns3:recherche></SOAP-ENV:Body></SOAP:Envelope>"#;
        let rules = vec![simple_rule(
            "soap-header-sibling",
            ConditionGroup {
                all_of: vec![Condition {
                    source: ConditionSource::XPath("Envelope/Body/recherche".into()),
                    operator: Operator::Exists,
                }],
                any_of: vec![],
            },
        )];
        let req = make_req(&[], &[], body, Some("text/xml"));
        assert!(MatchEngine::first_match(&rules, &req).is_some());
    }

    #[test]
    fn xpath_soap_distinguishes_sibling_operations() {
        // Two operations of one service (recherche, mode), same envelope with a Header: only the rule whose XPath names the
        // operation present in the body matches.
        let body_recherche = br#"<SOAP:Envelope><SOAP-ENV:Header></SOAP-ENV:Header><SOAP-ENV:Body><ns3:recherche><ns3:Siret>12345678901234</ns3:Siret></ns3:recherche></SOAP-ENV:Body></SOAP:Envelope>"#;
        let rules = vec![
            simple_rule(
                "op-mode",
                ConditionGroup {
                    all_of: vec![Condition {
                        source: ConditionSource::XPath("Envelope/Body/mode".into()),
                        operator: Operator::Exists,
                    }],
                    any_of: vec![],
                },
            ),
            simple_rule(
                "op-recherche",
                ConditionGroup {
                    all_of: vec![Condition {
                        source: ConditionSource::XPath("Envelope/Body/recherche".into()),
                        operator: Operator::Exists,
                    }],
                    any_of: vec![],
                },
            ),
        ];
        let req = make_req(&[], &[], body_recherche, Some("text/xml"));
        let (matched, _) = MatchEngine::first_match(&rules, &req).unwrap();
        assert_eq!(matched.name, "op-recherche");
    }

    #[test]
    fn xpath_matches_self_closing_target_element() {
        // A self-closing operation element (<ns3:mode/>, with no children) must match too.
        let body = br#"<SOAP:Envelope><SOAP-ENV:Header/><SOAP-ENV:Body><ns3:mode/></SOAP-ENV:Body></SOAP:Envelope>"#;
        let result = MatchEngine::extract_xpath(body, "Envelope/Body/mode");
        assert_eq!(result, Some(String::new()));
    }

    #[test]
    fn xpath_finds_nothing_past_a_syntax_error() {
        // The reader could resume after the broken markup and reach `<b>`: a body that stops being XML is read no
        // further, so a condition never matches on what follows the error.
        for body in [
            &br#"<root><!x><b>found</b></root>"#[..],
            br#"<root></x><b>found</b></root>"#,
        ] {
            assert_eq!(MatchEngine::extract_xpath(body, "root/b"), None);
        }
    }

    // The deepest element read is the one `XML_DEPTH_LIMIT` elements down, self-closing or not, whether the path leads
    // to it or the value being captured holds it; one level more finds nothing.
    #[test]
    fn xpath_reads_up_to_the_depth_limit_and_finds_nothing_past_it() {
        let nested = |depth: usize| format!("{}x{}", "<a>".repeat(depth), "</a>".repeat(depth));
        let path = |depth: usize| vec!["a"; depth].join("/");
        let limit = XML_DEPTH_LIMIT;
        assert_eq!(
            MatchEngine::extract_xpath(nested(limit).as_bytes(), &path(limit)),
            Some("x".to_string())
        );
        assert_eq!(
            MatchEngine::extract_xpath(nested(limit + 1).as_bytes(), &path(limit + 1)),
            None
        );
        let self_closing = |depth: usize| {
            format!(
                "{}<a/>{}",
                "<a>".repeat(depth - 1),
                "</a>".repeat(depth - 1)
            )
        };
        assert_eq!(
            MatchEngine::extract_xpath(self_closing(limit).as_bytes(), &path(limit)),
            Some(String::new())
        );
        assert_eq!(
            MatchEngine::extract_xpath(self_closing(limit + 1).as_bytes(), &path(limit + 1)),
            None
        );
        let under_the_value = |depth: usize| format!("<v>y{}", "<b>".repeat(depth - 1));
        let body = format!("{}</b>", under_the_value(limit));
        assert_eq!(
            MatchEngine::extract_xpath(body.as_bytes(), "v"),
            Some("y".to_string())
        );
        let body = format!("{}</b>", under_the_value(limit + 1));
        assert_eq!(MatchEngine::extract_xpath(body.as_bytes(), "v"), None);
    }

    #[test]
    fn xpath_absent_from_a_well_formed_body_is_none() {
        // The whole document is read without finding the path: a sibling, a prefix of the path or a path one level too
        // deep is no match.
        let body = br#"<root><a>1</a><c/></root>"#;
        for path in ["root/b", "a", "root/a/b", "root/c/d", "root/a/1"] {
            assert_eq!(MatchEngine::extract_xpath(body, path), None, "{path}");
        }
    }

    #[test]
    fn form_field_extraction() {
        let body = b"username=admin&password=secret";
        let rules = vec![simple_rule(
            "form",
            ConditionGroup {
                all_of: vec![Condition {
                    source: ConditionSource::FormField("username".into()),
                    operator: Operator::Eq("admin".into()),
                }],
                any_of: vec![],
            },
        )];
        let req = make_req(&[], &[], body, Some("application/x-www-form-urlencoded"));
        assert!(MatchEngine::first_match(&rules, &req).is_some());
    }

    #[test]
    fn body_raw_contains() {
        let body = b"Hello World test payload";
        let rules = vec![simple_rule(
            "raw",
            ConditionGroup {
                all_of: vec![Condition {
                    source: ConditionSource::BodyRaw,
                    operator: Operator::Contains("World".into()),
                }],
                any_of: vec![],
            },
        )];
        let req = make_req(&[], &[], body, None);
        assert!(MatchEngine::first_match(&rules, &req).is_some());
    }

    #[test]
    fn regex_operator() {
        let rules = vec![simple_rule(
            "rgx",
            ConditionGroup {
                all_of: vec![Condition {
                    source: ConditionSource::QueryParam("code".into()),
                    operator: Operator::Regex(r"^\d{3}$".into()),
                }],
                any_of: vec![],
            },
        )];
        let yes = make_req(&[("code", "200")], &[], b"", None);
        let no = make_req(&[("code", "abcd")], &[], b"", None);
        assert!(MatchEngine::first_match(&rules, &yes).is_some());
        assert!(MatchEngine::first_match(&rules, &no).is_none());
    }

    #[test]
    fn exists_operator() {
        let rules = vec![simple_rule(
            "ex",
            ConditionGroup {
                all_of: vec![Condition {
                    source: ConditionSource::Header("x-debug".into()),
                    operator: Operator::Exists,
                }],
                any_of: vec![],
            },
        )];
        let yes = make_req(&[], &[("x-debug", "")], b"", None);
        let no = make_req(&[], &[], b"", None);
        assert!(MatchEngine::first_match(&rules, &yes).is_some());
        assert!(MatchEngine::first_match(&rules, &no).is_none());
    }

    #[test]
    fn all_of_and_any_of_combined() {
        let rules = vec![simple_rule(
            "combo",
            ConditionGroup {
                all_of: vec![Condition {
                    source: ConditionSource::Header("x-env".into()),
                    operator: Operator::Eq("staging".into()),
                }],
                any_of: vec![
                    Condition {
                        source: ConditionSource::QueryParam("debug".into()),
                        operator: Operator::Exists,
                    },
                    Condition {
                        source: ConditionSource::QueryParam("trace".into()),
                        operator: Operator::Exists,
                    },
                ],
            },
        )];

        let ok1 = make_req(&[("debug", "1")], &[("x-env", "staging")], b"", None);
        let ok2 = make_req(&[("trace", "1")], &[("x-env", "staging")], b"", None);
        let fail_header = make_req(&[("debug", "1")], &[("x-env", "prod")], b"", None);
        let fail_any = make_req(&[], &[("x-env", "staging")], b"", None);

        assert!(MatchEngine::first_match(&rules, &ok1).is_some());
        assert!(MatchEngine::first_match(&rules, &ok2).is_some());
        assert!(MatchEngine::first_match(&rules, &fail_header).is_none());
        assert!(MatchEngine::first_match(&rules, &fail_any).is_none());
    }

    #[test]
    fn path_param_condition_reads_the_rule_s_own_sub_path_parameters() {
        // `/orders/{id}` with a condition on `id`: the rule tester merged the sub-path parameters before judging the
        // conditions, production did not, so the rule passed in the tester and never matched a real request.
        let rule = |name: &str, id: &str| Rule {
            sub_path: Some("/orders/{id}".into()),
            ..simple_rule(
                name,
                cg(
                    vec![Condition {
                        source: ConditionSource::PathParam("id".into()),
                        operator: Operator::Eq(id.into()),
                    }],
                    vec![],
                ),
            )
        };
        let rules = vec![rule("first", "1"), rule("second", "2")];
        let mut req = make_req(&[], &[], b"", None);
        req.remaining_path = "/orders/2".into();

        let (matched, params) = MatchEngine::first_match(&rules, &req).unwrap();
        assert_eq!(matched.name, "second");
        assert_eq!(params.get("id").map(String::as_str), Some("2"));

        // A parameter of the service's listen path keeps its own value unless the sub-path names the same parameter,
        // which then wins, as when the response is rendered.
        req.path_params.insert("id".into(), "1".into());
        let (matched, _) = MatchEngine::first_match(&rules, &req).unwrap();
        assert_eq!(matched.name, "second");
    }

    // --- Method matching tests ---

    #[test]
    fn rule_method_get_matches_get_only() {
        let mut rule = simple_rule("get-only", ConditionGroup::default());
        rule.method = "GET".into();
        let rules = vec![rule];

        let mut req_get = make_req(&[], &[], b"", None);
        req_get.method = "GET".into();
        assert!(MatchEngine::first_match(&rules, &req_get).is_some());

        let mut req_post = make_req(&[], &[], b"", None);
        req_post.method = "POST".into();
        assert!(MatchEngine::first_match(&rules, &req_post).is_none());
    }

    #[test]
    fn rule_method_must_match_exactly() {
        let mut rule = simple_rule("get-only", ConditionGroup::default());
        rule.method = "GET".into();
        let rules = vec![rule];

        let mut req_post = make_req(&[], &[], b"", None);
        req_post.method = "POST".into();
        assert!(MatchEngine::first_match(&rules, &req_post).is_none());
    }

    #[test]
    fn sub_path_matches_remaining() {
        let mut rule = simple_rule("sub", ConditionGroup::default());
        rule.sub_path = Some("/users/{id}".into());
        let rules = vec![rule];

        let mut req = make_req(&[], &[], b"", None);
        req.remaining_path = "/users/42".into();
        let (matched, sub_params) = MatchEngine::first_match(&rules, &req).unwrap();
        assert_eq!(matched.name, "sub");
        assert_eq!(sub_params.get("id").unwrap(), "42");
    }

    #[test]
    fn sub_path_no_match() {
        let mut rule = simple_rule("sub", ConditionGroup::default());
        rule.sub_path = Some("/users/{id}".into());
        let rules = vec![rule];

        let mut req = make_req(&[], &[], b"", None);
        req.remaining_path = "/orders/1".into();
        assert!(MatchEngine::first_match(&rules, &req).is_none());
    }

    #[test]
    fn method_and_sub_path_combined() {
        let mut get_rule = simple_rule("get-users", ConditionGroup::default());
        get_rule.method = "GET".into();
        get_rule.sub_path = Some("/users/{id}".into());

        let mut post_rule = simple_rule("post-users", ConditionGroup::default());
        post_rule.method = "POST".into();
        post_rule.sub_path = Some("/users".into());

        let rules = vec![get_rule, post_rule];

        let mut req_get = make_req(&[], &[], b"", None);
        req_get.method = "GET".into();
        req_get.remaining_path = "/users/42".into();
        let (matched, params) = MatchEngine::first_match(&rules, &req_get).unwrap();
        assert_eq!(matched.name, "get-users");
        assert_eq!(params.get("id").unwrap(), "42");

        let mut req_post = make_req(&[], &[], b"", None);
        req_post.method = "POST".into();
        req_post.remaining_path = "/users".into();
        let (matched, _) = MatchEngine::first_match(&rules, &req_post).unwrap();
        assert_eq!(matched.name, "post-users");
    }

    // --- match_path tests ---

    #[test]
    fn two_patterns_meet_where_one_path_is_accepted_by_both() {
        let names = ["a", "b", "{x}", "*"];
        let up_to_three = |names: &[&str]| -> Vec<String> {
            let mut all: Vec<String> = Vec::new();
            let mut last = vec![String::new()];
            for _ in 0..3 {
                let longer = last.iter().flat_map(|start| {
                    let named = names.iter();
                    named.map(move |name| format!("{start}/{name}"))
                });
                last = longer.collect();
                all.extend(last.iter().cloned());
            }
            all
        };
        let mut patterns = up_to_three(&names);
        // It accepts nothing, not even what a lone wildcard does.
        patterns.push(String::new());
        // `c` is what only a parameter or a wildcard takes; a wildcard may take nothing.
        let mut paths = up_to_three(&["a", "b", "c"]);
        paths.push("/".into());
        for one in &patterns {
            for other in &patterns {
                let both = |path: &String| {
                    match_path(one, path).is_some() && match_path(other, path).is_some()
                };
                assert_eq!(
                    patterns_meet(&pattern_segments(one), &pattern_segments(other)),
                    paths.iter().any(both),
                    "{one} {other}"
                );
            }
        }
    }

    #[test]
    fn match_path_wildcard() {
        let r = match_path("/svc-a/*", "/svc-a/foo/bar");
        assert!(r.is_some());
        let (_, remaining) = r.unwrap();
        assert_eq!(remaining, "/foo/bar");
    }

    #[test]
    fn match_path_named_param() {
        let r = match_path("/v4/insee/{siret}", "/v4/insee/44306184100047");
        assert!(r.is_some());
        let (params, _) = r.unwrap();
        assert_eq!(params.get("siret").unwrap(), "44306184100047");
    }

    #[test]
    fn match_path_url_encoded() {
        let r = match_path("/api/v1/*", "/api/v1/hello%20world");
        assert!(r.is_some());
        let (_, remaining) = r.unwrap();
        assert_eq!(remaining, "/hello world");
    }

    #[test]
    fn match_path_encoded_param() {
        let r = match_path("/users/{name}", "/users/John%20Doe");
        assert!(r.is_some());
        let (params, _) = r.unwrap();
        assert_eq!(params.get("name").unwrap(), "John Doe");
    }

    #[test]
    fn match_path_special_chars() {
        let r = match_path("/api/*", "/api/path%3Awith%3Acolons");
        assert!(r.is_some());
        let (_, remaining) = r.unwrap();
        assert_eq!(remaining, "/path:with:colons");
    }

    #[test]
    fn match_path_jenkins_spaces_in_pattern() {
        let pattern = "/job/Zone - Services/job/{branch}/build";
        let url = "/job/Zone%20-%20Services/job/develop/build";
        let r = match_path(pattern, url);
        assert!(r.is_some(), "spaces in pattern must match %20 in URL");
        let (params, _) = r.unwrap();
        assert_eq!(params.get("branch").unwrap(), "develop");
    }

    #[test]
    fn match_path_pattern_encoded() {
        let pattern = "/job/Zone%20-%20Services/job/{branch}/build";
        let url = "/job/Zone%20-%20Services/job/main/build";
        let r = match_path(pattern, url);
        assert!(r.is_some(), "%20 in pattern must match %20 in URL");
        let (params, _) = r.unwrap();
        assert_eq!(params.get("branch").unwrap(), "main");
    }

    #[test]
    fn match_path_jenkins_deep_nested() {
        let pattern = "/job/Zone - Services aux usagers/job/QUARTIER-Gestion/job/ILOT-Cnt/job/{space}/job/{project}/build";
        let url = "/job/Zone%20-%20Services%20aux%20usagers/job/QUARTIER-Gestion/job/ILOT-Cnt/job/my-space/job/my-project/build";
        let r = match_path(pattern, url);
        assert!(r.is_some());
        let (params, _) = r.unwrap();
        assert_eq!(params.get("space").unwrap(), "my-space");
        assert_eq!(params.get("project").unwrap(), "my-project");
    }

    #[test]
    fn match_path_empty_never_matches() {
        assert!(match_path("", "/").is_none());
        assert!(match_path("/", "/").is_none());
    }

    #[test]
    fn match_path_segment_with_one_brace_only_is_literal() {
        // A parameter is a segment wrapped in both braces; one brace alone is part of a literal segment.
        for pattern in ["/orders/{id", "/orders/id}"] {
            let literal = pattern.trim_start_matches("/orders");
            let (params, _) = match_path(pattern, &format!("/orders{literal}")).unwrap();
            assert!(params.is_empty(), "{pattern}");
            assert!(match_path(pattern, "/orders/42").is_none(), "{pattern}");
        }
    }

    #[test]
    fn an_encoded_segment_of_a_pattern_is_the_text_itself() {
        for (pattern, text) in [
            ("/%7Bid%7D", "/{id}"),
            ("/%3Aid", "/:id"),
            ("/%2A", "/*"),
            ("/a%20", "/a "),
        ] {
            let (params, _) = match_path(pattern, text).unwrap();
            assert!(params.is_empty(), "{pattern}");
            assert!(match_path(pattern, "/other").is_none(), "{pattern}");
        }
        let (params, _) = match_path("/:a%20b/{c%20d}", "/1/2").unwrap();
        assert_eq!((&params["a b"][..], &params["c d"][..]), ("1", "2"));
    }

    #[test]
    fn a_sub_path_of_one_slash_is_the_root_of_the_service_alone() {
        let accepts = |sub_path: Option<&str>, remaining: &str| {
            MatchEngine::matches_sub_path(&sub_path.map(String::from), remaining).is_some()
        };
        assert!(accepts(Some("/"), "") && accepts(Some("/"), "/"));
        assert!(!accepts(Some("/"), "/orders"));
        assert!(!accepts(Some("/{id}"), ""));
        assert!(accepts(None, "") && accepts(None, "/orders"));
    }

    // --- evaluate_group / ConditionEvaluation (rule tester) ---

    fn cg(all_of: Vec<Condition>, any_of: Vec<Condition>) -> ConditionGroup {
        ConditionGroup { all_of, any_of }
    }

    #[test]
    fn evaluate_group_reports_found_value_on_match() {
        let group = cg(
            vec![Condition {
                source: ConditionSource::QueryParam("id".into()),
                operator: Operator::Eq("42".into()),
            }],
            vec![],
        );
        let req = make_req(&[("id", "42")], &[], b"", None);
        let result = MatchEngine::evaluate_group(&group, &req);
        assert!(result.matched);
        assert!(result.all_of[0].matched);
        assert_eq!(result.all_of[0].found_value.as_deref(), Some("42"));
        assert!(result.all_of[0].hint.is_none());
    }

    #[test]
    fn evaluate_group_hint_query_param_found_as_path_param() {
        // The typical mistake: a path parameter chosen as a query parameter.
        let group = cg(
            vec![Condition {
                source: ConditionSource::QueryParam("foo".into()),
                operator: Operator::Eq("bar".into()),
            }],
            vec![],
        );
        let mut req = make_req(&[], &[], b"", None);
        req.path_params.insert("foo".into(), "bar".into());
        let result = MatchEngine::evaluate_group(&group, &req);
        assert!(!result.matched);
        assert!(!result.all_of[0].matched);
        assert!(result.all_of[0].found_value.is_none());
        let hint = result.all_of[0].hint.as_deref().unwrap();
        assert!(hint.contains("foo"));
        assert!(hint.contains("path parameter"));
    }

    #[test]
    fn evaluate_group_hint_path_param_found_as_header() {
        let group = cg(
            vec![Condition {
                source: ConditionSource::PathParam("token".into()),
                operator: Operator::Exists,
            }],
            vec![],
        );
        let req = make_req(&[], &[("token", "abc")], b"", None);
        let result = MatchEngine::evaluate_group(&group, &req);
        assert!(!result.all_of[0].matched);
        assert_eq!(
            result.all_of[0].hint.as_deref(),
            Some(
                "'token' was not found as a path parameter, but it is present as a header in this request"
            )
        );
    }

    #[test]
    fn evaluate_group_hint_names_every_other_source_holding_the_key() {
        // Exhaustive over the four named sources and every set of places the key is present in: the hint names the
        // other places holding the key, in the order path, query, header, and never the condition's own source. The
        // header is stored with another case, which the lookup ignores.
        let sources = [
            (ConditionSource::PathParam("k".into()), "path parameter"),
            (ConditionSource::QueryParam("k".into()), "query parameter"),
            (ConditionSource::Header("k".into()), "header"),
            (ConditionSource::FormField("k".into()), "form field"),
        ];
        let places = ["path parameter", "query parameter", "header"];
        for (source, own_label) in &sources {
            for present in 0..8u8 {
                let held = |place: usize| present & (1 << place) != 0;
                let mut req = make_req(&[], &[], b"", None);
                if held(0) {
                    req.path_params.insert("k".into(), "v".into());
                }
                if held(1) {
                    req.query_params.insert("k".into(), "v".into());
                }
                if held(2) {
                    req.headers.insert("K".into(), "v".into());
                }
                let condition = Condition {
                    source: source.clone(),
                    operator: Operator::Eq("never".into()),
                };
                let result = MatchEngine::evaluate_group(&cg(vec![condition], vec![]), &req);
                let others: Vec<&str> = (0..3)
                    .filter(|&p| held(p) && places[p] != *own_label)
                    .map(|p| places[p])
                    .collect();
                let expected = (!others.is_empty()).then(|| {
                    format!(
                        "'k' was not found as a {own_label}, but it is present as a {} in this request",
                        others.join(", ")
                    )
                });
                assert_eq!(
                    result.all_of[0].hint, expected,
                    "source {own_label}, present {present:03b}"
                );
            }
        }
    }

    #[test]
    fn evaluate_group_no_hint_when_key_nowhere_else() {
        let group = cg(
            vec![Condition {
                source: ConditionSource::QueryParam("missing".into()),
                operator: Operator::Exists,
            }],
            vec![],
        );
        let req = make_req(&[], &[], b"", None);
        let result = MatchEngine::evaluate_group(&group, &req);
        assert!(!result.all_of[0].matched);
        assert!(result.all_of[0].hint.is_none());
    }

    #[test]
    fn evaluate_group_no_hint_for_structured_sources() {
        // JSON pointers, XPath and the raw body are not named keys: never a cross-source hint, even on failure.
        let group = cg(
            vec![Condition {
                source: ConditionSource::JsonPointer("/missing".into()),
                operator: Operator::Exists,
            }],
            vec![],
        );
        let req = make_req(&[], &[], b"{}", Some("application/json"));
        let result = MatchEngine::evaluate_group(&group, &req);
        assert!(!result.all_of[0].matched);
        assert!(result.all_of[0].hint.is_none());
    }

    #[test]
    fn evaluate_group_matches_agree_with_matches_group() {
        // evaluate_group must never disagree with the production boolean, over a matrix of cases (match or not, all_of
        // and any_of, several sources).
        let cases: Vec<(ConditionGroup, RequestData)> = vec![
            (
                cg(
                    vec![Condition {
                        source: ConditionSource::Header("x-env".into()),
                        operator: Operator::Eq("prod".into()),
                    }],
                    vec![],
                ),
                make_req(&[], &[("x-env", "prod")], b"", None),
            ),
            (
                cg(
                    vec![Condition {
                        source: ConditionSource::Header("x-env".into()),
                        operator: Operator::Eq("prod".into()),
                    }],
                    vec![],
                ),
                make_req(&[], &[("x-env", "dev")], b"", None),
            ),
            (
                cg(
                    vec![],
                    vec![
                        Condition {
                            source: ConditionSource::QueryParam("debug".into()),
                            operator: Operator::Exists,
                        },
                        Condition {
                            source: ConditionSource::QueryParam("trace".into()),
                            operator: Operator::Exists,
                        },
                    ],
                ),
                make_req(&[("trace", "1")], &[], b"", None),
            ),
            (ConditionGroup::default(), make_req(&[], &[], b"", None)),
        ];

        for (group, req) in cases {
            let boolean_result = MatchEngine::matches_group(&group, &req, None);
            let detailed_result = MatchEngine::evaluate_group(&group, &req).matched;
            assert_eq!(
                boolean_result, detailed_result,
                "matches_group et evaluate_group doivent toujours s'accorder"
            );
        }
    }

    // --- evaluate_rule_test tests ---

    #[test]
    fn evaluate_rule_test_nominal_match() {
        let conditions = cg(
            vec![Condition {
                source: ConditionSource::PathParam("id".into()),
                operator: Operator::Eq("42".into()),
            }],
            vec![],
        );
        let sub_path = Some("/orders/{id}".into());
        let mut req = make_req(&[], &[], b"", None);
        req.method = "GET".into();
        req.remaining_path = "/orders/42".into();

        let outcome = MatchEngine::evaluate_rule_test(
            RuleTestInput {
                only_in: None,
                method: "GET",
                sub_path: &sub_path,
                conditions: &conditions,
            },
            &req,
        );

        assert!(outcome.method_matches);
        assert!(outcome.sub_path_matches);
        assert!(outcome.overall_matched);
        assert_eq!(outcome.path_params.get("id").unwrap(), "42");
        assert!(outcome.group.matched);
    }

    #[test]
    fn evaluate_rule_test_method_mismatch() {
        let conditions = ConditionGroup::default();
        let sub_path = None;
        let mut req = make_req(&[], &[], b"", None);
        req.method = "POST".into();

        let outcome = MatchEngine::evaluate_rule_test(
            RuleTestInput {
                only_in: None,
                method: "GET",
                sub_path: &sub_path,
                conditions: &conditions,
            },
            &req,
        );

        assert!(!outcome.method_matches);
        assert!(!outcome.overall_matched);
    }

    #[test]
    fn evaluate_rule_test_sub_path_mismatch_still_reports_conditions() {
        let conditions = cg(
            vec![Condition {
                source: ConditionSource::Header("x-env".into()),
                operator: Operator::Eq("prod".into()),
            }],
            vec![],
        );
        let sub_path = Some("/orders/{id}".into());
        let mut req = make_req(&[], &[("x-env", "prod")], b"", None);
        req.remaining_path = "/other/path".into();

        let outcome = MatchEngine::evaluate_rule_test(
            RuleTestInput {
                only_in: None,
                method: "GET",
                sub_path: &sub_path,
                conditions: &conditions,
            },
            &req,
        );

        assert!(!outcome.sub_path_matches);
        assert!(!outcome.overall_matched);
        // The conditions are still detailed when the sub-path itself does not match: the UI needs them to explain.
        assert!(outcome.group.matched);
    }

    #[test]
    fn evaluate_rule_test_no_sub_path_matches_any_remaining() {
        let conditions = ConditionGroup::default();
        let sub_path = None;
        let mut req = make_req(&[], &[], b"", None);
        req.remaining_path = "/anything/at/all".into();

        let outcome = MatchEngine::evaluate_rule_test(
            RuleTestInput {
                only_in: None,
                method: "GET",
                sub_path: &sub_path,
                conditions: &conditions,
            },
            &req,
        );

        assert!(outcome.sub_path_matches);
        assert!(outcome.path_params.is_empty());
    }

    // --- find_rule_conflicts tests ---

    fn header_eq(key: &str, val: &str) -> Condition {
        Condition {
            source: ConditionSource::Header(key.into()),
            operator: Operator::Eq(val.into()),
        }
    }

    #[test]
    fn find_rule_conflicts_identical_conditions_detected() {
        let draft_conditions = cg(vec![header_eq("x-env", "prod")], vec![]);
        let other_conditions = cg(vec![header_eq("x-env", "prod")], vec![]);
        let draft = RuleConflictDraft {
            only_in: None,
            method: "GET",
            sub_path: &None,
            conditions: &draft_conditions,
        };
        let other = OtherRuleConflictInput {
            only_in: None,
            name: "existing",
            method: "GET",
            sub_path: &None,
            conditions: &other_conditions,
        };

        let conflicts = MatchEngine::find_rule_conflicts(&draft, &[other], 1);
        assert_eq!(conflicts.len(), 1);
        assert_eq!(conflicts[0].other_rule_name, "existing");
    }

    #[test]
    fn find_rule_conflicts_general_rule_after_a_specific_one_is_no_conflict() {
        // The draft has no condition (matches everything) and the other rule one more: a general fallback added after
        // a more specific rule. Both trigger, the order settles which one answers: nothing to report.
        let draft_conditions = ConditionGroup::default();
        let other_conditions = cg(vec![header_eq("x-env", "prod")], vec![]);
        let draft = RuleConflictDraft {
            only_in: None,
            method: "POST",
            sub_path: &None,
            conditions: &draft_conditions,
        };
        let other = OtherRuleConflictInput {
            only_in: None,
            name: "specific-rule",
            method: "POST",
            sub_path: &None,
            conditions: &other_conditions,
        };

        assert!(MatchEngine::find_rule_conflicts(&draft, &[other], 1).is_empty());
    }

    #[test]
    fn find_rule_conflicts_general_rule_before_a_specific_one_hides_it() {
        let draft_conditions = ConditionGroup::default();
        let other_conditions = cg(vec![header_eq("x-env", "prod")], vec![]);
        let draft = RuleConflictDraft {
            only_in: None,
            method: "POST",
            sub_path: &None,
            conditions: &draft_conditions,
        };
        let other = OtherRuleConflictInput {
            only_in: None,
            name: "specific-rule",
            method: "POST",
            sub_path: &None,
            conditions: &other_conditions,
        };

        let conflicts = MatchEngine::find_rule_conflicts(&draft, &[other], 0);
        assert_eq!(conflicts.len(), 1);
        assert_eq!(conflicts[0].other_rule_name, "specific-rule");
        assert_eq!(conflicts[0].winner, ConflictWinner::Draft);
    }

    #[test]
    fn find_rule_conflicts_no_false_positive_on_disjoint_conditions() {
        let draft_conditions = cg(vec![header_eq("x-env", "prod")], vec![]);
        let other_conditions = cg(vec![header_eq("x-env", "staging")], vec![]);
        let draft = RuleConflictDraft {
            only_in: None,
            method: "GET",
            sub_path: &None,
            conditions: &draft_conditions,
        };
        let other = OtherRuleConflictInput {
            only_in: None,
            name: "staging-rule",
            method: "GET",
            sub_path: &None,
            conditions: &other_conditions,
        };

        let conflicts = MatchEngine::find_rule_conflicts(&draft, &[other], 1);
        assert!(conflicts.is_empty());
    }

    #[test]
    fn find_rule_conflicts_no_conflict_on_different_method() {
        let conditions = ConditionGroup::default();
        let draft = RuleConflictDraft {
            only_in: None,
            method: "GET",
            sub_path: &None,
            conditions: &conditions,
        };
        let other = OtherRuleConflictInput {
            only_in: None,
            name: "post-rule",
            method: "POST",
            sub_path: &None,
            conditions: &conditions,
        };

        let conflicts = MatchEngine::find_rule_conflicts(&draft, &[other], 1);
        assert!(conflicts.is_empty());
    }

    #[test]
    fn find_rule_conflicts_no_conflict_on_incompatible_sub_path_shape() {
        let conditions = ConditionGroup::default();
        let draft_sub = Some("/a/{id}".to_string());
        let other_sub = Some("/b".to_string());
        let draft = RuleConflictDraft {
            only_in: None,
            method: "GET",
            sub_path: &draft_sub,
            conditions: &conditions,
        };
        let other = OtherRuleConflictInput {
            only_in: None,
            name: "other-shape",
            method: "GET",
            sub_path: &other_sub,
            conditions: &conditions,
        };

        let conflicts = MatchEngine::find_rule_conflicts(&draft, &[other], 1);
        assert!(conflicts.is_empty());
    }

    #[test]
    fn find_rule_conflicts_sub_path_same_shape_different_param_name_compatible() {
        let conditions = ConditionGroup::default();
        let draft_sub = Some("/orders/{id}".to_string());
        let other_sub = Some("/orders/:orderId".to_string());
        let draft = RuleConflictDraft {
            only_in: None,
            method: "GET",
            sub_path: &draft_sub,
            conditions: &conditions,
        };
        let other = OtherRuleConflictInput {
            only_in: None,
            name: "colon-syntax-rule",
            method: "GET",
            sub_path: &other_sub,
            conditions: &conditions,
        };

        let conflicts = MatchEngine::find_rule_conflicts(&draft, &[other], 1);
        assert_eq!(conflicts.len(), 1);
    }

    #[test]
    fn find_rule_conflicts_missing_sub_path_covers_any_pattern() {
        let conditions = ConditionGroup::default();
        let other_sub = Some("/x/{id}".to_string());
        let draft = RuleConflictDraft {
            only_in: None,
            method: "GET",
            sub_path: &None,
            conditions: &conditions,
        };
        let other = OtherRuleConflictInput {
            only_in: None,
            name: "specific-path-rule",
            method: "GET",
            sub_path: &other_sub,
            conditions: &conditions,
        };

        // Placed after the rule with a sub-path, the draft still answers every other path; placed before, it hides it.
        assert!(
            MatchEngine::find_rule_conflicts(&draft, std::slice::from_ref(&other), 1).is_empty()
        );
        let conflicts = MatchEngine::find_rule_conflicts(&draft, &[other], 0);
        assert_eq!(conflicts.len(), 1);
    }

    #[test]
    fn find_rule_conflicts_winner_other_when_positioned_before_draft() {
        let conditions = ConditionGroup::default();
        let draft = RuleConflictDraft {
            only_in: None,
            method: "GET",
            sub_path: &None,
            conditions: &conditions,
        };
        let other = OtherRuleConflictInput {
            only_in: None,
            name: "earlier-rule",
            method: "GET",
            sub_path: &None,
            conditions: &conditions,
        };

        // The other rule is at index 0 and the draft is appended (position 1): the other rule is evaluated first and wins.
        let conflicts = MatchEngine::find_rule_conflicts(&draft, &[other], 1);
        assert_eq!(conflicts[0].winner, ConflictWinner::Other);
    }

    #[test]
    fn find_rule_conflicts_winner_draft_when_positioned_after_draft() {
        let conditions = ConditionGroup::default();
        let draft = RuleConflictDraft {
            only_in: None,
            method: "GET",
            sub_path: &None,
            conditions: &conditions,
        };
        let other = OtherRuleConflictInput {
            only_in: None,
            name: "later-rule",
            method: "GET",
            sub_path: &None,
            conditions: &conditions,
        };

        // The draft is edited in place at the head (position 0): the other rule comes after it, so the draft wins.
        let conflicts = MatchEngine::find_rule_conflicts(&draft, &[other], 0);
        assert_eq!(conflicts[0].winner, ConflictWinner::Draft);
    }

    #[test]
    fn find_rule_conflicts_general_rule_after_an_any_of_rule_is_no_conflict() {
        // The draft, with no condition, still answers the requests that meet neither alternative of the other rule.
        let draft_conditions = ConditionGroup::default();
        let other_conditions = cg(
            vec![],
            vec![
                header_eq("x-env", "prod"),
                Condition {
                    source: ConditionSource::QueryParam("debug".into()),
                    operator: Operator::Exists,
                },
            ],
        );
        let draft = RuleConflictDraft {
            only_in: None,
            method: "GET",
            sub_path: &None,
            conditions: &draft_conditions,
        };
        let other = OtherRuleConflictInput {
            only_in: None,
            name: "any-of-rule",
            method: "GET",
            sub_path: &None,
            conditions: &other_conditions,
        };

        let conflicts = MatchEngine::find_rule_conflicts(&draft, &[other], 1);
        assert!(conflicts.is_empty());
    }

    #[test]
    fn path_params_are_decoded_as_utf8_in_any_script() {
        let (params, _) = match_path("/users/{name}", "/users/%C3%A9t%C3%A9").unwrap();
        assert_eq!(params["name"], "été");
        let (params, _) = match_path("/商品/{id}", "/%E5%95%86%E5%93%81/7").unwrap();
        assert_eq!(params["id"], "7");
        let (params, _) = match_path("/q/{text}", "/q/%D9%85%D8%B1%D8%AD%D8%A8%D8%A7").unwrap();
        assert_eq!(params["text"], "مرحبا");
        assert!(match_path("/café/{id}", "/caf%C3%A9/42").is_some());
    }

    #[test]
    fn only_two_hex_digits_form_an_escape() {
        assert_eq!(url_decode("%+1"), "%+1");
        assert_eq!(url_decode("100%"), "100%");
        assert_eq!(url_decode("%2"), "%2");
        assert_eq!(url_decode("%41%zz"), "A%zz");
    }

    #[test]
    fn xpath_text_resolves_entities_and_character_references() {
        let body =
            b"<order><customer>Tom &amp; Jerry &#233;t&#xE9; &lt;3 &unknown;</customer></order>";
        assert_eq!(
            MatchEngine::extract_xpath(body, "order/customer").as_deref(),
            Some("Tom & Jerry été <3 ")
        );
    }
}
