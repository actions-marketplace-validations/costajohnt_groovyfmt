//! Suppressing reports from the source: comments and `@SuppressWarnings`, applied to a file's
//! violations inside `lint_file`, so the CLI, `--fix` and the language server all see the same
//! result.
//!
//! - `// groovyfmt-ignore [Rule, ...]` on a line with code: that line; alone on its line: the
//!   line after it.
//! - `// groovyfmt-ignore-start [Rule, ...]` up to `// groovyfmt-ignore-end` (or the end of
//!   the file).
//! - CodeNarc's own, on any line of a comment and anywhere in it: `codenarc-disable [Rule, ...]`
//!   up to the line before a `codenarc-enable [Rule, ...]` for the rule (or the end of the file),
//!   `codenarc-disable-line [Rule, ...]` for its line, and
//!   `@SuppressWarnings('Rule')` / `@SuppressWarnings(['A', 'B'])` on a class, method,
//!   constructor, field, enum constant or variable for that declaration (on an import, the
//!   package or the only class: the whole file), with `'all'` or `'CodeNarc'` for every rule.
//! - npm-groovy-lint's own: `groovylint-disable [Rule, ...]` up to a `groovylint-enable` with the
//!   same rules (or the end of the file), `groovylint-disable-line` for its line and
//!   `groovylint-disable-next-line` for the next, with `all` for every rule. A rule can have its
//!   category in front: `basic.DeadCode`.
//!
//! Without a rule list a directive covers every rule. Either comment form works (`//` or
//! `/* */`). A report is suppressed by where it starts.

use super::ast::Lazy;
use super::{Rule, Violation, at, quoted};
use crate::text;
use std::cell::LazyCell;
use std::collections::{HashMap, VecDeque};
use tree_sitter::Node;

pub(super) const RULES: &[Rule] = &[
    // Suppressions (src/lint/suppress.rs)
    Rule {
        name: "UnusedSuppression",
        default: false,
        description: "a groovyfmt-ignore comment that suppresses nothing, or a codenarc-disable or groovylint-disable comment or @SuppressWarnings naming a groovyfmt rule it doesn't suppress (off by default: a suppression can be kept for code that comes and goes)",
        why: "A suppression that matches nothing hides the next real report on that line, and a misspelled rule name in it suppresses nothing at all.",
        bad: "// groovyfmt-ignore UnusedImport\nprintln 'hello'",
        good: "import a.Unused // groovyfmt-ignore UnusedImport -- loaded for its side effect\nprintln 'hello'",
        fixable: false,
    },
];

/// The node kinds `apply` looks at.
pub(super) const KINDS: &[&str] = &["line_comment", "block_comment", "annotation"];

/// The rules a directive names: all of them, or a list.
enum Rules {
    All,
    Some(Vec<String>),
}

impl Rules {
    /// `A, B -- why`: the names before an optional ` -- ` and the reason after it.
    fn parse(list: &str) -> Rules {
        let list = list.split(" -- ").next().unwrap_or("");
        let names: Vec<String> = list
            .split([',', ' ', '\t'])
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string)
            .collect();
        if names.is_empty() {
            Rules::All
        } else {
            Rules::Some(names)
        }
    }

    /// The names in order, the same for two directives that name the same rules. None for all.
    fn sorted(&self) -> Vec<String> {
        match self {
            Rules::All => Vec::new(),
            Rules::Some(names) => {
                let mut names = names.clone();
                names.sort_unstable();
                names
            }
        }
    }
}

/// The name a rule has here: without the category npm-groovy-lint can have in front
/// (`basic.DeadCode`), and for one of CodeNarc's that has another name here, that one.
fn bare(name: &str) -> &str {
    super::our_name(name.rsplit('.').next().unwrap_or(name))
}

#[derive(Clone, Copy, PartialEq)]
enum Family {
    Groovyfmt,
    Codenarc,
    Groovylint,
    Annotation,
}

/// One directive: its rules and the lines it covers (1-based, inclusive).
struct Directive<'a> {
    node: Node<'a>,
    family: Family,
    from: usize,
    /// The last line for each of the rules, or for all of them
    to: Vec<usize>,
    rules: Rules,
}

pub(super) fn apply<'a>(src: &'a str, tree: &Lazy<'a>, nodes: &[Node<'a>], v: &mut Vec<Violation>) {
    // most files have none: one scan of the text instead of a look at every comment
    if ![
        "groovyfmt-ignore",
        "codenarc-",
        "groovylint-",
        "SuppressWarnings",
    ]
    .iter()
    .any(|w| src.contains(w))
    {
        return;
    }
    let ds = directives(src, tree, nodes);
    if ds.is_empty() {
        return;
    }
    // Both ways round by binary search: the time is that of the reports and the directives, not
    // of one times the other. First which directives suppress something, each judged alone, so
    // that none is called unused because an outer one got there first.
    let places = Places::of(v);
    let unused: Vec<(Node, String)> = ds
        .iter()
        .filter_map(|d| Some((d.node, d.unused(&places)?)))
        .collect();
    // then which reports a directive covers
    let mut covers: HashMap<(bool, &str), Vec<(usize, usize)>> = HashMap::new();
    for d in &ds {
        let theirs = d.family != Family::Groovyfmt;
        for (name, to) in d.each() {
            let lines = covers.entry((theirs, bare(name))).or_default();
            lines.push((d.from, to));
        }
    }
    for lines in covers.values_mut() {
        // by first line, each with the furthest last line up to there
        lines.sort_unstable();
        let mut far = 0;
        for (_, to) in lines {
            far = far.max(*to);
            *to = far;
        }
    }
    let covered = |theirs: bool, rule: &str, line: usize| {
        covers.get(&(theirs, rule)).is_some_and(|lines| {
            let before = lines.partition_point(|&(from, _)| from <= line);
            before > 0 && lines[before - 1].1 >= line
        })
    };
    v.retain(|x| {
        !["", x.rule].iter().any(|rule| {
            covered(false, rule, x.line)
                || covered(true, rule, x.line)
                || x.method_line.is_some_and(|l| covered(true, rule, l))
        })
    });
    for (node, names) in unused {
        v.push(at(
            node,
            "UnusedSuppression",
            format!(
                "This suppression of {} matches no report; remove it (or fix the rule name)",
                quoted(&names)
            ),
        ));
    }
}

/// The lines of a file's reports, in order: of each rule, and of all under `""`.
struct Places {
    at: HashMap<&'static str, Vec<usize>>,
    /// The lines of the methods, where CodeNarc has the reports of their parameters
    methods: HashMap<&'static str, Vec<usize>>,
}

impl Places {
    fn of(v: &[Violation]) -> Places {
        let mut places = Places {
            at: HashMap::new(),
            methods: HashMap::new(),
        };
        for x in v {
            for rule in ["", x.rule] {
                places.at.entry(rule).or_default().push(x.line);
                if let Some(l) = x.method_line {
                    places.methods.entry(rule).or_default().push(l);
                }
            }
        }
        let all = places.at.values_mut().chain(places.methods.values_mut());
        all.for_each(|lines| lines.sort_unstable());
        places
    }
}

impl<'a> Directive<'a> {
    fn new(node: Node<'a>, family: Family, from: usize, to: usize, rules: Rules) -> Self {
        let count = match &rules {
            Rules::All => 1,
            Rules::Some(names) => names.len(),
        };
        let to = vec![to; count];
        Directive {
            node,
            family,
            from,
            to,
            rules,
        }
    }

    /// Its rules, `""` for all, each with the last line it covers.
    fn each(&self) -> impl Iterator<Item = (&str, usize)> {
        let names: &[String] = match &self.rules {
            Rules::All => &[],
            Rules::Some(names) => names,
        };
        let all = matches!(self.rules, Rules::All).then_some("");
        let names = all.into_iter().chain(names.iter().map(String::as_str));
        names.zip(self.to.iter().copied())
    }

    /// Whether it covers a report of `rule`, or any report for `""`, up to the line `to`.
    fn takes(&self, rule: &str, to: usize, places: &Places) -> bool {
        let within = |lines: &HashMap<&str, Vec<usize>>| {
            lines.get(rule).is_some_and(|lines| {
                let next = lines.partition_point(|&l| l < self.from);
                lines.get(next).is_some_and(|&l| l <= to)
            })
        };
        within(&places.at) || self.family != Family::Groovyfmt && within(&places.methods)
    }

    /// The rules it names and has no report of, if there are any.
    fn unused(&self, places: &Places) -> Option<String> {
        let ours = self.family == Family::Groovyfmt;
        match &self.rules {
            // a bare `codenarc-disable` or `@SuppressWarnings('all')` serves CodeNarc and
            // the compiler too, so only groovyfmt's own are judged
            Rules::All => (ours && !self.takes("", self.to[0], places)).then(|| "any rule".into()),
            Rules::Some(_) => {
                let unused: Vec<&str> = self
                    .each()
                    .filter(|(n, to)| !self.takes(bare(n), *to, places))
                    .map(|(n, _)| n)
                    .filter(|n| ours || super::RULES.iter().any(|r| r.name == bare(n)))
                    .collect();
                (!unused.is_empty()).then(|| unused.join(", "))
            }
        }
    }
}

/// The comment's text without its markers.
fn body<'a>(n: Node, src: &'a str) -> &'a str {
    let t = text(n, src);
    t.strip_prefix("//")
        .or_else(|| {
            t.strip_prefix("/*")
                .map(|b| b.strip_suffix("*/").unwrap_or(b))
        })
        .unwrap_or(t)
        .trim()
}

/// The directives in a comment, each with its line and what comes after its word. groovyfmt's
/// starts the comment. npm-groovy-lint and CodeNarc read line by line, the one what a line of the
/// comment starts with, the other what is anywhere in it.
fn in_comment<'a>(src: &'a str, n: Node<'a>) -> Vec<(usize, &'static str, &'a str)> {
    let first = n.start_position().row + 1;
    let t = text(n, src);
    let mut out = Vec::new();
    if t.contains("groovyfmt-") {
        let line = body(n, src).lines().next().unwrap_or("");
        let ours = directive(line).filter(|(w, _)| w.starts_with("groovyfmt-"));
        out.extend(ours.map(|(w, rest)| (first, w, rest)));
    }
    if !t.contains("groovylint-") && !t.contains("codenarc-") {
        return out;
    }
    for (i, l) in t.lines().enumerate() {
        let l = l.trim_end().trim_end_matches("*/").trim();
        let start = if i > 0 {
            l
        } else if let Some(l) = l.strip_prefix("//") {
            l.trim_start()
        } else {
            l.trim_start_matches("/*").trim_start()
        };
        let theirs = directive(start).filter(|(w, _)| w.starts_with("groovylint-"));
        out.extend(theirs.map(|(w, rest)| (first + i, w, rest)));
        for word in ["codenarc-disable", "codenarc-enable"] {
            let at = l.find(word).and_then(|at| directive(&l[at..]));
            // up to its description
            let at = at.map(|(w, rest)| (w, rest.split("--").next().unwrap_or("")));
            out.extend(at.map(|(w, rest)| (first + i, w, rest)));
        }
    }
    out
}

/// The directive word `b` starts with, and the rest.
fn directive(b: &str) -> Option<(&'static str, &str)> {
    const WORDS: &[&str] = &[
        "groovyfmt-ignore-start",
        "groovyfmt-ignore-end",
        "groovyfmt-ignore",
        "codenarc-disable-line",
        "codenarc-disable",
        "codenarc-enable",
        "groovylint-disable-next-line",
        "groovylint-disable-line",
        "groovylint-disable",
        "groovylint-enable",
    ];
    WORDS.iter().find_map(|w| {
        let rest = b.strip_prefix(w)?;
        // CodeNarc and npm-groovy-lint read nothing with a colon
        let ours = w.starts_with("groovyfmt-");
        let rest = rest.strip_prefix(':').filter(|_| ours).unwrap_or(rest);
        // a whole word: `groovyfmt-ignored` is prose
        (rest.is_empty() || rest.starts_with([' ', '\t', ','])).then_some((*w, rest))
    })
}

/// The regions of a family that are open, by each name they have (`""` for all rules), so that
/// an end looks only at those it closes: a directive's index, and that of the name in it.
type Open = HashMap<String, Vec<(usize, usize)>>;

/// Whether each line of `src` has code on it, which is anything but the comments among `nodes`.
fn code_lines(src: &str, nodes: &[Node]) -> Vec<bool> {
    let mut out = vec![false];
    let mut see = |t: &str, code: bool| {
        for c in t.chars() {
            if c == '\n' {
                out.push(false);
            } else if code && !c.is_whitespace() {
                *out.last_mut().expect("starts with a line") = true;
            }
        }
    };
    // a byte order mark is no code
    let mut from = if src.starts_with('\u{feff}') { 3 } else { 0 };
    for n in nodes.iter().filter(|n| n.kind() != "annotation") {
        see(&src[from..n.start_byte()], true);
        see(&src[n.byte_range()], false);
        from = n.end_byte();
    }
    see(&src[from..], true);
    out
}

fn directives<'a>(src: &'a str, tree: &Lazy<'a>, nodes: &[Node<'a>]) -> Vec<Directive<'a>> {
    let last = src.split('\n').count();
    let mut out: Vec<Directive> = Vec::new();
    let mut ignored = Open::new();
    let mut codenarc = Open::new();
    // npm-groovy-lint's, by all their names
    let mut groovylint: HashMap<Vec<String>, VecDeque<usize>> = HashMap::new();
    let code = LazyCell::new(|| code_lines(src, nodes));
    let one_class = LazyCell::new(|| is_one_class(tree.root()));
    let (annotations, comments): (Vec<Node>, Vec<Node>) = nodes
        .iter()
        .copied()
        .partition(|n| n.kind() == "annotation");
    let warnings = |n: Node<'a>| suppress_warnings(src, tree, n, last, &one_class);
    out.extend(annotations.into_iter().filter_map(warnings));
    for (n, (line, word, rest)) in comments
        .into_iter()
        .flat_map(|n| in_comment(src, n).into_iter().map(move |d| (n, d)))
    {
        let mut rules = Rules::parse(rest);
        if word.starts_with("groovylint-")
            && matches!(&rules, Rules::Some(names) if names[0] == "all")
        {
            rules = Rules::All;
        }
        let (family, from, to) = match word {
            "groovyfmt-ignore" => {
                // the lines the comment is on, or the one after them
                let end = n.end_position().row + 1;
                if code[line - 1] || code[end - 1] {
                    (Family::Groovyfmt, line, end)
                } else {
                    (Family::Groovyfmt, end + 1, end + 1)
                }
            }
            "codenarc-disable-line" => (Family::Codenarc, line, line),
            "groovylint-disable-line" => (Family::Groovylint, line, line),
            "groovylint-disable-next-line" => (Family::Groovylint, line + 1, line + 1),
            "groovylint-disable" => (Family::Groovylint, line, last),
            "groovylint-enable" => {
                // npm-groovy-lint ends the first open region with the same rules, and only that
                let same = groovylint.get_mut(&rules.sorted());
                if let Some(i) = same.and_then(VecDeque::pop_front) {
                    out[i].to.fill(line);
                }
                continue;
            }
            "groovyfmt-ignore-start" => (Family::Groovyfmt, line, last),
            "codenarc-disable" => (Family::Codenarc, line, last),
            _ => {
                // An end closes the open regions of its family, or those of the rules it names.
                // CodeNarc's rules are on again from its line on.
                let (open, end) = if word == "groovyfmt-ignore-end" {
                    (&mut ignored, line)
                } else {
                    (&mut codenarc, line - 1)
                };
                let closes: Vec<(usize, usize)> = match &rules {
                    Rules::All => std::mem::take(open).into_values().flatten().collect(),
                    Rules::Some(names) => names
                        .iter()
                        .filter_map(|n| open.remove(n))
                        .flatten()
                        .collect(),
                };
                for (i, name) in closes {
                    out[i].to[name] = end;
                }
                continue;
            }
        };
        let open = match word {
            "groovyfmt-ignore-start" => Some(&mut ignored),
            "codenarc-disable" => Some(&mut codenarc),
            _ => None,
        };
        if let Some(open) = open {
            let names = match &rules {
                Rules::All => vec![String::new()],
                Rules::Some(names) => names.clone(),
            };
            for (i, name) in names.into_iter().enumerate() {
                open.entry(name).or_default().push((out.len(), i));
            }
        } else if word == "groovylint-disable" {
            let same = groovylint.entry(rules.sorted()).or_default();
            same.push_back(out.len());
        }
        out.push(Directive::new(n, family, from, to, rules));
    }
    out
}

/// Whether a file's one class is all there is in it: CodeNarc then takes the class's
/// `@SuppressWarnings` for the whole file. A class in it counts as another one, with a name or
/// without, and so does the script that statements and methods outside of a class make.
fn is_one_class(root: Node) -> bool {
    let mut c = root.walk();
    let script = root.named_children(&mut c).any(|n| {
        !n.is_extra()
            && n.kind() != "shebang"
            && !matches!(n.kind(), "import_declaration" | "package_declaration")
            && !is_type(n)
    });
    let mut types = 0;
    if !script {
        crate::preorder(root, |n| {
            types += usize::from(
                is_type(n)
                    || matches!(n.kind(), "object_creation_expression" | "enum_constant")
                        && n.child_by_field_name("body").is_some(),
            );
            types < 2
        });
    }
    types == 1
}

fn is_type(n: Node) -> bool {
    matches!(
        n.kind(),
        "class_declaration"
            | "interface_declaration"
            | "trait_declaration"
            | "enum_declaration"
            | "record_declaration"
            | "annotation_type_declaration"
    )
}

/// `@SuppressWarnings('A')` / `@SuppressWarnings(['A', 'B'])`, covering the declaration it
/// annotates (an import, the package or the file's one class: the whole file).
fn suppress_warnings<'a>(
    src: &str,
    tree: &Lazy<'a>,
    n: Node<'a>,
    last: usize,
    one_class: &dyn std::ops::Deref<Target = bool>,
) -> Option<Directive<'a>> {
    let name = text(n.child_by_field_name("name")?, src);
    if name.rsplit('.').next() != Some("SuppressWarnings") {
        return None;
    }
    let args = n.child_by_field_name("arguments")?;
    let mut names = Vec::new();
    crate::preorder(args, |x| {
        if x.kind() == "string_literal" {
            let t = text(x, src).trim_matches(['\'', '"']);
            names.push(t.to_string());
            return false;
        }
        true
    });
    let all = names.iter().any(|x| x == "all" || x == "CodeNarc");
    let rules = if all { Rules::All } else { Rules::Some(names) };
    let decl = tree.parent(n)?;
    let k = decl.kind();
    let (from, to) = if matches!(k, "import_declaration" | "package_declaration")
        || is_type(decl) && **one_class
    {
        (1, last)
    } else if k.ends_with("_declaration") || k == "enum_constant" {
        (decl.start_position().row + 1, decl.end_position().row + 1)
    } else {
        return None;
    };
    Some(Directive::new(n, Family::Annotation, from, to, rules))
}

#[cfg(test)]
mod tests {
    use crate::lint::lint;

    fn rules(src: &str) -> Vec<(&'static str, usize)> {
        lint(src)
            .expect("parses")
            .into_iter()
            .filter(|v| !crate::lint::themes::themed(v.rule))
            .map(|v| (v.rule, v.line))
            .collect()
    }

    #[test]
    fn ignore_comments_cover_their_line_or_the_next() {
        let src = "import a.B // groovyfmt-ignore\n// groovyfmt-ignore UnusedImport\nimport a.C\nimport a.D // groovyfmt-ignore DuplicateImport\nx = 1; // groovyfmt-ignore UnusedImport, UnnecessarySemicolon -- generated\ny = 2;\n";
        assert_eq!(
            rules(src),
            vec![
                ("UnusedImport", 4),
                ("UnusedSuppression", 4),
                ("UnusedSuppression", 5),
                ("UnnecessarySemicolon", 6)
            ]
        );
        // block comments too; prose that merely starts with the word is no directive
        let src = "import a.B /* groovyfmt-ignore */\nimport a.C // groovyfmt-ignored by us\n";
        assert_eq!(rules(src), vec![("UnusedImport", 2)]);
    }

    #[test]
    fn regions() {
        let src = "// groovyfmt-ignore-start UnusedImport\nimport a.B\nx = 1;\n// groovyfmt-ignore-end\nimport a.C\n// groovyfmt-ignore-start\ny = 2;\n";
        assert_eq!(
            rules(src),
            vec![("UnnecessarySemicolon", 3), ("UnusedImport", 5)]
        );
    }

    #[test]
    fn codenarc_comments() {
        let src = "// codenarc-disable UnusedImport, OwnRule\nimport a.B\n// codenarc-enable UnusedImport, OwnRule\nimport a.C\nx = 1; /* codenarc-disable-line */\n/* codenarc-disable */\ny = 2;\n/* codenarc-enable */\nz = 3;\n";
        assert_eq!(
            rules(src),
            vec![("UnusedImport", 4), ("UnnecessarySemicolon", 9)]
        );
    }

    #[test]
    fn groovylint_comments() {
        // the next line, this line, a category, a list, and `all`
        let src = "// groovylint-disable-next-line UnusedImport\nimport a.B\nimport a.C // groovylint-disable-line imports.UnusedImport, NoSuchRule\nimport a.D // groovylint-disable-line\n/* groovylint-disable-next-line all */\nimport a.E\nimport a.F // groovylint-disable-line DeadCode\nimport a.G // groovylint-disabled by us\n";
        assert_eq!(
            rules(src),
            vec![
                ("UnusedImport", 7),
                ("UnusedSuppression", 7),
                ("UnusedImport", 8)
            ]
        );
        // npm-groovy-lint reads line by line, so also within a longer comment
        let src = "import a.A\n/*\n * Tears down.\n\ngroovylint-disable UnusedImport\n*/\nimport a.B\n/* one\n   groovylint-enable UnusedImport */\nimport a.C\n";
        assert_eq!(rules(src), vec![("UnusedImport", 1), ("UnusedImport", 10)]);
        // only an enable with the same rules ends a region, and only one of them
        let src = "/* groovylint-disable UnusedImport, DeadCode */\nimport a.B\n// groovylint-enable\nimport a.C\n// groovylint-enable DeadCode, UnusedImport\nimport a.D\n// groovylint-disable\nimport a.E\nx = 1;\n// groovylint-enable all\ny = 1;\n// groovylint-disable\nz = 1;\n";
        assert_eq!(
            rules(src),
            vec![
                // DeadCode had nothing to suppress
                ("UnusedSuppression", 1),
                ("UnusedImport", 6),
                ("UnnecessarySemicolon", 11)
            ]
        );
        // codenarc-enable is another tool's
        let src = "// groovylint-disable\nimport a.B\n// codenarc-enable\nimport a.C\n";
        assert_eq!(rules(src), vec![]);
    }

    /// CodeNarc reports an unused parameter on the line of its method.
    #[test]
    fn a_comment_above_a_method_covers_its_parameters() {
        let of = |src: &str| crate::lint::themes::tests::lines(src, "UnusedMethodParameter");
        let method = "def m(a,\n      b) {\n  c()\n}\ndef n(d) {\n}\n";
        assert_eq!(of(method), vec![1, 2, 5]);
        for c in [
            "// groovylint-disable-next-line UnusedMethodParameter\n",
            "// groovylint-disable-next-line\n",
        ] {
            assert_eq!(of(&format!("{c}{method}")), vec![6], "{c}");
        }
        let src = method.replacen(
            "(a,",
            "(a, // codenarc-disable-line UnusedMethodParameter",
            1,
        );
        assert_eq!(of(&src), vec![5]);
        // the body is not covered
        let src = "// groovylint-disable-next-line\ndef m(a,\n      b) {\n  def n = { c(); }\n  c();\n}\n";
        assert!(rules(src).contains(&("UnnecessarySemicolon", 5)));
    }

    #[test]
    fn suppress_warnings_annotations() {
        let src = "@SuppressWarnings('UnusedPrivateField')\nclass A {\n  private int a\n}\nclass B {\n  @SuppressWarnings(['UnusedPrivateField', 'unchecked'])\n  private int b\n  private int c\n}\n@SuppressWarnings('all')\nclass C {\n  private int d\n}\n@SuppressWarnings('CodeNarc')\nclass D {\n  private int e\n}\n";
        assert_eq!(rules(src), vec![("UnusedPrivateField", 8)]);
        // on an import: the whole file
        let src = "@SuppressWarnings('UnusedImport')\nimport a.B\nimport a.C\n";
        assert_eq!(rules(src), vec![]);
        // #117: a DSL delegate's private members, on the method or the class
        let src = "class Site {\n  @SuppressWarnings('UnusedPrivateMethod')\n  private void page() { }\n  private void gone() { }\n}\n@SuppressWarnings(['UnusedPrivateMethod', 'UnusedPrivateField'])\nclass Dsl {\n  private int n\n  private void entry() { }\n}\n";
        assert_eq!(rules(src), vec![("UnusedPrivateMethod", 4)]);
    }

    /// A rule named twice is used twice.
    /// CodeNarc's name for a rule that has another here.
    #[test]
    fn a_rule_by_its_name_in_codenarc() {
        let spec = |with: &str, on: &str| {
            format!(
                "class A extends Specification {{\n  {on}\n  def \"a\"() {{\n    expect:\n    if (b) {{\n      {with}\n      c == 1\n    }}\n  }}\n}}\n"
            )
        };
        assert_eq!(rules(&spec("", "")), [("SpockUnassertedCondition", 7)]);
        for name in ["SpockMissingAssert", "SpockUnassertedCondition"] {
            for with in [
                "// groovyfmt-ignore",
                "// groovylint-disable-next-line",
                "// groovylint-disable",
                "// codenarc-disable",
            ] {
                assert_eq!(rules(&spec(&format!("{with} {name}"), "")), [], "{with}");
            }
            let on = format!("@SuppressWarnings('{name}')");
            assert_eq!(rules(&spec("", &on)), [], "{on}");
        }
        assert_eq!(
            rules(&spec(
                "// groovylint-disable-next-line spock.SpockMissingAssert",
                ""
            )),
            []
        );
        // one that suppresses nothing
        let unused =
            "// groovyfmt-ignore SpockMissingAssert\na()\n// codenarc-disable SpockMissingAssert\n";
        assert_eq!(
            rules(unused),
            [("UnusedSuppression", 1), ("UnusedSuppression", 3)]
        );
    }

    #[test]
    fn a_rule_named_twice() {
        let src =
            "// groovyfmt-ignore UnusedImport, basic.UnusedImport, UnusedImport\nimport a.B\n";
        assert_eq!(rules(src), vec![]);
        let src = "import a.B\n// codenarc-disable UnusedImport, DeadCode\nimport a.C\n// codenarc-enable DeadCode\nimport a.D\n// codenarc-enable UnusedImport\nimport a.E\n";
        let lines: Vec<usize> = rules(src)
            .iter()
            .map(|r| r.1)
            .filter(|l| l % 2 == 1)
            .collect();
        assert_eq!(lines, vec![1, 7]);
        // and groovyfmt's own: an end with a name ends that rule, a bare one all of them
        let src = "// groovyfmt-ignore-start UnusedImport, UnnecessarySemicolon\nimport a.B;\n// groovyfmt-ignore-end UnusedImport\nimport a.C;\n// groovyfmt-ignore-end\nimport a.D;\n";
        let mut got = rules(src);
        got.sort_by_key(|r| (r.1, r.0));
        assert_eq!(
            got,
            vec![
                ("UnusedImport", 4),
                ("UnnecessarySemicolon", 6),
                ("UnusedImport", 6)
            ]
        );
    }

    /// What is on its line, before or after it, decides what a groovyfmt-ignore covers.
    #[test]
    fn code_on_the_line_of_an_ignore_comment() {
        for (src, left) in [
            (
                "/* groovyfmt-ignore UnusedImport */ import a.B\nimport a.C\n",
                vec![2],
            ),
            (
                "  /* groovyfmt-ignore UnusedImport */\nimport a.B\nimport a.C\n",
                vec![3],
            ),
            // over two lines: from its end
            (
                "/* groovyfmt-ignore UnusedImport\n   for its side effect */\nimport a.B\nimport a.C\n",
                vec![4],
            ),
            (
                "/*\n * a\n */\n/*\n groovyfmt-ignore UnusedImport\n */\nimport a.B\nimport a.C\n",
                vec![8],
            ),
            (
                "/* groovyfmt-ignore UnusedImport\n */ import a.B\nimport a.C\n",
                vec![3],
            ),
            (
                "import a.B /* groovyfmt-ignore UnusedImport\n */\nimport a.C\n",
                vec![3],
            ),
            // a byte order mark is no code
            (
                "\u{feff}// groovyfmt-ignore UnusedImport\nimport a.B\nimport a.C\n",
                vec![3],
            ),
            (
                "\u{feff}import a.B // groovyfmt-ignore UnusedImport\nimport a.C\n",
                vec![2],
            ),
            // a colon after the word
            (
                "import a.B // groovyfmt-ignore: UnusedImport\nimport a.C\n",
                vec![2],
            ),
            (
                "// groovyfmt-ignore-start: UnusedImport\nimport a.B\n// groovyfmt-ignore-end\nimport a.C\n",
                vec![4],
            ),
            // another comment is no code
            (
                "/* groovyfmt-ignore UnusedImport */ /* groovyfmt-ignore UnnecessarySemicolon */ // b\nimport a.B;\nimport a.C\n",
                vec![3],
            ),
        ] {
            let got: Vec<usize> = rules(src).iter().map(|r| r.1).collect();
            assert_eq!(got, left, "{src}");
        }
    }

    /// What CodeNarc 4.0.0 reports with these, line by line.
    #[test]
    fn codenarc_suppressions_as_in_codenarc() {
        let import = "UnusedImport";
        let semicolon = "UnnecessarySemicolon";
        for (src, left) in [
            // an enable ends only the rules it names, and before its line
            (
                "// codenarc-disable UnusedImport, UnnecessarySemicolon\nimport a.A;\n// codenarc-enable UnnecessarySemicolon\nimport a.B;\nimport a.C;\n// codenarc-enable\nimport a.D;\n",
                vec![(semicolon, 4), (semicolon, 5), (import, 7), (semicolon, 7)],
            ),
            (
                "// codenarc-disable UnusedImport\nimport a.A\nimport a.B // codenarc-enable UnusedImport\nimport a.C\n",
                vec![(import, 3), (import, 4)],
            ),
            (
                "// codenarc-disable\nimport a.A\n// codenarc-enable UnusedImport\nimport a.B\n// codenarc-enable\nimport a.C\n",
                vec![(import, 6)],
            ),
            (
                "// codenarc-disable UnusedImport\n// codenarc-disable UnusedImport\nimport a.A\n// codenarc-enable UnusedImport\nimport a.B\n",
                vec![(import, 5)],
            ),
            // anywhere in a comment, on any of its lines
            (
                "import a.B // NOPMD codenarc-disable-line UnusedImport\nimport a.C\n",
                vec![(import, 2)],
            ),
            (
                "import a.B // codenarc-disable-line: UnusedImport\nimport a.C // codenarc-disable-lines\nimport a.D // codenarc-disable-line UnusedImport--why\n",
                vec![(import, 1), (import, 2)],
            ),
            (
                "/* one\n * codenarc-disable UnusedImport\n */\nimport a.A\n/*\n codenarc-enable UnusedImport */\nimport a.B\n",
                vec![(import, 7)],
            ),
        ] {
            let mut got = rules(src);
            got.retain(|r| r.0 != "UnusedSuppression");
            got.sort_by_key(|r| (r.1, r.0 == semicolon));
            assert_eq!(got, left, "{src}");
        }
    }

    /// The same for `@SuppressWarnings`: the file of a single class is suppressed as a whole.
    #[test]
    fn suppress_warnings_as_in_codenarc() {
        let on = "import a.b.C\n@SuppressWarnings('UnusedImport')\n";
        for one in [
            "class A { }\n",
            "class A { }\n\nimport a.b.D\n",
            "class A { def c = { 1 } }\n",
            "enum A { X, Y }\n",
            "interface A { }\n",
            "trait A { }\n",
            "@interface A { }\n",
            "record A(int x) { }\n",
        ] {
            assert_eq!(rules(&format!("{on}{one}")), vec![], "{one}");
        }
        for more in [
            "class A { }\nclass B { }\n",
            "class A { class B { } }\n",
            "class A { def x = new Object() { } }\n",
            "class A { }\nprintln 1\n",
            "class A { }\ndef f() { 1 }\n",
            "enum A { X, Y { int z() { 1 } }; int z() { 0 } }\n",
        ] {
            let got = rules(&format!("{on}{more}"));
            assert!(got.contains(&("UnusedImport", 1)), "{more}");
        }
        let src = "import a.b.C\nclass A { @SuppressWarnings('UnusedImport') int x }\n";
        assert!(rules(src).contains(&("UnusedImport", 1)));
        // the package: the whole file
        let src = "@SuppressWarnings('UnusedImport')\npackage p\nimport a.b.C\nclass A { }\nclass B { }\n";
        assert_eq!(rules(src), vec![]);
        // an enum constant
        let src = "enum A {\n  @SuppressWarnings('UnusedPrivateField')\n  X { private int a },\n  Y { private int b }\n}\n";
        assert_eq!(rules(src), vec![("UnusedPrivateField", 4)]);
    }

    #[test]
    fn unused_suppressions() {
        let src = "// groovyfmt-ignore\nrun 1\nrun 2 // groovyfmt-ignore UnusedImport, NoSuchRule\n// codenarc-disable-line UnusedImport, OwnRule\n@SuppressWarnings(['unchecked', 'UnusedPrivateField'])\nclass A { }\n@SuppressWarnings('all')\nclass B { }\n";
        let v = crate::lint::themes::tests::unthemed(src);
        let got: Vec<_> = v.iter().map(|v| (v.rule, v.line)).collect();
        assert_eq!(
            got,
            vec![
                ("UnusedSuppression", 1),
                ("UnusedSuppression", 3),
                ("UnusedSuppression", 4),
                ("UnusedSuppression", 5)
            ]
        );
        assert!(
            v[1].message.contains("UnusedImport, NoSuchRule"),
            "{}",
            v[1].message
        );
        assert!(
            v[2].message.contains("of UnusedImport matches"),
            "{}",
            v[2].message
        );
    }
}
