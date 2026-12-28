//! What a rule can be told in `[lint]`: `MethodSize = { maxLines = 60, severity = "error" }`.
//! The names and their meaning are CodeNarc's, so that `--import-codenarc` carries them over.
//!
//! A module lists its rules' options in an `OPTIONS` table, which goes in `PARTS`; the rule
//! asks for them by name (`Options::regex` and the like). `COMMON` are the ones every rule
//! takes, applied to its reports (`Options::scope`), so a rule has nothing to do for them.

use super::pattern::{Names, Pattern};
use super::themes::{LONGEST_NAME, TypeNames, is_type, name_of};
use super::{
    Rule, Violation, braces, conventions, design, duplicates, general, layout, naming, unused,
};
use crate::text;
use std::collections::{BTreeMap, HashMap};
use std::path::Path;
use std::sync::{LazyLock, OnceLock};

/// The options of one rule, besides `COMMON`.
pub struct RuleOptions {
    pub rule: &'static str,
    pub options: &'static [Opt],
}

pub struct Opt {
    pub name: &'static str,
    /// What it is without a setting, which also says of what type it is.
    pub default: Preset,
    pub about: &'static str,
}

/// An option's default. An empty text means that there is none.
#[derive(Clone, Copy)]
pub enum Preset {
    /// A whole number, 0 or more.
    Int(i64),
    Bool(bool),
    /// Yes or no, where no setting is a third answer.
    Flag,
    /// Names separated by commas, with wildcards.
    Names(&'static str),
    Regex(&'static str),
    Text(&'static str),
}

/// A setting of an option.
#[derive(Clone, Debug, PartialEq)]
enum Value {
    Int(i64),
    Bool(bool),
    Names(Names),
    Regex(Box<Pattern>),
    Text(String),
}

const PARTS: &[&[RuleOptions]] = &[
    general::OPTIONS,
    unused::OPTIONS,
    design::OPTIONS,
    naming::OPTIONS,
    layout::OPTIONS,
    braces::OPTIONS,
    conventions::OPTIONS,
    duplicates::OPTIONS,
];

/// The rules that do nothing without an option, with what `--explain` shows their example
/// with.
const EXAMPLES: &[(&str, &str)] = &[
    ("AbstractClassName", "{ regex = 'Abstract.*' }"),
    ("InterfaceName", "{ regex = 'I[A-Z].*' }"),
    (
        "PackageNameMatchesFilePath",
        "{ groupId = \"org.example\" }",
    ),
];

/// The setting that `rule` needs to do anything, for its example.
pub fn example(rule: &str) -> Option<&'static str> {
    let example = EXAMPLES.iter().find(|(name, _)| *name == rule);
    example.map(|(_, to)| *to)
}

/// `rule` as its example has it.
#[cfg(test)]
pub(super) fn with_example(rule: &str) -> Options {
    let to = example(rule).unwrap_or("true");
    let cfg = crate::config::Config::parse(&format!("[lint]\n{rule} = {to}"));
    cfg.unwrap().options
}

/// The most characters of a `Preset::Text`.
const LONGEST_TEXT: usize = 300;

/// The options of every rule.
pub const COMMON: &[Opt] = &[
    Opt {
        name: "applyToFileNames",
        default: Preset::Names(""),
        about: "report only in files with these names; a name with a `/` is compared with the whole path",
    },
    Opt {
        name: "doNotApplyToFileNames",
        default: Preset::Names(""),
        about: "don't report in files with these names",
    },
    Opt {
        name: "applyToFilesMatching",
        default: Preset::Regex(""),
        about: "report only in files whose whole absolute path matches",
    },
    Opt {
        name: "doNotApplyToFilesMatching",
        default: Preset::Regex(""),
        about: "don't report in files whose whole absolute path matches",
    },
    Opt {
        name: "applyToClassNames",
        default: Preset::Names(""),
        about: "report only in classes with these names, with or without the package",
    },
    Opt {
        name: "doNotApplyToClassNames",
        default: Preset::Names(""),
        about: "don't report in classes with these names",
    },
    Opt {
        name: "violationMessage",
        default: Preset::Text(""),
        about: "the message to report instead of the rule's own",
    },
];

/// The options `rule` has besides `COMMON`.
pub fn own(rule: &str) -> &'static [Opt] {
    let all = PARTS.iter().copied().flatten();
    all.filter(|o| o.rule == rule)
        .map(|o| o.options)
        .next()
        .unwrap_or_default()
}

fn find(rule: &str, name: &str) -> Option<&'static Opt> {
    own(rule).iter().chain(COMMON).find(|o| o.name == name)
}

impl Value {
    fn toml(&self) -> toml::Value {
        toml::Value::String(match self {
            Value::Int(n) => return toml::Value::Integer(*n),
            Value::Bool(b) => return toml::Value::Boolean(*b),
            Value::Names(n) => n.text().to_string(),
            Value::Regex(p) => p.text().to_string(),
            Value::Text(t) => t.clone(),
        })
    }
}

impl Preset {
    /// Whether the option has no value until one is set.
    fn is_none(self) -> bool {
        matches!(
            self,
            Preset::Flag | Preset::Names("") | Preset::Regex("") | Preset::Text("")
        )
    }

    fn value(self) -> Option<Value> {
        self.read(&match self {
            Preset::Int(n) => toml::Value::Integer(n),
            Preset::Bool(b) => toml::Value::Boolean(b),
            Preset::Flag => toml::Value::Boolean(false),
            Preset::Names(t) | Preset::Regex(t) | Preset::Text(t) => toml::Value::String(t.into()),
        })
        .ok()
    }

    /// A setting of an option of this type, or what is wrong with it.
    fn read(self, to: &toml::Value) -> Result<Value, String> {
        use toml::Value::{Boolean, Integer, String};
        Ok(match (self, to) {
            (Preset::Int(_), Integer(n)) if *n >= 0 => Value::Int(*n),
            (Preset::Int(_), _) => return Err(" must be a whole number, 0 or more".into()),
            (Preset::Bool(_) | Preset::Flag, Boolean(b)) => Value::Bool(*b),
            (Preset::Bool(_) | Preset::Flag, _) => return Err(" must be true or false".into()),
            (Preset::Names(_), String(t)) => Value::Names(Names::new(t)),
            (Preset::Names(_), _) => {
                return Err(" must be a string of names separated by commas".into());
            }
            (Preset::Regex(_), String(t)) => {
                Value::Regex(Box::new(Pattern::new(t).map_err(|e| format!(": {e}"))?))
            }
            (Preset::Regex(_), _) => {
                return Err(" must be a string that holds a regular expression".into());
            }
            // every report has its own copy of a message
            (Preset::Text(_), String(t)) if t.chars().count() > LONGEST_TEXT => {
                return Err(format!(" must be at most {LONGEST_TEXT} characters long"));
            }
            (Preset::Text(_), String(t)) => Value::Text(t.clone()),
            (Preset::Text(_), _) => return Err(" must be a string".into()),
        })
    }
}

/// A value as the config writes it, on one line and in printable characters, so that it can
/// go in a report too.
pub fn toml_text(v: &toml::Value) -> String {
    let toml::Value::String(s) = v else {
        return v.to_string();
    };
    if s.contains(['\\', '"']) && !s.contains('\'') && crate::printable(s) == *s {
        return format!("'{s}'");
    }
    let mut out = String::from("\"");
    for c in s.chars() {
        match c {
            '"' | '\\' => {
                out.push('\\');
                out.push(c);
            }
            '\n' => out += "\\n",
            '\r' => out += "\\r",
            '\t' => out += "\\t",
            c if crate::unsafe_char(c) => out += &format!("\\u{:04X}", u32::from(c)),
            c => out.push(c),
        }
    }
    // `##[` starts a command in GitHub's log
    out.replace("##[", "#\\u0023[") + "\""
}

/// `value`, as a CodeNarc configuration writes it, for option `name` of `rule`: as TOML, or
/// why groovyfmt can't take it.
pub fn from_codenarc(rule: &str, name: &str, value: &str) -> Result<toml::Value, String> {
    let o = find(rule, name).ok_or("groovyfmt has no such option")?;
    let to = match o.default {
        Preset::Int(_) => value.trim().parse().ok().map(toml::Value::Integer),
        Preset::Bool(_) | Preset::Flag => value.trim().parse().ok().map(toml::Value::Boolean),
        _ => Some(toml::Value::String(value.into())),
    };
    let to = to.unwrap_or_else(|| toml::Value::String(value.into()));
    match o.default.read(&to) {
        Ok(_) => Ok(to),
        Err(e) => Err(e.trim_start_matches([':', ' ']).to_string()),
    }
}

/// The options a config sets, by rule.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Options {
    set: BTreeMap<&'static str, BTreeMap<&'static str, Value>>,
}

/// No settings, for linting without a config.
pub(super) static NONE: Options = Options {
    set: BTreeMap::new(),
};

/// The default of each option that has one, worked out when a rule first asks.
type Defaults = HashMap<(&'static str, &'static str), (Preset, OnceLock<Option<Value>>)>;
static DEFAULTS: LazyLock<Defaults> = LazyLock::new(|| {
    let all = PARTS.iter().copied().flatten();
    all.flat_map(|r| r.options.iter().map(|o| (r.rule, o)))
        .filter(|(_, o)| !o.default.is_none())
        .map(|(rule, o)| ((rule, o.name), (o.default, OnceLock::new())))
        .collect()
});

impl Options {
    /// Sets option `name` of `rule`. An error names both.
    pub fn set(&mut self, rule: &Rule, name: &str, to: &toml::Value) -> Result<(), String> {
        let Some(o) = find(rule.name, name) else {
            let names = |all: &[Opt]| all.iter().map(|o| o.name).collect::<Vec<_>>().join(", ");
            let own = match own(rule.name) {
                [] => String::new(),
                own => format!("{}, ", names(own)),
            };
            return Err(format!(
                "`lint.{}` has no option `{name}` (known: severity, {own}and for every rule {})",
                rule.name,
                names(COMMON)
            ));
        };
        let value = o.default.read(to);
        let value = value.map_err(|e| format!("`lint.{}.{name}`{e}", rule.name))?;
        let all = self.set.entry(rule.name).or_default();
        // as in CodeNarc, an empty setting of an option without a default is none
        if o.default.is_none() && to.as_str() == Some("") {
            return Ok(());
        }
        all.insert(o.name, value);
        Ok(())
    }

    fn get(&self, rule: &'static str, name: &'static str) -> Option<&Value> {
        debug_assert!(find(rule, name).is_some(), "{rule} has no option {name}");
        if let Some(v) = self.set.get(rule).and_then(|o| o.get(name)) {
            return Some(v);
        }
        let (default, made) = DEFAULTS.get(&(rule, name))?;
        made.get_or_init(|| default.value()).as_ref()
    }

    /// The number an option is.
    pub fn int(&self, rule: &'static str, name: &'static str) -> usize {
        match self.get(rule, name) {
            Some(Value::Int(n)) => usize::try_from(*n).unwrap_or(usize::MAX),
            _ => 0,
        }
    }

    /// Whether an option is on.
    pub fn bool(&self, rule: &'static str, name: &'static str) -> bool {
        matches!(self.get(rule, name), Some(Value::Bool(true)))
    }

    /// Whether a `Preset::Flag` is on, `None` when it isn't set.
    pub fn flag(&self, rule: &'static str, name: &'static str) -> Option<bool> {
        match self.get(rule, name) {
            Some(Value::Bool(b)) => Some(*b),
            _ => None,
        }
    }

    /// Whether `s` is one of the names of an option.
    pub fn names(&self, rule: &'static str, name: &'static str, s: &str) -> bool {
        matches!(self.get(rule, name), Some(Value::Names(n)) if n.matches(s))
    }

    /// The regular expression of an option, `None` when it has none.
    pub fn regex(&self, rule: &'static str, name: &'static str) -> Option<&Pattern> {
        match self.get(rule, name) {
            Some(Value::Regex(p)) if !p.text().is_empty() => Some(p),
            _ => None,
        }
    }

    /// The text of an option, `None` when it has none.
    pub fn text(&self, rule: &'static str, name: &'static str) -> Option<&str> {
        match self.get(rule, name) {
            Some(Value::Text(t)) if !t.is_empty() => Some(t),
            _ => None,
        }
    }

    /// `rule`'s options as the inline table that sets them, defaults included, without the
    /// ones that have no value; `None` when there are none.
    pub fn shown(&self, rule: &'static str) -> Option<String> {
        let all = own(rule).iter().chain(COMMON);
        let shown: Vec<String> = all
            .filter_map(|o| {
                Some(format!(
                    "{} = {}",
                    o.name,
                    toml_text(&self.get(rule, o.name)?.toml())
                ))
            })
            .collect();
        (!shown.is_empty()).then(|| format!("{{ {} }}", shown.join(", ")))
    }

    /// Leaves out the reports in `vs`, of the file at `path` with the text `src`, that the
    /// options every rule has exclude, and gives the others the message those set.
    pub(super) fn scope(&self, path: &Path, src: &str, vs: &mut Vec<Violation>) {
        if self.set.is_empty() {
            return;
        }
        // a rule's answer for the file, worked out at its first report
        let mut file: HashMap<&str, bool> = HashMap::new();
        let mut classes = None;
        let script = path.file_stem().unwrap_or_default().to_string_lossy();
        vs.retain_mut(|v| {
            let Some(set) = self.set.get(v.rule) else {
                return true;
            };
            if !*file.entry(v.rule).or_insert_with(|| applies(set, path)) {
                return false;
            }
            let (yes, no) = (set.get("applyToClassNames"), set.get("doNotApplyToClassNames"));
            if yes.is_some() || no.is_some() {
                let classes = classes.get_or_insert_with(|| Classes::new(&script, src));
                let (simple, full) = classes.at(v.span.start);
                let named = |n: &Value| {
                    matches!(n, Value::Names(n) if n.matches(simple) || n.matches(full))
                };
                if !yes.is_none_or(named) || no.is_some_and(named) {
                    return false;
                }
            }
            if let Some(Value::Text(t)) = set.get("violationMessage") {
                v.message.clone_from(t);
            }
            true
        });
    }
}

/// The absolute path of the file at `path`, with `/` between its names; `None` for standard
/// input without one.
pub(super) fn whole_path(path: &Path) -> Option<String> {
    if path.as_os_str().is_empty() {
        return None;
    }
    let cwd = std::env::current_dir().unwrap_or_default();
    let whole = crate::config::normalize(&cwd.join(path));
    Some(whole.to_string_lossy().replace('\\', "/"))
}

/// Whether the file options in `set` let the rule report in the file at `path`.
fn applies(set: &BTreeMap<&'static str, Value>, path: &Path) -> bool {
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    let whole = LazyLock::new(|| whole_path(path).unwrap_or_default());
    let matches = |option: &str| {
        set.get(option).map(|v| match v {
            Value::Names(n) if n.text().contains('/') => n.matches(&whole),
            Value::Names(n) => n.matches(&name),
            Value::Regex(p) => p.matches(&whole),
            _ => false,
        })
    };
    matches("applyToFileNames").unwrap_or(true)
        && matches("applyToFilesMatching").unwrap_or(true)
        && !matches("doNotApplyToFileNames").unwrap_or(false)
        && !matches("doNotApplyToFilesMatching").unwrap_or(false)
}

/// The class each part of a file is in, by the name CodeNarc knows it by: `Outer$Inner` for a
/// nested one, and for code outside of any the class of a script, which has the file's name.
struct Classes<'t> {
    names: TypeNames<'t>,
    /// The package and a dot, or nothing.
    package: String,
    /// Where the text of a class starts or goes on after one in it, and its place in `names`.
    from: Vec<(usize, usize)>,
    /// The class `at` was last asked for, by its place, with its name without and with the
    /// package: reports come by the class.
    last: Option<(usize, String, String)>,
}

impl<'t> Classes<'t> {
    /// `script`: the name of the file, without what follows the dot.
    fn new(script: &'t str, src: &'t str) -> Classes<'t> {
        let mut package = String::new();
        let mut names = TypeNames::default();
        let script = names.add(script, None);
        let mut from = vec![(0, script)];
        // the ends of the classes around the node at hand, with their places in `names`
        let mut around: Vec<(usize, usize)> = Vec::new();
        let tree = crate::parse(src);
        crate::preorder(tree.root_node(), |n| {
            while let Some((end, _)) = around.pop_if(|(end, _)| *end <= n.start_byte()) {
                from.push((end, around.last().map_or(script, |a| a.1)));
            }
            if n.kind() == "package_declaration" {
                let name = n.child_by_field_name("name");
                package = name.map_or_else(String::new, |k| {
                    text(k, src).split_whitespace().collect::<String>() + "."
                });
            } else if is_type(n.kind()) || n.kind() == "annotation_type_declaration" {
                let name = names.add(name_of(src, n), around.last().map(|a| a.1));
                around.push((n.end_byte(), name));
                from.push((n.start_byte(), name));
            }
            true
        });
        while let Some((end, _)) = around.pop() {
            from.push((end, around.last().map_or(script, |a| a.1)));
        }
        // each name asked for has a copy; one as long as this is no real package
        if package.len() > LONGEST_NAME {
            package.clear();
        }
        Classes {
            names,
            package,
            from,
            last: None,
        }
    }

    fn at(&mut self, byte: usize) -> (&str, &str) {
        let after = self.from.partition_point(|(from, _)| *from <= byte);
        let of = self.from[after.max(1) - 1].1;
        if self.last.as_ref().is_none_or(|l| l.0 != of) {
            let simple = self.names.full(of);
            let full = format!("{}{simple}", self.package);
            self.last = Some((of, simple, full));
        }
        let (_, simple, full) = self.last.as_ref().expect("just set");
        (simple, full)
    }
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;
    use crate::config::Config;
    use crate::lint::{RULES, lint_opt_in};

    /// The lines `rule` reports in `src` as the file at `path` when `[lint]` says `rule = to`,
    /// each with its message.
    pub fn found(path: &str, src: &str, rule: &str, to: &str) -> Vec<(usize, String)> {
        let cfg = Config::parse(&format!("[lint]\n{rule} = {to}")).unwrap();
        let cx = crate::lint::Context::new(|_| None).with_options(&cfg.options);
        let vs = lint_opt_in(Path::new(path), src, None, &cx).expect("parses");
        let vs = vs.into_iter().filter(|v| v.rule == rule);
        vs.map(|v| (v.line, v.message)).collect()
    }

    pub fn lines(path: &str, src: &str, rule: &str, to: &str) -> Vec<usize> {
        let all = found(path, src, rule, to);
        all.into_iter().map(|(line, _)| line).collect()
    }

    #[test]
    fn the_tables_fit_together() {
        for r in PARTS.iter().copied().flatten() {
            assert!(RULES.iter().any(|x| x.name == r.rule), "{}", r.rule);
            assert_eq!(
                own(r.rule).len(),
                r.options.len(),
                "{} is there twice",
                r.rule
            );
            assert!(
                example(r.rule).is_none() || r.options.iter().all(|o| o.default.is_none()),
                "{} does something without an option",
                r.rule
            );
            for o in r.options {
                assert!(COMMON.iter().all(|c| c.name != o.name), "{}", o.name);
                assert!(o.default.value().is_some(), "{}.{}", r.rule, o.name);
            }
        }
        let root = Path::new(env!("CARGO_MANIFEST_DIR"));
        if !root.join("docs").is_dir() {
            return; // the crates.io package
        }
        let docs = std::fs::read_to_string(root.join("docs/lint.md")).unwrap();
        for r in PARTS.iter().copied().flatten() {
            for o in r.options {
                let row = format!("| {} | `{}` | ", r.rule, o.name);
                assert!(docs.contains(&row), "docs/lint.md: no row `{row}`");
            }
        }
        for o in COMMON {
            let row = format!("| `{}` | ", o.name);
            assert!(docs.contains(&row), "docs/lint.md: no row `{row}`");
        }
    }

    #[test]
    fn types_of_settings() {
        use toml::Value::{Boolean, Integer, String};
        assert_eq!(Preset::Int(1).read(&Integer(0)), Ok(Value::Int(0)));
        assert_eq!(
            Preset::Bool(true).read(&Boolean(false)),
            Ok(Value::Bool(false))
        );
        for (kind, bad) in [
            (Preset::Int(1), Integer(-1)),
            (Preset::Int(1), String("1".into())),
            (Preset::Bool(true), Integer(1)),
            (Preset::Text(""), Boolean(true)),
            (Preset::Text(""), String("é".repeat(301))),
        ] {
            assert!(kind.read(&bad).unwrap_err().starts_with(" must be "));
        }
        for (v, text) in [
            ("plain", "\"plain\""),
            (r"a\w", r"'a\w'"),
            (r"it's \w", r#""it's \\w""#),
            ("a\tb\u{202e}##[", "\"a\\tb\\u202E#\\u0023[\""),
        ] {
            let shown = toml_text(&String(v.into()));
            assert_eq!(shown, text);
            let back: toml::Table = format!("a = {shown}").parse().unwrap();
            assert_eq!(back["a"].as_str(), Some(v));
        }
    }

    #[test]
    fn files_a_rule_applies_to() {
        let at = |path: &str, to: &str| {
            !lines(path, "try { a() } catch (e) { }\n", "EmptyCatchBlock", to).is_empty()
        };
        let spec = "src/test/a/FooSpec.groovy";
        let main = "src/main/a/Foo.groovy";
        assert!(at(spec, "{}") && at("", "{}"));
        for (option, only) in [
            (
                "doNotApplyToFileNames = \"*Spec.groovy,*Test.groovy\"",
                main,
            ),
            ("doNotApplyToFileNames = \"**/test/**\"", main),
            ("applyToFileNames = \"*Spec.groovy\"", spec),
            ("applyToFilesMatching = '.*/test/.*'", spec),
            ("doNotApplyToFilesMatching = '.*Spec\\.groovy'", main),
        ] {
            let to = format!("{{ {option} }}");
            for path in [spec, main] {
                assert_eq!(at(path, &to), path == only, "{path}: {option}");
            }
        }
        // the whole path has to match, and an empty setting is none
        assert!(at(spec, "{ doNotApplyToFilesMatching = 'Spec' }"));
        assert!(at(
            spec,
            "{ applyToFileNames = \"\", applyToFilesMatching = \"\" }"
        ));
    }

    #[test]
    fn classes_a_rule_applies_to() {
        let c = "try { a() } catch (e) { }";
        let src = format!(
            "package p.q\n{c}\nclass A {{\n  def f() {{ {c} }}\n  static class B {{\n    def f() {{ {c} }}\n  }}\n  def g = {{ {c} }}\n  def h = new Object() {{ def f() {{ {c} }} }}\n}}\n{c}\ntrait T {{\n  def f() {{ {c} }}\n}}\n"
        );
        let at = |to: &str| lines("x/Run.groovy", &src, "EmptyCatchBlock", to);
        assert_eq!(at("true"), vec![2, 4, 6, 8, 9, 11, 13]);
        for (names, want) in [
            ("A", vec![4, 8, 9]),
            ("p.q.A", vec![4, 8, 9]),
            ("q.A", vec![]),
            ("A$B", vec![6]),
            ("A*", vec![4, 6, 8, 9]),
            ("B", vec![]),
            // the script's own class
            ("Run", vec![2, 11]),
            ("T,p.q.Run", vec![2, 11, 13]),
        ] {
            assert_eq!(
                at(&format!("{{ applyToClassNames = \"{names}\" }}")),
                want,
                "{names}"
            );
            let mut rest = at("true");
            rest.retain(|l| !want.contains(l));
            let not = format!("{{ doNotApplyToClassNames = \"{names}\" }}");
            assert_eq!(at(&not), rest, "{names}");
        }
    }

    #[test]
    fn classes_are_found_in_linear_time() {
        let cfg = "{ doNotApplyToClassNames = \"A\" }";
        let c = "try { a() } catch (e) { }\n";
        let row = |n: usize| {
            let src = format!("class B {{ def f() {{ {c} }} }}\n").repeat(n);
            assert_eq!(lines("X.groovy", &src, "EmptyCatchBlock", cfg).len(), n);
        };
        crate::scaling::assert_scales_up_to("classes", row, 250, 8_000, 4, 8);
        let line = |n: usize| {
            let src = format!(
                "class B {{ def f() {{ {} }} }}\n",
                c.replace('\n', ";").repeat(n)
            );
            assert_eq!(lines("X.groovy", &src, "EmptyCatchBlock", cfg).len(), n);
        };
        crate::scaling::assert_scales_up_to("one line", line, 250, 8_000, 4, 8);
    }

    #[test]
    fn names_of_nested_classes_stay_in_proportion() {
        // kept whole, these would be 2,000 names of up to 200 KB
        let deep = format!("class {} {{ ", "a".repeat(100)).repeat(2_000) + &"} ".repeat(2_000);
        let mut classes = Classes::new("Run", &deep);
        let (simple, full) = classes.at(deep.find("} ").unwrap() - 1);
        assert!(simple.len() <= 255 && full == simple, "{}", simple.len());
        assert!(simple.starts_with("aaa") && simple.contains("a$a"));
        // around a class with a very long name, and in a package with one
        let long = "é".repeat(100_000);
        let src = format!("package {long}\nclass {long} {{ class B {{ }} }}\n");
        let mut classes = Classes::new("Run", &src);
        assert_eq!(classes.at(src.find("B {").unwrap()), ("B", "B"));
        assert!(classes.at(src.find("class").unwrap()).0.len() <= 255);
    }

    #[test]
    fn a_message_of_ones_own() {
        let src = "try { a() } catch (e) { }\n";
        let to = "{ violationMessage = \"say why\" }";
        let v = found("A.groovy", src, "EmptyCatchBlock", to);
        assert_eq!(v, vec![(1, "say why".to_string())]);
    }

    #[test]
    fn the_rules_heed_their_own() {
        for (rule, src, to, usual, then) in [
            (
                "EmptyCatchBlock",
                "try { a() } catch (e) { }\ntry { a() } catch (E ignored) { }\ntry { a() } catch (E expected) { }\n",
                "{ ignoreRegex = \"e|expected\" }",
                vec![1, 3],
                vec![2],
            ),
            // none is left out
            (
                "EmptyCatchBlock",
                "try { a() } catch (E ignored) { }\n",
                "{ ignoreRegex = \"\" }",
                vec![],
                vec![1],
            ),
            (
                "UnusedVariable",
                "def f() {\n  def a = 1\n  def tmpB = 1\n  def ignored = 1\n  g()\n}\n",
                "{ ignoreVariableNames = \"tmp*\" }",
                vec![2, 3],
                vec![2],
            ),
            (
                "UnusedPrivateField",
                "class A {\n  private a\n  private b\n  private serialVersionUID\n}\n@x.Row class B {\n  private c\n}\n",
                "{ ignoreFieldNames = \"a\", ignoreClassesAnnotatedWithNames = \"R*\" }",
                vec![2, 3, 7],
                vec![3],
            ),
            (
                "UnusedMethodParameter",
                "class A {\n  def f(a) { 1 }\n  def f(b, int unusedC) { 1 }\n  private g(d) { 1 }\n}\nclass B {\n  def f(a) { 1 }\n}\n",
                "{ ignoreRegex = \"unused\", ignoreClassRegex = \"B\" }",
                vec![2, 3, 3, 7],
                vec![2, 3],
            ),
            (
                "UnusedPrivateMethodParameter",
                "class A {\n  private f(a, ignored) { 1 }\n}\n",
                "{ ignoreRegex = \"^a$\" }",
                vec![2],
                vec![2],
            ),
            (
                "BuilderMethodWithSideEffects",
                "class A {\n  void makeB() { b() }\n  void newB() { b() }\n}\n",
                "{ methodNameRegex = \"new[A-Z].*\" }",
                vec![2],
                vec![3],
            ),
        ] {
            assert_eq!(lines("A.groovy", src, rule, "true"), usual, "{rule}");
            assert_eq!(lines("A.groovy", src, rule, to), then, "{rule} = {to}");
        }
    }
}
