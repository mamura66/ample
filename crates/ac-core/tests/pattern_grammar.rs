mod isolated_data_home;
mod support;

use ac_core::catalog::{
    load_catalog_dir, load_catalog_from_rules, load_verified_catalog, parse_rule, Catalog,
    CatalogError, CatalogSignatureVerifier, Disposition, Rule,
};
use std::path::Path;
use support::Fixture;

fn rule_yaml(id: &str, disposition: &str, macos_patterns: &[&str]) -> String {
    let paths = macos_patterns
        .iter()
        .map(|pattern| format!("    - \"{pattern}\"\n"))
        .collect::<String>();
    format!(
        "id: {id}\n\
         version: 1\n\
         tier: developer\n\
         category: fixture\n\
         disposition: {disposition}\n\
         name: \"{id}\"\n\
         paths:\n\
         \x20 macos:\n{paths}\
         \x20 windows: []\n\
         \x20 linux: []\n\
         explain:\n\
         \x20 what: \"fixture rule\"\n\
         \x20 regenerates: true\n\
         \x20 consequence: \"nothing\"\n\
         test_fixture: fixtures/{id}/\n"
    )
}

fn rule(id: &str, disposition: &str, macos_patterns: &[&str]) -> Rule {
    parse_rule(&rule_yaml(id, disposition, macos_patterns))
        .unwrap_or_else(|err| panic!("fixture rule {id} should parse: {err}"))
}

fn catalog_of(id: &str, patterns: &[&str]) -> Catalog {
    load_catalog_from_rules(vec![rule(id, "safe", patterns)])
        .unwrap_or_else(|err| panic!("catalog for {id} should load: {err}"))
}

fn matches(catalog: &Catalog, path: &str) -> Option<String> {
    catalog
        .match_path(Path::new(path))
        .map(|matched| matched.id.clone())
}

fn assert_hits(catalog: &Catalog, id: &str, hits: &[&str], misses: &[&str]) {
    let mut wrong = Vec::new();
    for path in hits {
        if matches(catalog, path).as_deref() != Some(id) {
            wrong.push(format!("{path} should match {id}, matched {:?}", matches(catalog, path)));
        }
    }
    for path in misses {
        if matches(catalog, path).is_some() {
            wrong.push(format!(
                "{path} should match nothing, matched {:?}",
                matches(catalog, path)
            ));
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

fn as_sequence(rules: &[String]) -> String {
    rules
        .iter()
        .map(|yaml| {
            let indented: String = yaml
                .lines()
                .map(|line| format!("  {line}\n"))
                .collect();
            format!("- {}", &indented[2..])
        })
        .collect()
}

struct AcceptingVerifier;

impl CatalogSignatureVerifier for AcceptingVerifier {
    fn verify(&self, _payload: &[u8], _signature: &[u8]) -> Result<(), CatalogError> {
        Ok(())
    }
}

#[test]
fn schema_rule_7_a_star_inside_a_filename_matches_that_extension_only() {
    let catalog = catalog_of("fixture.dmg", &["/opt/acfixture/downloads/*.dmg"]);
    assert_hits(
        &catalog,
        "fixture.dmg",
        &[
            "/opt/acfixture/downloads/installer.dmg",
            "/opt/acfixture/downloads/Some App 2.1.dmg",
        ],
        &[
            "/opt/acfixture/downloads/notes.txt",
            "/opt/acfixture/downloads/installer.dmg.part",
        ],
    );
}

#[test]
fn schema_rule_7_a_star_inside_a_filename_never_crosses_a_path_component_boundary() {
    let catalog = catalog_of("fixture.dmg", &["/opt/acfixture/downloads/*.dmg"]);
    assert_hits(
        &catalog,
        "fixture.dmg",
        &["/opt/acfixture/downloads/installer.dmg"],
        &[
            "/opt/acfixture/downloads/nested/installer.dmg",
            "/opt/acfixture/downloads/a/b/installer.dmg",
        ],
    );
}

#[test]
fn schema_rule_7_a_star_matches_a_partial_filename_segment_with_a_literal_prefix_and_suffix() {
    let catalog = catalog_of("fixture.shot", &["/opt/acfixture/desktop/Screenshot *.png"]);
    assert_hits(
        &catalog,
        "fixture.shot",
        &[
            "/opt/acfixture/desktop/Screenshot 2026-08-31 at 10.14.02.png",
            "/opt/acfixture/desktop/Screenshot 1.png",
        ],
        &[
            "/opt/acfixture/desktop/Photo.png",
            "/opt/acfixture/desktop/Screenshot.jpg",
            "/opt/acfixture/desktop/Screen Recording 1.mov",
        ],
    );
}

#[test]
fn schema_rule_7_a_mid_path_glob_matches_one_intermediate_component() {
    let catalog = catalog_of(
        "fixture.firefox",
        &["/opt/acfixture/Profiles/*/cache2/*"],
    );
    assert_hits(
        &catalog,
        "fixture.firefox",
        &[
            "/opt/acfixture/Profiles/abc123.default/cache2/entry-0001",
            "/opt/acfixture/Profiles/other/cache2/entry-0002",
        ],
        &[
            "/opt/acfixture/Profiles/abc123.default/other/entry-0001",
            "/opt/acfixture/Profiles/cache2/entry-0001",
        ],
    );
}

#[test]
fn schema_rule_7_a_leading_double_star_matches_the_named_directory_at_any_depth() {
    let catalog = catalog_of("fixture.nodemodules", &["**/node_modules"]);
    assert_hits(
        &catalog,
        "fixture.nodemodules",
        &[
            "/opt/acfixture/project/node_modules",
            "/opt/acfixture/a/b/c/d/e/node_modules",
        ],
        &[
            "/opt/acfixture/project/src",
            "/opt/acfixture/project/node_modules_old",
        ],
    );
}

#[test]
fn schema_rule_7_a_double_star_matches_any_number_of_intermediate_components() {
    let catalog = catalog_of("fixture.deep", &["/opt/acfixture/a/**/target"]);
    assert_hits(
        &catalog,
        "fixture.deep",
        &[
            "/opt/acfixture/a/b/target",
            "/opt/acfixture/a/b/c/d/e/target",
        ],
        &["/opt/acfixture/a/b/other", "/opt/acfixture/z/b/target"],
    );
}

#[test]
fn schema_rule_7_a_trailing_slash_star_and_slash_double_star_still_load_and_match() {
    let single = catalog_of("fixture.single", &["/opt/acfixture/caches/*"]);
    assert_hits(
        &single,
        "fixture.single",
        &["/opt/acfixture/caches/blob.bin"],
        &[],
    );

    let recursive = catalog_of("fixture.recursive", &["/opt/acfixture/derived/**"]);
    assert_hits(
        &recursive,
        "fixture.recursive",
        &[
            "/opt/acfixture/derived/blob.bin",
            "/opt/acfixture/derived/a/b/c/blob.bin",
        ],
        &[],
    );
}

#[test]
fn schema_rule_7_the_exclude_pattern_from_the_specs_own_worked_example_parses() {
    for pattern in ["**/*.xcuserstate", "**/DiagnosticReports/**"] {
        let yaml = rule_yaml("fixture.excluder", "safe", &["/opt/acfixture/derived/**"])
            .replace(
                "test_fixture:",
                &format!("exclude:\n  - \"{pattern}\"\ntest_fixture:"),
            );
        parse_rule(&yaml)
            .unwrap_or_else(|err| panic!("exclude pattern {pattern} should parse: {err}"));
    }
}

#[test]
fn schema_rule_7_a_leading_double_star_rule_is_still_overridden_by_a_never_subtree() {
    let catalog = load_catalog_from_rules(vec![
        rule("fixture.nodemodules", "safe", &["**/node_modules"]),
        rule("fixture.protected", "never", &["/opt/acfixture/documents"]),
    ])
    .expect("catalog should load");

    let inside = catalog
        .match_path(Path::new(
            "/opt/acfixture/documents/project/node_modules",
        ))
        .expect("path should match");
    assert_eq!(
        inside.disposition,
        Disposition::Never,
        "an unbounded ** rule reached inside a never subtree and resolved to {}",
        inside.id
    );

    let outside = catalog
        .match_path(Path::new("/opt/acfixture/work/project/node_modules"))
        .expect("path should match");
    assert_eq!(outside.id, "fixture.nodemodules");
}

#[test]
fn schema_rule_7_a_glob_pattern_still_cannot_resolve_to_a_home_or_volume_root() {
    let home = std::env::var("HOME").expect("HOME must be set");
    let dangerous = [
        "**".to_string(),
        "**/*".to_string(),
        "/*/*".to_string(),
        "/Users/*".to_string(),
        "/Users/*/**".to_string(),
        "/Volumes/*".to_string(),
        "/Volumes/*/**".to_string(),
        format!("{home}/*"),
    ];
    let mut accepted = Vec::new();
    for pattern in &dangerous {
        match parse_rule(&rule_yaml("fixture.danger", "safe", &[pattern])) {
            Err(CatalogError::DangerousPattern { .. }) => {}
            Err(other) => accepted.push(format!("{pattern} => wrong error {other}")),
            Ok(_) => accepted.push(format!("{pattern} => loaded")),
        }
    }
    assert!(
        accepted.is_empty(),
        "a glob must not become a way past the dangerous-prefix check: {accepted:?}"
    );
}

#[test]
fn schema_rule_8_a_bad_pattern_fails_the_whole_catalog_when_loaded_from_the_repo_directory() {
    let fixture = Fixture::new("rule8-ci");
    let dir = fixture.dir("catalog");
    std::fs::write(
        dir.join("good.yaml"),
        as_sequence(&[rule_yaml(
            "fixture.good",
            "safe",
            &["/opt/acfixture/good/**"],
        )]),
    )
    .unwrap();
    std::fs::write(
        dir.join("bad.yaml"),
        as_sequence(&[rule_yaml("fixture.bad", "safe", &["/opt/acfixture/bad/{[**"])]),
    )
    .unwrap();

    match load_catalog_dir(&dir) {
        Err(err) => {
            let text = err.to_string();
            assert!(
                text.contains("fixture.bad"),
                "the CI-strict failure must name the offending rule, got: {text}"
            );
        }
        Ok(catalog) => panic!(
            "a malformed pattern loaded from the repo directory instead of failing CI; {} rules loaded",
            catalog.rules().len()
        ),
    }
}

#[test]
fn schema_rule_8_a_bad_pattern_fails_only_its_own_rule_when_loaded_from_a_signed_bundle_at_runtime() {
    let payload = as_sequence(&[
        rule_yaml("fixture.good", "safe", &["/opt/acfixture/good/**"]),
        rule_yaml("fixture.bad", "safe", &["/opt/acfixture/bad/{[**"]),
    ]);

    let catalog = load_verified_catalog(payload.as_bytes(), b"signature", &AcceptingVerifier)
        .unwrap_or_else(|err| {
            panic!("one bad pattern left the user with no catalog at all at runtime: {err}")
        });

    assert_eq!(
        matches(&catalog, "/opt/acfixture/good/blob.bin").as_deref(),
        Some("fixture.good"),
        "the sound rules must still be in force after a bad rule is skipped"
    );
    assert!(
        catalog.rules().iter().all(|rule| rule.id != "fixture.bad"),
        "the malformed rule must not be in force"
    );
}

#[test]
fn schema_rule_8_a_rule_skipped_at_runtime_is_reported_with_its_id_and_reason_never_silently() {
    let payload = as_sequence(&[
        rule_yaml("fixture.good", "safe", &["/opt/acfixture/good/**"]),
        rule_yaml("fixture.bad", "safe", &["/opt/acfixture/bad/{[**"]),
    ]);

    let catalog = load_verified_catalog(payload.as_bytes(), b"signature", &AcceptingVerifier)
        .expect("the sound rule must still load");

    let skipped = catalog.skipped();
    assert_eq!(
        skipped.len(),
        1,
        "exactly one rule was malformed, got {:?}",
        skipped
            .iter()
            .map(|entry| entry.rule_id.clone())
            .collect::<Vec<String>>()
    );
    assert_eq!(
        skipped[0].rule_id, "fixture.bad",
        "the skip report must name the skipped rule"
    );
    assert!(
        skipped[0].reason.contains("/opt/acfixture/bad/{[**"),
        "the skip reason must name the offending pattern so a human can fix it, got: {}",
        skipped[0].reason
    );
}

#[test]
fn schema_rule_8_a_catalog_with_no_bad_pattern_reports_nothing_as_skipped() {
    let payload = as_sequence(&[rule_yaml(
        "fixture.good",
        "safe",
        &["/opt/acfixture/good/**"],
    )]);

    let catalog = load_verified_catalog(payload.as_bytes(), b"signature", &AcceptingVerifier)
        .expect("a sound catalog must load");
    assert!(
        catalog.skipped().is_empty(),
        "a sound catalog must not report phantom skips: {:?}",
        catalog.skipped()
    );
}

#[test]
fn specificity_a_filename_glob_with_a_literal_beats_a_bare_star_in_the_same_component() {
    let catalog = load_catalog_from_rules(vec![
        rule("fixture.catch-all", "ask", &["/opt/acfixture/downloads/*"]),
        rule("fixture.dmg", "safe", &["/opt/acfixture/downloads/*.dmg"]),
    ])
    .expect("catalog should load");

    assert_eq!(
        matches(&catalog, "/opt/acfixture/downloads/SomeApp 2.1.dmg").as_deref(),
        Some("fixture.dmg"),
        "*.dmg must beat * for a dmg"
    );
    assert_eq!(
        matches(&catalog, "/opt/acfixture/downloads/notes.txt").as_deref(),
        Some("fixture.catch-all"),
        "a file *.dmg does not claim must fall through to *"
    );
}

#[test]
fn specificity_the_within_component_ladder_runs_literal_then_partial_glob_then_bare_star() {
    let catalog = load_catalog_from_rules(vec![
        rule("fixture.star", "ask", &["/opt/acfixture/downloads/*"]),
        rule("fixture.partial", "ask", &["/opt/acfixture/downloads/*.dmg"]),
        rule(
            "fixture.literal",
            "ask",
            &["/opt/acfixture/downloads/exact.dmg"],
        ),
    ])
    .expect("catalog should load");

    assert_eq!(
        matches(&catalog, "/opt/acfixture/downloads/exact.dmg").as_deref(),
        Some("fixture.literal"),
        "a literal filename is the most specific"
    );
    assert_eq!(
        matches(&catalog, "/opt/acfixture/downloads/other.dmg").as_deref(),
        Some("fixture.partial"),
        "a partial glob beats a bare star"
    );
    assert_eq!(
        matches(&catalog, "/opt/acfixture/downloads/notes.txt").as_deref(),
        Some("fixture.star"),
        "a bare star claims what no more specific rule claims"
    );
}

#[test]
fn a_trailing_slash_star_matches_a_direct_child_only_and_a_trailing_slash_double_star_is_recursive() {
    let single = catalog_of("fixture.single", &["/opt/acfixture/downloads/*"]);
    assert_eq!(
        matches(&single, "/opt/acfixture/downloads/notes.txt").as_deref(),
        Some("fixture.single"),
        "a trailing /* must match a direct child"
    );
    assert_eq!(
        matches(&single, "/opt/acfixture/downloads/nested/notes.txt"),
        None,
        "a trailing /* must not reach a nested grandchild"
    );
    assert_eq!(
        matches(&single, "/opt/acfixture/downloads/a/b/c/notes.txt"),
        None,
        "a trailing /* must not reach any depth"
    );

    let recursive = catalog_of("fixture.recursive", &["/opt/acfixture/derived/**"]);
    assert_eq!(
        matches(&recursive, "/opt/acfixture/derived/notes.txt").as_deref(),
        Some("fixture.recursive"),
        "a trailing /** must match a direct child"
    );
    assert_eq!(
        matches(&recursive, "/opt/acfixture/derived/a/b/c/notes.txt").as_deref(),
        Some("fixture.recursive"),
        "a trailing /** must reach any depth"
    );
}

#[test]
fn a_bare_star_and_a_double_star_at_one_anchor_refuse_to_load_naming_both_rules() {
    for reversed in [false, true] {
        let mut rules = vec![
            rule("fixture.star", "ask", &["/opt/acfixture/scratch/*"]),
            rule("fixture.double", "safe", &["/opt/acfixture/scratch/**"]),
        ];
        if reversed {
            rules.reverse();
        }
        match load_catalog_from_rules(rules) {
            Err(CatalogError::AmbiguousPrecedence { prefix, rule_ids }) => {
                assert!(
                    rule_ids.contains(&"fixture.star".to_string())
                        && rule_ids.contains(&"fixture.double".to_string()),
                    "both conflicting rules must be named, got {rule_ids:?} reversed={reversed}"
                );
                assert!(
                    prefix.contains("acfixture/scratch"),
                    "the contested anchor must be named, got {prefix}"
                );
            }
            Err(other) => panic!("expected AmbiguousPrecedence, got {other} reversed={reversed}"),
            Ok(catalog) => panic!(
                "two rules disagreeing on scope at one anchor loaded and silently resolved to {:?} reversed={reversed}",
                matches(&catalog, "/opt/acfixture/scratch/notes.txt")
            ),
        }
    }
}

#[test]
fn a_partial_filename_glob_against_a_bare_star_is_not_caught_by_the_scope_conflict_check() {
    let catalog = load_catalog_from_rules(vec![
        rule("fixture.star", "ask", &["/opt/acfixture/downloads/*"]),
        rule("fixture.dmg", "safe", &["/opt/acfixture/downloads/*.dmg"]),
    ])
    .unwrap_or_else(|err| {
        panic!("*.dmg against * is a rank difference, not a scope conflict, but it was refused: {err}")
    });

    assert_eq!(
        matches(&catalog, "/opt/acfixture/downloads/SomeApp.dmg").as_deref(),
        Some("fixture.dmg"),
        "the rank resolver must still prefer *.dmg"
    );
    assert_eq!(
        matches(&catalog, "/opt/acfixture/downloads/notes.txt").as_deref(),
        Some("fixture.star"),
        "a file *.dmg does not claim must still fall through to *"
    );
}

#[test]
fn a_partial_filename_glob_against_a_double_star_is_not_caught_by_the_scope_conflict_check() {
    let catalog = load_catalog_from_rules(vec![
        rule("fixture.double", "ask", &["/opt/acfixture/downloads/**"]),
        rule("fixture.dmg", "safe", &["/opt/acfixture/downloads/*.dmg"]),
    ])
    .unwrap_or_else(|err| {
        panic!("*.dmg against ** is a rank difference, not a scope conflict, but it was refused: {err}")
    });

    assert_eq!(
        matches(&catalog, "/opt/acfixture/downloads/SomeApp.dmg").as_deref(),
        Some("fixture.dmg")
    );
    assert_eq!(
        matches(&catalog, "/opt/acfixture/downloads/nested/deep/blob.bin").as_deref(),
        Some("fixture.double"),
        "only the double star reaches below one component"
    );
}

#[test]
fn a_never_rule_at_either_wildcard_resolves_the_scope_conflict_instead_of_refusing_the_load() {
    let never_on_star = load_catalog_from_rules(vec![
        rule("fixture.never-star", "never", &["/opt/acfixture/scratch/*"]),
        rule("fixture.safe-double", "safe", &["/opt/acfixture/scratch/**"]),
    ])
    .unwrap_or_else(|err| panic!("a never rule must resolve the scope conflict, not refuse: {err}"));

    let winner = never_on_star
        .match_path(Path::new("/opt/acfixture/scratch/notes.txt"))
        .expect("a direct child must match");
    assert_eq!(
        winner.disposition,
        Disposition::Never,
        "never must win the scope conflict, got {}",
        winner.id
    );

    let never_on_double = load_catalog_from_rules(vec![
        rule("fixture.safe-star", "safe", &["/opt/acfixture/scratch/*"]),
        rule("fixture.never-double", "never", &["/opt/acfixture/scratch/**"]),
    ])
    .unwrap_or_else(|err| panic!("a never rule must resolve the scope conflict, not refuse: {err}"));

    for path in [
        "/opt/acfixture/scratch/notes.txt",
        "/opt/acfixture/scratch/a/b/notes.txt",
    ] {
        let winner = never_on_double
            .match_path(Path::new(path))
            .unwrap_or_else(|| panic!("{path} must match"));
        assert_eq!(
            winner.disposition,
            Disposition::Never,
            "{path} resolved to {} instead of the never rule",
            winner.id
        );
    }
}

#[test]
fn specificity_never_still_wins_against_a_more_specific_sibling_in_the_same_component() {
    let catalog = load_catalog_from_rules(vec![
        rule("fixture.never-star", "never", &["/opt/acfixture/downloads/*"]),
        rule("fixture.safe-dmg", "safe", &["/opt/acfixture/downloads/*.dmg"]),
    ])
    .expect("catalog should load");

    let winner = catalog
        .match_path(Path::new("/opt/acfixture/downloads/SomeApp.dmg"))
        .expect("path should match");
    assert_eq!(
        winner.disposition,
        Disposition::Never,
        "a less specific never must still beat a more specific sibling, got {}",
        winner.id
    );
    assert_eq!(winner.id, "fixture.never-star");
}

#[test]
fn accepted_debt_two_overlapping_globs_that_are_structurally_distinct_are_resolved_by_insertion_order()
{
    let build = |reversed: bool| {
        let mut rules = vec![
            rule("fixture.targz", "ask", &["/opt/acfixture/downloads/*.tar.gz"]),
            rule("fixture.gz", "safe", &["/opt/acfixture/downloads/*.gz"]),
        ];
        if reversed {
            rules.reverse();
        }
        load_catalog_from_rules(rules).expect("both patterns are structurally distinct so both load")
    };

    let forward = build(false);
    let reversed = build(true);
    let path = "/opt/acfixture/downloads/archive.tar.gz";

    assert_eq!(matches(&forward, path).as_deref(), Some("fixture.targz"));
    assert_eq!(matches(&reversed, path).as_deref(), Some("fixture.gz"));
}

