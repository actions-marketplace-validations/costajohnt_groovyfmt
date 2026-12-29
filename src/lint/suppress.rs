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

use super::{Rule, Violation, at, quoted};
use crate::text;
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

/// The rules a directive names: all of them, or a list with whether each suppressed
/// anything.
enum Rules {
    All(bool),
    Some(Vec<(String, bool)>),
}

impl Rules {
    /// `A, B -- why`: the names before an optional ` -- ` and the reason after it.
    fn parse(list: &str) -> Rules {
        let list = list.split(" -- ").next().unwrap_or("");
        let names: Vec<(String, bool)> = list
            .split([',', ' ', '\t'])
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(|s| (s.to_string(), false))
            .collect();
        if names.is_empty() {
            Rules::All(false)
        } else {
            Rules::Some(names)
        }
    }

    /// Whether both name the same rules, in any order.
    fn same(&self, other: &Rules) -> bool {
        match (self, other) {
            (Rules::All(_), Rules::All(_)) => true,
            (Rules::Some(a), Rules::Some(b)) => {
                a.len() == b.len() && a.iter().all(|(x, _)| b.iter().any(|(y, _)| x == y))
            }
            _ => false,
        }
    }

    /// Whether this covers `rule`, marking the name used if so.
    fn take(&mut self, rule: &str) -> bool {
        match self {
            Rules::All(used) => {
                *used = true;
                true
            }
            Rules::Some(names) => names.iter_mut().any(|(n, used)| {
                let hit = bare(n) == rule;
                *used |= hit;
                hit
            }),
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

pub(super) fn apply(src: &str, nodes: &[Node], v: &mut Vec<Violation>) {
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
    let mut ds = directives(src, nodes);
    if ds.is_empty() {
        return;
    }
    v.retain(|x| {
        // every directive covering the report counts as used, so none is called unused
        // because an outer one got there first
        let mut hit = false;
        for d in ds.iter_mut() {
            let lines = d.from..=d.to;
            let theirs = d.family != Family::Groovyfmt;
            if lines.contains(&x.line)
                || theirs && x.method_line.is_some_and(|l| lines.contains(&l))
            {
                hit |= d.rules.take(x.rule);
            }
        }
        !hit
    });
    for d in &ds {
        let unused: Vec<&str> = match &d.rules {
            // a bare `codenarc-disable` or `@SuppressWarnings('all')` serves CodeNarc and
            // the compiler too, so only groovyfmt's own are judged
            Rules::All(false) if d.family == Family::Groovyfmt => vec!["any rule"],
            Rules::All(_) => vec![],
            Rules::Some(names) => names
                .iter()
                .filter(|(n, used)| {
                    !used
                        && (d.family == Family::Groovyfmt
                            || super::RULES.iter().any(|r| r.name == bare(n)))
                })
                .map(|(n, _)| n.as_str())
                .collect(),
        };
        if !unused.is_empty() {
            v.push(at(
                d.node,
                "UnusedSuppression",
                format!(
                    "This suppression of {} matches no report; remove it (or fix the rule name)",
                    quoted(&unused.join(", "))
                ),
            ));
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

fn directives<'a>(src: &'a str, nodes: &[Node<'a>]) -> Vec<Directive<'a>> {
    let last = src.split('\n').count();
    let mut out: Vec<Directive> = Vec::new();
    // open regions, by family: indexes into `out`
    let mut open: Vec<usize> = Vec::new();
    for (n, line, comment) in nodes.iter().flat_map(|&n| comments(src, n)) {
        if n.kind() == "annotation" {
            if let Some(d) = suppress_warnings(src, n, last) {
                out.push(d);
            }
            continue;
        }
        let Some((word, rest)) = directive(comment) else {
            continue;
        };
        let mut rules = Rules::parse(rest);
        if word.starts_with("groovylint-")
            && matches!(&rules, Rules::Some(names) if names[0].0 == "all")
        {
            rules = Rules::All(false);
        }
        let (family, from, to) = match word {
            "groovyfmt-ignore" => {
                let alone = src[..n.start_byte()]
                    .rsplit('\n')
                    .next()
                    .is_some_and(|before| before.trim().is_empty());
                let l = if alone { line + 1 } else { line };
                (Family::Groovyfmt, l, l)
            }
            "codenarc-disable-line" => (Family::Codenarc, line, line),
            "groovylint-disable-line" => (Family::Groovylint, line, line),
            "groovylint-disable-next-line" => (Family::Groovylint, line + 1, line + 1),
            "groovylint-disable" => (Family::Groovylint, line, last),
            "groovylint-enable" => {
                // npm-groovy-lint ends the first open region with the same rules, and only that
                if let Some(k) = open
                    .iter()
                    .position(|&i| out[i].family == Family::Groovylint && out[i].rules.same(&rules))
                {
                    out[open.remove(k)].to = line;
                }
                continue;
            }
            "groovyfmt-ignore-start" => (Family::Groovyfmt, line, last),
            "codenarc-disable" => (Family::Codenarc, line, last),
            _ => {
                // an end: closes the open regions of its family (those naming its rules,
                // when it names any)
                let family = if word == "groovyfmt-ignore-end" {
                    Family::Groovyfmt
                } else {
                    Family::Codenarc
                };
                open.retain(|&i| {
                    let d = &mut out[i];
                    let closes = d.family == family
                        && match (&rules, &d.rules) {
                            (Rules::All(_), _) => true,
                            (Rules::Some(names), Rules::Some(theirs)) => names
                                .iter()
                                .any(|(n, _)| theirs.iter().any(|(t, _)| t == n)),
                            (Rules::Some(_), Rules::All(_)) => false,
                        };
                    if closes {
                        d.to = line;
                    }
                    !closes
                });
                continue;
            }
        };
        if matches!(
            word,
            "groovyfmt-ignore-start" | "codenarc-disable" | "groovylint-disable"
        ) {
            open.push(out.len());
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
fn suppress_warnings<'a>(src: &str, n: Node<'a>, last: usize) -> Option<Directive<'a>> {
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
    let rules = if all {
        Rules::All(false)
    } else {
        Rules::Some(names.into_iter().map(|x| (x, false)).collect())
    };
    let decl = n.parent()?;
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
