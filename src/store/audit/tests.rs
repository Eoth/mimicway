//! The files of the log against a plain model, a list of numbers; the change told from two configurations; and what an
//! author may take. Who the author of a call is, and that no route is left out: `server/api/audit/tests.rs`.
use super::*;
use crate::server::test_support::{mock_service, temp_data_dir};
use proptest::prelude::*;
use serde_json::{Value, json};

fn audit(most: usize) -> Audit {
    Audit::new(&temp_data_dir("audit").canonicalize().unwrap(), most)
}

/// An entry whose line takes about `length` bytes.
fn entry(length: usize) -> Entry {
    Entry {
        at: now(),
        who: Who::User("marie".into()),
        via: "x".repeat(length),
        changes: Vec::new(),
        more: 0,
        reordered: false,
    }
}

fn values(page: &Page) -> Vec<Value> {
    let lines = page.entries.iter().map(|one| one.get());
    lines
        .map(|one| serde_json::from_str(one).unwrap())
        .collect()
}

fn numbers(page: &Page) -> Vec<u64> {
    let all = values(page);
    all.iter().map(|one| one["seq"].as_u64().unwrap()).collect()
}

fn held(place: &Place) -> u64 {
    place.files().unwrap().iter().map(|part| part.length).sum()
}

/// What happens to a log: an entry of so many bytes, the process that stops, or stops while it writes.
#[derive(Debug, Clone)]
enum Step {
    Entry(usize),
    Restart,
    CutLine,
}

fn steps() -> impl Strategy<Value = Vec<Step>> {
    let step = prop_oneof![
        8 => (0usize..900).prop_map(Step::Entry),
        1 => Just(Step::Restart),
        1 => Just(Step::CutLine),
    ];
    prop::collection::vec(step, 1..80)
}

proptest! {
    #![proptest_config(crate::test_seed::config(64, 0xa0d1))]

    #[test]
    fn the_last_entries_are_kept_in_their_order_within_the_bound(steps in steps(), limit in 1usize..9) {
        let place = audit(8 * 1024).place;
        let mut writer = Writer::new(place.clone());
        // The numbers of the lines there should be, and whether each can be read.
        let mut all: Vec<(u64, bool)> = Vec::new();
        let mut cut = false;
        for step in steps {
            let next = all.last().map_or(1, |(seq, _)| seq + 1);
            match step {
                Step::Entry(length) => {
                    writer.write(&entry(length)).unwrap();
                    all.push((next, true));
                    cut = false;
                }
                Step::Restart => writer = Writer::new(place.clone()),
                // Cut already, and nothing wrote since.
                Step::CutLine if cut => {}
                Step::CutLine => {
                    cut = true;
                    let Some(last) = place.files().unwrap().pop() else { continue };
                    let mut file = std::fs::File::options().append(true).open(last.path).unwrap();
                    file.write_all(b"{\"seq\":").unwrap();
                    all.push((next, false));
                    writer = Writer::new(place.clone());
                }
            }
            prop_assert!(held(&place) <= 8 * 1024, "{}", held(&place));
        }
        // Read from the end, page by page.
        let (mut read, mut before) = (Vec::new(), u64::MAX);
        loop {
            let page = place.page(before, limit).unwrap();
            prop_assert!(page.entries.len() <= limit);
            for one in values(&page) {
                read.push((one["seq"].as_u64().unwrap(), one.get("unreadable").is_none()));
            }
            match page.before {
                Some(next) => before = next,
                None => break,
            }
        }
        read.reverse();
        prop_assert_eq!(&read[..], &all[all.len() - read.len()..]);
        // What left made room: seven files of eight stay.
        let lost = all.len() > read.len();
        prop_assert!(!lost || held(&place) > 4 * 1024, "{} left", held(&place));
    }
}

#[test]
fn an_entry_that_the_disk_refuses_is_counted_in_the_next_one() {
    let place = audit(8 * 1024 * 1024).place;
    let mut writer = Writer::new(place.clone());
    writer.write(&entry(1)).unwrap();
    // A file where the directory was: nothing can be written.
    let (dir, away) = (place.root.join("audit"), place.root.join("away"));
    std::fs::rename(&dir, &away).unwrap();
    std::fs::write(&dir, "").unwrap();
    assert!(writer.write(&entry(1)).is_err());
    assert!(writer.write(&entry(1)).is_err());
    std::fs::remove_file(&dir).unwrap();
    std::fs::rename(&away, &dir).unwrap();
    writer.write(&entry(1)).unwrap();
    writer.write(&entry(1)).unwrap();
    let page = place.page(u64::MAX, 10).unwrap();
    assert_eq!(numbers(&page), [3, 2, 1]);
    let missed: Vec<_> = values(&page)
        .iter()
        .map(|one| one["missed"].clone())
        .collect();
    assert_eq!(missed, [Value::Null, json!(2), Value::Null]);
}

#[cfg(unix)]
#[test]
fn a_link_in_the_place_of_the_directory_leads_nowhere() {
    let place = audit(8 * 1024 * 1024).place;
    let elsewhere = temp_data_dir("elsewhere");
    std::os::unix::fs::symlink(&elsewhere, place.root.join("audit")).unwrap();
    assert!(Writer::new(place).write(&entry(1)).is_err());
    assert_eq!(std::fs::read_dir(elsewhere).unwrap().count(), 0);
}

/// What is done by hand in the directory while the server runs: no number is given twice, and no link is followed.
#[cfg(unix)]
#[test]
fn a_file_taken_away_or_replaced_by_a_link_is_left_for_a_new_one() {
    use std::os::unix::fs::symlink;
    let place = audit(8 * 1024 * 1024).place;
    let mut writer = Writer::new(place.clone());
    let file = |first: u64| place.root.join(format!("audit/audit-{first:012}.jsonl"));
    let elsewhere = temp_data_dir("elsewhere").join("held");
    std::fs::write(&elsewhere, "").unwrap();
    writer.write(&entry(1)).unwrap();
    std::fs::remove_file(file(1)).unwrap();
    writer.write(&entry(1)).unwrap();
    assert!(!file(1).exists() && file(2).exists());
    std::fs::remove_file(file(2)).unwrap();
    symlink(&elsewhere, file(2)).unwrap();
    writer.write(&entry(1)).unwrap();
    writer.write(&entry(1)).unwrap();
    std::fs::remove_file(file(3)).unwrap();
    symlink(&elsewhere, file(5)).unwrap();
    assert!(writer.write(&entry(1)).is_err());
    assert_eq!(std::fs::read(&elsewhere).unwrap(), b"");
}

#[test]
fn a_file_whose_first_entry_did_not_hold_says_nothing() {
    let place = audit(8 * 1024 * 1024).place;
    std::fs::create_dir(place.root.join("audit")).unwrap();
    std::fs::write(place.root.join("audit/audit-000000000007.jsonl"), "").unwrap();
    assert!(place.page(u64::MAX, 10).unwrap().entries.is_empty());
    Writer::new(place.clone()).write(&entry(1)).unwrap();
    assert_eq!(numbers(&place.page(u64::MAX, 10).unwrap()), [7]);
}

#[test]
fn pages_of_long_entries_stay_short_and_reach_the_first_one() {
    let place = audit(64 * 1024 * 1024).place;
    let mut writer = Writer::new(place.clone());
    // The third one is longer than a page.
    let lengths = [2, 2, 6, 2, 2].map(|quarters| quarters * PAGE_BYTES / 4);
    lengths
        .iter()
        .for_each(|length| writer.write(&entry(*length)).unwrap());
    let (mut pages, mut before) = (Vec::new(), u64::MAX);
    while let Some(next) = {
        let page = place.page(before, 50).unwrap();
        pages.push(numbers(&page));
        page.before
    } {
        assert!(next < before, "the same page again");
        before = next;
    }
    assert_eq!(pages, [vec![5, 4], vec![3], vec![2, 1]]);
}

fn in_group(name: &str, group: Option<&str>) -> Service {
    Service {
        group_name: group.map(String::from),
        ..mock_service(name, name)
    }
}

fn group(name: &str) -> Group {
    serde_json::from_value(json!({"name": name, "code": name})).unwrap()
}

fn config(groups: Vec<Group>, services: Vec<Service>) -> MockConfig {
    MockConfig { services, groups }
}

/// The entry of a change of some of what is there.
fn edited(audit: &Audit, before: &MockConfig, after: &MockConfig) -> Entry {
    Entry::of_configuration(audit, before, after, true)
}

/// What an entry says of each thing, without the lines.
fn told(entry: Entry) -> (Vec<String>, bool) {
    let one = |change: &Change| {
        let value = serde_json::to_value(change).unwrap();
        let word = |key: &str| value[key].as_str().unwrap_or("-").to_string();
        let was = match &value["was"] {
            Value::Null => String::new(),
            was => format!(" was {}", was["name"].as_str().unwrap()),
        };
        let from = match &value["was"]["group"] {
            Value::Null => String::new(),
            group => format!(" in {}", group.as_str().unwrap()),
        };
        format!(
            "{} {} {}/{}{was}{from}",
            word("did"),
            word("kind"),
            word("group"),
            word("name")
        )
    };
    (entry.changes.iter().map(one).collect(), entry.reordered)
}

#[test]
fn an_entry_tells_what_came_what_went_and_what_has_another_name() {
    let a = in_group("a", None);
    let (b, moved) = (in_group("b", None), in_group("b", Some("team")));
    let changed = Service {
        is_mocked: false,
        ..a.clone()
    };
    let none = MockConfig::empty();
    let case = |before: &MockConfig, after: &MockConfig, wanted: &[&str], reordered: bool| {
        let wanted = wanted.iter().map(|one| one.to_string()).collect();
        let entry = edited(&audit(1 << 20), before, after);
        assert_eq!(told(entry), (wanted, reordered));
    };
    let both = config(vec![], vec![a.clone(), b.clone()]);
    case(
        &none,
        &both,
        &["created service -/a", "created service -/b"],
        false,
    );
    case(
        &both,
        &none,
        &["removed service -/a", "removed service -/b"],
        false,
    );
    case(
        &both,
        &config(vec![], vec![changed, b.clone()]),
        &["changed service -/a"],
        false,
    );
    case(
        &both,
        &config(vec![], vec![b.clone()]),
        &["removed service -/a"],
        false,
    );
    case(
        &both,
        &config(vec![], vec![b.clone(), a.clone()]),
        &[],
        true,
    );
    case(
        &both,
        &config(vec![group("team")], vec![a.clone(), moved.clone()]),
        &["created group -/team", "changed service team/b was b"],
        false,
    );
    // The services follow the group that has another name.
    let other = in_group("b", Some("crew"));
    case(
        &config(vec![group("team")], vec![moved]),
        &config(vec![group("crew")], vec![other]),
        &[
            "changed group -/crew was team",
            "changed service crew/b was b in team",
        ],
        false,
    );
    // Another configuration in its place renames nothing.
    let imported = config(vec![], vec![in_group("c", None), in_group("d", None)]);
    let entry = Entry::of_configuration(&audit(1 << 20), &both, &imported, false);
    let went = ["created -/c", "created -/d", "removed -/a", "removed -/b"];
    let went = went.map(|one| one.replacen(' ', " service ", 1));
    assert_eq!(told(entry).0, went);
}

#[test]
fn a_body_that_two_rules_share_is_told_where_it_changes() {
    let mut service = mock_service("a", &"long ".repeat(40));
    let mut second = service.rules[0].clone();
    second.name = "second".into();
    service.rules.push(second);
    let mut after = service.clone();
    after.rules[0].response.status = 500;
    let text = |service: &Service| of_service(service).text;
    assert!(!text(&service).contains('&') && !text(&service).contains('*'));
    let entry = edited(
        &audit(1 << 20),
        &config(vec![], vec![service]),
        &config(vec![], vec![after]),
    );
    let lines = entry.changes[0].diff.lines();
    let marked: Vec<&str> = lines.filter(|l| l.starts_with(['+', '-'])).collect();
    assert_eq!(marked, ["+    status: 500"]);
}

#[test]
fn an_entry_holds_in_a_file_whatever_is_replaced() {
    let audit = audit(64 * 1024);
    let long = |n: usize, body: &str| mock_service(&format!("{n}-{}", "n".repeat(60)), body);
    let many: Vec<Service> = (0..300)
        .map(|n| long(n, &"\"\\\" body".repeat(60)))
        .collect();
    let entry = edited(&audit, &MockConfig::empty(), &config(vec![], many));
    assert_eq!(entry.changes.len() + entry.more, 300);
    assert!(entry.more > 0 && !entry.changes.is_empty());
    assert!(!entry.changes[0].cut && entry.changes.last().unwrap().cut);
    let length = serde_json::to_vec(&entry).unwrap().len() as u64;
    assert!(length <= audit.place.file_bytes(), "{length}");
}

fn by<T>(who: &str, work: impl FnOnce() -> T) -> T {
    let (who, via) = (Who::User(who.into()), String::new());
    ACTOR.sync_scope(RefCell::new(Arc::new(Actor { who, via })), work)
}

#[test]
fn an_author_past_their_share_has_entries_without_lines_and_takes_nothing_from_another() {
    let audit = audit(8 * 64 * 1024);
    let body = "x".repeat(15 * 1024);
    let after = config(vec![], vec![mock_service("a", &body)]);
    let cut = |who: &str| {
        let entry = by(who, || edited(&audit, &MockConfig::empty(), &after));
        entry.changes[0].cut
    };
    let marie: Vec<bool> = (0..6).map(|_| cut("marie")).collect();
    assert_eq!(marie, [false, false, false, false, true, true]);
    assert!(!cut("paul"));
    let half = Duration::from_secs(1800);
    assert_eq!(Shares::still(64, half, 64), 32);
    assert_eq!(Shares::still(64, 2 * half, 64), 0);
}

/// Whatever its author did before: here the longest names, more than hold in a short entry, each time.
#[test]
fn each_change_has_its_entry_and_an_author_past_their_share_only_short_ones() {
    let audit = audit(4 * 1024 * 1024);
    let mut writer = Writer::new(audit.place.clone());
    let sign = "\"".repeat(LONGEST_NAME);
    let named = |n: usize| {
        let name = format!("{n}{sign}{sign}");
        let services = (0..10).map(|at| in_group(&format!("s{at}"), Some(&name)));
        config(vec![group(&name)], services.collect())
    };
    let both = [named(0), named(1)];
    let change = |n: usize| edited(&audit, &both[n % 2], &both[(n + 1) % 2]);
    // Marie takes her share.
    while by("marie", || change(0)).changes.len() > 2 {}
    let entries = (0..1100).map(|n| by(if n == 100 { "paul" } else { "marie" }, || change(n)));
    entries.for_each(|entry| {
        assert_eq!(entry.changes.len() + entry.more, 11);
        assert!(!entry.changes.is_empty());
        let short = serde_json::to_vec(&entry).unwrap().len() < SHORT_ENTRY + 1024;
        assert_eq!(short, entry.who != Who::User("paul".into()));
        writer.write(&entry).unwrap();
    });
    // However much was written, an hour gives the share back.
    let share = audit.place.file_bytes();
    let taken = audit.shares.0.lock().unwrap()[&Who::User("marie".into())].0;
    assert_eq!(Shares::still(taken, HOUR, share), 0);
    let file = |part: &Part| std::fs::read_to_string(&part.path).unwrap();
    let kept: String = audit.place.files().unwrap().iter().map(file).collect();
    assert!(kept.lines().count() >= 1000, "{}", kept.lines().count());
    assert!(kept.contains("paul"));
}

/// A line taken out with the server stopped, to remove a password for instance.
#[test]
fn no_number_is_given_twice_after_a_line_is_taken_out_by_hand() {
    let place = audit(8 * 1024 * 1024).place;
    let mut writer = Writer::new(place.clone());
    (0..5).for_each(|_| writer.write(&entry(1)).unwrap());
    let file = place.files().unwrap().pop().unwrap().path;
    let held = std::fs::read_to_string(&file).unwrap();
    let kept: Vec<&str> = held.lines().filter(|l| !l.contains("\"seq\":3,")).collect();
    std::fs::write(&file, kept.join("\n") + "\n").unwrap();
    let mut writer = Writer::new(place.clone());
    (0..2).for_each(|_| writer.write(&entry(1)).unwrap());
    assert_eq!(
        numbers(&place.page(u64::MAX, 10).unwrap()),
        [7, 6, 5, 4, 2, 1]
    );
}

#[tokio::test]
async fn a_stop_waits_for_the_entry_of_a_change_outside_of_the_configuration() {
    let dir = temp_data_dir("outside");
    let store = MockStore::new(dir.join("mock-config.yaml")).unwrap();
    let changing = store.changing_outside().await;
    let soon = Duration::from_millis(50);
    assert!(tokio::time::timeout(soon, store.flush()).await.is_err());
    drop(changing);
    store.flush().await;
}

#[tokio::test]
async fn a_change_whose_client_left_while_it_waited_for_the_disk_is_not_made() {
    let dir = temp_data_dir("left");
    let store = MockStore::new(dir.join("mock-config.yaml")).unwrap();
    let add =
        |name: &'static str| store.update(move |cfg| cfg.services.push(mock_service(name, "")));
    add("a").await.unwrap();
    let slots = store
        .writer
        .tx
        .reserve_many(super::super::WRITE_QUEUE_CAPACITY);
    let slots = slots.await.unwrap();
    let left = tokio::time::timeout(Duration::from_millis(50), add("b")).await;
    assert!(left.is_err());
    let length = || store.length.load(std::sync::atomic::Ordering::Relaxed);
    let one = length();
    let left = tokio::time::timeout(Duration::from_millis(50), store.reset()).await;
    assert!(left.is_err());
    assert_eq!(
        (one, one),
        (length(), saved::length(&*store.snapshot().await))
    );
    drop(slots);
    add("c").await.unwrap();
    let names = |config: &MockConfig| -> Vec<String> {
        config.services.iter().map(|s| s.name.clone()).collect()
    };
    assert_eq!(names(&*store.snapshot().await), ["a", "c"]);
    let page = store.audit_page(None, 10).await.unwrap();
    assert_eq!(numbers(&page), [2, 1]);
    assert_eq!(values(&page)[0]["who"], json!({"kind": "server"}));
    let saved = std::fs::read_to_string(dir.join("mock-config.yaml")).unwrap();
    assert_eq!(names(&saved::read(&saved).unwrap()), ["a", "c"]);
}

#[tokio::test]
async fn zero_bytes_keep_no_log() {
    let dir = temp_data_dir("none");
    let mut store = MockStore::new(dir.join("mock-config.yaml")).unwrap();
    store.audit = Audit::new(&store.root, 0);
    store
        .replace(config(vec![], vec![mock_service("a", "")]))
        .await
        .unwrap();
    let page = store.audit_page(None, 10).await.unwrap();
    assert!(!page.kept && page.entries.is_empty());
    assert!(!dir.join("audit").exists());
}
