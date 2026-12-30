//! CodeNarc rules on blank lines, line breaks in closures, tabs and trailing commas: the
//! layout that formatting leaves as it is. A layout rule is here only when it can't fight the
//! formatter: what it asks for, formatting keeps. The CodeNarc rules on the spaces within a
//! line have no counterpart, since `normalize_spacing` does what they ask
//! (`codenarc::FORMATTER`), but for the two on the spaces around a comment's `//` or `/*`,
//! which formatting never changes.
//!
//! These rules look at lines, not only at nodes, so they have a pass of their own, which runs
//! only when one of them is on.

use super::options::{Opt, Options, Preset, RuleOptions};
use super::themes::On;
use super::{Edit, Rule, Violation};
use crate::kind;
use std::cell::OnceCell;
use std::ops::Range;
use tree_sitter::Node;

const AFTER_DELIMITER: &str = "SpaceAfterCommentDelimiter";
const BEFORE_DELIMITER: &str = "SpaceBeforeCommentDelimiter";

pub(super) const RULES: &[Rule] = &[
    // Layout (src/lint/layout.rs)
    Rule {
        name: "BlankLineBeforePackage",
        default: false,
        description: "a blank line before the `package` line, outside a comment",
        why: "A house style: the file starts with its package, or with a comment right above it. Many projects leave a blank line after a license header, so the rule is off by default.",
        bad: "// Copyright Example\n\npackage a.b\n\nclass A { }",
        good: "// Copyright Example\npackage a.b\n\nclass A { }",
        fixable: true,
    },
    Rule {
        name: "BlockEndsWithBlankLine",
        default: false,
        description: "a blank line before the `}` of a block, closure or `switch`",
        why: "The brace already ends the block, so the blank line is left over from an edit. A matter of style, so the rule is off by default.",
        bad: "def f() {\n    g()\n\n}",
        good: "def f() {\n    g()\n}",
        fixable: true,
    },
    Rule {
        name: "BlockStartsWithBlankLine",
        default: false,
        description: "a blank line after the `{` (or the `->`) of a block, closure or `switch`",
        why: "The brace already starts the block, so the blank line is left over from an edit. A matter of style, so the rule is off by default.",
        bad: "def f() {\n\n    g()\n}",
        good: "def f() {\n    g()\n}",
        fixable: true,
    },
    Rule {
        name: "ClassEndsWithBlankLine",
        default: false,
        description: "a class whose last member has no blank line after it; not a class on one line, or with nothing in it",
        why: "A house style that sets the last member apart from the `}`. Most projects do without, so the rule is off by default.",
        bad: "class A {\n\n    int x\n}",
        good: "class A {\n\n    int x\n\n}",
        fixable: true,
    },
    Rule {
        name: "ClassStartsWithBlankLine",
        default: false,
        description: "a class whose first member has no blank line before it; not a class on one line, or with nothing in it",
        why: "A house style that sets the first member apart from the class's name. Many projects do without, so the rule is off by default.",
        bad: "class A {\n    int x\n}",
        good: "class A {\n\n    int x\n}",
        fixable: true,
    },
    Rule {
        name: "ClosureStatementOnOpeningLineOfMultipleLineClosure",
        default: false,
        description: "a closure of several lines with a statement on the line of its `{`",
        why: "The first statement is easily overlooked beside the parameters. A matter of style, so the rule is off by default.",
        bad: "names.each { name -> println name\n    count++\n}",
        good: "names.each { name ->\n    println name\n    count++\n}",
        fixable: true,
    },
    Rule {
        name: "MissingBlankLineAfterImports",
        default: false,
        description: "no blank line after the last import",
        why: "The blank line shows where the code starts. A matter of style, so the rule is off by default.",
        bad: "import a.B\nclass C extends B { }",
        good: "import a.B\n\nclass C extends B { }",
        fixable: true,
    },
    Rule {
        name: "MissingBlankLineAfterPackage",
        default: false,
        description: "no blank line after the `package` line",
        why: "The blank line sets the package apart from the imports. A matter of style, so the rule is off by default.",
        bad: "package a.b\nimport a.C\n\nclass D extends C { }",
        good: "package a.b\n\nimport a.C\n\nclass D extends C { }",
        fixable: true,
    },
    Rule {
        name: "MissingBlankLineBeforeAnnotatedField",
        default: false,
        description: "a field with an annotation on a line above it, and no blank line (or comment) before that; not the first member of its class",
        why: "Without the blank line the annotation is easily read as part of the member before it. A matter of style, so the rule is off by default.",
        bad: "class A {\n    int x\n    @Lazy\n    List y = load()\n}",
        good: "class A {\n    int x\n\n    @Lazy\n    List y = load()\n}",
        fixable: true,
    },
    Rule {
        name: "NoTabCharacter",
        default: false,
        description: "a tab anywhere in the file, reported once, at the first",
        why: "A tab is as wide as each editor makes it. Formatting replaces the ones in indentation (unless `use_tabs` is set), and with `normalize_spacing` those between tokens; one in a string or a comment is part of its text and stays. A house style, so the rule is off by default.",
        bad: "def row = 'a\tb'",
        good: "def row = 'a\\tb'",
        fixable: false,
    },
    Rule {
        name: AFTER_DELIMITER,
        default: false,
        description: "a comment whose text starts right after the `//`, `/*` or `/**`",
        why: "The space sets the text apart, and most projects write it. Commented-out code is reported as well. A matter of style, so the rule is off by default.",
        bad: "def total = 0 //in cents",
        good: "def total = 0 // in cents",
        fixable: true,
    },
    Rule {
        name: BEFORE_DELIMITER,
        default: false,
        description: "a comment right after code, without a space before its `//`, `/*` or `/**`",
        why: "The space sets the comment apart from the code. A matter of style, so the rule is off by default.",
        bad: "def total = 0// in cents",
        good: "def total = 0 // in cents",
        fixable: true,
    },
    Rule {
        name: "TrailingComma",
        default: false,
        description: "a list or map of several lines and more than one element, with its `]` on a line of its own and no comma after the last element",
        why: "With the comma, adding an element changes one line of the diff, not two. A matter of style, so the rule is off by default.",
        bad: "def ports = [\n    http: 80,\n    https: 443\n]",
        good: "def ports = [\n    http: 80,\n    https: 443,\n]",
        fixable: true,
    },
];

const BLANK_LINE: [Opt; 3] = [
    Opt {
        name: "blankLineRequired",
        default: Preset::Bool(true),
        about: "`false`: report a blank line there instead of a missing one",
    },
    Opt {
        name: "ignoreInnerClasses",
        default: Preset::Bool(false),
        about: "leave classes in other classes alone, and those without a name",
    },
    Opt {
        name: "ignoreSingleLineClasses",
        default: Preset::Bool(true),
        about: "`false`: with `blankLineRequired`, report classes on one line as well",
    },
];

pub(super) const OPTIONS: &[RuleOptions] = &[
    RuleOptions {
        rule: "ClassEndsWithBlankLine",
        options: &BLANK_LINE,
    },
    RuleOptions {
        rule: "ClassStartsWithBlankLine",
        options: &BLANK_LINE,
    },
    RuleOptions {
        rule: "TrailingComma",
        options: &[
            Opt {
                name: "checkList",
                default: Preset::Bool(true),
                about: "look at lists",
            },
            Opt {
                name: "checkMap",
                default: Preset::Bool(true),
                about: "look at maps",
            },
            Opt {
                name: "ignoreSingleElementList",
                default: Preset::Bool(true),
                about: "leave lists of one element alone",
            },
            Opt {
                name: "ignoreSingleElementMap",
                default: Preset::Bool(true),
                about: "leave maps of one entry alone",
            },
        ],
    },
];

/// Whether `rule` is one of these: another fix may add or take away what they report, as when
/// the last import goes.
pub(super) fn holds(rule: &str) -> bool {
    RULES.iter().any(|r| r.name == rule)
}

/// How many edits that rewrite a stretch of code may lie in each other. Each holds the text of
/// those in it, and one is made per round of `--fix`.
pub(super) const MAX_NESTED: usize = 16;

/// A file's lines, by row.
pub(super) struct Lines<'s, 't> {
    pub src: &'s str,
    /// Where each starts, with the end of the file after the last.
    starts: Vec<usize>,
    /// Its first byte that isn't whitespace; `None` for a blank line.
    first: Vec<Option<usize>>,
    pub nodes: &'s [Node<'t>],
    /// The rows that start inside a string or a comment.
    inside: OnceCell<Vec<bool>>,
    unit: OnceCell<&'s str>,
}

impl<'s, 't> Lines<'s, 't> {
    /// `nodes`: all of the file's, in preorder.
    pub fn new(src: &'s str, nodes: &'s [Node<'t>]) -> Lines<'s, 't> {
        let (mut starts, mut first) = (Vec::new(), Vec::new());
        let mut at = 0;
        for line in src.split_inclusive('\n') {
            starts.push(at);
            let i = line.bytes().position(|b| !b.is_ascii_whitespace());
            first.push(i.map(|i| at + i));
            at += line.len();
        }
        starts.push(at);
        Lines {
            src,
            starts,
            first,
            nodes,
            inside: OnceCell::new(),
            unit: OnceCell::new(),
        }
    }

    /// Whether `row` is a line with nothing on it. The end of the file is none.
    fn blank(&self, row: usize) -> bool {
        self.first.get(row).is_some_and(Option::is_none)
    }

    /// Whether `row` is a line with something on it.
    fn filled(&self, row: usize) -> bool {
        self.first.get(row).is_some_and(Option::is_some)
    }

    /// Whether `n` is the first thing on its line.
    fn leads(&self, n: Node) -> bool {
        self.first[n.start_position().row] == Some(n.start_byte())
    }

    /// The whitespace that `row` starts with.
    pub fn indent(&self, row: usize) -> &'s str {
        let start = self.starts[row];
        &self.src[start..self.first[row].unwrap_or(start)]
    }

    /// The line break that ends `row`, or the file's when it ends there.
    pub fn eol(&self, row: usize) -> &'static str {
        let row = if row + 2 < self.starts.len() { row } else { 0 };
        let end = self.starts.get(row + 1).copied().unwrap_or(0);
        if self.src[..end].ends_with("\r\n") {
            "\r\n"
        } else {
            "\n"
        }
    }

    /// Whether only whitespace or a line comment follows `at` on its line.
    fn ends_line(&self, at: usize) -> bool {
        let rest = &self.src[at..];
        let next = rest
            .bytes()
            .position(|b| b == b'\n' || !b.is_ascii_whitespace());
        next.is_none_or(|i| rest[i..].starts_with('\n') || rest[i..].starts_with("//"))
    }

    /// Whether `row` starts inside a string or a comment, so that its indentation is text.
    fn inside(&self, row: usize) -> bool {
        self.inside.get_or_init(|| {
            let mut rows = vec![false; self.first.len()];
            let mut end = 0;
            for n in self.nodes {
                if n.start_byte() >= end && kind::is(*n, kind::STRING | kind::COMMENT) {
                    end = n.end_byte();
                    let (from, to) = (n.start_position().row + 1, n.end_position().row);
                    if from <= to {
                        rows[from..=to].fill(true);
                    }
                }
            }
            rows
        })[row]
    }

    /// One level of the file's indentation: what the first line after one that ends in `{` has
    /// more than that one, or four spaces.
    fn unit(&self) -> &'s str {
        self.unit.get_or_init(|| {
            let mut above = None;
            for row in (0..self.first.len()).filter(|&r| self.filled(r) && !self.inside(r)) {
                if let Some(above) = above.replace(row) {
                    let line = self.src[..self.starts[above + 1]].trim_end();
                    let more = self.indent(row).strip_prefix(self.indent(above));
                    if line.ends_with('{')
                        && let Some(more) = more.filter(|m| !m.is_empty())
                    {
                        return more;
                    }
                }
            }
            "    "
        })
    }

    /// `code`, which starts on `row`, as lines of their own between two braces: after a line
    /// break, one level deeper than `indent`, with its other lines moved right as well when
    /// they aren't that deep already. Lines inside a string or a comment stay.
    pub fn set_apart(&self, code: Range<usize>, row: usize, indent: &str) -> String {
        let (eol, unit) = (self.eol(row), self.unit());
        let deep = indent.len() + unit.len();
        let rows = row + 1..self.starts.partition_point(|&s| s < code.end);
        let moves = |r: usize| self.filled(r) && !self.inside(r);
        let shift = rows
            .clone()
            .any(|r| moves(r) && self.indent(r).len() < deep);
        let mut out = format!("{eol}{indent}{unit}");
        let mut at = code.start;
        for r in rows.filter(|&r| shift && moves(r)) {
            out += &self.src[at..self.starts[r]];
            out += unit;
            at = self.starts[r];
        }
        out + &self.src[at..code.end]
    }

    /// A violation on what `row` holds.
    fn on(&self, row: usize, rule: &'static str, message: &str, fix: Option<Edit>) -> Violation {
        let start = self.starts[row];
        let from = self.first[row].unwrap_or(start);
        let line = &self.src[from..self.starts[row + 1]];
        // a blank line has only its line break
        let len = line.trim_end().len();
        let span = from..if len == 0 {
            self.starts[row + 1]
        } else {
            from + len
        };
        Violation {
            line: row + 1,
            col: from - start + 1,
            end_line: row + 1,
            end_col: from - start + len + 1,
            rule,
            message: message.to_string(),
            fix,
            span,
            owner: None,
            method_line: None,
        }
    }

    /// The edit that puts a blank line before `row`.
    fn insert(&self, row: usize) -> Option<Edit> {
        let at = self.starts[row];
        Some(Edit {
            range: at..at,
            with: self.eol(row.saturating_sub(1)).to_string(),
        })
    }

    /// The edit that removes `rows`.
    fn remove(&self, rows: Range<usize>) -> Option<Edit> {
        Some(Edit {
            range: self.starts[rows.start]..self.starts[rows.end],
            with: String::new(),
        })
    }
}

/// What the options of a rule on a class's first or last line say.
struct BlankLine {
    required: bool,
    inner: bool,
    single: bool,
}

/// `kinds`: the name of each node's kind, in the order of `lines.nodes`.
pub(super) fn check<'t>(
    on: On,
    options: &Options,
    lines: &Lines<'_, 't>,
    kinds: &[(&'static str, u16)],
    v: &mut Vec<Violation>,
) {
    file(lines, kinds, v);
    if on.any(super::themes::COMMENTS) {
        comments(lines, kinds, v);
    }
    if !on.any(super::themes::LAYOUT_NODES) {
        return;
    }
    let ends = ["ClassStartsWithBlankLine", "ClassEndsWithBlankLine"].map(|rule| BlankLine {
        required: options.bool(rule, "blankLineRequired"),
        inner: !options.bool(rule, "ignoreInnerClasses"),
        single: !options.bool(rule, "ignoreSingleLineClasses"),
    });
    let comma = |name| options.bool("TrailingComma", name);
    // whether to look at lists and at maps, and the fewest elements they have then
    let commas = [
        ("checkList", "ignoreSingleElementList"),
        ("checkMap", "ignoreSingleElementMap"),
    ]
    .map(|(look, single)| comma(look).then(|| 1 + usize::from(comma(single))));
    // where the closures around the node end that ClosureStatement... reports
    let mut open = Vec::new();
    // where the last declared class's body starts, and the outermost class around the node ends
    let (mut declared, mut outer) = (None, 0);
    for (&n, (kind, _)) in lines.nodes.iter().zip(kinds) {
        match *kind {
            "class_body" | "enum_body" => {
                let inner = n.start_byte() < outer || declared != Some(n.start_byte());
                outer = outer.max(n.end_byte());
                class(lines, n, inner, &ends, v);
            }
            "block" | "switch_block" => block(lines, n, v),
            "closure" => {
                block(lines, n, v);
                closure(lines, n, &mut open, v);
            }
            "list_literal" => literal(n, commas[0], v),
            "map_literal" => literal(n, commas[1], v),
            k if super::themes::is_type(k) => {
                declared = n.child_by_field_name("body").map(|b| b.start_byte());
            }
            _ => {}
        }
    }
}

/// The rules on a file's first lines, and NoTabCharacter.
fn file(lines: &Lines, kinds: &[(&'static str, u16)], v: &mut Vec<Violation>) {
    if let Some(at) = lines.src.find('\t') {
        let row = lines.starts.partition_point(|&s| s <= at) - 1;
        v.push(Violation {
            col: at - lines.starts[row] + 1,
            end_col: at - lines.starts[row] + 2,
            span: at..at + 1,
            ..lines.on(row, "NoTabCharacter", "The file has a tab", None)
        });
    }
    let (mut last_import, mut packaged) = (None, false);
    for (n, (kind, _)) in lines.nodes.iter().zip(kinds) {
        match *kind {
            "import_declaration" => last_import = Some(n.end_position().row),
            "package_declaration" => {
                let (start, end) = (n.start_position().row, n.end_position().row);
                // Groovy takes one: what is before another isn't the top of the file
                let mut row = if packaged { start } else { 0 };
                packaged = true;
                while row < start {
                    let from = row;
                    while row < start && lines.blank(row) && !lines.inside(row) {
                        row += 1;
                    }
                    if from < row {
                        v.push(lines.on(
                            from,
                            "BlankLineBeforePackage",
                            "Blank line before the package declaration",
                            lines.remove(from..row),
                        ));
                    }
                    row += 1;
                }
                if lines.filled(end + 1) {
                    v.push(lines.on(
                        end,
                        "MissingBlankLineAfterPackage",
                        "Missing blank line after the package declaration",
                        lines.insert(end + 1),
                    ));
                }
            }
            _ => {}
        }
    }
    if let Some(row) = last_import.map(|r| r + 1)
        && lines.filled(row)
    {
        v.push(lines.on(
            row,
            "MissingBlankLineAfterImports",
            "Missing blank line after the imports",
            lines.insert(row),
        ));
    }
}

/// `lint::rewritten` for the space after what a comment starts with: the comment is another one
/// then, but only by that space.
pub(super) fn rewritten(rule: &str, src: &str, e: &Edit) -> Option<super::Rewritten> {
    let taken = &src[e.range.clone()];
    let start = e.with.split_once(' ')?.0;
    let same = taken.strip_prefix(start)? == &e.with[start.len() + 1..];
    let start = start.trim_end_matches('*');
    let whole = |t: &str| 0..t.len();
    (rule == AFTER_DELIMITER && same && !start.is_empty() && start.bytes().all(|b| b == b'/'))
        .then(|| (vec![whole(taken)], vec![whole(&e.with)]))
}

/// The two rules on the spaces around what a comment starts with. Their fixes add one space each.
fn comments(lines: &Lines, kinds: &[(&'static str, u16)], v: &mut Vec<Violation>) {
    let src = lines.src;
    // the comments that touch their text and that only start a run of `//` lines or are part
    // of the last one: the row of each, and its place in `v`
    let mut run: Vec<usize> = Vec::new();
    let (mut last, mut code) = (None, false);
    // no fix in a run that has code: its lines stay in line with each other
    let end = |run: &mut Vec<usize>, code: bool, v: &mut Vec<Violation>| {
        for i in run.drain(..).filter(|_| code) {
            v[i].fix = None;
        }
    };
    for (&n, (kind, _)) in lines.nodes.iter().zip(kinds) {
        if !matches!(
            *kind,
            "line_comment" | "block_comment" | "groovydoc_comment"
        ) {
            continue;
        }
        let (t, at, row) = (crate::text(n, src), n.start_byte(), n.start_position().row);
        let before = src[..at].trim_start_matches('\u{feff}').chars().next_back();
        let line = *kind == "line_comment";
        // CodeNarc takes a `//` after one of these for a URL or a `$//` string
        let url = line && matches!(before, Some(':' | '$'));
        let touches = |c: char| !c.is_whitespace();
        if before.is_some_and(touches) && !url {
            v.push(delimiter(
                n,
                BEFORE_DELIMITER,
                2,
                "No space before the comment",
                Some(Edit {
                    range: at..at,
                    with: " ".to_string(),
                }),
            ));
        }
        let length = match line {
            // `///` too
            true => t.len() - t.trim_start_matches('/').len(),
            false => 2 + usize::from(*kind == "groovydoc_comment" && t.starts_with("/**")),
        };
        let words = t.get(length..).unwrap_or("");
        let alone = line && lines.leads(n);
        if !alone || last != Some(row) {
            end(&mut run, code, v);
            code = false;
        }
        last = alone.then_some(row + 1);
        let stays = is_code(words) || is_marker(words);
        code |= alone && stays;
        if words.starts_with(|c: char| c.is_ascii_alphanumeric() || c == '_')
            && (length > 2 || !url)
        {
            if alone {
                run.push(v.len());
            }
            v.push(delimiter(
                n,
                AFTER_DELIMITER,
                length,
                "No space at the start of the comment",
                (!stays).then(|| Edit {
                    range: n.byte_range(),
                    with: format!("{} {words}", &t[..length]),
                }),
            ));
        }
    }
    end(&mut run, code, v);
}

/// A report on the first `length` bytes of a comment, with its fix.
fn delimiter(
    n: Node,
    rule: &'static str,
    length: usize,
    message: &str,
    fix: Option<Edit>,
) -> Violation {
    let (at, start) = (n.start_byte(), n.start_position());
    Violation {
        line: start.row + 1,
        col: start.column + 1,
        end_line: start.row + 1,
        end_col: start.column + length + 1,
        rule,
        message: message.to_string(),
        fix,
        span: at..at + length,
        owner: None,
        method_line: None,
    }
}

/// Whether the text of a comment may be code that is commented out. Prose that looks like it
/// counts too.
fn is_code(t: &str) -> bool {
    const FIRST: &[&str] = &[
        "assert",
        "break",
        "continue",
        "def",
        "echo",
        "else",
        "final",
        "import",
        "package",
        "print",
        "println",
        "private",
        "protected",
        "public",
        "return",
        "sh",
        "static",
        "throw",
    ];
    let t = t.trim_end_matches("*/").trim();
    let first = t.split(|c: char| !c.is_alphanumeric()).next().unwrap_or("");
    let bytes = t.as_bytes();
    FIRST.contains(&first)
        || t.ends_with(',')
        || t.contains(['{', '}', '[', ']', '=', ';'])
        || t.contains("->")
        || bytes
            .windows(2)
            .any(|w| w[1] == b'(' && (w[0].is_ascii_alphanumeric() || w[0] == b'_'))
}

/// Whether a comment is one that an editor looks for: IntelliJ writes these without a space.
fn is_marker(t: &str) -> bool {
    let first = t.split(|c: char| !c.is_alphanumeric()).next();
    matches!(first, Some("noinspection" | "region" | "endregion"))
}

/// The rules on the first and last line of a class, and on its fields. `inner`: it is in
/// another one, or has no name.
fn class(
    lines: &Lines,
    body: Node,
    inner: bool,
    [start, end]: &[BlankLine; 2],
    v: &mut Vec<Violation>,
) {
    let (open, close) = (body.start_position().row, body.end_position().row);
    if open == close {
        for (rule, on) in [
            ("ClassStartsWithBlankLine", start),
            ("ClassEndsWithBlankLine", end),
        ] {
            if on.required && on.single && (on.inner || !inner) {
                v.push(lines.on(open, rule, "The class is on a single line", None));
            }
        }
        return;
    }
    let mut c = body.walk();
    let (mut any, mut member) = (false, false);
    for n in body.children(&mut c).filter(|n| n.is_named()) {
        any = true;
        if member && n.kind() == "field_declaration" {
            annotated_field(lines, n, v);
        }
        member |= !kind::is(n, kind::COMMENT);
    }
    // with a member on the line of the `{`, there is more to change than a blank line
    let apart = lines.ends_line(body.start_byte() + 1);
    let blank = apart && lines.blank(open + 1);
    if (start.inner || !inner) && blank != start.required && (any || blank) {
        let row = open + usize::from(apart);
        let (message, fix) = if blank {
            let filled = (row..close).find(|&r| !lines.blank(r));
            (
                "The class starts with a blank line",
                lines.remove(row..filled.unwrap_or(close)),
            )
        } else {
            (
                "The class doesn't start with a blank line",
                lines.insert(row).filter(|_| apart),
            )
        };
        v.push(lines.on(row, "ClassStartsWithBlankLine", message, fix));
    }
    let alone = lines.first[close] == Some(body.end_byte() - 1);
    let blank = alone && close > open + 1 && lines.blank(close - 1);
    if (end.inner || !inner) && blank != end.required && (any || blank) {
        let (message, fix) = if blank {
            let filled = (open + 1..close).rev().find(|&r| !lines.blank(r));
            (
                "The class ends with a blank line",
                lines.remove(filled.unwrap_or(open) + 1..close),
            )
        } else {
            (
                "The class doesn't end with a blank line",
                lines.insert(close).filter(|_| alone),
            )
        };
        v.push(lines.on(close, "ClassEndsWithBlankLine", message, fix));
    }
}

/// MissingBlankLineBeforeAnnotatedField, on a field that isn't its class's first member.
fn annotated_field(lines: &Lines, n: Node, v: &mut Vec<Violation>) {
    let row = n.start_position().row;
    if row == 0 || !lines.leads(n) || lines.blank(row - 1) {
        return;
    }
    let mut c = n.walk();
    let mut parts = n.children(&mut c);
    if parts.next().is_none_or(|a| a.kind() != "annotation") {
        return;
    }
    // a modifier can stand between two annotations
    let declared = parts.find(|p| p.kind() != "annotation");
    let above = &lines.src[lines.first[row - 1].unwrap_or(0)..];
    if declared.is_some_and(|d| d.start_position().row > row)
        && !["//", "/*", "*"].iter().any(|c| above.starts_with(c))
    {
        v.push(lines.on(
            row,
            "MissingBlankLineBeforeAnnotatedField",
            "Missing blank line before a field with annotations",
            lines.insert(row),
        ));
    }
}

/// The end of a body's `{`, or of the `->` after its parameters.
fn opening<'t>(body: Node<'t>) -> Node<'t> {
    let mut c = body.walk();
    c.goto_first_child();
    let brace = c.node();
    while c.goto_next_sibling() && kind::is(c.node(), kind::COMMENT) {}
    if c.node().kind() == "closure_parameters" {
        c.node()
    } else {
        brace
    }
}

/// The rules on the first and last line of a block.
fn block(lines: &Lines, body: Node, v: &mut Vec<Violation>) {
    let close = body.end_position().row;
    if body.start_position().row == close {
        return;
    }
    let brace = opening(body);
    let open = brace.end_position().row;
    if open + 1 < close && lines.blank(open + 1) && lines.ends_line(brace.end_byte()) {
        let end = (open + 1..close).find(|&r| !lines.blank(r));
        v.push(lines.on(
            open + 1,
            "BlockStartsWithBlankLine",
            "The block starts with a blank line",
            lines.remove(open + 1..end.unwrap_or(close)),
        ));
    }
    if open + 1 < close && lines.blank(close - 1) && lines.first[close] == Some(body.end_byte() - 1)
    {
        let filled = (open + 1..close).rev().find(|&r| !lines.blank(r));
        v.push(lines.on(
            close - 1,
            "BlockEndsWithBlankLine",
            "The block ends with a blank line",
            lines.remove(filled.unwrap_or(open) + 1..close),
        ));
    }
}

/// ClosureStatementOnOpeningLineOfMultipleLineClosure. `open`: where the reported closures
/// around this one end.
fn closure(lines: &Lines, n: Node, open: &mut Vec<usize>, v: &mut Vec<Violation>) {
    while open.pop_if(|end| *end <= n.start_byte()).is_some() {}
    let (row, close) = (n.start_position().row, n.end_position().row);
    if row == close {
        return;
    }
    let head = opening(n);
    let brace = n.end_byte() - 1;
    let mut c = n.walk();
    let body: Vec<Node> = n
        .children(&mut c)
        .filter(|k| k.start_byte() >= head.end_byte() && k.start_byte() < brace)
        .collect();
    let mut statements = body
        .iter()
        .filter(|s| s.is_named() && !kind::is(**s, kind::COMMENT));
    let Some(first) = statements.next() else {
        return;
    };
    let last = statements.next_back().unwrap_or(first);
    if first.start_position().row > row || last.end_position().row == row {
        return;
    }
    open.push(n.end_byte());
    let fix = (open.len() <= MAX_NESTED)
        .then(|| (body.first(), body.last()))
        .and_then(|(from, to)| {
            let code = from?.start_byte()..to?.end_byte();
            let indent = lines.indent(row);
            let mut with = lines.set_apart(code.clone(), row, indent);
            let mut range = head.end_byte()..code.end;
            if lines.first[close] != Some(brace) {
                with += lines.eol(row);
                with += indent;
                range.end = brace;
            } else if with.ends_with(&lines.src[code.clone()]) {
                with.truncate(with.len() - code.len());
                range.end = code.start;
            }
            Some(Edit { range, with })
        });
    v.push(Violation {
        fix,
        ..super::at(
            *first,
            "ClosureStatementOnOpeningLineOfMultipleLineClosure",
            "The closure has several lines, and a statement on its opening line".to_string(),
        )
    });
}

/// TrailingComma. `fewest`: how many elements a list or map has that the rule looks at.
fn literal(n: Node, fewest: Option<usize>, v: &mut Vec<Violation>) {
    let Some(fewest) = fewest else {
        return;
    };
    if n.start_position().row == n.end_position().row {
        return;
    }
    let mut c = n.walk();
    let (mut elements, mut last) = (0, None);
    for k in n.children(&mut c).filter(|k| !kind::is(*k, kind::COMMENT)) {
        elements += usize::from(k.is_named());
        if k.kind() != "]" {
            last = Some(k);
        }
    }
    if elements >= fewest
        && let Some(last) = last.filter(|l| l.kind() != ",")
        && last.end_position().row < n.end_position().row
    {
        let kind = n.kind().trim_end_matches("_literal");
        let at = last.end_byte();
        v.push(Violation {
            fix: Some(Edit {
                range: at..at,
                with: ",".to_string(),
            }),
            ..super::at(
                n.child(0).unwrap_or(n),
                "TrailingComma",
                format!("The last element of the {kind} has no comma after it"),
            )
        });
    }
}

#[cfg(test)]
pub(super) mod tests {
    use super::super::themes::tests::lines;
    use super::{AFTER_DELIMITER, BEFORE_DELIMITER};
    use crate::fix::{Fix, fix};
    use std::path::Path;

    /// `src` with what `rules` report fixed, `None` when none of it is.
    pub fn fixed(src: &str, rules: &[&str]) -> Option<String> {
        fixed_with("", src, rules)
    }

    /// The same with the lines `lint` in the config's `[lint]`.
    pub fn fixed_with(lint: &str, src: &str, rules: &[&str]) -> Option<String> {
        let cfg = crate::config::Config::parse(&format!("[lint]\n{lint}")).unwrap();
        let cx = crate::lint::Context::new(|_| None).with_options(&cfg.options);
        let wanted = |v: &crate::lint::Violation, _: &str| rules.contains(&v.rule);
        match fix(Path::new("A.groovy"), src, None, &cx, wanted) {
            Fix::Fixed(out, _) => Some(out),
            Fix::Nothing => None,
            Fix::Refused(why) => panic!("{src:?}: {why}"),
        }
    }

    fn format(src: &str) -> String {
        match crate::format::format(src, &crate::format::Style::default()) {
            crate::format::Outcome::Formatted(out) => out,
            crate::format::Outcome::Unchanged => src.to_string(),
            other => panic!("{src:?}: {other:?}"),
        }
    }

    const START: &str = "ClassStartsWithBlankLine";
    const END: &str = "ClassEndsWithBlankLine";
    const BLOCK_START: &str = "BlockStartsWithBlankLine";
    const BLOCK_END: &str = "BlockEndsWithBlankLine";
    const CLOSURE: &str = "ClosureStatementOnOpeningLineOfMultipleLineClosure";
    const AFTER: &str = "MissingBlankLineAfterPackage";
    const IMPORTS: &str = "MissingBlankLineAfterImports";
    const FIELD: &str = "MissingBlankLineBeforeAnnotatedField";
    const COMMA: &str = "TrailingComma";

    #[test]
    fn options() {
        let to = |rule: &str, option: &str, src: &str| {
            fixed_with(&format!("{rule} = {{ {option} }}"), src, &[rule])
        };
        let no = "blankLineRequired = false";
        let src = "class A {\n\n    int x\n\n\n}\nclass B {\n    int x\n}\nclass C {\n\n}\n";
        assert_eq!(
            to(START, no, src).as_deref(),
            Some("class A {\n    int x\n\n\n}\nclass B {\n    int x\n}\nclass C {\n}\n")
        );
        assert_eq!(
            to(END, no, src).as_deref(),
            Some("class A {\n\n    int x\n}\nclass B {\n    int x\n}\nclass C {\n}\n")
        );
        let nested = "class A {\n\n    enum B {\n        C\n    }\n    def d = new E() {\n        int x\n    }\n\n}\n";
        for rule in [START, END] {
            assert!(to(rule, "", nested).is_some());
            assert_eq!(to(rule, "ignoreInnerClasses = true", nested), None);
            let own = "class A {\n    int x\n}\n";
            assert!(to(rule, "ignoreInnerClasses = true", own).is_some());
        }
        let single = |option: &str| {
            let cfg = format!("[lint]\n{START} = {{ {option} }}\n{END} = {{ {option} }}");
            let cfg = crate::config::Config::parse(&cfg).unwrap();
            let cx = crate::lint::Context::new(|_| None).with_options(&cfg.options);
            let vs = crate::lint::lint_opt_in(Path::new("A.groovy"), "class A { }\n", None, &cx)
                .unwrap();
            vs.iter().filter(|v| [START, END].contains(&v.rule)).count()
        };
        assert_eq!(single(""), 0);
        assert_eq!(single("ignoreSingleLineClasses = false"), 2);
        assert_eq!(single(&format!("ignoreSingleLineClasses = false, {no}")), 0);

        let (list, map) = ("a = [\n  1,\n  2\n]\n", "a = [\n  b: 1,\n  c: 2\n]\n");
        for (option, src) in [("checkList", list), ("checkMap", map)] {
            assert!(to(COMMA, "", src).is_some());
            assert_eq!(to(COMMA, &format!("{option} = false"), src), None);
        }
        assert_eq!(
            to(COMMA, "ignoreSingleElementList = false", "a = [\n  1\n]\n").as_deref(),
            Some("a = [\n  1,\n]\n")
        );
        assert_eq!(
            to(
                COMMA,
                "ignoreSingleElementMap = false",
                "a = [\n  b: 1\n]\n"
            )
            .as_deref(),
            Some("a = [\n  b: 1,\n]\n")
        );
    }

    /// Each rule's report of `src` on `line`, and the text once it is fixed.
    fn fixes(rule: &str, src: &str, line: usize, to: &str) {
        assert_eq!(lines(src, rule), [line], "{rule}: {src:?}");
        assert_eq!(fixed(src, &[rule]).as_deref(), Some(to), "{rule}: {src:?}");
        assert_eq!(lines(to, rule), [0; 0], "{rule}: {to:?}");
    }

    fn quiet(rule: &str, src: &str) {
        assert_eq!(lines(src, rule), [0; 0], "{rule}: {src:?}");
    }

    #[test]
    fn blank_lines_in_a_class() {
        fixes(
            START,
            "class A {\n  int x\n}\n",
            2,
            "class A {\n\n  int x\n}\n",
        );
        fixes(
            END,
            "class A {\n  int x\n}\n",
            3,
            "class A {\n  int x\n\n}\n",
        );
        for head in [
            "interface A",
            "trait A",
            "@interface A",
            "class A<T>\n    extends B<T>\n",
        ] {
            let src = format!("{head} {{\n  int x()\n}}\n");
            assert_eq!(lines(&src, START).len(), 1, "{src}");
            assert_eq!(lines(&src, END).len(), 1, "{src}");
        }
        fixes(START, "enum E {\n  A, B\n}\n", 2, "enum E {\n\n  A, B\n}\n");
        // a comment beside the brace, and one as the first line
        fixes(
            START,
            "class A { // a\n  int x\n}\n",
            2,
            "class A { // a\n\n  int x\n}\n",
        );
        fixes(
            START,
            "class A {\n  // a\n  int x\n}\n",
            2,
            "class A {\n\n  // a\n  int x\n}\n",
        );
        for src in [
            "class A {\n\n  int x\n\n}\n",
            "class A {\n  \t\n  int x\n  \n}\n",
            "class A { int x }\n",
            "class A { }\n",
            "class A {\n}\n",
            "class A\n{\n}\n",
            "def f() {\n  g()\n}\n",
        ] {
            quiet(START, src);
            quiet(END, src);
        }
        // the brace shares its line with a member: reported, not fixed
        let src = "class A { int x\n  int y }\n";
        assert_eq!(lines(src, START), [1]);
        assert_eq!(lines(src, END), [2]);
        assert_eq!(fixed(src, &[START, END]), None);
    }

    #[test]
    fn blank_lines_in_a_block() {
        for (open, close) in [
            ("def f() {", "}"),
            ("if (a) {", "}"),
            ("for (x in xs) {", "}"),
            ("try {", "} finally { c() }"),
            ("xs.each {", "}"),
            ("xs.each { x ->", "}"),
            ("xs.each { ->", "}"),
            ("xs.each { int x,\n  int y ->", "}"),
            ("xs.each { // why", "}"),
            ("f(a, {", "})"),
        ] {
            let row = open.lines().count();
            let good = format!("{open}\n  b()\n{close}\n");
            quiet(BLOCK_START, &good);
            quiet(BLOCK_END, &good);
            fixes(
                BLOCK_START,
                &format!("{open}\n\n  b()\n{close}\n"),
                row + 1,
                &good,
            );
            fixes(
                BLOCK_START,
                &format!("{open}\n  \n\t\n  b()\n{close}\n"),
                row + 1,
                &good,
            );
            fixes(
                BLOCK_END,
                &format!("{open}\n  b()\n\n{close}\n"),
                row + 2,
                &good,
            );
            fixes(
                BLOCK_END,
                &format!("{open}\n  b()\n\n\n{close}\n"),
                row + 3,
                &good,
            );
        }
        let switch = "switch (a) {\n\n  case 1:\n    b()\n\n}\n";
        assert_eq!(
            fixed(switch, &[BLOCK_START, BLOCK_END]).unwrap(),
            "switch (a) {\n  case 1:\n    b()\n}\n"
        );
        // both rules on the same lines
        let empty = "def f() {\n\n\n}\n";
        assert_eq!(
            fixed(empty, &[BLOCK_START, BLOCK_END]).unwrap(),
            "def f() {\n}\n"
        );
        for src in [
            "class A {\n\n  int x\n\n}\n",
            "def f() {\n}\n",
            "def f() { b()\n\n  c() }\n",
            "def s = \"\"\"{\n\n}\"\"\"\n",
            "def f() {\n  '''\n\n'''\n}\n",
            "def m = [\n\n  a: 1\n\n]\n",
        ] {
            quiet(BLOCK_START, src);
            quiet(BLOCK_END, src);
        }
    }

    #[test]
    fn blank_lines_at_the_top_of_a_file() {
        const BEFORE: &str = "BlankLineBeforePackage";
        fixes(BEFORE, "\n\npackage a\n", 1, "package a\n");
        fixes(
            BEFORE,
            "/* a\n\n b */\n\npackage a\n",
            4,
            "/* a\n\n b */\npackage a\n",
        );
        let two = "// a\n\n// b\n\npackage a\n";
        assert_eq!(lines(two, BEFORE), [2, 4]);
        assert_eq!(fixed(two, &[BEFORE]).unwrap(), "// a\n// b\npackage a\n");
        quiet(BEFORE, "// a\npackage a\n\nclass A { }\n");
        quiet(BEFORE, "\n\nclass A { }\n");
        quiet(BEFORE, "\u{feff}package a\n");

        fixes(
            AFTER,
            "package a\nimport b.C\n",
            1,
            "package a\n\nimport b.C\n",
        );
        fixes(
            AFTER,
            "package a // a\nclass A { }\n",
            1,
            "package a // a\n\nclass A { }\n",
        );
        quiet(AFTER, "package a\n\nimport b.C\n");
        quiet(AFTER, "package a\n  \nimport b.C\n");
        quiet(AFTER, "package a\n");
        quiet(AFTER, "package a");

        fixes(IMPORTS, "import b.C\nC.d()\n", 2, "import b.C\n\nC.d()\n");
        fixes(
            IMPORTS,
            "import b.C\n\nimport b.D\n/** e */\nclass E { }\n",
            4,
            "import b.C\n\nimport b.D\n\n/** e */\nclass E { }\n",
        );
        quiet(IMPORTS, "import b.C\nimport b.D\n\nC.d()\n");
        quiet(IMPORTS, "import b.C\n");
        quiet(IMPORTS, "import b.C; C.d()\n");
        quiet(IMPORTS, "package a\nclass A { }\n");
        // the file's own line breaks
        assert_eq!(
            fixed("package a\r\nimport b.C\r\nC.d()\r\n", &[AFTER, IMPORTS]).unwrap(),
            "package a\r\n\r\nimport b.C\r\n\r\nC.d()\r\n"
        );
    }

    /// The grammar takes any number of `package`s, Groovy one. Each blank line was reported
    /// again for each of them.
    #[test]
    fn only_the_first_package_has_blank_lines_before_it() {
        const BEFORE: &str = "BlankLineBeforePackage";
        let twice = "\npackage a\n\npackage b\n";
        assert_eq!(lines(twice, BEFORE), [1]);
        assert_eq!(fixed(twice, &[BEFORE]).unwrap(), "package a\n\npackage b\n");
        let run = |n: usize| assert!(lines(&"package a\n\n".repeat(n), BEFORE).is_empty());
        crate::scaling::assert_scales_up_to("packages", run, 500, 64_000, 4, 8);
        let run = |n: usize| {
            lines(&("\n// a\n".repeat(n) + "package a\n"), BEFORE);
        };
        crate::scaling::assert_scales_up_to("lines before", run, 500, 64_000, 4, 8);
    }

    #[test]
    fn blank_line_before_an_annotated_field() {
        let class = |s: &str| format!("class A {{\n{s}}}\n");
        fixes(
            FIELD,
            &class("  int x\n  @Lazy\n  def y\n"),
            3,
            &class("  int x\n\n  @Lazy\n  def y\n"),
        );
        fixes(
            FIELD,
            &class("  int x\n  @Lazy @B\n  @C(\n    1)\n  private def y\n"),
            3,
            &class("  int x\n\n  @Lazy @B\n  @C(\n    1)\n  private def y\n"),
        );
        for s in [
            "  @Lazy\n  def y\n",
            "  // a\n  @Lazy\n  def y\n",
            "  int x\n  // a\n  @Lazy\n  def y\n",
            "  int x\n  /** a */\n  @Lazy\n  def y\n",
            "  int x\n  /*\n   * a\n   */\n  @Lazy\n  def y\n",
            "  int x\n  @Lazy def y\n",
            "  int x\n  @Lazy private\n    def y\n",
            "  int x\n  def y\n",
            "  int x\n  @Override\n  def y() { }\n",
            "  int x\n\n  @Lazy\n  def y\n",
        ] {
            quiet(FIELD, &class(s));
        }
        quiet(FIELD, "int x\n@Field\ndef y\n");
    }

    #[test]
    fn a_statement_beside_the_brace_of_a_closure() {
        fixes(
            CLOSURE,
            "xs.each { x -> a(x)\n    b(x)\n}\n",
            1,
            "xs.each { x ->\n    a(x)\n    b(x)\n}\n",
        );
        fixes(
            CLOSURE,
            "a { b {\n  c()\n} }\n",
            1,
            "a {\n  b {\n    c()\n  }\n}\n",
        );
        // the file's indentation, and text that isn't indentation
        fixes(
            CLOSURE,
            "def f() {\n\ta { b('''\n x''',\n\tc) }\n}\n",
            2,
            "def f() {\n\ta {\n\t\tb('''\n x''',\n\t\tc)\n\t}\n}\n",
        );
        fixes(
            CLOSURE,
            "a { /* c */ b(\n    1)\n}\n",
            1,
            "a {\n    /* c */ b(\n    1)\n}\n",
        );
        fixes(
            CLOSURE,
            "a { b(\n    1); }\n",
            1,
            "a {\n    b(\n    1);\n}\n",
        );
        for src in [
            "xs.each { x ->\n    a(x)\n}\n",
            "xs.each { a(it) }\n",
            "xs.each { // c\n    a(it)\n}\n",
            "xs.each { a(it)\n}\n",
            "xs.each { x ->\n}\n",
            "def f() { a()\n    b() }\n",
            "xs.each { int x,\n    int y -> a(\n    1)\n}\n",
        ] {
            quiet(CLOSURE, src);
        }
        // one in another is fixed after it
        let nested = "a { b { c {\n    d()\n} } }\n";
        assert_eq!(lines(nested, CLOSURE), [1, 1]);
        assert_eq!(
            fixed(nested, &[CLOSURE]).unwrap(),
            "a {\n    b {\n        c {\n            d()\n        }\n    }\n}\n"
        );
    }

    #[test]
    fn statements_beside_a_comment_or_a_long_string() {
        fixes(
            CLOSURE,
            "xs.each { a(it) // c\n    b(it)\n}\n",
            1,
            "xs.each {\n    a(it) // c\n    b(it)\n}\n",
        );
        fixes(
            CLOSURE,
            "xs.each { x -> a(x) // c\n    b(x) } // d\n",
            1,
            "xs.each { x ->\n    a(x) // c\n    b(x)\n} // d\n",
        );
        // the lines of a string stay as they are, wherever it starts
        fixes(
            CLOSURE,
            "a { b \"\"\"x\n  y { // z\n\"\"\"\n    c() }\n",
            1,
            "a {\n    b \"\"\"x\n  y { // z\n\"\"\"\n    c()\n}\n",
        );
        fixes(
            CLOSURE,
            "a { b()\nc(\'\'\'x\ny\'\'\')\n}\n",
            1,
            "a {\n    b()\n    c(\'\'\'x\ny\'\'\')\n}\n",
        );
        for src in [
            "xs.each { x -> // c\n    a(x)\n}\n",
            "xs.each { /* c */ // d\n    a(it)\n}\n",
        ] {
            quiet(CLOSURE, src);
        }
    }

    #[test]
    fn new_lines_end_as_the_files_do() {
        for (rule, line, src, to) in [
            (
                START,
                2,
                "class A {\n    int x\n}\n",
                "class A {\n\n    int x\n}\n",
            ),
            (
                END,
                3,
                "class A {\n    int x\n}\n",
                "class A {\n    int x\n\n}\n",
            ),
            (AFTER, 1, "package a\nb()\n", "package a\n\nb()\n"),
            (IMPORTS, 2, "import b.C\nC.d()\n", "import b.C\n\nC.d()\n"),
            (
                FIELD,
                3,
                "class A {\n    int x\n    @B\n    int y\n}\n",
                "class A {\n    int x\n\n    @B\n    int y\n}\n",
            ),
            (
                CLOSURE,
                1,
                "a { b(1,\n2)\nc('''\nd''') }\n",
                "a {\n    b(1,\n    2)\n    c('''\nd''')\n}\n",
            ),
            (
                COMMA,
                1,
                "a = [\n  1,\n  2 // b\n]\n",
                "a = [\n  1,\n  2, // b\n]\n",
            ),
        ] {
            fixes(rule, src, line, to);
            let crlf = |s: &str| s.replace('\n', "\r\n");
            fixes(rule, &crlf(src), line, &crlf(to));
        }
    }

    #[test]
    fn a_comma_after_the_last_element() {
        fixes(
            COMMA,
            "a = [\n  1,\n  2 // b, c\n  // d\n]\n",
            1,
            "a = [\n  1,\n  2, // b, c\n  // d\n]\n",
        );
        fixes(
            COMMA,
            "a = [\n  1,\n  2 /* b */\n]\n",
            1,
            "a = [\n  1,\n  2, /* b */\n]\n",
        );
        fixes(
            COMMA,
            "a = [\n  1,\n  \"\"\"b\n  ]\"\"\"\n]\n",
            1,
            "a = [\n  1,\n  \"\"\"b\n  ]\"\"\",\n]\n",
        );
        fixes(
            COMMA,
            "a = [\n  b: 1,\n  c: { d ->\n    e(d)\n  }\n]\n",
            1,
            "a = [\n  b: 1,\n  c: { d ->\n    e(d)\n  },\n]\n",
        );
        fixes(
            COMMA,
            "a = [\n  1,\n  b.collect {\n    it\n  } // c\n]\n",
            1,
            "a = [\n  1,\n  b.collect {\n    it\n  }, // c\n]\n",
        );
        fixes(COMMA, "a = [\n  1,\n  2\n]\n", 1, "a = [\n  1,\n  2,\n]\n");
        fixes(
            COMMA,
            "a = [\n  b: 1, c: [2, 3] // d\n]\n",
            1,
            "a = [\n  b: 1, c: [2, 3], // d\n]\n",
        );
        fixes(
            COMMA,
            "a([\n  *b,\n  c { }\n])\n",
            1,
            "a([\n  *b,\n  c { },\n])\n",
        );
        for src in [
            "a = [1, 2]\n",
            "a = [\n  1,\n  2,\n]\n",
            "a = [\n  1,\n  2, // d\n]\n",
            "a = [\n  1\n]\n",
            "a = [\n  b: 1\n]\n",
            "a = [1,\n  2]\n",
            "a = [b, {\n  c()\n}]\n",
            "a = [\n]\n",
            "a = [\n  :\n]\n",
            "a(\n  1,\n  2\n)\n",
            "a(\n  b: 1,\n  c: 2\n)\n",
            "int a\nint b\n",
        ] {
            quiet(COMMA, src);
        }
    }

    #[test]
    fn fixes_beside_other_fixes() {
        let fixed = |src: &str| {
            let on = [
                "UnusedImport",
                "UnnecessarySemicolon",
                "MissingBlankLineAfterImports",
            ];
            fixed(src, &on).unwrap()
        };
        // the last import goes: nothing to put a blank line after, or another one
        assert_eq!(fixed("import a.B\nx = 1\n"), "x = 1\n");
        assert_eq!(
            fixed("import a.B\nimport c.D\nB.x()\n"),
            "import a.B\n\nB.x()\n"
        );
        assert_eq!(fixed("import a.B;\nB.x();\n"), "import a.B\n\nB.x()\n");
        // a rule that is off doesn't keep another's fix from being made
        assert_eq!(
            super::tests::fixed("import a.B\nx = 1\n", &["UnusedImport"]).unwrap(),
            "x = 1\n"
        );
    }

    #[test]
    fn a_tab_is_reported_once() {
        const TAB: &str = "NoTabCharacter";
        assert_eq!(lines("a()\n\tb()\n\tc()\n", TAB), [2]);
        assert_eq!(lines("// a\tb\n", TAB), [1]);
        quiet(TAB, "a = 'b\\tc'\n");
    }

    #[test]
    fn a_space_before_a_comment() {
        let rule = BEFORE_DELIMITER;
        fixes(rule, "a()// b\n", 1, "a() // b\n");
        fixes(rule, "a()/* b */\n", 1, "a() /* b */\n");
        fixes(
            rule,
            "class A {/** b */\n  int x\n}\n",
            1,
            "class A { /** b */\n  int x\n}\n",
        );
        fixes(rule, "/* a *//* b */\n", 1, "/* a */ /* b */\n");
        fixes(rule, "x = 'a'//b\n", 1, "x = 'a' //b\n");
        fixes(rule, "x = \"${a/* b */}\"\n", 1, "x = \"${a /* b */}\"\n");
        for src in [
            "// a\n",
            "\u{feff}// a\n",
            "a()\n// b\n/// c\n",
            "a() // b\n",
            "a()\t// b//c\n",
            "x = 'http://a.b/*'\n",
            "x = $//a.b/$\n",
            "/* a//b */\n",
            "#!/usr/bin/env groovy\na()\n",
            // CodeNarc takes these for URLs
            "switch (a) {\n  case 1:// b\n    c()\n}\n",
        ] {
            quiet(rule, src);
        }
    }

    #[test]
    fn a_space_after_what_starts_a_comment() {
        let rule = AFTER_DELIMITER;
        fixes(rule, "//Über alles\n//a\n", 2, "//Über alles\n// a\n");
        fixes(rule, "a() //b c\n", 1, "a() // b c\n");
        fixes(rule, "///b\n", 1, "/// b\n");
        fixes(rule, "/*b\n  c*/\n", 1, "/* b\n  c*/\n");
        fixes(rule, "/**b */\ndef a\n", 1, "/** b */\ndef a\n");
        fixes(rule, "//https://a.b/c\n", 1, "// https://a.b/c\n");
        fixes(rule, "a('b') //don't\n", 1, "a('b') // don't\n");
        for src in [
            "// a\n",
            "//\n//-----\n//$NON-NLS-1$\n//@formatter:off\n",
            "#!/usr/bin/env groovy\na()\n",
            "/*-- a */\n/***a*/\n/**\n *a\n */\ndef b\n",
            "x = 'http://a.b/*c'\n",
            "x = /b\\/*a/\n",
        ] {
            quiet(rule, src);
        }
        // reported, and left as it is
        for src in [
            "//noinspection GroovyUnusedDeclaration\n",
            "//region a\n",
            "//a.b()\n",
            "//println a\n",
            "a() //b = c\n",
            "/*a()\n*/\n",
        ] {
            assert_eq!(lines(src, rule), [1], "{src}");
            assert_eq!(fixed(src, &[rule]), None, "{src}");
        }
        // all lines of a run with code in it, and no other
        let src = "//a b\n\n//if a\n//b()\n//c d\ne() //f\n//g\n";
        assert_eq!(lines(src, rule), [1, 3, 4, 5, 6, 7]);
        assert_eq!(
            fixed(src, &[rule]).as_deref(),
            Some("// a b\n\n//if a\n//b()\n//c d\ne() // f\n// g\n")
        );
    }

    #[test]
    fn both_spaces_of_a_comment() {
        let both = [AFTER_DELIMITER, BEFORE_DELIMITER];
        assert_eq!(fixed("a()//b\n", &both).as_deref(), Some("a() // b\n"));
        assert_eq!(
            fixed("a()/*b*//**c*/\n", &both).as_deref(),
            Some("a() /* b*/ /** c*/\n")
        );
    }

    #[test]
    fn fixed_code_is_what_formatting_leaves_and_the_other_way_round() {
        let all: Vec<&str> = super::RULES.iter().map(|r| r.name).collect();
        for src in [
            "\n// a\n\npackage a\nimport b.C\nclass A {\n  int x\n  @Lazy\n  def y\n  def f() {\n\n\n    g { h {\n  i()\n} }\n\n  }\n}\n",
            "class A { int x\n  def z = [\n 1,\n    2 ] }\n",
            "enum E {\n A,\n B\n  def f() {\n\n  }\n}\n",
            "a { b -> c(d,\n   [\n  e: 1,\n f: '''\n x''' ])\n  g() }\n",
            "def m = [\n  a: 1,\n  b: { c -> d()\n  e() }\n]\n",
            "a {//b\n//c\n    //d\n  e(1,//f\n   2)/*g\n  h*/\n x  =  1//i\n yy = 2  //j\n}//k\n",
        ] {
            let fixed = |s: &str| fixed(s, &all).unwrap_or_else(|| s.to_string());
            let there = format(&fixed(src));
            assert_eq!(fixed(&there), there, "{src}");
            let back = fixed(&format(src));
            assert_eq!(format(&back), there, "{src}");
        }
    }

    #[test]
    fn layout_rules_are_linear() {
        let lint = |src: String| {
            std::hint::black_box(crate::lint::lint(&src).expect("parses"));
        };
        use crate::scaling::assert_scales_up_to as scales;
        let deep = |n: usize| lint(format!("{}\n{}\n", "a { b\n".repeat(n), "}".repeat(n)));
        scales("closures in closures", deep, 50, 800, 4, 8);
        let line = |n: usize| lint(format!("{}b(\n1){}\n", "a { ".repeat(n), " }".repeat(n)));
        scales("closures in closures on a line", line, 50, 800, 4, 8);
        let wide = |n: usize| lint(format!("a({}1)\n", "{ b }, ".repeat(n)));
        scales("closures in a line", wide, 250, 16_000, 4, 8);
        let many = |n: usize| lint("a { b(\n'''\n''') }\n\n\n".repeat(n));
        scales("closures in a file", many, 250, 16_000, 4, 8);
        let fields = |n: usize| {
            let f = "  int x\n  @A\n  def y\n".repeat(n);
            lint(format!("class A {{\n{f}}}\n"));
        };
        scales("fields in a class", fields, 250, 16_000, 4, 8);
        let lists = |n: usize| lint(format!("a = {}{}\n", "[\n1, ".repeat(n), "\n]".repeat(n)));
        scales("lists in lists", lists, 50, 800, 4, 8);
        let comments = |n: usize| lint("//a\n//b()\nc()//d\n/*e*//*f*/\n".repeat(n));
        scales("comments", comments, 250, 16_000, 4, 8);
        let blank = |n: usize| lint(format!("{}package a\n", "\n".repeat(n)));
        scales("blank lines", blank, 4_000, 1_000_000, 4, 8);
    }
}
