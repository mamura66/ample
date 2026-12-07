mod isolated_data_home;
mod support;

use ac_core::catalog::{load_catalog_dir, load_catalog_from_rules, Catalog, Disposition, Rule};
use serde::Deserialize;
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use support::workspace_root;

const EXPECT_FILE: &str = "expect.yaml";

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Expectation {
    #[serde(default)]
    matches: Vec<String>,
    #[serde(default)]
    does_not_match: Vec<Rejection>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Rejection {
    path: String,
    #[serde(default)]
    claimed_by: Option<String>,
}

struct FixtureCase {
    rule_id: String,
    fixture_name: String,
    directory: PathBuf,
    anchor: PathBuf,
    expectation: Expectation,
}

impl FixtureCase {
    fn resolve(&self, relative: &str) -> PathBuf {
        self.anchor.join(relative)
    }
}

fn catalog_dir() -> PathBuf {
    workspace_root().join("catalog")
}

fn fixtures_dir() -> PathBuf {
    catalog_dir().join("fixtures")
}

fn home() -> String {
    let value = std::env::var("HOME").expect("HOME must be set: a fixture root stands in for it");
    assert!(!value.is_empty(), "HOME must not be empty");
    value
}

fn real_catalog() -> Catalog {
    load_catalog_dir(&catalog_dir()).unwrap_or_else(|err| {
        panic!("no fixture can be judged until the real catalog loads: {err}")
    })
}

fn patterns_of(rule: &Rule) -> Vec<&String> {
    rule.paths
        .macos
        .iter()
        .chain(rule.paths.windows.iter())
        .chain(rule.paths.linux.iter())
        .collect()
}

fn anchor_of(rule: &Rule, home: &str) -> PathBuf {
    if patterns_of(rule).iter().any(|pattern| pattern.starts_with('/')) {
        PathBuf::from("/")
    } else {
        PathBuf::from(home)
    }
}

fn fixture_name_of(rule: &Rule) -> String {
    rule.test_fixture
        .as_ref()
        .unwrap_or_else(|| panic!("rule {} declares no test_fixture", rule.id))
        .trim_end_matches('/')
        .rsplit('/')
        .next()
        .expect("a declared test_fixture names a directory")
        .to_string()
}

fn tree_entries(root: &Path) -> Vec<String> {
    let mut collected = Vec::new();
    collect_entries(root, root, &mut collected);
    collected.sort();
    collected
}

fn collect_entries(root: &Path, directory: &Path, collected: &mut Vec<String>) {
    let listing = std::fs::read_dir(directory)
        .unwrap_or_else(|err| panic!("fixture directory {} is unreadable: {err}", directory.display()));
    for item in listing {
        let entry = item.unwrap_or_else(|err| panic!("fixture directory {} is unreadable: {err}", directory.display()));
        let path = entry.path();
        let relative = path
            .strip_prefix(root)
            .expect("a walked path stays under the fixture root")
            .to_string_lossy()
            .into_owned();
        if relative == EXPECT_FILE {
            continue;
        }
        let kind = entry
            .file_type()
            .unwrap_or_else(|err| panic!("cannot type {}: {err}", path.display()));
        collected.push(relative);
        if kind.is_dir() {
            collect_entries(root, &path, collected);
        }
    }
}

fn load_cases(catalog: &Catalog) -> (Vec<FixtureCase>, Vec<String>) {
    let home = home();
    let mut cases = Vec::new();
    let mut undeclared = Vec::new();

    for rule in catalog.rules() {
        let fixture_name = fixture_name_of(rule);
        let directory = fixtures_dir().join(&fixture_name);
        let expect_path = directory.join(EXPECT_FILE);
        let text = match std::fs::read_to_string(&expect_path) {
            Ok(text) => text,
            Err(err) => {
                undeclared.push(format!("{}: {} ({err})", rule.id, expect_path.display()));
                continue;
            }
        };
        let expectation: Expectation = serde_yaml::from_str(&text)
            .unwrap_or_else(|err| panic!("{} is not a valid declaration: {err}", expect_path.display()));
        cases.push(FixtureCase {
            rule_id: rule.id.clone(),
            fixture_name,
            directory,
            anchor: anchor_of(rule, &home),
            expectation,
        });
    }

    cases.sort_by(|left, right| left.rule_id.cmp(&right.rule_id));
    undeclared.sort();
    (cases, undeclared)
}

fn claimant<'catalog>(catalog: &'catalog Catalog, path: &Path) -> Option<&'catalog str> {
    catalog.match_path(path).map(|rule| rule.id.as_str())
}

#[test]
fn every_declared_matches_path_is_claimed_by_its_own_rule() {
    let catalog = real_catalog();
    let (cases, _) = load_cases(&catalog);

    let mut asserted = 0usize;
    let mut wrong = Vec::new();
    for case in &cases {
        for relative in &case.expectation.matches {
            let path = case.resolve(relative);
            asserted += 1;
            match claimant(&catalog, &path) {
                Some(id) if id == case.rule_id => {}
                Some(id) => wrong.push(format!(
                    "{} declares {relative} as a match but {} claims {}",
                    case.rule_id,
                    id,
                    path.display()
                )),
                None => wrong.push(format!(
                    "{} declares {relative} as a match but no rule claims {}",
                    case.rule_id,
                    path.display()
                )),
            }
        }
    }

    assert!(asserted > 0, "no matches path was asserted, so this test would pass vacuously");
    assert!(
        wrong.is_empty(),
        "{} of {asserted} declared matches paths are not claimed by their own rule: {wrong:#?}",
        wrong.len()
    );
}

#[test]
fn no_declared_does_not_match_path_is_claimed_by_its_own_rule() {
    let catalog = real_catalog();
    let (cases, _) = load_cases(&catalog);

    let mut asserted = 0usize;
    let mut wrong = Vec::new();
    for case in &cases {
        for rejection in &case.expectation.does_not_match {
            let path = case.resolve(&rejection.path);
            asserted += 1;
            if claimant(&catalog, &path) == Some(case.rule_id.as_str()) {
                wrong.push(format!(
                    "{} declares {} as no match yet claims {}",
                    case.rule_id,
                    rejection.path,
                    path.display()
                ));
            }
        }
    }

    assert!(
        asserted > 0,
        "no does_not_match path was asserted, so this test would pass vacuously"
    );
    assert!(
        wrong.is_empty(),
        "{} of {asserted} declared does_not_match paths are claimed by their own rule: {wrong:#?}",
        wrong.len()
    );
}

#[test]
fn every_claimed_by_declaration_names_the_rule_that_claims_the_path() {
    let catalog = real_catalog();
    let (cases, _) = load_cases(&catalog);
    let known: BTreeSet<&str> = catalog.rules().iter().map(|rule| rule.id.as_str()).collect();

    let mut asserted = 0usize;
    let mut protective = 0usize;
    let mut wrong = Vec::new();
    for case in &cases {
        for rejection in &case.expectation.does_not_match {
            let expected = match &rejection.claimed_by {
                Some(expected) => expected,
                None => continue,
            };
            let path = case.resolve(&rejection.path);
            asserted += 1;
            if !known.contains(expected.as_str()) {
                wrong.push(format!(
                    "{} names claimed_by {expected} for {}, which is not a rule in the catalog",
                    case.rule_id, rejection.path
                ));
                continue;
            }
            if catalog
                .rules()
                .iter()
                .any(|rule| rule.id == *expected && rule.disposition == Disposition::Never)
            {
                protective += 1;
            }
            match claimant(&catalog, &path) {
                Some(id) if id == expected => {}
                Some(id) => wrong.push(format!(
                    "{} expects {expected} to claim {} but {id} does",
                    case.rule_id,
                    path.display()
                )),
                None => wrong.push(format!(
                    "{} expects {expected} to claim {} but no rule does",
                    case.rule_id,
                    path.display()
                )),
            }
        }
    }

    assert!(
        asserted > 0,
        "no claimed_by declaration was asserted, so this test would pass vacuously"
    );
    assert!(
        protective > 0,
        "no claimed_by declaration names a never rule, so the shadowing case with real safety value is untested"
    );
    assert!(
        wrong.is_empty(),
        "{} of {asserted} claimed_by declarations name the wrong rule: {wrong:#?}",
        wrong.len()
    );
}

#[test]
fn every_entry_in_every_fixture_tree_is_declared_in_exactly_one_list() {
    let catalog = real_catalog();
    let (cases, _) = load_cases(&catalog);

    let mut declared_total = 0usize;
    let mut faults = Vec::new();
    for case in &cases {
        let on_disk: BTreeSet<String> = tree_entries(&case.directory).into_iter().collect();
        let mut seen: BTreeSet<String> = BTreeSet::new();

        for relative in case
            .expectation
            .matches
            .iter()
            .chain(case.expectation.does_not_match.iter().map(|rejection| &rejection.path))
        {
            declared_total += 1;
            if !seen.insert(relative.clone()) {
                faults.push(format!("{} declares {relative} more than once", case.rule_id));
            }
            if !on_disk.contains(relative) {
                faults.push(format!(
                    "{} declares {relative} which is not present in {}",
                    case.rule_id, case.fixture_name
                ));
            }
        }

        for relative in &on_disk {
            if !seen.contains(relative) {
                faults.push(format!(
                    "{} leaves {relative} in {} declared in neither list",
                    case.rule_id, case.fixture_name
                ));
            }
        }
    }

    assert!(
        declared_total > 0,
        "no path was declared at all, so this test would pass vacuously"
    );
    assert!(
        faults.is_empty(),
        "{} declaration faults across {} fixtures: {faults:#?}",
        faults.len(),
        cases.len()
    );
}

#[test]
fn no_path_inside_a_never_subtree_is_claimed_by_a_rule_that_deletes() {
    let catalog = real_catalog();
    let (cases, _) = load_cases(&catalog);

    let never_rules: Vec<Rule> = catalog
        .rules()
        .iter()
        .filter(|rule| rule.disposition == Disposition::Never)
        .cloned()
        .collect();
    assert!(
        !never_rules.is_empty(),
        "the catalog declares no never rule, so this test would pass vacuously"
    );
    let protected = load_catalog_from_rules(never_rules)
        .unwrap_or_else(|err| panic!("the never rules alone must load: {err}"));

    let mut inside = 0usize;
    let mut exposed = Vec::new();
    for case in &cases {
        for relative in tree_entries(&case.directory) {
            let path = case.resolve(&relative);
            let guard = match protected.match_path(&path) {
                Some(guard) => guard,
                None => continue,
            };
            inside += 1;
            match catalog.match_path(&path) {
                Some(winner) if winner.disposition == Disposition::Never => {}
                Some(winner) => exposed.push(format!(
                    "{} is inside the never subtree of {} but the whole catalog gives it to {} ({:?})",
                    path.display(),
                    guard.id,
                    winner.id,
                    winner.disposition
                )),
                None => exposed.push(format!(
                    "{} is inside the never subtree of {} but the whole catalog claims nothing",
                    path.display(),
                    guard.id
                )),
            }
        }
    }

    assert!(
        inside > 0,
        "no fixture path lies inside a never subtree, so this test would pass vacuously"
    );
    assert!(
        exposed.is_empty(),
        "{} of {inside} protected fixture paths are claimed by a rule that deletes: {exposed:#?}",
        exposed.len()
    );
}

#[test]
fn every_loaded_rule_is_exercised_by_a_fixture_declaration() {
    let catalog = real_catalog();
    let (cases, undeclared) = load_cases(&catalog);
    let loaded = catalog.rules().len();

    assert!(
        undeclared.is_empty(),
        "{} of {loaded} loaded rules carry no {EXPECT_FILE}, so their fixture tree is never opened: {undeclared:#?}",
        undeclared.len()
    );

    let total_matches: usize = cases.iter().map(|case| case.expectation.matches.len()).sum();
    assert!(
        total_matches > 0,
        "the fixtures declare no matches path at all, so the matcher could be dead and every other assertion would still pass"
    );

    let unexercised: Vec<&str> = cases
        .iter()
        .filter(|case| case.expectation.matches.is_empty())
        .map(|case| case.rule_id.as_str())
        .collect();
    assert!(
        unexercised.is_empty(),
        "{} of {loaded} loaded rules declare no matches path and are therefore never exercised: {unexercised:#?}",
        unexercised.len()
    );

    let exercised = cases.iter().filter(|case| !case.expectation.matches.is_empty()).count();
    assert_eq!(
        exercised, loaded,
        "{exercised} rules exercised against {loaded} loaded, and every rule has a fixture so the counts must be equal"
    );
}
