mod isolated_data_home;
mod support;

use ac_core::catalog::{
    load_catalog_dir, load_catalog_from_rules, load_verified_catalog, parse_rule, Catalog,
    CatalogError, CatalogSignatureVerifier, Disposition, SUMMARY_CHAR_CAP,
};
use std::path::PathBuf;
use support::{workspace_root, Fixture};

fn catalog_dir() -> PathBuf {
    workspace_root().join("catalog")
}

fn yaml_files() -> Vec<PathBuf> {
    let mut paths: Vec<PathBuf> = std::fs::read_dir(catalog_dir())
        .expect("catalog directory must exist")
        .filter_map(|entry| entry.ok())
        .map(|entry| entry.path())
        .filter(|path| {
            matches!(
                path.extension().and_then(|ext| ext.to_str()),
                Some("yaml") | Some("yml")
            )
        })
        .collect();
    paths.sort();
    paths
}

fn rule_id_of(chunk: &str) -> String {
    chunk
        .lines()
        .find_map(|line| line.split("id: ").nth(1))
        .expect("every declared rule has an id")
        .trim()
        .to_string()
}

fn split_declared_rules(text: &str) -> Vec<(String, String)> {
    let mut out: Vec<(String, String)> = Vec::new();
    let mut current = String::new();
    for line in text.lines() {
        if line.starts_with("- ") && !current.trim().is_empty() {
            out.push((rule_id_of(&current), std::mem::take(&mut current)));
        }
        current.push_str(line);
        current.push('\n');
    }
    if !current.trim().is_empty() {
        out.push((rule_id_of(&current), current));
    }
    out
}

fn declared_rules() -> Vec<(String, String)> {
    yaml_files()
        .iter()
        .flat_map(|path| split_declared_rules(&std::fs::read_to_string(path).unwrap()))
        .collect()
}

fn declared_count() -> usize {
    let count = declared_rules().len();
    assert!(
        count >= 40,
        "only {count} rules found in the catalog directory, which means the fixture is wrong rather than the catalog being small"
    );
    count
}

struct AcceptingVerifier;

impl CatalogSignatureVerifier for AcceptingVerifier {
    fn verify(&self, _payload: &[u8], _signature: &[u8]) -> Result<(), CatalogError> {
        Ok(())
    }
}

fn bundle_payload() -> Vec<u8> {
    let mut payload = String::new();
    for path in yaml_files() {
        payload.push_str(std::fs::read_to_string(&path).unwrap().trim_end());
        payload.push('\n');
    }
    payload.into_bytes()
}

fn load_bundle() -> Result<Catalog, CatalogError> {
    load_verified_catalog(&bundle_payload(), b"signature", &AcceptingVerifier)
}

fn probe_path_for(pattern: &str, home: &str) -> Option<PathBuf> {
    let expanded = if pattern == "~" {
        home.to_string()
    } else if let Some(rest) = pattern.strip_prefix("~/") {
        format!("{}/{}", home.trim_end_matches('/'), rest)
    } else {
        pattern.to_string()
    };
    if expanded.contains('?') || expanded.contains('[') {
        return None;
    }
    let mut components: Vec<String> = Vec::new();
    for part in expanded.split('/') {
        if part.is_empty() {
            continue;
        }
        if part == "**" {
            components.push("anydir".to_string());
            components.push("probe.bin".to_string());
        } else if part == "*" {
            components.push("probe-entry".to_string());
        } else if part.contains('*') {
            components.push(part.replace('*', "probe"));
        } else {
            components.push(part.to_string());
        }
    }
    if components.is_empty() {
        return None;
    }
    Some(PathBuf::from(format!("/{}", components.join("/"))))
}

fn patterns_of(rule: &ac_core::catalog::Rule) -> Vec<&String> {
    rule.paths
        .macos
        .iter()
        .chain(rule.paths.windows.iter())
        .chain(rule.paths.linux.iter())
        .collect()
}

fn shadowed_by_never(catalog: &Catalog, home: &str) -> Vec<String> {
    let mut shadowed = Vec::new();
    for rule in catalog.rules() {
        if rule.disposition == Disposition::Never {
            continue;
        }
        for pattern in patterns_of(rule) {
            let probe = match probe_path_for(pattern, home) {
                Some(probe) => probe,
                None => continue,
            };
            if let Some(matched) = catalog.match_path(&probe) {
                if matched.id != rule.id && matched.disposition == Disposition::Never {
                    shadowed.push(format!(
                        "{} pattern {pattern} is shadowed by never rule {}",
                        rule.id, matched.id
                    ));
                }
            }
        }
    }
    shadowed
}

#[test]
fn the_real_catalog_directory_loads_without_error() {
    let expected = declared_count();
    assert!(!yaml_files().is_empty(), "the catalog directory must contain rule files");

    match load_catalog_dir(&catalog_dir()) {
        Ok(catalog) => assert_eq!(
            catalog.rules().len(),
            expected,
            "the directory declares {expected} rules but {} loaded",
            catalog.rules().len()
        ),
        Err(err) => panic!("the real catalog directory failed to load: {err}"),
    }
}

#[test]
fn the_real_catalog_loads_as_a_signed_bundle_with_no_rule_skipped() {
    let expected = declared_count();
    match load_bundle() {
        Ok(catalog) => {
            assert_eq!(
                catalog.rules().len(),
                expected,
                "the bundle declares {expected} rules but {} loaded",
                catalog.rules().len()
            );
            let skipped: Vec<String> = catalog
                .skipped()
                .iter()
                .map(|entry| format!("{}: {}", entry.rule_id, entry.reason))
                .collect();
            assert!(
                skipped.is_empty(),
                "the shipped catalog must not rely on runtime skipping: {skipped:#?}"
            );
        }
        Err(err) => panic!("the real catalog failed to load as a signed bundle: {err}"),
    }
}

#[test]
fn the_real_catalog_declares_rules_with_unique_ids_and_the_loader_accepts_every_one() {
    let declared = declared_rules();
    let expected = declared_count();

    let mut ids: Vec<String> = declared.iter().map(|(id, _)| id.clone()).collect();
    ids.sort();
    let before = ids.len();
    ids.dedup();
    assert_eq!(before, ids.len(), "duplicate rule ids in the real catalog");

    let mut refused = Vec::new();
    for (id, chunk) in &declared {
        if let Err(err) = load_verified_catalog(chunk.as_bytes(), b"signature", &AcceptingVerifier) {
            refused.push(format!("{id}: {err}"));
        }
    }
    assert!(
        refused.is_empty(),
        "{} of {expected} real rules are refused by the loader: {refused:#?}",
        refused.len()
    );
}

#[test]
fn every_rule_in_the_real_catalog_is_reachable_by_the_matcher() {
    let home = std::env::var("HOME").expect("HOME must be set");
    let expected = declared_count();
    let catalog = match load_bundle() {
        Ok(catalog) => catalog,
        Err(err) => panic!("cannot test reachability, the real catalog does not load: {err}"),
    };
    assert_eq!(
        catalog.rules().len(),
        expected,
        "reachability must be checked against every declared rule"
    );

    let mut unreachable = Vec::new();
    for rule in catalog.rules() {
        let patterns = patterns_of(rule);
        assert!(
            !patterns.is_empty(),
            "rule {} declares no paths at all and can never fire",
            rule.id
        );

        let mut reached = false;
        let mut failures = Vec::new();
        for pattern in &patterns {
            let probe = match probe_path_for(pattern, &home) {
                Some(probe) => probe,
                None => continue,
            };
            match catalog.match_path(&probe) {
                Some(matched) if matched.id == rule.id => reached = true,
                Some(matched) => failures.push(format!(
                    "{} pattern {pattern} probe {} matched {} instead",
                    rule.id,
                    probe.display(),
                    matched.id
                )),
                None => failures.push(format!(
                    "{} pattern {pattern} probe {} matched nothing",
                    rule.id,
                    probe.display()
                )),
            }
        }
        if !reached {
            unreachable.extend(failures);
        }
    }

    assert!(
        unreachable.is_empty(),
        "rules that load but never fire for their own declared patterns: {unreachable:#?}"
    );
}

#[test]
fn no_rule_in_the_real_catalog_is_shadowed_by_a_never_rule() {
    let home = std::env::var("HOME").expect("HOME must be set");
    let catalog = load_bundle().expect("the real catalog must load");

    let shadowed = shadowed_by_never(&catalog, &home);
    assert!(
        shadowed.is_empty(),
        "a rule a never rule shadows must be deleted, not tolerated: {shadowed:#?}"
    );
}

#[test]
fn a_rule_declared_inside_a_never_subtree_is_detected_as_shadowed() {
    let home = std::env::var("HOME").expect("HOME must be set");
    let protected: Vec<String> = declared_rules()
        .iter()
        .filter(|(id, _)| id == "protected.desktop")
        .map(|(_, chunk)| chunk.clone())
        .collect();
    assert_eq!(
        protected.len(),
        1,
        "this test depends on the real protected.desktop rule"
    );

    let newcomer = parse_rule(
        "id: fixture.desktop-screenshots\n\
         version: 1\n\
         tier: everyday\n\
         category: fixture\n\
         disposition: safe\n\
         name: \"screenshots on the desktop\"\n\
         paths:\n\
         \x20 macos:\n\
         \x20   - \"~/Desktop/Screenshot *.png\"\n\
         \x20 windows: []\n\
         \x20 linux: []\n\
         explain:\n\
         \x20 what: \"a well-meaning contribution\"\n\
         \x20 regenerates: false\n\
         \x20 consequence: \"a file the user chose to keep is deleted\"\n\
         test_fixture: fixtures/fixture.desktop-screenshots/\n",
    )
    .expect("the newcomer rule is schema-valid, which is what makes it dangerous");

    let mut rules = ac_core::catalog::parse_rule_sequence(protected[0].as_bytes())
        .expect("protected.desktop must parse");
    rules.push(newcomer);

    let catalog = load_catalog_from_rules(rules).expect("both rules load without complaint");

    let shadowed = shadowed_by_never(&catalog, &home);
    assert_eq!(
        shadowed.len(),
        1,
        "the shadow check must fire on a rule added inside a protected location, got {shadowed:#?}"
    );
    assert!(
        shadowed[0].contains("fixture.desktop-screenshots")
            && shadowed[0].contains("protected.desktop"),
        "the report must name both the shadowed rule and the never rule shadowing it: {}",
        shadowed[0]
    );
}

#[test]
fn a_never_rule_on_a_real_protected_directory_also_covers_the_files_inside_it() {
    let home = std::env::var("HOME").expect("HOME must be set");
    let protected: Vec<String> = declared_rules()
        .iter()
        .filter(|(id, _)| id.starts_with("protected."))
        .map(|(_, chunk)| chunk.clone())
        .collect();
    assert!(!protected.is_empty(), "the real catalog must declare protected paths");

    let payload: String = protected.concat();
    let catalog = load_verified_catalog(payload.as_bytes(), b"signature", &AcceptingVerifier)
        .expect("the protected-paths rules must load");

    let mut unprotected = Vec::new();
    for rule in catalog.rules() {
        for pattern in &rule.paths.macos {
            if pattern.contains('*') {
                continue;
            }
            let base = probe_path_for(pattern, &home).unwrap();
            let inside = base.join("nested").join("user-file.txt");
            match catalog.match_path(&inside) {
                Some(matched) if matched.id == rule.id => {}
                other => unprotected.push(format!(
                    "{} declares {pattern} but {} matched {:?}",
                    rule.id,
                    inside.display(),
                    other.map(|matched| matched.id.clone())
                )),
            }
        }
    }

    assert!(
        unprotected.is_empty(),
        "disposition never must exclude the whole subtree, not just the directory node: {unprotected:#?}"
    );
}

#[test]
fn the_real_downloads_rules_prefer_the_dmg_rule_over_the_catch_all_downloads_rule() {
    let home = std::env::var("HOME").expect("HOME must be set");
    let catalog = load_bundle().expect("the real catalog must load");
    let downloads = PathBuf::from(format!("{}/Downloads", home.trim_end_matches('/')));

    let dmg = catalog
        .match_path(&downloads.join("SomeApp 2.1.dmg"))
        .expect("a dmg in Downloads must match a rule");
    assert_eq!(
        dmg.id, "trash.downloaded-dmg",
        "the more specific *.dmg rule must beat the catch-all ~/Downloads/*, got {}",
        dmg.id
    );

    let pkg = catalog
        .match_path(&downloads.join("installer.pkg"))
        .expect("a pkg in Downloads must match a rule");
    assert_eq!(pkg.id, "trash.downloaded-pkg", "got {}", pkg.id);

    let other = catalog
        .match_path(&downloads.join("notes.txt"))
        .expect("any file in Downloads matches the catch-all");
    assert_eq!(
        other.id, "downloads.aged-files",
        "a file no specific rule claims falls through to the catch-all, got {}",
        other.id
    );
}

fn fixture_dir() -> PathBuf {
    catalog_dir().join("fixtures")
}

fn fixture_directories_on_disk() -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(fixture_dir())
        .expect("the catalog fixtures directory must exist")
        .filter_map(|entry| entry.ok())
        .filter(|entry| entry.file_type().map(|kind| kind.is_dir()).unwrap_or(false))
        .map(|entry| entry.file_name().to_string_lossy().to_string())
        .collect();
    names.sort();
    names
}

fn fixture_names_referenced_by_rules(catalog: &Catalog) -> Vec<String> {
    let mut names: Vec<String> = catalog
        .rules()
        .iter()
        .map(|rule| {
            let declared = rule
                .test_fixture
                .as_ref()
                .unwrap_or_else(|| panic!("rule {} declares no test_fixture", rule.id));
            declared
                .trim_end_matches('/')
                .rsplit('/')
                .next()
                .expect("a declared test_fixture path names a directory")
                .to_string()
        })
        .collect();
    names.sort();
    names.dedup();
    names
}

#[test]
fn every_declared_test_fixture_directory_exists_on_disk() {
    let catalog = load_bundle().expect("the real catalog must load");
    let on_disk = fixture_directories_on_disk();
    assert!(
        !on_disk.is_empty(),
        "no fixture directories found, so this test would pass vacuously"
    );

    let missing: Vec<String> = fixture_names_referenced_by_rules(&catalog)
        .into_iter()
        .filter(|name| !on_disk.contains(name))
        .collect();
    assert!(
        missing.is_empty(),
        "rules declare a test_fixture directory that does not exist: {missing:#?}"
    );
}

#[test]
fn every_fixture_directory_on_disk_is_referenced_by_a_rule() {
    let catalog = load_bundle().expect("the real catalog must load");
    let referenced = fixture_names_referenced_by_rules(&catalog);
    assert!(
        !referenced.is_empty(),
        "no rule declares a test_fixture, so this test would pass vacuously"
    );

    let orphaned: Vec<String> = fixture_directories_on_disk()
        .into_iter()
        .filter(|name| !referenced.contains(name))
        .collect();
    assert!(
        orphaned.is_empty(),
        "fixture directories no rule references, so nothing they contain is asserted by any test — a renamed or deleted rule leaves its fixture silently inert: {orphaned:#?}"
    );
}

#[test]
fn every_summary_in_the_real_catalog_is_within_the_cap_and_at_least_one_rule_carries_one() {
    let catalog = load_catalog_dir(&catalog_dir()).expect("the real catalog must load");
    let carried: Vec<(&str, usize)> = catalog
        .rules()
        .iter()
        .filter_map(|rule| rule.summary.as_deref().map(|summary| (rule.id.as_str(), summary.chars().count())))
        .collect();
    assert!(
        !carried.is_empty(),
        "no rule carries a summary, so the cap would be enforced over nothing and this gate would certify nothing"
    );
    let over: Vec<String> = carried
        .iter()
        .filter(|(_, chars)| *chars > SUMMARY_CHAR_CAP)
        .map(|(id, chars)| format!("{id}: {chars} characters"))
        .collect();
    assert!(over.is_empty(), "these summaries exceed the {SUMMARY_CHAR_CAP} character cap:\n{over:#?}");
}

#[test]
fn lengthening_one_real_summary_past_the_cap_refuses_the_whole_real_catalog() {
    let fixture = Fixture::new("summary-cap");
    let mut lengthened: Option<String> = None;
    for path in yaml_files() {
        let text = std::fs::read_to_string(&path).expect("a catalog file must be readable");
        let name = path.file_name().expect("a catalog file has a name").to_string_lossy().into_owned();
        let rewritten = match (&lengthened, text.find("summary: \"")) {
            (None, Some(at)) => {
                let opening = at + "summary: \"".len();
                let closing = opening + text[opening..].find('"').expect("a summary is quoted");
                lengthened = Some(rule_id_of(&text[..opening]));
                format!("{}{}{}", &text[..opening], "a".repeat(SUMMARY_CHAR_CAP + 1), &text[closing..])
            }
            _ => text,
        };
        std::fs::write(fixture.root().join(name), rewritten).expect("the copy must be writable");
    }
    assert!(
        lengthened.is_some(),
        "no catalog file carried a summary to lengthen, so this gate exercised nothing"
    );

    match load_catalog_dir(fixture.root()) {
        Err(CatalogError::SummaryTooLong { chars, cap, .. }) => {
            assert_eq!(chars, SUMMARY_CHAR_CAP + 1);
            assert_eq!(cap, SUMMARY_CHAR_CAP);
        }
        Err(other) => panic!("the copy was refused for the wrong reason: {other}"),
        Ok(catalog) => panic!(
            "one summary of {} characters was accepted across {} rules, so an author can type sixty and every gate passes",
            SUMMARY_CHAR_CAP + 1,
            catalog.rules().len()
        ),
    }
}
