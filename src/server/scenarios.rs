//! Which of the answers of a rule a request asks for: `X-Mimicway-Scenario: timeout`, else `?mimicway-scenario=timeout`,
//! else the cookie `mimicway-scenario=timeout`. Read from the request alone, so that two runs of tests on the same
//! instance get different ones at the same time. A rule without a scenario of that name gives its own response.
use crate::models::{MockResponse, Rule, Scenario};
use std::collections::HashMap;

const HEADER: &str = "x-mimicway-scenario";
const PARAMETER: &str = "mimicway-scenario";

/// The rule that answers a request, and the scenario it answers with, when the request asks for one that it has.
#[derive(Clone, Copy)]
pub struct Answering<'a> {
    pub rule: &'a Rule,
    pub scenario: Option<&'a Scenario>,
}

impl<'a> Answering<'a> {
    pub fn new(
        rule: &'a Rule,
        headers: &HashMap<String, String>,
        query: &HashMap<String, String>,
    ) -> Self {
        let named = |name: &str| rule.scenarios.iter().find(|one| one.name == name);
        let scenario = match rule.scenarios.is_empty() {
            true => None,
            false => asked(headers, query).and_then(named),
        };
        Self { rule, scenario }
    }

    pub fn response(&self) -> &'a MockResponse {
        self.scenario
            .map_or(&self.rule.response, |one| &one.response)
    }

    pub fn scenario_name(&self) -> Option<&'a str> {
        self.scenario.map(|one| one.name.as_str())
    }
}

/// The name a request asks for. A blank one asks for nothing, so that a client may always send the header.
fn asked<'r>(
    headers: &'r HashMap<String, String>,
    query: &'r HashMap<String, String>,
) -> Option<&'r str> {
    let cookies = headers
        .get("cookie")
        .into_iter()
        .flat_map(|all| all.split(';'));
    let of_cookie = cookies
        .filter_map(|one| one.split_once('='))
        .find(|(name, _)| name.trim() == PARAMETER)
        .map(|(_, value)| value);
    let said = [
        headers.get(HEADER).map(String::as_str),
        query.get(PARAMETER).map(String::as_str),
        of_cookie,
    ];
    let mut names = said.into_iter().flatten().map(str::trim);
    names.find(|name| !name.is_empty())
}

#[cfg(test)]
mod tests;
