//! Which of the answers of a rule a request asks for: `X-Mimicway-Scenario: timeout`, else `?mimicway-scenario=timeout`,
//! else the cookie `mimicway-scenario=timeout`. Read from the request alone, so that two runs of tests on the same
//! instance get different ones at the same time. A rule without a scenario of that name answers as in the situation of
//! its group (`server::situations`), else gives its own response.
use crate::models::{Fault, MockResponse, Rule, Scenario, Situation};
use axum::http::HeaderMap;
use std::collections::HashMap;

/// Where a request says a name: a header, else a query parameter, else a cookie that has the name of the parameter.
pub struct Place {
    pub(super) header: &'static str,
    pub(super) parameter: &'static str,
}

pub const SCENARIO: Place = Place {
    header: "x-mimicway-scenario",
    parameter: "mimicway-scenario",
};
pub const SITUATION: Place = Place {
    header: "x-mimicway-situation",
    parameter: "mimicway-situation",
};

pub const TIME: Place = Place {
    header: "x-mimicway-time",
    parameter: "mimicway-time",
};

/// What a request may say a name in.
#[derive(Clone, Copy)]
pub struct Asked<'r> {
    /// As they came: a cookie may be on any of several lines, beside one that is no text.
    pub headers: &'r HeaderMap,
    pub query: &'r HashMap<String, String>,
}

impl<'r> Asked<'r> {
    /// The name a request asks for. A blank one asks for nothing, so that a client may always send the header.
    pub fn name(self, place: &Place) -> Option<&'r str> {
        let lines = self.headers.get_all("cookie").into_iter();
        let of_cookie = lines
            .flat_map(|line| line.as_bytes().split(|byte| *byte == b';'))
            .filter_map(|one| std::str::from_utf8(one).ok()?.split_once('='))
            .find(|(name, _)| name.trim() == place.parameter)
            .map(|(_, value)| value);
        let said = [
            // What is no text is no name either, but it was said: a time that cannot be read is refused.
            (self.headers.get(place.header))
                .map(|value| std::str::from_utf8(value.as_bytes()).unwrap_or("\u{fffd}")),
            self.query.get(place.parameter).map(String::as_str),
            of_cookie,
        ];
        let mut names = said.into_iter().flatten().map(str::trim);
        names.find(|name| !name.is_empty())
    }
}

/// The rule that answers a request, and what it answers with when that is not its usual response.
#[derive(Clone, Copy)]
pub struct Answering<'a> {
    pub rule: &'a Rule,
    pub scenario: Option<&'a Scenario>,
    /// The situation that chose the scenario; `None` when the request did.
    pub situation: Option<&'a str>,
    /// Where the connection is closed, when an error of the chaos mode does it.
    pub fault: Option<Fault>,
}

impl<'a> Answering<'a> {
    pub fn new(
        rule: &'a Rule,
        service: &str,
        asked: Asked,
        situation: Option<&'a Situation>,
    ) -> Self {
        let named = |name: &str| rule.scenarios.iter().find(|one| one.name == name);
        let usual = Self {
            rule,
            scenario: None,
            situation: None,
            fault: None,
        };
        if rule.scenarios.is_empty() {
            return usual;
        }
        if let Some(scenario) = asked.name(&SCENARIO).and_then(named) {
            return Self {
                scenario: Some(scenario),
                ..usual
            };
        }
        let in_it = situation.and_then(|situation| {
            let name = super::situations::scenario_in(situation, service, &rule.name)?;
            Some((named(name)?, situation))
        });
        in_it.map_or(usual, |(scenario, situation)| Self {
            scenario: Some(scenario),
            situation: Some(&situation.name),
            ..usual
        })
    }

    pub fn response(&self) -> &'a MockResponse {
        self.scenario
            .map_or(&self.rule.response, |one| &one.response)
    }

    pub fn scenario_name(&self) -> Option<&'a str> {
        self.scenario.map(|one| one.name.as_str())
    }
}

#[cfg(test)]
mod tests;
