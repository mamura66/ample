use serde::de::{Error as DeError, MapAccess, Visitor};
use serde::{Deserialize, Deserializer};
use std::collections::HashMap;
use std::fmt;
use std::path::{Component, Path, PathBuf};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Tier {
    Everyday,
    Developer,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Disposition {
    Safe,
    Ask,
    Never,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ActionableDisposition {
    Safe,
    Ask,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CategoryDisposition {
    Derived(ActionableDisposition),
    NoActionableRules,
}

fn actionable(disposition: Disposition) -> Option<ActionableDisposition> {
    match disposition {
        Disposition::Safe => Some(ActionableDisposition::Safe),
        Disposition::Ask => Some(ActionableDisposition::Ask),
        Disposition::Never => None,
    }
}

fn caution_rank(disposition: ActionableDisposition) -> u8 {
    match disposition {
        ActionableDisposition::Safe => 0,
        ActionableDisposition::Ask => 1,
    }
}

fn more_cautious(left: ActionableDisposition, right: ActionableDisposition) -> ActionableDisposition {
    if caution_rank(right) > caution_rank(left) {
        right
    } else {
        left
    }
}

#[derive(Debug, Clone, Deserialize)]
pub struct OwnerApp {
    pub name: String,
    #[serde(default)]
    pub bundle_id: Option<String>,
    #[serde(default)]
    pub min_version: Option<String>,
    #[serde(default)]
    pub max_version: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct Explain {
    pub what: String,
    pub regenerates: bool,
    #[serde(default)]
    pub regenerate_cost: Option<String>,
    pub consequence: String,
}

#[derive(Debug, Clone, Default, Deserialize)]
pub struct PathsByPlatform {
    #[serde(default)]
    pub macos: Vec<String>,
    #[serde(default)]
    pub windows: Vec<String>,
    #[serde(default)]
    pub linux: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Precondition {
    OwnerAppNotRunning,
    PathNotSymlink,
    MinAgeDays(u64),
}

const OWNER_APP_NOT_RUNNING: &str = "owner_app_not_running";
const PATH_NOT_SYMLINK: &str = "path_not_symlink";
const MIN_AGE_DAYS: &str = "min_age_days";
const PRECONDITION_NAMES: &[&str] = &[OWNER_APP_NOT_RUNNING, PATH_NOT_SYMLINK, MIN_AGE_DAYS];
const BARE_PRECONDITION_NAMES: &[&str] = &[OWNER_APP_NOT_RUNNING, PATH_NOT_SYMLINK];

struct PreconditionVisitor;

impl<'de> Visitor<'de> for PreconditionVisitor {
    type Value = Precondition;

    fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "one of {BARE_PRECONDITION_NAMES:?}, or {MIN_AGE_DAYS} with a whole number of days")
    }

    fn visit_str<E: DeError>(self, value: &str) -> Result<Self::Value, E> {
        match value {
            OWNER_APP_NOT_RUNNING => Ok(Precondition::OwnerAppNotRunning),
            PATH_NOT_SYMLINK => Ok(Precondition::PathNotSymlink),
            other => Err(E::unknown_variant(other, BARE_PRECONDITION_NAMES)),
        }
    }

    fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Self::Value, A::Error> {
        let key: String = match map.next_key()? {
            Some(key) => key,
            None => return Err(A::Error::invalid_length(0, &self)),
        };
        if key != MIN_AGE_DAYS {
            return Err(A::Error::unknown_variant(&key, PRECONDITION_NAMES));
        }
        let days: u64 = map.next_value()?;
        if map.next_key::<String>()?.is_some() {
            return Err(A::Error::invalid_length(2, &self));
        }
        Ok(Precondition::MinAgeDays(days))
    }
}

impl<'de> Deserialize<'de> for Precondition {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        deserializer.deserialize_any(PreconditionVisitor)
    }
}

pub const SUMMARY_CHAR_CAP: usize = 32;

#[derive(Debug, Clone, Deserialize)]
pub struct Rule {
    pub id: String,
    pub version: u32,
    pub tier: Tier,
    pub category: String,
    pub disposition: Disposition,
    #[serde(default)]
    pub summary: Option<String>,
    pub name: String,
    #[serde(default)]
    pub owner_app: Option<OwnerApp>,
    pub paths: PathsByPlatform,
    pub explain: Explain,
    #[serde(default)]
    pub native_command: Option<HashMap<String, String>>,
    #[serde(default)]
    pub preconditions: Vec<Precondition>,
    #[serde(default)]
    pub exclude: Vec<String>,
    #[serde(default)]
    pub test_fixture: Option<String>,
}

#[derive(Debug)]
pub enum CatalogError {
    Io(std::io::Error),
    Yaml(serde_yaml::Error),
    InvalidUtf8,
    DangerousPattern { rule_id: String, pattern: String },
    UnsupportedPattern { rule_id: String, pattern: String },
    ExcludeOnNeverRule { rule_id: String },
    ReservedRuleId { rule_id: String },
    SummaryTooLong { rule_id: String, chars: usize, cap: usize },
    AmbiguousPrecedence { prefix: String, rule_ids: Vec<String> },
    SignatureRejected,
    SignatureMissing,
    SignatureMalformed,
    CatalogPublicKeyUnset,
    CatalogPublicKeyMalformed,
    EmptyPayload,
}

impl fmt::Display for CatalogError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            CatalogError::Io(err) => write!(f, "catalog io error: {err}"),
            CatalogError::Yaml(err) => write!(f, "catalog yaml error: {err}"),
            CatalogError::InvalidUtf8 => write!(f, "catalog payload is not valid utf-8"),
            CatalogError::DangerousPattern { rule_id, pattern } => {
                write!(f, "rule {rule_id} has dangerous pattern {pattern}")
            }
            CatalogError::UnsupportedPattern { rule_id, pattern } => {
                write!(f, "rule {rule_id} has unsupported pattern {pattern}")
            }
            CatalogError::ExcludeOnNeverRule { rule_id } => write!(
                f,
                "rule {rule_id} is disposition never and carries exclude; never is recursive and absolute, and subtracting from it needs an override field with its own review gate"
            ),
            CatalogError::ReservedRuleId { rule_id } => {
                write!(f, "rule id {rule_id} is reserved for the engine and cannot be used by a catalog rule")
            }
            CatalogError::SummaryTooLong { rule_id, chars, cap } => write!(
                f,
                "rule {rule_id} has a {chars} character summary against a cap of {cap}; a row composes several and a long value clips rather than wraps, so the overflow is a defect in the field"
            ),
            CatalogError::AmbiguousPrecedence { prefix, rule_ids } => {
                write!(f, "rules {rule_ids:?} tie at prefix {prefix} with no never rule to break the tie")
            }
            CatalogError::SignatureRejected => write!(f, "catalog signature rejected"),
            CatalogError::SignatureMissing => write!(f, "catalog payload carries no signature"),
            CatalogError::SignatureMalformed => write!(f, "catalog signature is not 64 raw ed25519 bytes"),
            CatalogError::CatalogPublicKeyUnset => {
                write!(f, "no catalog public key is compiled in; run scripts/eddsa-keygen.sh and set CATALOG_PUBLIC_KEY_BASE64")
            }
            CatalogError::CatalogPublicKeyMalformed => {
                write!(f, "the compiled-in catalog public key is not 32 base64-encoded ed25519 bytes")
            }
            CatalogError::EmptyPayload => write!(f, "catalog payload has no rule files"),
        }
    }
}

impl std::error::Error for CatalogError {}

impl From<std::io::Error> for CatalogError {
    fn from(err: std::io::Error) -> Self {
        CatalogError::Io(err)
    }
}

impl From<serde_yaml::Error> for CatalogError {
    fn from(err: serde_yaml::Error) -> Self {
        CatalogError::Yaml(err)
    }
}

pub trait CatalogSignatureVerifier {
    fn verify(&self, payload: &[u8], signature: &[u8]) -> Result<(), CatalogError>;
}

fn home_dir() -> Option<String> {
    crate::data_home::user_home().map(|home| home.to_string_lossy().into_owned())
}

fn expand_home(raw: &str, home: Option<&str>) -> String {
    if raw == "~" {
        return home.unwrap_or(raw).to_string();
    }
    if let Some(rest) = raw.strip_prefix("~/") {
        if let Some(home) = home {
            return format!("{}/{}", home.trim_end_matches('/'), rest);
        }
    }
    raw.to_string()
}

fn platform_patterns(rule: &Rule) -> impl Iterator<Item = &str> {
    rule.paths
        .macos
        .iter()
        .chain(rule.paths.windows.iter())
        .chain(rule.paths.linux.iter())
        .map(String::as_str)
}

#[derive(Debug, Clone, PartialEq)]
enum GlobToken {
    Literal(String),
    Star,
}

#[derive(Debug, Clone, PartialEq)]
enum PatternComponent {
    Literal(String),
    Glob(Vec<GlobToken>),
    DoubleStar,
}

fn suffix_rank(suffix: &[PatternComponent]) -> u8 {
    match suffix.first() {
        None => 0,
        Some(PatternComponent::Literal(_)) => 1,
        Some(PatternComponent::Glob(tokens)) if tokens.iter().any(|token| matches!(token, GlobToken::Literal(_))) => 2,
        Some(PatternComponent::Glob(_)) => 3,
        Some(PatternComponent::DoubleStar) => 4,
    }
}

fn suffix_has_literal(suffix: &[PatternComponent]) -> bool {
    suffix.iter().any(|component| matches!(component, PatternComponent::Literal(_)))
}

fn classify_component(raw: &str) -> Result<PatternComponent, ()> {
    if raw == "**" {
        return Ok(PatternComponent::DoubleStar);
    }
    if raw.contains('?') || raw.contains('[') || raw.contains(']') {
        return Err(());
    }
    if raw.contains("**") {
        return Err(());
    }
    if !raw.contains('*') {
        return Ok(PatternComponent::Literal(raw.to_string()));
    }
    let mut tokens = Vec::new();
    let mut buf = String::new();
    for ch in raw.chars() {
        if ch == '*' {
            if !buf.is_empty() {
                tokens.push(GlobToken::Literal(std::mem::take(&mut buf)));
            }
            tokens.push(GlobToken::Star);
        } else {
            buf.push(ch);
        }
    }
    if !buf.is_empty() {
        tokens.push(GlobToken::Literal(buf));
    }
    Ok(PatternComponent::Glob(tokens))
}

fn match_tokens(tokens: &[GlobToken], text: &[u8]) -> bool {
    match tokens.split_first() {
        None => text.is_empty(),
        Some((GlobToken::Literal(lit), rest)) => {
            let lit_bytes = lit.as_bytes();
            text.len() >= lit_bytes.len() && &text[..lit_bytes.len()] == lit_bytes && match_tokens(rest, &text[lit_bytes.len()..])
        }
        Some((GlobToken::Star, rest)) => (0..=text.len()).any(|split| match_tokens(rest, &text[split..])),
    }
}

fn glob_component_matches(tokens: &[GlobToken], name: &str) -> bool {
    match_tokens(tokens, name.as_bytes())
}

fn components_match_suffix(pattern: &[PatternComponent], path: &[String]) -> bool {
    match pattern.split_first() {
        None => path.is_empty(),
        Some((PatternComponent::DoubleStar, rest)) => {
            if rest.is_empty() {
                true
            } else {
                (0..=path.len()).any(|skip| components_match_suffix(rest, &path[skip..]))
            }
        }
        Some((PatternComponent::Literal(lit), rest)) => {
            !path.is_empty() && &path[0] == lit && components_match_suffix(rest, &path[1..])
        }
        Some((PatternComponent::Glob(tokens), rest)) => {
            !path.is_empty() && glob_component_matches(tokens, &path[0]) && components_match_suffix(rest, &path[1..])
        }
    }
}

fn compile_full_pattern(rule_id: &str, raw: &str, home: Option<&str>) -> Result<Vec<PatternComponent>, CatalogError> {
    let expanded = expand_home(raw, home);
    let trimmed = expanded.trim_start_matches('/');
    let mut components = vec![PatternComponent::Literal("/".to_string())];
    for raw_component in trimmed.split('/').filter(|part| !part.is_empty()) {
        match classify_component(raw_component) {
            Ok(component) => components.push(component),
            Err(()) => {
                return Err(CatalogError::UnsupportedPattern {
                    rule_id: rule_id.to_string(),
                    pattern: raw.to_string(),
                })
            }
        }
    }
    Ok(components)
}

fn literal_component_strings(components: &[PatternComponent]) -> Vec<&str> {
    components
        .iter()
        .filter_map(|component| match component {
            PatternComponent::Literal(value) if value != "/" => Some(value.as_str()),
            _ => None,
        })
        .collect()
}

fn split_anchor(components: Vec<PatternComponent>) -> (Vec<String>, Vec<PatternComponent>) {
    let split_at = components
        .iter()
        .position(|component| !matches!(component, PatternComponent::Literal(_)))
        .unwrap_or(components.len());
    let mut iter = components.into_iter();
    let anchor: Vec<String> = (&mut iter)
        .take(split_at)
        .map(|component| match component {
            PatternComponent::Literal(value) => value,
            _ => unreachable!(),
        })
        .collect();
    let suffix: Vec<PatternComponent> = iter.collect();
    (anchor, suffix)
}

fn join_components(components: &[String]) -> String {
    if components.is_empty() {
        return String::new();
    }
    if components[0] == "/" {
        if components.len() == 1 {
            return "/".to_string();
        }
        return format!("/{}", components[1..].join("/"));
    }
    components.join("/")
}

fn is_dangerous_prefix(prefix: &str, home: Option<&str>) -> bool {
    let normalized = prefix.trim_end_matches('/');
    if normalized.is_empty() {
        return true;
    }
    if let Some(home) = home {
        if normalized == home.trim_end_matches('/') {
            return true;
        }
    }
    let components: Vec<&str> = normalized.split('/').filter(|part| !part.is_empty()).collect();
    if components.is_empty() {
        return true;
    }
    if components.len() <= 2 && matches!(components[0], "Users" | "Volumes") {
        return true;
    }
    false
}

fn force_recursive_if_never(disposition: Disposition, mut suffix: Vec<PatternComponent>) -> Vec<PatternComponent> {
    if disposition == Disposition::Never {
        let already_recursive = matches!(suffix.last(), Some(PatternComponent::DoubleStar));
        if !already_recursive {
            suffix.push(PatternComponent::DoubleStar);
        }
    }
    suffix
}

fn compile_pattern(
    rule_id: &str,
    raw: &str,
    disposition: Disposition,
    home: Option<&str>,
) -> Result<(Vec<String>, u8, Vec<PatternComponent>), CatalogError> {
    let full = compile_full_pattern(rule_id, raw, home)?;
    let literals = literal_component_strings(&full);

    if literals.is_empty() || literals.iter().all(|value| *value == "Users" || *value == "Volumes") {
        return Err(CatalogError::DangerousPattern {
            rule_id: rule_id.to_string(),
            pattern: raw.to_string(),
        });
    }

    let (anchor, suffix) = split_anchor(full);

    if anchor.len() > 1 && !suffix_has_literal(&suffix) && is_dangerous_prefix(&join_components(&anchor), home) {
        return Err(CatalogError::DangerousPattern {
            rule_id: rule_id.to_string(),
            pattern: raw.to_string(),
        });
    }

    let rank = suffix_rank(&suffix);
    let suffix = force_recursive_if_never(disposition, suffix);

    Ok((anchor, rank, suffix))
}

fn compile_excludes(rule: &Rule, home: Option<&str>) -> Result<Vec<Vec<PatternComponent>>, CatalogError> {
    let mut compiled = Vec::with_capacity(rule.exclude.len());
    for raw in &rule.exclude {
        if rule.disposition == Disposition::Never {
            return Err(CatalogError::ExcludeOnNeverRule { rule_id: rule.id.clone() });
        }
        compiled.push(compile_full_pattern(&rule.id, raw, home)?);
    }
    Ok(compiled)
}

fn validate_summary(rule: &Rule) -> Result<(), CatalogError> {
    let summary = match rule.summary.as_deref() {
        Some(summary) => summary,
        None => return Ok(()),
    };
    let chars = summary.chars().count();
    if chars > SUMMARY_CHAR_CAP {
        return Err(CatalogError::SummaryTooLong {
            rule_id: rule.id.clone(),
            chars,
            cap: SUMMARY_CHAR_CAP,
        });
    }
    Ok(())
}

fn refuse_reserved_id(rule: &Rule) -> Result<(), CatalogError> {
    if rule.id == "duplicate-copy"
        || rule.id == "picked-media"
        || rule.id == "picked-downloads"
        || rule.id == "picked-disk"
    {
        return Err(CatalogError::ReservedRuleId { rule_id: rule.id.clone() });
    }
    Ok(())
}

fn validate_rule(rule: &Rule, home: Option<&str>) -> Result<(), CatalogError> {
    refuse_reserved_id(rule)?;
    validate_summary(rule)?;
    for pattern in platform_patterns(rule) {
        compile_pattern(&rule.id, pattern, rule.disposition, home)?;
    }
    compile_excludes(rule, home)?;
    Ok(())
}

pub fn parse_rule(yaml: &str) -> Result<Rule, CatalogError> {
    let rule: Rule = serde_yaml::from_str(yaml)?;
    validate_rule(&rule, home_dir().as_deref())?;
    Ok(rule)
}

fn decode_rule_sequence(yaml: &[u8]) -> Result<Vec<Rule>, CatalogError> {
    let text = std::str::from_utf8(yaml).map_err(|_| CatalogError::InvalidUtf8)?;
    let rules: Vec<Rule> = serde_yaml::from_str(text)?;
    Ok(rules)
}

pub fn parse_rule_sequence(yaml: &[u8]) -> Result<Vec<Rule>, CatalogError> {
    let rules = decode_rule_sequence(yaml)?;
    let home = home_dir();
    for rule in &rules {
        validate_rule(rule, home.as_deref())?;
    }
    Ok(rules)
}

pub fn load_catalog_dir(dir: &Path) -> Result<Catalog, CatalogError> {
    load_catalog_dir_reading_dirs_with(dir, |path| {
        std::fs::read_dir(path).map(|listing| listing.map(|entry| entry.map(|entry| entry.path())))
    })
}

pub fn load_catalog_dir_reading_dirs_with<I>(
    dir: &Path,
    open: impl FnMut(&Path) -> std::io::Result<I>,
) -> Result<Catalog, CatalogError>
where
    I: IntoIterator<Item = std::io::Result<PathBuf>>,
{
    let listing = crate::walker::read_dir_retrying_io(dir, open)?;
    let mut paths: Vec<PathBuf> = crate::walker::dir_entries_retrying(listing)?
        .into_iter()
        .filter(|path| matches!(path.extension().and_then(|ext| ext.to_str()), Some("yaml") | Some("yml")))
        .collect();
    paths.sort();

    let mut rules = Vec::new();
    for path in paths {
        let text = std::fs::read_to_string(&path)?;
        rules.extend(parse_rule_sequence(text.as_bytes())?);
    }
    load_catalog_from_rules(rules)
}

#[derive(Debug, Clone)]
pub struct SkippedRule {
    pub rule_id: String,
    pub reason: String,
}

pub fn load_verified_catalog(
    payload: &[u8],
    signature: &[u8],
    verifier: &dyn CatalogSignatureVerifier,
) -> Result<Catalog, CatalogError> {
    verifier.verify(payload, signature)?;
    let all_rules = decode_rule_sequence(payload)?;
    let home = home_dir();

    let mut accepted = Vec::new();
    let mut skipped = Vec::new();
    for rule in all_rules {
        match validate_rule(&rule, home.as_deref()) {
            Ok(()) => accepted.push(rule),
            Err(err @ CatalogError::UnsupportedPattern { .. }) => {
                skipped.push(SkippedRule {
                    rule_id: rule.id.clone(),
                    reason: err.to_string(),
                });
            }
            Err(other) => return Err(other),
        }
    }

    build_catalog(accepted, skipped)
}

#[derive(Debug, Clone, Copy)]
struct RuleRef {
    rule_index: usize,
}

struct AnchoredRule {
    rank: u8,
    suffix: Vec<PatternComponent>,
    rule_ref: RuleRef,
}

#[derive(Default)]
struct TrieNode {
    children: HashMap<String, TrieNode>,
    rules: Vec<AnchoredRule>,
}

fn component_key(component: Component<'_>) -> Option<String> {
    match component {
        Component::RootDir => Some("/".to_string()),
        Component::Normal(part) => Some(part.to_string_lossy().into_owned()),
        _ => None,
    }
}

fn component_keys(path: &Path) -> Vec<String> {
    path.components().filter_map(component_key).collect()
}

fn insert_pattern(root: &mut TrieNode, anchor: &[String], rank: u8, suffix: Vec<PatternComponent>, rule_index: usize) {
    let mut node = root;
    for key in anchor {
        node = node.children.entry(key.clone()).or_default();
    }
    node.rules.push(AnchoredRule {
        rank,
        suffix,
        rule_ref: RuleRef { rule_index },
    });
}

fn is_bare_star_only(suffix: &[PatternComponent]) -> bool {
    matches!(suffix, [PatternComponent::Glob(tokens)] if tokens.len() == 1 && matches!(tokens[0], GlobToken::Star))
}

fn is_doublestar_only(suffix: &[PatternComponent]) -> bool {
    matches!(suffix, [PatternComponent::DoubleStar])
}

fn validate_trie(node: &TrieNode, rules: &[Rule], prefix: &str) -> Result<(), CatalogError> {
    for anchored in &node.rules {
        let identical: Vec<&AnchoredRule> = node.rules.iter().filter(|other| other.suffix == anchored.suffix).collect();
        if identical.len() > 1 {
            let has_never = identical.iter().any(|other| rules[other.rule_ref.rule_index].disposition == Disposition::Never);
            if !has_never {
                return Err(CatalogError::AmbiguousPrecedence {
                    prefix: prefix.to_string(),
                    rule_ids: identical.iter().map(|other| rules[other.rule_ref.rule_index].id.clone()).collect(),
                });
            }
        }
    }

    let bare_star_rules: Vec<&AnchoredRule> = node.rules.iter().filter(|anchored| is_bare_star_only(&anchored.suffix)).collect();
    let doublestar_rules: Vec<&AnchoredRule> = node.rules.iter().filter(|anchored| is_doublestar_only(&anchored.suffix)).collect();
    if !bare_star_rules.is_empty() && !doublestar_rules.is_empty() {
        let scope_conflict: Vec<&AnchoredRule> = bare_star_rules.into_iter().chain(doublestar_rules).collect();
        let has_never = scope_conflict
            .iter()
            .any(|anchored| rules[anchored.rule_ref.rule_index].disposition == Disposition::Never);
        if !has_never {
            return Err(CatalogError::AmbiguousPrecedence {
                prefix: prefix.to_string(),
                rule_ids: scope_conflict.iter().map(|anchored| rules[anchored.rule_ref.rule_index].id.clone()).collect(),
            });
        }
    }

    for (name, child) in &node.children {
        let child_prefix = format!("{}/{}", prefix.trim_end_matches('/'), name);
        validate_trie(child, rules, &child_prefix)?;
    }
    Ok(())
}

pub struct PathKeys(Vec<String>);

impl PathKeys {
    pub fn of(path: &Path) -> PathKeys {
        PathKeys(component_keys(path))
    }
}

pub struct Catalog {
    rules: Vec<Rule>,
    root: TrieNode,
    excludes: Vec<Vec<Vec<PatternComponent>>>,
    skipped: Vec<SkippedRule>,
}

impl Catalog {
    pub fn rules(&self) -> &[Rule] {
        &self.rules
    }

    pub fn category_disposition(&self, category: &str) -> CategoryDisposition {
        self.rules
            .iter()
            .filter(|rule| rule.category == category)
            .filter_map(|rule| actionable(rule.disposition))
            .reduce(more_cautious)
            .map_or(CategoryDisposition::NoActionableRules, CategoryDisposition::Derived)
    }

    pub fn skipped(&self) -> &[SkippedRule] {
        &self.skipped
    }

    fn excludes_components(&self, rule_index: usize, components: &[String]) -> bool {
        match self.excludes.get(rule_index) {
            Some(patterns) => patterns.iter().any(|pattern| components_match_suffix(pattern, components)),
            None => false,
        }
    }

    pub fn rule_excludes_path(&self, rule_index: usize, path: &Path) -> bool {
        self.excludes_components(rule_index, &component_keys(path))
    }

    pub fn rule_excludes_keys(&self, rule_index: usize, keys: &PathKeys) -> bool {
        self.excludes_components(rule_index, &keys.0)
    }

    pub fn match_keys_indexed(&self, keys: &PathKeys) -> Option<(usize, &Rule)> {
        self.match_components_indexed(&keys.0)
    }

    pub fn match_path(&self, path: &Path) -> Option<&Rule> {
        self.match_path_indexed(path).map(|(_, rule)| rule)
    }

    pub fn match_path_indexed(&self, path: &Path) -> Option<(usize, &Rule)> {
        self.match_components_indexed(&component_keys(path))
    }

    fn match_components_indexed(&self, components: &[String]) -> Option<(usize, &Rule)> {
        let mut node = &self.root;
        let mut best: Option<(usize, usize)> = None;

        for depth in 0..=components.len() {
            let remaining = &components[depth..];
            let matching: Vec<&AnchoredRule> = node
                .rules
                .iter()
                .filter(|anchored| components_match_suffix(&anchored.suffix, remaining))
                .filter(|anchored| !self.excludes_components(anchored.rule_ref.rule_index, components))
                .collect();

            if let Some(never_rule) = matching
                .iter()
                .find(|anchored| self.rules[anchored.rule_ref.rule_index].disposition == Disposition::Never)
            {
                let rule_index = never_rule.rule_ref.rule_index;
                return Some((rule_index, &self.rules[rule_index]));
            }

            if let Some(winner) = matching.iter().min_by_key(|anchored| anchored.rank) {
                best = Some((depth, winner.rule_ref.rule_index));
            }

            if depth == components.len() {
                break;
            }

            match node.children.get(&components[depth]) {
                Some(child) => node = child,
                None => break,
            }
        }

        best.map(|(_, rule_index)| (rule_index, &self.rules[rule_index]))
    }
}

fn build_catalog(rules: Vec<Rule>, skipped: Vec<SkippedRule>) -> Result<Catalog, CatalogError> {
    let home = home_dir();
    let mut root = TrieNode::default();
    let mut excludes = Vec::with_capacity(rules.len());

    for (rule_index, rule) in rules.iter().enumerate() {
        refuse_reserved_id(rule)?;
        for pattern in platform_patterns(rule) {
            let (anchor, rank, suffix) = compile_pattern(&rule.id, pattern, rule.disposition, home.as_deref())?;
            insert_pattern(&mut root, &anchor, rank, suffix, rule_index);
        }
        excludes.push(compile_excludes(rule, home.as_deref())?);
    }

    validate_trie(&root, &rules, "")?;

    Ok(Catalog { rules, root, excludes, skipped })
}

pub fn load_catalog_from_rules(rules: Vec<Rule>) -> Result<Catalog, CatalogError> {
    build_catalog(rules, Vec::new())
}

pub fn ed25519_verify(public_key: &[u8; 32], message: &[u8], signature: &[u8; 64]) -> bool {
    let Ok(key) = ed25519_dalek::VerifyingKey::from_bytes(public_key) else {
        return false;
    };
    if key.is_weak() {
        return false;
    }
    let signature = ed25519_dalek::Signature::from_bytes(signature);
    key.verify_strict(message, &signature).is_ok()
}

fn decode_base64(text: &str) -> Option<Vec<u8>> {
    let mut out = Vec::new();
    let mut accumulator: u32 = 0;
    let mut bits: u32 = 0;
    let mut padding = 0usize;
    for character in text.chars() {
        if character == '\n' || character == '\r' {
            continue;
        }
        if character == '=' {
            padding += 1;
            continue;
        }
        if padding > 0 {
            return None;
        }
        let value = match character {
            'A'..='Z' => character as u32 - 'A' as u32,
            'a'..='z' => character as u32 - 'a' as u32 + 26,
            '0'..='9' => character as u32 - '0' as u32 + 52,
            '+' => 62,
            '/' => 63,
            _ => return None,
        };
        accumulator = (accumulator << 6) | value;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((accumulator >> bits) as u8);
            accumulator &= (1u32 << bits) - 1;
        }
    }
    if accumulator != 0 {
        return None;
    }
    Some(out)
}

pub const CATALOG_SIGNING_DOMAIN: &[u8] = b"AmpleCapacity/catalog-v1\n";

pub const CATALOG_PUBLIC_KEY_UNSET: &str = "AC-CATALOG-PUBLIC-KEY-UNSET";

const CATALOG_PUBLIC_KEY_BASE64: &str = CATALOG_PUBLIC_KEY_UNSET;

pub struct Ed25519CatalogVerifier {
    public_key: [u8; 32],
}

impl Ed25519CatalogVerifier {
    pub fn compiled_in() -> Result<Self, CatalogError> {
        if CATALOG_PUBLIC_KEY_BASE64 == CATALOG_PUBLIC_KEY_UNSET {
            return Err(CatalogError::CatalogPublicKeyUnset);
        }
        let decoded = decode_base64(CATALOG_PUBLIC_KEY_BASE64).ok_or(CatalogError::CatalogPublicKeyMalformed)?;
        let public_key: [u8; 32] = decoded
            .as_slice()
            .try_into()
            .map_err(|_| CatalogError::CatalogPublicKeyMalformed)?;
        if ed25519_dalek::VerifyingKey::from_bytes(&public_key).is_err() {
            return Err(CatalogError::CatalogPublicKeyMalformed);
        }
        Ok(Ed25519CatalogVerifier { public_key })
    }
}

impl CatalogSignatureVerifier for Ed25519CatalogVerifier {
    fn verify(&self, payload: &[u8], signature: &[u8]) -> Result<(), CatalogError> {
        if signature.is_empty() {
            return Err(CatalogError::SignatureMissing);
        }
        let signature: [u8; 64] = signature.try_into().map_err(|_| CatalogError::SignatureMalformed)?;
        let mut signed_bytes = Vec::with_capacity(CATALOG_SIGNING_DOMAIN.len() + payload.len());
        signed_bytes.extend_from_slice(CATALOG_SIGNING_DOMAIN);
        signed_bytes.extend_from_slice(payload);
        if ed25519_verify(&self.public_key, &signed_bytes, &signature) {
            Ok(())
        } else {
            Err(CatalogError::SignatureRejected)
        }
    }
}

pub fn decode_catalog_signature(base64_signature: &str) -> Result<[u8; 64], CatalogError> {
    let trimmed = base64_signature.trim();
    if trimmed.is_empty() {
        return Err(CatalogError::SignatureMissing);
    }
    let decoded = decode_base64(trimmed).ok_or(CatalogError::SignatureMalformed)?;
    decoded
        .as_slice()
        .try_into()
        .map_err(|_| CatalogError::SignatureMalformed)
}

pub fn catalog_payload_from_dir(dir: &Path) -> Result<Vec<u8>, CatalogError> {
    let listing = crate::walker::read_dir_retrying_io(dir, |path| {
        std::fs::read_dir(path).map(|listing| listing.map(|entry| entry.map(|entry| entry.path())))
    })?;
    let mut paths: Vec<PathBuf> = crate::walker::dir_entries_retrying(listing)?
        .into_iter()
        .filter(|path| path.is_file())
        .filter(|path| matches!(path.extension().and_then(|ext| ext.to_str()), Some("yaml") | Some("yml")))
        .collect();
    paths.sort();

    if paths.is_empty() {
        return Err(CatalogError::EmptyPayload);
    }

    let mut payload = Vec::new();
    for path in &paths {
        let text = std::fs::read_to_string(path)?;
        payload.extend_from_slice(text.trim_end().as_bytes());
        payload.push(b'\n');
    }
    Ok(payload)
}
