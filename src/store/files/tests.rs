// The files on the disk against the names the configuration and the backups hold. The judge of a digest is the
// `sha256sum` of the system.
use super::*;
use crate::models::{BodyFile, MockConfig};
use crate::server::test_support::{mock_service, temp_data_dir};
use crate::store::Quotas;

const KIB: usize = 1024;

fn store_of(files_bytes: usize) -> (MockStore, PathBuf) {
    let dir = temp_data_dir("files");
    std::fs::create_dir_all(&dir).unwrap();
    let quotas = Quotas {
        files_bytes,
        ..Quotas::from_lookup(|_| None)
    };
    let store = MockStore::new(dir.join("mock-config.yaml")).unwrap();
    (store.with_quotas(quotas), dir)
}

fn config_naming(digests: &[Digest]) -> MockConfig {
    let service = |digest: &Digest| {
        let mut service = mock_service(&format!("s{digest}")[..9], "");
        let file = BodyFile {
            sha256: digest.to_string(),
            name: "a.pdf".into(),
        };
        service.rules[0].response.file = Some(file);
        service
    };
    MockConfig {
        services: digests.iter().map(service).collect(),
        groups: vec![],
    }
}

/// As if the files had been sent two hours ago.
fn age(dir: &Path) {
    let past = std::time::SystemTime::now() - 2 * UNNAMED_FOR;
    for entry in std::fs::read_dir(dir.join("files")).unwrap() {
        let file = std::fs::File::options()
            .write(true)
            .open(entry.unwrap().path());
        file.unwrap().set_modified(past).unwrap();
    }
}

async fn bytes_of(store: &MockStore, digest: Digest) -> Option<Vec<u8>> {
    let file = store.stored_file(digest).await?;
    Some(file.read(0, file.length()).await.unwrap().to_vec())
}

#[tokio::test]
async fn a_file_is_kept_byte_for_byte_under_the_digest_other_tools_give() {
    let (store, dir) = store_of(1 << 20);
    for length in [0, 1, 255, 9000] {
        let bytes: Vec<u8> = (0..length).map(|at| (at * 7) as u8).collect();
        let digest = store.keep_file(bytes.clone().into()).await.unwrap();
        let path = dir.join("files").join(digest.to_string());
        let said = std::process::Command::new("sha256sum").arg(&path).output();
        let said = String::from_utf8(said.unwrap().stdout).unwrap();
        assert!(said.starts_with(&digest.to_string()), "{said}");
        assert_eq!(bytes_of(&store, digest).await, Some(bytes));
        assert_eq!(Digest::parse(&digest.to_string()), Some(digest));
    }
    assert!(!dir.join("files").join(".writing").exists());
}

#[test]
fn nothing_but_64_lower_case_digits_names_a_file() {
    let good = "0123456789abcdef".repeat(4);
    assert!(Digest::parse(&good).is_some());
    for bad in [
        String::new(),
        good[1..].to_string(),
        format!("{good}0"),
        good.to_uppercase(),
        good.replace('0', "/"),
        good.replace('0', "."),
        good.replacen("0", "g", 1),
        good.replacen("01", "é", 1),
    ] {
        assert_eq!(Digest::parse(&bad), None, "{bad}");
    }
}

#[tokio::test]
async fn room_is_made_from_the_old_files_that_neither_the_configuration_nor_a_backup_names() {
    let (store, dir) = store_of(4 * 100 * KIB);
    let file = |letter: u8| Bytes::from(vec![letter; 100 * KIB]);
    let mut kept = Vec::new();
    for letter in *b"abcd" {
        kept.push(store.keep_file(file(letter)).await.unwrap());
    }
    // `b` is named by a backup alone, `a` by the configuration.
    store.replace(config_naming(&kept[1..2])).await.unwrap();
    store.flush().await;
    store.replace(config_naming(&kept[..1])).await.unwrap();

    // All of them are recent.
    let refused = store.keep_file(file(b'e')).await.unwrap_err().to_string();
    assert!(refused.contains("(MAX_FILES_BYTES)"), "{refused}");
    // A file that is already here takes no more room.
    store.keep_file(file(b'd')).await.unwrap();

    age(&dir);
    // Sent again: recent anew.
    store.keep_file(file(b'd')).await.unwrap();
    let new = store.keep_file(file(b'e')).await.unwrap();
    let mut here = Vec::new();
    for digest in kept.iter().copied().chain([new]) {
        here.push(bytes_of(&store, digest).await.is_some());
    }
    assert_eq!(here, [true, true, false, true, true]);

    age(&dir);
    store.replace(config_naming(&kept[3..])).await.unwrap();
    let last = store.keep_file(file(b'f')).await.unwrap();
    assert!(bytes_of(&store, new).await.is_none());
    age(&dir);
    store
        .replace(config_naming(&[kept[0], last]))
        .await
        .unwrap();
    store.keep_file(file(b'g')).await.unwrap_err();
}

/// The configuration in memory is the one that answers: while the disk refuses it, its file names other files.
#[tokio::test]
async fn a_file_that_only_the_configuration_in_memory_names_stays() {
    let (store, dir) = store_of(200 * KIB);
    let named = store.keep_file(vec![b'a'; 100 * KIB].into()).await.unwrap();
    age(&dir);
    std::fs::create_dir(dir.join(".mock-config.yaml.tmp")).unwrap();
    store.replace(config_naming(&[named])).await.unwrap();
    let other = vec![b'b'; 150 * KIB];
    store.keep_file(other.into()).await.unwrap_err();
    assert!(bytes_of(&store, named).await.is_some());
}

#[tokio::test]
async fn a_small_file_counts_for_what_it_takes_on_the_disk() {
    let (store, _) = store_of(3 * BLOCK as usize);
    for letter in *b"abc" {
        store.keep_file(vec![letter].into()).await.unwrap();
    }
    store.keep_file(vec![b'd'].into()).await.unwrap_err();
}
