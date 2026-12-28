//! What a file of mocks says, before it is a service: a value where no key is given twice, then completed with what a
//! file may leave out. The API asks for these fields: there, one that is missing is more often misspelt than meant, and
//! a service would lose its rules for it.
use crate::i18n::tr;
use serde::de::{
    Deserialize, DeserializeOwned, Deserializer, Error, MapAccess, SeqAccess, Visitor,
};
use serde_json::{Map, Value, json};
use std::fmt;

/// What a file may leave out, by the kinds of the schema: the key, and what it is then.
pub(super) fn left_out(kind: &str) -> Vec<(&'static str, Value)> {
    match kind {
        "Configuration" => vec![("services", json!([])), ("groups", json!([]))],
        "Service" => vec![
            ("listen_path", json!("")),
            ("real_target_url", json!("")),
            ("wsdl_mode", json!("auto")),
            ("rules", json!([])),
        ],
        "Rule" => vec![
            ("action", json!("mock")),
            ("conditions", json!({"all_of": [], "any_of": []})),
        ],
        "MockResponse" => vec![("body", json!([]))],
        _ => vec![],
    }
}

/// The kinds that `left_out` completes, each under the ones that hold it.
const WITHIN: [(&str, &str, &str); 4] = [
    ("Configuration", "services", "Service"),
    ("Service", "rules", "Rule"),
    ("Rule", "response", "MockResponse"),
    ("Rule", "scenarios", "Scenario"),
];
/// A scenario holds a response as a rule does.
const WITHIN_SCENARIO: (&str, &str) = ("response", "MockResponse");

pub(super) fn complete(kind: &str, given: &mut Value) {
    let Some(members) = given.as_object_mut() else {
        return;
    };
    for (key, value) in left_out(kind) {
        members.entry(key).or_insert(value);
    }
    let within = WITHIN.iter().filter(|one| one.0 == kind);
    let mut within: Vec<(&str, &str)> = within.map(|one| (one.1, one.2)).collect();
    if kind == "Scenario" {
        within.push(WITHIN_SCENARIO);
    }
    for (key, kind) in within {
        match members.get_mut(key) {
            Some(Value::Array(items)) => items.iter_mut().for_each(|item| complete(kind, item)),
            Some(one) => complete(kind, one),
            None => {}
        }
    }
}

/// Read as a `T`, or why it is not one, with the place.
pub(super) fn typed<T: DeserializeOwned>(given: Value) -> Result<T, String> {
    serde_path_to_error::deserialize(given).map_err(|e| {
        let (at, why) = (e.path().to_string(), e.inner().to_string());
        let at = if at == "." { String::new() } else { at };
        let field = why.strip_prefix("missing field `");
        if let Some((field, _)) = field.and_then(|after| after.split_once('`')) {
            let place = match at.as_str() {
                "" => field.to_string(),
                _ => format!("{at}.{field}"),
            };
            return tr("The field \"{0}\" is missing.", &[&place]);
        }
        match at.as_str() {
            "" => why,
            _ => format!("{at}: {why}"),
        }
    })
}

/// A value read from a text where no key is given twice: the reading of a `Value` keeps the last one in silence.
pub(super) struct Given(pub Value);

impl<'de> Deserialize<'de> for Given {
    fn deserialize<D: Deserializer<'de>>(from: D) -> Result<Self, D::Error> {
        from.deserialize_any(Any).map(Self)
    }
}

struct Any;

impl<'de> Visitor<'de> for Any {
    type Value = Value;

    fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("a text, a number, a list or an object")
    }

    fn visit_bool<E>(self, value: bool) -> Result<Value, E> {
        Ok(value.into())
    }

    fn visit_i64<E>(self, value: i64) -> Result<Value, E> {
        Ok(value.into())
    }

    fn visit_u64<E>(self, value: u64) -> Result<Value, E> {
        Ok(value.into())
    }

    // Past 64 bits, as JSON reads them.
    fn visit_i128<E>(self, value: i128) -> Result<Value, E> {
        Ok((value as f64).into())
    }

    fn visit_u128<E>(self, value: u128) -> Result<Value, E> {
        Ok((value as f64).into())
    }

    fn visit_f64<E: Error>(self, value: f64) -> Result<Value, E> {
        // YAML has them, JSON does not: a value would become none in silence.
        if !value.is_finite() {
            return Err(E::custom(tr("{0} is not a number of JSON", &[&value])));
        }
        Ok(value.into())
    }

    fn visit_str<E>(self, value: &str) -> Result<Value, E> {
        Ok(value.into())
    }

    fn visit_unit<E>(self) -> Result<Value, E> {
        Ok(Value::Null)
    }

    fn visit_none<E>(self) -> Result<Value, E> {
        Ok(Value::Null)
    }

    fn visit_some<D: Deserializer<'de>>(self, from: D) -> Result<Value, D::Error> {
        from.deserialize_any(self)
    }

    fn visit_seq<A: SeqAccess<'de>>(self, mut items: A) -> Result<Value, A::Error> {
        let mut all = Vec::new();
        while let Some(Given(item)) = items.next_element()? {
            all.push(item);
        }
        Ok(all.into())
    }

    fn visit_map<A: MapAccess<'de>>(self, mut members: A) -> Result<Value, A::Error> {
        let mut all = Map::new();
        while let Some(key) = members.next_key::<String>()? {
            if all.contains_key(&key) {
                return Err(A::Error::custom(tr(
                    "the key \"{0}\" is given twice",
                    &[&key],
                )));
            }
            let Given(value) = members.next_value()?;
            all.insert(key, value);
        }
        Ok(all.into())
    }
}
