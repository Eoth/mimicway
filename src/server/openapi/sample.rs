//! A value for a schema, written as a response template: what the document gives (a constant, an example, a default, a
//! list of values), else a value made for the type, with fake data where the format or the name of a field says what
//! it holds.
//!
//! How schemas compose. A value answers a list of schemas at once, `[S]` to begin with:
//!
//! | Keyword                    | What it does to the list                                                          |
//! |----------------------------|-----------------------------------------------------------------------------------|
//! | `$ref`                     | the schema it leads to joins the list; outside the document, no value              |
//! | `allOf`                    | every branch joins the list                                                       |
//! | `oneOf`, `anyOf`           | the first branch joins the list, a branch that only says `null` left out          |
//! | a field declared twice     | its value answers both declarations                                               |
//! | `additionalProperties`     | joins the schemas of each field its own schema does not declare                   |
//! | two bounds                 | the narrower one                                                                  |
//! | two lists of values        | the values of both                                                                |
//! | `format`                   | its text must also fit the length, the pattern and another format, else none |
//! | two types                  | the types of both, an integer being a number; `null` where both allow it           |
//! | `example`, `default`       | taken from the schema itself, not from one branch of several, which says a part only |
//! | `discriminator`            | the field it names says which schema was taken                                    |
//! | a schema inside itself     | no value: an optional field is left out, a list is empty, `null` where it may be; |
//! |                            | else the value around it has none either                                          |
//!
//! What it does not see: the branch taken may accept a value that another branch of a `oneOf` accepts too; the
//! keywords of `UNREAD` are named to the user instead of being applied.
use super::document::{Looks, Node, Target, follow, too_large, write_block, write_text};
use super::pattern;
use crate::engine::template::literal_template;
use crate::i18n::tr;
use indexmap::{IndexMap, IndexSet};
use regex::Regex;
use std::collections::HashMap;

/// Schemas inside schemas, before a value is given up.
const MAX_DEPTH: usize = 40;
const MAX_ITEMS: usize = 1000;
const MAX_TEXT: usize = 10_000;
/// What a pattern costs, in steps, the first time the document gives it, by the size it compiles to.
const PATTERN_STEPS: [(usize, usize); 2] = [(1 << 16, 1000), (1 << 20, 10_000)];
const MAX_PATTERN: usize = 1000;
/// Different remarks about one answer, and the characters of the document one of them repeats.
const MAX_NOTES: usize = 20;
const MAX_QUOTED: usize = 200;
/// Types a schema gives: JSON Schema knows seven.
const MAX_TYPES: usize = 8;
/// The schemas one body reads before its optional fields are left out: beyond, nobody reads it whole, and a document
/// whose objects all lead to each other would spend its budget on one answer.
const LARGE_BODY: usize = 1000;
const UNREAD: [&str; 7] = [
    "not",
    "if",
    "contains",
    "patternProperties",
    "propertyNames",
    "dependentRequired",
    "dependentSchemas",
];

/// What the values of one document may cost together: a document of a few kilobytes can ask for billions of fields, by
/// references that each lead to several others.
pub(super) struct Budget<'a> {
    /// Schemas read.
    pub(super) steps: usize,
    /// Bytes written.
    pub(super) bytes: usize,
    pub(super) looks: &'a Looks,
    /// The patterns compiled so far; none for one that cannot be.
    pub(super) patterns: HashMap<&'a str, Option<Regex>>,
    /// The texts made for patterns and a length.
    pub(super) texts: HashMap<(Vec<&'a str>, usize, usize), Option<String>>,
}

pub(super) struct Sampler<'a, 'b> {
    pub(super) root: &'a Node,
    pub(super) budget: &'b mut Budget<'a>,
    /// Why a part of the value is missing or may be wrong, for the user.
    pub(super) notes: Vec<String>,
    active: Vec<&'a str>,
    depth: usize,
    /// The steps left once this body is large.
    large_at: usize,
    /// The place of the value in its list: a list whose items must differ asks for others.
    nth: usize,
}

/// Why a value could not be made: `Spent` ends the reading of the document.
#[derive(Debug, PartialEq)]
pub(super) struct Spent;

type Sampled = Result<Option<String>, Spent>;

impl Spent {
    pub(super) fn message(&self) -> String {
        too_large()
    }
}

/// What the schemas of a list ask together.
#[derive(Default)]
struct View<'a> {
    given: Option<&'a Node>,
    values: Option<Vec<&'a Node>>,
    types: Option<Vec<&'a str>>,
    /// Whether a schema of the list gives a type without `null`: it takes all of them to allow it.
    refuses_null: bool,
    /// Those that say a form: any other text is a comment.
    formats: Vec<&'a str>,
    /// A format given apart from the list of values: nothing here can tell which of them have it.
    format_apart: bool,
    patterns: Vec<&'a str>,
    /// The same, compiled; none when one cannot be.
    compiled: Option<Vec<Regex>>,
    min: Option<Bound>,
    max: Option<Bound>,
    multiples: Vec<f64>,
    min_length: usize,
    max_length: Option<usize>,
    min_items: usize,
    max_items: Option<usize>,
    unique: bool,
    items: Vec<&'a Node>,
    prefix: &'a [Node],
    fields: IndexMap<&'a str, Vec<&'a Node>>,
    required: IndexSet<&'a str>,
    /// What each schema asks of the fields it does not declare, with the ones it does.
    other_fields: Vec<(&'a Node, Option<&'a Node>)>,
    min_fields: usize,
    discriminators: Vec<(&'a str, String)>,
    refs: Vec<&'a str>,
    impossible: bool,
}

#[derive(Clone, Copy)]
struct Bound {
    value: f64,
    exclusive: bool,
}

impl<'a, 'b> Sampler<'a, 'b> {
    pub(super) fn new(root: &'a Node, budget: &'b mut Budget<'a>) -> Self {
        Self {
            root,
            large_at: budget.steps.saturating_sub(LARGE_BODY),
            budget,
            notes: Vec::new(),
            active: Vec::new(),
            depth: 0,
            nth: 0,
        }
    }

    /// A JSON value for the schema, as a template.
    pub(super) fn json(&mut self, schema: &'a Node) -> Sampled {
        self.value(&[schema], None, 0)
    }

    /// A value without JSON around it, for a header or a body in plain text: none for an object or a list.
    pub(super) fn plain(&mut self, schema: &'a Node, name: Option<&str>) -> Sampled {
        Ok(self
            .value(&[schema], name, 0)?
            .and_then(|json| match json.strip_prefix('"') {
                Some(text) => {
                    // The quoted text holds no character that JSON escapes, or it is given up.
                    let text = text.strip_suffix('"')?;
                    (!text.contains('\\')).then(|| text.to_string())
                }
                None => (!json.starts_with(['{', '['])).then_some(json),
            }))
    }

    /// What the document gives, as a template.
    pub(super) fn literal(&mut self, node: &Node, indent: usize) -> Result<String, Spent> {
        self.look(node.weight())?;
        self.spend(1, node.json_size(indent))?;
        let mut out = String::new();
        node.write_json(&mut out, indent);
        Ok(literal_template(&out))
    }

    pub(super) fn spend(&mut self, steps: usize, bytes: usize) -> Result<(), Spent> {
        self.budget.steps = self.budget.steps.checked_sub(steps).ok_or(Spent)?;
        self.budget.bytes = self.budget.bytes.checked_sub(bytes).ok_or(Spent)?;
        self.look(0)
    }

    fn look(&mut self, at: usize) -> Result<(), Spent> {
        self.budget.looks.pay(at).then_some(()).ok_or(Spent)
    }

    /// A text of the document as it is, for a header or a body.
    pub(super) fn text_as_given(&mut self, text: &str) -> Result<String, Spent> {
        self.spend(1, text.len())?;
        Ok(literal_template(text))
    }

    pub(super) fn note(&mut self, reason: String) {
        if self.notes.len() < MAX_NOTES && !self.notes.contains(&reason) {
            self.notes.push(reason);
        }
    }

    /// Pays for the work of a pattern, which makes the body no larger.
    fn spend_on_pattern(&mut self, steps: usize) -> Result<(), Spent> {
        self.large_at = self.large_at.saturating_sub(steps);
        self.spend(steps, 0)
    }

    /// Compiles the patterns of a view, once each for the whole document.
    fn compile(&mut self, view: &mut View<'a>) -> Result<(), Spent> {
        let mut compiled = Some(Vec::new());
        for &pattern in &view.patterns {
            // `(?i)` and the like are no part of the expressions of JSON Schema (ECMA 262), and make this engine unfold
            // whole alphabets.
            if pattern.len() > MAX_PATTERN || sets_flags(pattern) {
                compiled = None;
                break;
            }
            if !self.budget.patterns.contains_key(pattern) {
                let mut regex = None;
                for (size, steps) in PATTERN_STEPS {
                    if regex.is_none() {
                        self.spend_on_pattern(steps)?;
                        regex = pattern::compiled(pattern, size);
                    }
                }
                self.budget.patterns.insert(pattern, regex);
            }
            let regex = self.budget.patterns.get(pattern).cloned().flatten();
            compiled = compiled.zip(regex).map(|(mut all, regex)| {
                all.push(regex);
                all
            });
        }
        view.compiled = compiled;
        Ok(())
    }

    fn value(&mut self, schemas: &[&'a Node], name: Option<&str>, indent: usize) -> Sampled {
        self.spend(1, 0)?;
        let mut view = View::default();
        if self.depth >= MAX_DEPTH {
            return Ok(None);
        }
        let whole = schemas.len() == 1;
        for schema in schemas {
            self.absorb(schema, whole, 0, &mut view)?;
        }
        if view.impossible {
            return Ok(None);
        }
        self.compile(&mut view)?;
        // Each value given is read by each pattern and divided by each multiple.
        let given = view.given.iter().chain(view.values.iter().flatten());
        let read: usize = given
            .map(|given| match given {
                Node::Text(text) => 1 + text.len(),
                Node::Map(_) => 1 + view.required.len(),
                _ => 1,
            })
            .sum();
        self.look(read.saturating_mul(1 + view.patterns.len() + view.multiples.len()))?;
        if let Some(given) = view.given.filter(|given| view.accepts(given)) {
            return self.literal(given, indent).map(Some);
        }
        if let Some(values) = &view.values {
            let accepted: Vec<&Node> = values
                .iter()
                .copied()
                .filter(|value| {
                    view.accepts(value) && !(view.format_apart && value.text().is_some())
                })
                .collect();
            let chosen = accepted
                .iter()
                .filter(|value| !matches!(value, Node::Null))
                .nth(self.nth)
                .or(accepted.first());
            return match chosen {
                Some(value) => self.literal(value, indent).map(Some),
                None => Ok(None),
            };
        }
        let inside_itself = view.refs.iter().any(|r| self.active.contains(r));
        let made = if inside_itself {
            None
        } else {
            let before = self.active.len();
            self.active.extend(&view.refs);
            self.depth += 1;
            let made = self.make(&view, name, indent);
            self.depth -= 1;
            self.active.truncate(before);
            made?
        };
        let made = made.or_else(|| (!view.refuses_null).then(|| "null".to_string()));
        if let Some(made) = &made {
            // The texts written here only: those of the values inside have been counted.
            if !made.starts_with(['{', '[']) {
                self.spend(0, made.len())?;
            }
        }
        Ok(made)
    }

    /// Adds what a schema asks to the view. `whole`: the schema says all of the value, not a part of it.
    fn absorb(
        &mut self,
        schema: &'a Node,
        whole: bool,
        depth: usize,
        view: &mut View<'a>,
    ) -> Result<(), Spent> {
        self.spend(1, 0)?;
        self.look(self.active.len() + view.refs.len())?;
        match schema {
            Node::Bool(true) => return Ok(()),
            Node::Map(_) if depth < MAX_DEPTH => {}
            _ => {
                view.impossible = true;
                return Ok(());
            }
        }
        if let Some(reference) = schema.get("$ref").and_then(Node::text) {
            if view.refs.contains(&reference) {
                return Ok(());
            }
            view.refs.push(reference);
            match super::document::resolve(self.root, reference, self.budget.looks) {
                Target::Found(target) => self.absorb(target, whole, depth + 1, view)?,
                Target::Outside(address) => {
                    self.note(outside(address));
                    view.impossible = true;
                }
                Target::Lost(address) => {
                    self.note(lost(address));
                    view.impossible = true;
                }
            }
        }
        let lists = ["properties", "required", "oneOf", "anyOf"];
        let listed: usize = lists
            .iter()
            .filter_map(|key| schema.get(key))
            .map(Node::len)
            .sum();
        let mapping = schema.get("discriminator").and_then(|d| d.get("mapping"));
        self.look(listed + mapping.map_or(0, Node::len))?;
        if let Some(values) = schema.get("enum") {
            // Compared with those another schema gives.
            self.look(values.weight() * view.values.as_ref().map_or(1, |known| 1 + known.len()))?;
        }
        for keyword in UNREAD {
            if schema.get(keyword).is_some() {
                self.note(tr(
                    "The keyword \"{0}\" of a schema is not read: the value may break it.",
                    &[&keyword],
                ));
            }
        }
        let all = schema.get("allOf").map(Node::items).unwrap_or_default();
        // The branch taken, and whether another one allows `null` whatever this one says.
        let chosen = ["oneOf", "anyOf"].map(|keyword| {
            let branches = schema.get(keyword).map(Node::items).unwrap_or_default();
            let only_null = |branch: &Node| branch.get("type").and_then(Node::text) == Some("null");
            branches
                .iter()
                .find(|branch| !only_null(branch))
                .map(|branch| (branch, branches.iter().any(only_null)))
        });
        let alone =
            schema.get("properties").is_none() && all.len() + chosen.iter().flatten().count() == 1;
        if let Some(name) = schema
            .get("discriminator")
            // Swagger 2 gives the name of the field itself.
            .and_then(|d| d.get("propertyName").unwrap_or(d).text())
        {
            let taken = chosen
                .iter()
                .flatten()
                .find_map(|(branch, _)| branch.get("$ref").and_then(Node::text))
                .or(view.refs.first().copied());
            if let Some(taken) = taken {
                view.discriminators
                    .push((name, schema_name(schema, taken).to_string()));
            }
        }
        view.read(schema, whole);
        for branch in all {
            self.absorb(branch, whole && alone, depth + 1, view)?;
        }
        for (branch, or_null) in chosen.into_iter().flatten() {
            let refused = view.refuses_null;
            self.absorb(branch, whole && alone, depth + 1, view)?;
            if or_null {
                view.refuses_null = refused;
            }
        }
        Ok(())
    }

    fn make(&mut self, view: &View<'a>, name: Option<&str>, indent: usize) -> Sampled {
        match view.kind() {
            Some("object") => self.object(view, indent),
            Some("array") => self.list(view, indent),
            Some("integer") => Ok(view.number_text(true, self.nth)),
            Some("number") => Ok(view.number_text(false, self.nth)),
            Some("boolean") => Ok(Some(self.nth.is_multiple_of(2).to_string())),
            Some("null") => Ok(Some("null".to_string())),
            Some("string") => self.text(view, name),
            Some("any") => Ok(Some("{}".to_string())),
            _ => Ok(None),
        }
    }

    fn object(&mut self, view: &View<'a>, indent: usize) -> Sampled {
        let mut written: Vec<(String, String)> = Vec::new();
        for (&field, schemas) in &view.fields {
            if self.budget.steps < self.large_at && !view.required.contains(field) {
                self.note(tr(
                    "This body is large: past its first fields, only the required ones are written.",
                    &[],
                ));
                continue;
            }
            self.look(1 + schemas.len())?;
            // Never sent by a server (OpenAPI): a password in the answer to its creation.
            if schemas.iter().all(|schema| self.write_only(schema)) {
                continue;
            }
            let told = view
                .discriminators
                .iter()
                .find(|(property, _)| *property == field)
                .map(|(_, value)| Node::Text(value.clone()));
            self.look(view.discriminators.len() + view.other_fields.len())?;
            let mut asked = schemas.clone();
            asked.extend(view.undeclared(field));
            let value = match told {
                Some(value) if self.allows(&asked, &value)? => {
                    Some(self.literal(&value, indent + 1)?)
                }
                _ => self.value(&asked, Some(field), indent + 1)?,
            };
            match value {
                Some(value) => written.push((field.to_string(), value)),
                None if view.required.contains(field) => return Ok(None),
                None => {}
            }
        }
        let undeclared: Vec<&str> = view
            .required
            .iter()
            .copied()
            .filter(|field| !view.fields.contains_key(field))
            .collect();
        self.look(undeclared.len() * (1 + view.other_fields.len()))?;
        // An object described by its other fields only is a map: one entry shows its shape.
        let shown = usize::from(view.fields.is_empty() && view.is_map());
        let missing = view.min_fields.max(shown);
        let more = missing.saturating_sub(written.len() + undeclared.len());
        let others = (1..=more.min(MAX_ITEMS)).map(|n| format!("key{n}"));
        for field in undeclared.into_iter().map(str::to_string).chain(others) {
            match self.value(&view.undeclared(&field), None, indent + 1)? {
                Some(value) => written.push((field, value)),
                None if view.required.contains(&field.as_str()) || view.min_fields > 0 => {
                    return Ok(None);
                }
                None => {}
            }
        }
        self.spend(
            0,
            written
                .iter()
                .map(|(field, _)| field.len() + 2 * indent + 8)
                .sum(),
        )?;
        let mut out = String::new();
        write_block(
            &mut out,
            indent,
            ['{', '}'],
            written,
            |out, (field, value)| {
                let mut key = String::new();
                write_text(&mut key, &field);
                out.push_str(&literal_template(&key));
                out.push_str(": ");
                out.push_str(&value);
            },
        );
        Ok(Some(out))
    }

    fn list(&mut self, view: &View<'a>, indent: usize) -> Sampled {
        let wanted = view
            .min_items
            .max(1)
            .max(view.prefix.len())
            .min(view.max_items.unwrap_or(usize::MAX));
        if wanted > MAX_ITEMS {
            return Ok(None);
        }
        let mut written: Vec<String> = Vec::new();
        let nth = self.nth;
        for n in 0..wanted {
            self.nth = if view.unique { n } else { 0 };
            let item = match view.prefix.get(n) {
                Some(schema) => self.value(&[schema], None, indent + 1),
                None => self.value(&view.items, None, indent + 1),
            };
            self.nth = nth;
            match item? {
                Some(item) if view.unique && written.contains(&item) => break,
                Some(item) => written.push(item),
                None => break,
            }
        }
        if written.len() < view.min_items {
            return Ok(None);
        }
        self.spend(0, written.len() * (2 * indent + 4))?;
        let mut out = String::new();
        write_block(&mut out, indent, ['[', ']'], written, |out, item| {
            out.push_str(&item);
        });
        Ok(Some(out))
    }

    fn text(&mut self, view: &View<'a>, name: Option<&str>) -> Sampled {
        let max = view.max_length.unwrap_or(usize::MAX);
        if view.min_length > max {
            return Ok(None);
        }
        let quoted = |text: &str| {
            let mut out = String::new();
            write_text(&mut out, text);
            Some(literal_template(&out))
        };
        let fits = |text: &str| (view.min_length..=max).contains(&text.chars().count());
        if let [format, others @ ..] = view.formats.as_slice() {
            // `shown`: a text of the same form, and of the same length but for an address, whose length varies.
            let (template, shown) = of_format(format).unwrap_or_default();
            if !others.is_empty() || !fits(shown) || !view.accepts_text(shown) {
                self.note(tr(
                    "No text could be made for the format {0} with what else the schema asks.",
                    &[format],
                ));
                return Ok(None);
            }
            let any_length = view.min_length <= 8 && max >= 64 && view.patterns.is_empty();
            let steady = any_length || !template.contains("fake.");
            return Ok(Some(format!(
                "\"{}\"",
                if steady { template } else { shown }
            )));
        }
        if !view.patterns.is_empty() {
            let text = self.matching(view, max)?;
            if text.is_none() {
                self.note(tr(
                    "No text could be made for the pattern {0}.",
                    &[&quoted_part(view.patterns[0])],
                ));
            }
            return Ok(text.and_then(|text| quoted(&text)));
        }
        // The length of a fake name varies: only where any length goes.
        let free = view.min_length <= 1 && view.max_length.is_none();
        if let Some(kind) = name.filter(|_| free && self.nth == 0).and_then(of_name) {
            return Ok(Some(format!("\"{{{{fake.{kind}}}}}\"")));
        }
        if view.min_length > MAX_TEXT {
            return Ok(None);
        }
        let mut text = match self.nth {
            0 => String::from("string"),
            nth => format!("{}string", nth + 1),
        };
        while text.len() < view.min_length {
            text.push_str(" string");
        }
        text.truncate(max);
        Ok(quoted(&text))
    }

    /// A text the patterns accept, made once for the same request.
    fn matching(&mut self, view: &View<'a>, max: usize) -> Sampled {
        let Some(compiled) = &view.compiled else {
            return Ok(None);
        };
        let asked = (view.patterns.clone(), view.min_length, max);
        self.look(view.patterns.iter().map(|pattern| pattern.len()).sum())?;
        if let Some(text) = self.budget.texts.get(&asked) {
            return Ok(text.clone());
        }
        self.spend_on_pattern(PATTERN_STEPS[0].1)?;
        let accepts = |text: &str| compiled.iter().all(|regex| regex.is_match(text));
        let text = pattern::matching(view.patterns[0], view.min_length, max, accepts);
        self.budget.texts.insert(asked, text.clone());
        Ok(text)
    }

    fn write_only(&self, schema: &'a Node) -> bool {
        let says = |node: &Node| node.get("writeOnly") == Some(&Node::Bool(true));
        says(schema)
            || matches!(follow(self.root, schema, self.budget.looks), Target::Found(target) if says(target))
    }

    fn allows(&mut self, schemas: &[&'a Node], value: &Node) -> Result<bool, Spent> {
        let mut view = View::default();
        for schema in schemas {
            self.absorb(schema, false, 0, &mut view)?;
        }
        self.compile(&mut view)?;
        Ok(view.accepts(value) && view.values.is_none_or(|values| values.contains(&value)))
    }
}

/// Whether a pattern changes how the rest of it is read: `(?` is followed by one of `:=!<` in JSON Schema.
pub(in crate::server) fn sets_flags(pattern: &str) -> bool {
    pattern
        .split("(?")
        .skip(1)
        .any(|rest| !rest.starts_with([':', '=', '!', '<']))
}

pub(super) fn outside(address: &str) -> String {
    tr(
        "The reference {0} leads outside the document: it is not followed.",
        &[&quoted_part(address)],
    )
}

pub(super) fn lost(address: &str) -> String {
    tr("The reference {0} leads nowhere.", &[&quoted_part(address)])
}

/// A text of the document as a remark repeats it.
pub(in crate::server) fn quoted_part(text: &str) -> String {
    match text.char_indices().nth(MAX_QUOTED) {
        Some((end, _)) => format!("{}…", &text[..end]),
        None => text.to_string(),
    }
}

/// The value of a discriminator for the schema taken: its key in `mapping`, else the name of the schema.
fn schema_name<'a>(schema: &'a Node, taken: &'a str) -> &'a str {
    schema
        .get("discriminator")
        .and_then(|d| d.get("mapping"))
        .and_then(|mapping| {
            mapping
                .members()
                // The reference itself, or the name of the schema alone.
                .find(|(_, target)| {
                    target.text().is_some_and(|target| {
                        let before = taken.strip_suffix(target);
                        target == taken || before.is_some_and(|before| before.ends_with('/'))
                    })
                })
        })
        .map_or_else(
            || taken.rsplit('/').next().unwrap_or(taken),
            |(name, _)| name,
        )
}

impl<'a> View<'a> {
    fn read(&mut self, schema: &'a Node, whole: bool) {
        let count = |key: &str| {
            schema
                .get(key)
                .and_then(Node::number)
                .map(|n| n.max(0.0) as usize)
        };
        if whole && self.given.is_none() {
            let examples = schema.get("examples").map(Node::items).unwrap_or_default();
            self.given = [
                schema.get("example"),
                examples.first(),
                schema.get("default"),
            ]
            .into_iter()
            .flatten()
            .find(|given| !matches!(given, Node::Null));
        }
        let listed = schema.get("enum").map(|list| list.items().iter().collect());
        let constant = schema.get("const").map(|value| vec![value]);
        for values in [listed, constant].into_iter().flatten() {
            self.values = Some(match self.values.take() {
                Some(known) => known.into_iter().filter(|v| values.contains(v)).collect(),
                None => values,
            });
        }
        let mut types: Vec<&str> = match schema.get("type") {
            Some(Node::Text(one)) => vec![one],
            Some(Node::List(several)) => several
                .iter()
                .take(MAX_TYPES)
                .filter_map(Node::text)
                .collect(),
            _ => Vec::new(),
        };
        let may_be_null = types.contains(&"null")
            || ["nullable", "x-nullable"]
                .iter()
                .any(|key| schema.get(key) == Some(&Node::Bool(true)));
        self.refuses_null |= !types.is_empty() && !may_be_null;
        if types.len() > 1 {
            types.retain(|t| *t != "null");
        }
        if !types.is_empty() {
            self.types = Some(match self.types.take() {
                Some(known) => both(&known, &types),
                None => types,
            });
        }
        self.format_apart |= schema.get("enum").or(schema.get("const")).is_none()
            && schema
                .get("format")
                .and_then(Node::text)
                .is_some_and(|format| of_format(format).is_some());
        self.formats.extend(
            schema
                .get("format")
                .and_then(Node::text)
                .filter(|format| of_format(format).is_some() && !self.formats.contains(format)),
        );
        self.patterns
            .extend(schema.get("pattern").and_then(Node::text));
        for (key, exclusive_key, lower) in [
            ("minimum", "exclusiveMinimum", true),
            ("maximum", "exclusiveMaximum", false),
        ] {
            // A boolean beside the bound in OpenAPI 3.0, a bound of its own in 3.1.
            let exclusive = schema.get(exclusive_key);
            let beside = exclusive == Some(&Node::Bool(true));
            let own = exclusive.and_then(Node::number).map(|value| (value, true));
            let bound = schema
                .get(key)
                .and_then(Node::number)
                .map(|value| (value, beside));
            for (value, exclusive) in [bound, own].into_iter().flatten() {
                let slot = if lower { &mut self.min } else { &mut self.max };
                let narrower = slot.is_none_or(|known| {
                    let beyond = if lower {
                        value > known.value
                    } else {
                        value < known.value
                    };
                    beyond || (value == known.value && exclusive)
                });
                if narrower {
                    *slot = Some(Bound { value, exclusive });
                }
            }
        }
        self.multiples
            .extend(schema.get("multipleOf").and_then(Node::number));
        self.min_length = self.min_length.max(count("minLength").unwrap_or(0));
        self.max_length = smaller(self.max_length, count("maxLength"));
        self.min_items = self.min_items.max(count("minItems").unwrap_or(0));
        self.max_items = smaller(self.max_items, count("maxItems"));
        self.unique |= schema.get("uniqueItems") == Some(&Node::Bool(true));
        self.items.extend(schema.get("items"));
        if let Some(prefix) = schema.get("prefixItems") {
            self.prefix = prefix.items();
        }
        for (field, declared) in schema
            .get("properties")
            .map(Node::members)
            .into_iter()
            .flatten()
        {
            self.fields.entry(field).or_default().push(declared);
        }
        let required = schema.get("required").map(Node::items).unwrap_or_default();
        self.required.extend(required.iter().filter_map(Node::text));
        self.min_fields = self.min_fields.max(count("minProperties").unwrap_or(0));
        self.other_fields.extend(
            schema
                .get("additionalProperties")
                .map(|other| (other, schema.get("properties"))),
        );
    }

    /// Whether it describes the fields it does not name.
    fn is_map(&self) -> bool {
        self.other_fields
            .iter()
            .any(|(other, _)| matches!(other, Node::Map(_)))
    }

    /// What is asked of a field that some schemas do not declare.
    fn undeclared(&self, field: &str) -> Vec<&'a Node> {
        self.other_fields
            .iter()
            .filter(|(_, declared)| declared.is_none_or(|fields| fields.get(field).is_none()))
            .map(|(other, _)| *other)
            .collect()
    }

    /// The type to make: the one asked, else the one its other keywords speak of.
    fn kind(&self) -> Option<&'a str> {
        if let Some(types) = &self.types {
            return types.first().copied();
        }
        let has_object = !self.fields.is_empty()
            || !self.required.is_empty()
            || self.is_map()
            || self.min_fields > 0;
        let has_list = !self.items.is_empty() || !self.prefix.is_empty() || self.min_items > 0;
        let has_number = self.min.is_some() || self.max.is_some() || !self.multiples.is_empty();
        let has_text = !self.formats.is_empty()
            || !self.patterns.is_empty()
            || self.min_length > 0
            || self.max_length.is_some();
        Some(match () {
            () if has_object => "object",
            () if has_list => "array",
            () if has_number => "number",
            () if has_text => "string",
            () => "any",
        })
    }

    /// Whether a value given by the document has the type and the bounds asked: documents hold examples that their own
    /// schema refuses. The inside of an object or of a list is taken as given.
    fn accepts(&self, value: &Node) -> bool {
        let kind = match value {
            Node::Null => return !self.refuses_null,
            Node::Bool(_) => "boolean",
            Node::Number(number)
                if number.is_f64() && number.as_f64().is_some_and(|n| n.fract() != 0.0) =>
            {
                "number"
            }
            Node::Number(_) => "integer",
            Node::Text(_) => "string",
            Node::List(_) => "array",
            Node::Map(_) => "object",
        };
        let typed = self.types.as_ref().is_none_or(|types| {
            types.contains(&kind) || (kind == "integer" && types.contains(&"number"))
        });
        typed
            && match value {
                Node::Number(_) => value.number().is_some_and(|n| self.allows_number(n)),
                Node::Text(text) => {
                    let length = text.chars().count();
                    length >= self.min_length
                        && self.max_length.is_none_or(|max| length <= max)
                        && self.accepts_text(text)
                }
                Node::List(items) => {
                    items.len() >= self.min_items
                        && self.max_items.is_none_or(|max| items.len() <= max)
                }
                Node::Map(members) => self
                    .required
                    .iter()
                    .all(|field| members.contains_key(*field)),
                _ => true,
            }
    }

    /// Whether every pattern accepts a text; one that cannot be read accepts none.
    fn accepts_text(&self, text: &str) -> bool {
        self.compiled
            .as_ref()
            .is_some_and(|all| all.iter().all(|regex| regex.is_match(text)))
    }

    fn allows_number(&self, n: f64) -> bool {
        let above = self
            .min
            .is_none_or(|min| n > min.value || (n == min.value && !min.exclusive));
        let below = self
            .max
            .is_none_or(|max| n < max.value || (n == max.value && !max.exclusive));
        above
            && below
            && self.multiples.iter().all(|&m| {
                let times = n / m;
                m > 0.0 && (times - times.round()).abs() < 1e-9 * times.abs().max(1.0)
            })
    }

    /// The `nth` number allowed that is easy to read: 1, 2, 3…, else those from the lower bound up, or from the upper
    /// one down.
    fn number_text(&self, integer: bool, nth: usize) -> Option<String> {
        let multiple = self.multiples.iter().copied().fold(0.0, f64::max);
        let step = match (multiple > 0.0, integer) {
            (true, true) if multiple.fract() != 0.0 => 1.0,
            (true, _) => multiple,
            (false, _) => 1.0,
        };
        let low = self.min.map(|min| (min.value / step).ceil() * step);
        let high = self.max.map(|max| (max.value / step).floor() * step);
        let between = match (self.min, self.max) {
            (Some(min), Some(max)) if !integer && multiple == 0.0 => {
                Some(min.value + (max.value - min.value) / (nth + 2) as f64)
            }
            _ => None,
        };
        // Bounds that exclude themselves take one step more; several multiples meet within their product.
        (0..64)
            .map(|k| k as f64 * step)
            .flat_map(|away| {
                [
                    (step >= 1.0 || self.min.is_none()).then_some(step + away),
                    low.map(|low| low + away),
                    high.map(|high| high - away),
                ]
            })
            .flatten()
            .chain(between)
            .filter(|&n| self.allows_number(n) && (!integer || n.fract() == 0.0))
            .fold(Vec::new(), |mut found: Vec<f64>, n| {
                if !found.contains(&n) {
                    found.push(n);
                }
                found
            })
            .get(nth)
            .map(|&n| {
                if n.fract() == 0.0 && n.abs() < 1e15 {
                    (n as i64).to_string()
                } else if n.fract() == 0.0 && n.abs() < 1e19 {
                    format!("{n:.0}")
                } else {
                    // Enough digits to be read back, without those that only say how a computer counts.
                    let short = format!("{n:.10}");
                    let short = short.trim_end_matches('0');
                    if short.parse() == Ok(n) {
                        short.to_string()
                    } else {
                        n.to_string()
                    }
                }
            })
    }
}

fn smaller(a: Option<usize>, b: Option<usize>) -> Option<usize> {
    match (a, b) {
        (Some(a), Some(b)) => Some(a.min(b)),
        (a, b) => a.or(b),
    }
}

/// The types two declarations have in common, an integer being a number.
fn both<'a>(known: &[&'a str], asked: &[&'a str]) -> Vec<&'a str> {
    let among = |t: &str, types: &[&str]| {
        types.contains(&t) || (t == "integer" && types.contains(&"number"))
    };
    known
        .iter()
        .filter(|t| among(t, asked))
        .chain(
            asked
                .iter()
                .filter(|t| among(t, known) && !known.contains(t)),
        )
        .copied()
        .collect()
}

/// The template of a format and a text of the same form, the formats of JSON Schema and of OpenAPI. An address stays in
/// the ranges and names kept for documentation (RFC 5737, RFC 3849, RFC 2606).
fn of_format(format: &str) -> Option<(&'static str, &'static str)> {
    let fixed = |text: &'static str| (text, text);
    Some(match format {
        "date-time" => ("{{now_iso}}", "2026-01-01T00:00:00Z"),
        "date" => ("{{now_iso | first(10)}}", "2026-01-01"),
        "time" => fixed("12:00:00Z"),
        "duration" => fixed("P1D"),
        "uuid" => ("{{uuid}}", "123e4567-e89b-12d3-a456-426614174000"),
        "email" | "idn-email" => ("{{fake.Email}}", "claire.martin12@example.com"),
        "uri" | "url" | "iri" | "uri-reference" | "iri-reference" => fixed("https://example.com/"),
        "uri-template" => fixed("https://example.com/{id}"),
        "hostname" | "idn-hostname" => fixed("example.com"),
        "ipv4" => fixed("192.0.2.1"),
        "ipv6" => fixed("2001:db8::1"),
        "byte" => fixed("TWltaWN3YXk="),
        "json-pointer" => fixed("/field"),
        "relative-json-pointer" => fixed("0/field"),
        "regex" => fixed("^a+$"),
        "password" => fixed("********"),
        _ => return None,
    })
}

/// The fake data of a field by its name, written in any of the usual ways (`first_name`, `firstName`, `FirstName`).
pub(in crate::server) fn of_name(name: &str) -> Option<&'static str> {
    let name: String = name
        .chars()
        .filter(char::is_ascii_alphanumeric)
        .map(|c| c.to_ascii_lowercase())
        .collect();
    Some(match name.as_str() {
        "firstname" | "givenname" => "FirstName",
        "lastname" | "familyname" | "surname" => "LastName",
        "email" | "emailaddress" | "mail" => "Email",
        "phone" | "phonenumber" | "mobile" | "telephone" => "PhoneNumberFR",
        "company" | "companyname" => "CompanyName",
        "street" | "streetname" => "StreetName",
        "city" => "CityFR",
        "postcode" | "postalcode" | "zip" | "zipcode" => "PostcodeFR",
        "country" => "CountryFR",
        "iban" => "IbanFR",
        "siren" => "Siren",
        "siret" => "Siret",
        "description" | "message" | "comment" | "summary" => "LoremSentence",
        _ => return None,
    })
}
