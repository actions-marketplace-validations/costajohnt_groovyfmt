//! Suppressing reports from the source: comments and `@SuppressWarnings`, applied to a file's
//! violations inside `lint_file`, so the CLI, `--fix` and the language server all see the same
//! result.
//!
//! - `// groovyfmt-ignore [Rule, ...]` on a line with code: that line; alone on its line: the
//!   next line.
//! - `// groovyfmt-ignore-start [Rule, ...]` up to `// groovyfmt-ignore-end` (or the end of
//!   the file).
//! - CodeNarc's own: `codenarc-disable [Rule, ...]` up to `codenarc-enable [Rule, ...]` (or the
//!   end of the file), `codenarc-disable-line [Rule, ...]` for its line, and
//!   `@SuppressWarnings('Rule')` / `@SuppressWarnings(['A', 'B'])` on a class, method,
//!   constructor, field or variable for that declaration (on an import: the whole file),
//!   with `'all'` or `'CodeNarc'` for every rule.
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

/// A rule's name without the category npm-groovy-lint can have in front: `basic.DeadCode`.
fn bare(name: &str) -> &str {
    name.rsplit('.').next().unwrap_or(name)
}

#[derive(Clone, Copy, PartialEq)]
enum Family {
    Groovyfmt,
    Codenarc,
    Groovylint,
    Annotation,
}

/// One directive: the lines it covers (1-based, inclusive) and its rules.
struct Directive<'a> {
    node: Node<'a>,
    family: Family,
    from: usize,
    to: usize,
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
        let mut add = |name| {
            let lines = covers.entry((theirs, name)).or_default();
            lines.push((d.from, d.to));
        };
        match &d.rules {
            Rules::All => add(""),
            Rules::Some(names) => names.iter().for_each(|n| add(bare(n))),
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

impl Directive<'_> {
    /// Whether it covers a report of `rule`, or any report for `""`.
    fn takes(&self, rule: &str, places: &Places) -> bool {
        let within = |lines: &HashMap<&str, Vec<usize>>| {
            lines.get(rule).is_some_and(|lines| {
                let next = lines.partition_point(|&l| l < self.from);
                lines.get(next).is_some_and(|&l| l <= self.to)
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
            Rules::All => (ours && !self.takes("", places)).then(|| "any rule".into()),
            Rules::Some(names) => {
                let unused: Vec<&str> = names
                    .iter()
                    .filter(|n| !self.takes(bare(n), places))
                    .filter(|n| ours || super::RULES.iter().any(|r| r.name == bare(n)))
                    .map(String::as_str)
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

/// The texts of a node that can hold a directive, each with its line: a comment's text, and for
/// npm-groovy-lint, which reads line by line, also each later line of a block comment.
fn comments<'a>(src: &'a str, n: Node<'a>) -> impl Iterator<Item = (Node<'a>, usize, &'a str)> {
    let line = n.start_position().row + 1;
    let (first, rest) = if n.kind() == "block_comment" && text(n, src).contains("groovylint-") {
        let t = text(n, src);
        (t.lines().next().unwrap_or(t), t)
    } else {
        ("", "")
    };
    let whole = if rest.is_empty() {
        body(n, src)
    } else {
        first.trim_start_matches("/*").trim_end_matches("*/").trim()
    };
    let later = rest.lines().enumerate().skip(1);
    std::iter::once((n, line, whole)).chain(later.filter_map(move |(i, l)| {
        let l = l.trim_end().trim_end_matches("*/").trim();
        l.starts_with("groovylint-").then_some((n, line + i, l))
    }))
}

/// The directive word a comment starts with, and the rest.
fn directive(b: &str) -> Option<(&str, &str)> {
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
        // a whole word: `groovyfmt-ignored` is prose
        (rest.is_empty() || rest.starts_with([' ', '\t', ','])).then_some((*w, rest))
    })
}

/// The regions of a family that are open, as indexes into the directives, by each name they
/// have (`""` for all rules), so that an end looks only at those it closes. A region with
/// several names stays under the others when one of them closes it.
type Open = HashMap<String, Vec<usize>>;

fn directives<'a>(src: &'a str, tree: &Lazy<'a>, nodes: &[Node<'a>]) -> Vec<Directive<'a>> {
    let last = src.split('\n').count();
    let mut out: Vec<Directive> = Vec::new();
    let mut ignored = Open::new();
    let mut codenarc = Open::new();
    // npm-groovy-lint's, by all their names
    let mut groovylint: HashMap<Vec<String>, VecDeque<usize>> = HashMap::new();
    for (n, line, comment) in nodes.iter().flat_map(|&n| comments(src, n)) {
        if n.kind() == "annotation" {
            if let Some(d) = suppress_warnings(src, tree, n, last) {
                out.push(d);
            }
            continue;
        }
        let Some((word, rest)) = directive(comment) else {
            continue;
        };
        let mut rules = Rules::parse(rest);
        if word.starts_with("groovylint-")
            && matches!(&rules, Rules::Some(names) if names[0] == "all")
        {
            rules = Rules::All;
        }
        let (family, from, to) = match word {
            "groovyfmt-ignore" => {
                let mut before = src[..n.start_byte()].chars().rev();
                let alone = before
                    .find(|c| *c == '\n' || !c.is_whitespace())
                    .is_none_or(|c| c == '\n');
                let l = if alone { line + 1 } else { line };
                (Family::Groovyfmt, l, l)
            }
            "codenarc-disable-line" => (Family::Codenarc, line, line),
            "groovylint-disable-line" => (Family::Groovylint, line, line),
            "groovylint-disable-next-line" => (Family::Groovylint, line + 1, line + 1),
            "groovylint-disable" => (Family::Groovylint, line, last),
            "groovylint-enable" => {
                // npm-groovy-lint ends the first open region with the same rules, and only that
                let same = groovylint.get_mut(&rules.sorted());
                if let Some(i) = same.and_then(VecDeque::pop_front) {
                    out[i].to = line;
                }
                continue;
            }
            "groovyfmt-ignore-start" => (Family::Groovyfmt, line, last),
            "codenarc-disable" => (Family::Codenarc, line, last),
            _ => {
                // an end: closes the open regions of its family (those naming its rules,
                // when it names any)
                let open = if word == "groovyfmt-ignore-end" {
                    &mut ignored
                } else {
                    &mut codenarc
                };
                let closes: Vec<usize> = match &rules {
                    Rules::All => std::mem::take(open).into_values().flatten().collect(),
                    Rules::Some(names) => names
                        .iter()
                        .filter_map(|n| open.remove(n))
                        .flatten()
                        .collect(),
                };
                for i in closes {
                    // the first end counts
                    out[i].to = out[i].to.min(line);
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
            for name in names {
                open.entry(name).or_default().push(out.len());
            }
        } else if word == "groovylint-disable" {
            let same = groovylint.entry(rules.sorted()).or_default();
            same.push_back(out.len());
        }
        out.push(Directive {
            node: n,
            family,
            from,
            to,
            rules,
        });
    }
    out
}

/// `@SuppressWarnings('A')` / `@SuppressWarnings(['A', 'B'])`, covering the declaration it
/// annotates (an import: the whole file).
fn suppress_warnings<'a>(
    src: &str,
    tree: &Lazy<'a>,
    n: Node<'a>,
    last: usize,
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
    let (from, to) = if decl.kind() == "import_declaration" {
        (1, last)
    } else if decl.kind().ends_with("_declaration") {
        (decl.start_position().row + 1, decl.end_position().row + 1)
    } else {
        return None;
    };
    Some(Directive {
        node: n,
        family: Family::Annotation,
        from,
        to,
        rules,
    })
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
        let src = "// codenarc-disable UnusedImport, GrailsStatelessService\nimport a.B\n// codenarc-enable UnusedImport, GrailsStatelessService\nimport a.C\nx = 1; /* codenarc-disable-line */\n/* codenarc-disable */\ny = 2;\n/* codenarc-enable */\nz = 3;\n";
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
        assert_eq!(lines, vec![1, 5, 7]);
    }

    #[test]
    fn unused_suppressions() {
        let src = "// groovyfmt-ignore\nrun 1\nrun 2 // groovyfmt-ignore UnusedImport, NoSuchRule\n// codenarc-disable-line UnusedImport, GrailsStatelessService\n@SuppressWarnings(['unchecked', 'UnusedPrivateField'])\nclass A { }\n@SuppressWarnings('all')\nclass B { }\n";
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
