//! The groups of the tokens against a model that holds no name: each group of the model has a number of its own, given
//! when it is made, and a token opens the groups whose number it was given. What it does not see: a power cut between
//! two system calls of a write.
use super::*;
use crate::models::Group;
use crate::server::test_support::temp_data_dir;
use proptest::prelude::*;

fn group(name: &str) -> Group {
    serde_json::from_value(serde_json::json!({"name": name, "code": "", "admins": []})).unwrap()
}

fn config(names: &[String]) -> MockConfig {
    MockConfig {
        services: Vec::new(),
        groups: names.iter().map(|name| group(name)).collect(),
    }
}

fn token(name: &str, scope: Scope, groups: &[&str]) -> ApiToken {
    let groups = groups.iter().map(|g| g.to_string()).collect();
    ApiToken::new(name.into(), scope, groups, "root".into(), 30)
}

#[derive(Debug, Clone)]
enum Op {
    AddGroup(usize),
    RenameGroup(usize, usize),
    DeleteGroup(usize),
    /// Another configuration, with the groups of these names.
    Replace(Vec<usize>),
    /// A token on the groups at these places.
    Create(usize, Vec<usize>),
    Revoke(usize),
    Restart,
}

const NAMES: [&str; 5] = ["a", "b", "c", "d", "e"];

fn ops() -> impl Strategy<Value = Vec<Op>> {
    let any = 0..NAMES.len();
    let some = || proptest::collection::vec(0..NAMES.len(), 0..4);
    let op = prop_oneof![
        4 => any.clone().prop_map(Op::AddGroup),
        3 => (any.clone(), any.clone()).prop_map(|(at, to)| Op::RenameGroup(at, to)),
        2 => any.clone().prop_map(Op::DeleteGroup),
        1 => some().prop_map(Op::Replace),
        4 => (any.clone(), some()).prop_map(|(name, on)| Op::Create(name, on)),
        1 => any.prop_map(Op::Revoke),
        2 => Just(Op::Restart),
    ];
    proptest::collection::vec(op, 1..40)
}

/// The groups there are, a number and a name each, in their order; the tokens, a name and the numbers they open.
#[derive(Default)]
struct Model {
    made: usize,
    groups: Vec<(usize, String)>,
    tokens: Vec<(String, Vec<usize>)>,
}

impl Model {
    fn names(&self) -> Vec<String> {
        self.groups.iter().map(|(_, name)| name.clone()).collect()
    }

    fn add(&mut self, name: &str) {
        self.made += 1;
        self.groups.push((self.made, name.to_string()));
    }

    fn opened(&self) -> Vec<(String, Vec<String>)> {
        let opened = |numbers: &Vec<usize>| {
            let of = |n: &usize| self.groups.iter().find(|(number, _)| number == n);
            numbers.iter().filter_map(of).map(|g| g.1.clone()).collect()
        };
        let tokens = self.tokens.iter();
        tokens
            .map(|(name, on)| (name.clone(), opened(on)))
            .collect()
    }
}

/// As the API creates one (`server::api::tokens`).
fn create(tokens: &ApiTokens, token: ApiToken) -> std::io::Result<Result<String, NotCreated>> {
    match tokens.add(token) {
        Ok(secret) => tokens.keep(&secret).map(|()| Ok(secret)),
        Err(why) => Ok(Err(why)),
    }
}

proptest! {
    #![proptest_config(crate::test_seed::config(256, 0x70c3))]

    #[test]
    fn a_token_opens_the_groups_it_was_given_whatever_they_are_called_since(ops in ops()) {
        let dir = temp_data_dir("tokens-model");
        std::fs::create_dir_all(&dir).unwrap();
        let mut model = Model::default();
        let mut tokens = ApiTokens::open(&dir, Some(&config(&[]))).unwrap();
        for op in ops {
            let before = config(&model.names());
            let taken = |name: &str, model: &Model| model.groups.iter().any(|g| g.1 == name);
            let mut replaced = false;
            match &op {
                Op::AddGroup(name) if !taken(NAMES[*name], &model) => model.add(NAMES[*name]),
                Op::RenameGroup(at, to) if *at < model.groups.len() && !taken(NAMES[*to], &model) => {
                    model.groups[*at].1 = NAMES[*to].into();
                }
                Op::DeleteGroup(at) if *at < model.groups.len() => drop(model.groups.remove(*at)),
                Op::Replace(names) => {
                    replaced = true;
                    let was = std::mem::take(&mut model.groups);
                    for name in names {
                        if taken(NAMES[*name], &model) {
                            continue;
                        }
                        match was.iter().find(|g| g.1 == NAMES[*name]) {
                            Some(kept) => model.groups.push(kept.clone()),
                            None => model.add(NAMES[*name]),
                        }
                    }
                }
                Op::Create(name, on) => {
                    let mut on = on.clone();
                    on.sort();
                    on.dedup();
                    let on: Vec<_> = on.iter().filter_map(|at| model.groups.get(*at)).collect();
                    let names: Vec<&str> = on.iter().map(|g| g.1.as_str()).collect();
                    let made = create(&tokens, token(NAMES[*name], Scope::Write, &names)).unwrap();
                    if model.tokens.iter().any(|t| t.0 == NAMES[*name]) {
                        prop_assert_eq!(made, Err(NotCreated::NameTaken));
                    } else {
                        let opened = tokens.check(&made.unwrap()).unwrap();
                        prop_assert_eq!(&opened.name, NAMES[*name]);
                        model.tokens.push((NAMES[*name].into(), on.iter().map(|g| g.0).collect()));
                    }
                }
                Op::Revoke(name) => {
                    let there = model.tokens.iter().position(|t| t.0 == NAMES[*name]);
                    prop_assert_eq!(tokens.revoke(NAMES[*name]).unwrap(), there.is_some());
                    if let Some(at) = there {
                        model.tokens.remove(at);
                    }
                }
                Op::Restart => tokens = ApiTokens::open(&dir, Some(&before)).unwrap(),
                _ => {}
            }
            let after = config(&model.names());
            if replaced {
                tokens.follow(&ConfigChange::Replaced(&after));
            } else if before != after {
                tokens.follow(&ConfigChange::Edited { before: &before, after: &after });
            }
            let opened: Vec<_> = tokens.list().into_iter().map(|t| (t.name, t.groups)).collect();
            prop_assert_eq!(opened, model.opened(), "after {:?}", op);
        }
    }
}

#[test]
fn a_secret_opens_its_token_and_no_other_until_its_end() {
    let tokens = ApiTokens::default();
    let one = create(&tokens, token("one", Scope::Read, &["a"]))
        .unwrap()
        .unwrap();
    let two = create(&tokens, token("two", Scope::Admin, &[]))
        .unwrap()
        .unwrap();
    assert_ne!(one, two);
    assert_eq!(one.len(), PREFIX.len() + 64);
    assert_eq!(tokens.check(&one).unwrap().name, "one");
    assert_eq!(tokens.check(&two).unwrap().name, "two");
    for wrong in ["", PREFIX, &one[..one.len() - 1], &format!("{one}0"), "one"] {
        assert_eq!(tokens.check(wrong), Err(Refused::Unknown), "{wrong}");
    }
    let mut old = token("old", Scope::Admin, &[]);
    old.expires_at = now_ms();
    let old = create(&tokens, old).unwrap().unwrap();
    assert_eq!(tokens.check(&old), Err(Refused::Expired));
}

#[test]
fn a_token_lasts_the_days_it_was_given() {
    let one = token("one", Scope::Read, &["a"]);
    assert_eq!(one.expires_at - one.created_at, 30 * 24 * 60 * 60 * 1000);
}

#[test]
fn the_file_never_holds_a_secret_and_only_its_owner_reads_it() {
    let dir = temp_data_dir("tokens-file");
    std::fs::create_dir_all(&dir).unwrap();
    let tokens = ApiTokens::open(&dir, Some(&config(&[]))).unwrap();
    let secret = create(&tokens, token("one", Scope::Admin, &[]))
        .unwrap()
        .unwrap();
    let file = dir.join(FILE);
    let written = std::fs::read_to_string(&file).unwrap();
    assert!(written.contains("\"one\""), "{written}");
    assert!(!written.contains(&secret[PREFIX.len()..]), "{written}");
    #[cfg(unix)]
    {
        let mode = std::os::unix::fs::PermissionsExt::mode(&file.metadata().unwrap().permissions());
        assert_eq!(mode & 0o777, 0o600);
    }
    let reopened = ApiTokens::open(&dir, Some(&config(&[]))).unwrap();
    assert_eq!(reopened.check(&secret).unwrap().name, "one");
    assert!(reopened.revoke("one").unwrap());
    let reopened = ApiTokens::open(&dir, Some(&config(&[]))).unwrap();
    assert_eq!(reopened.check(&secret), Err(Refused::Unknown));
}

#[test]
fn a_file_that_cannot_be_read_stops_the_server_and_stays() {
    let dir = temp_data_dir("tokens-broken");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join(FILE), "[{").unwrap();
    let error = ApiTokens::open(&dir, Some(&config(&[]))).err().unwrap();
    assert!(error.contains(FILE), "{error}");
    assert_eq!(std::fs::read_to_string(dir.join(FILE)).unwrap(), "[{");
}

#[test]
fn a_token_that_cannot_be_written_is_not_created_and_one_revoked_opens_nothing_all_the_same() {
    let dir = temp_data_dir("tokens-unwritable");
    std::fs::create_dir_all(&dir).unwrap();
    let tokens = ApiTokens::open(&dir, Some(&config(&[]))).unwrap();
    let secret = create(&tokens, token("one", Scope::Admin, &[]))
        .unwrap()
        .unwrap();
    std::fs::remove_dir_all(&dir).unwrap();
    assert!(create(&tokens, token("two", Scope::Admin, &[])).is_err());
    assert_eq!(tokens.list().len(), 1);
    assert!(tokens.revoke("one").is_err());
    assert_eq!(tokens.check(&secret), Err(Refused::Unknown));
    // Still there to be revoked again: the file holds it.
    let left: Vec<_> = tokens
        .list()
        .iter()
        .map(|t| (t.name.clone(), t.revoked))
        .collect();
    assert_eq!(left, [("one".to_string(), true)]);
    std::fs::create_dir_all(&dir).unwrap();
    assert!(tokens.revoke("one").unwrap());
    assert!(tokens.list().is_empty());
    assert!(!tokens.revoke("one").unwrap());
    let reopened = ApiTokens::open(&dir, Some(&config(&[]))).unwrap();
    assert_eq!(reopened.check(&secret), Err(Refused::Unknown));
}

#[test]
fn there_is_a_most_to_the_number_of_tokens() {
    let tokens = ApiTokens::default();
    for i in 0..MAX_TOKENS {
        let made = create(&tokens, token(&format!("t{i}"), Scope::Admin, &[]));
        made.unwrap().unwrap();
    }
    let more = create(&tokens, token("more", Scope::Admin, &[])).unwrap();
    assert_eq!(more, Err(NotCreated::TooMany));
}

/// Any later change that the disk takes ends the revocation it refused.
#[test]
fn a_revocation_the_disk_refused_ends_with_the_next_file_written() {
    let dir = temp_data_dir("tokens-late");
    let tokens = ApiTokens::open(&dir, Some(&config(&["a".into()]))).unwrap();
    let secret = create(&tokens, token("one", Scope::Read, &["a"])).unwrap();
    std::fs::remove_dir_all(&dir).unwrap();
    assert!(tokens.revoke("one").is_err());
    std::fs::create_dir_all(&dir).unwrap();
    create(&tokens, token("two", Scope::Read, &["a"]))
        .unwrap()
        .unwrap();
    let left: Vec<_> = tokens.list().into_iter().map(|t| t.name).collect();
    assert_eq!(left, ["two"]);
    let reopened = ApiTokens::open(&dir, Some(&config(&["a".into()]))).unwrap();
    assert_eq!(reopened.check(&secret.unwrap()), Err(Refused::Unknown));
}

/// Files are renamed, and gone for as long as a branch is: no order of the groups and no absence says anything of them.
#[test]
fn a_token_keeps_its_groups_while_the_configuration_is_read_from_files() {
    let dir = temp_data_dir("tokens-files");
    let named =
        |names: &[&str]| config(&names.iter().map(|one| one.to_string()).collect::<Vec<_>>());
    let of_store = ApiTokens::open(&dir, Some(&named(&["pay"]))).unwrap();
    create(&of_store, token("ci", Scope::Read, &["pay"]))
        .unwrap()
        .unwrap();
    let of_files = ApiTokens::open(&dir, None).unwrap();
    create(&of_files, token("other", Scope::Read, &["alpha"]))
        .unwrap()
        .unwrap();
    let changes = [
        (named(&["alpha", "pay"]), named(&["pay", "z"])),
        (named(&["pay", "z"]), named(&["z", "pay"])),
        (named(&["z", "pay"]), named(&[])),
    ];
    for (before, after) in &changes {
        of_files.follow(&ConfigChange::Edited { before, after });
    }
    let groups = |tokens: &ApiTokens| -> Vec<Vec<String>> {
        tokens.list().into_iter().map(|one| one.groups).collect()
    };
    assert_eq!(groups(&of_files), [["pay"], ["alpha"]]);
    // Back to its own configuration, which has no group `alpha`.
    let of_store = ApiTokens::open(&dir, Some(&named(&["pay"]))).unwrap();
    assert_eq!(groups(&of_store), [vec!["pay".to_string()], vec![]]);
}
