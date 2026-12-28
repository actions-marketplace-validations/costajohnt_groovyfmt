//! CodeNarc's rules on braces: `if`, `else`, `for` and `while` without them, and a `{` on a
//! line of its own.
//!
//! The fix that adds braces changes tokens, so `fix::check` proves each one: the block it made
//! holds the tokens that were there, and nothing else moved.

use super::layout::{Lines, MAX_NESTED};
use super::options::{Opt, Options, Preset, RuleOptions};
use super::{Edit, Rule, Violation, at};
use crate::kind;
use std::ops::Range;
use tree_sitter::Node;

pub(super) const RULES: &[Rule] = &[
    // Braces (src/lint/braces.rs)
    Rule {
        name: "BracesForClass",
        default: false,
        description: "a class, interface, trait, enum or record whose `{` is on a line of its own",
        why: "A house style: the brace ends the line it belongs to. Formatting leaves it where it is, so the rule is off by default.",
        bad: "class A\n{\n    int x\n}",
        good: "class A {\n    int x\n}",
        fixable: true,
    },
    Rule {
        name: "BracesForForLoop",
        default: false,
        description: "a `for` loop whose `{` isn't on the line its `)` is on",
        why: "A house style: the brace ends the line it belongs to. Formatting leaves it where it is, so the rule is off by default.",
        bad: "for (x in xs)\n{\n    println x\n}",
        good: "for (x in xs) {\n    println x\n}",
        fixable: true,
    },
    Rule {
        name: "BracesForIfElse",
        default: false,
        description: "an `if` whose `{` isn't on the line its `)` is on",
        why: "A house style: the brace ends the line it belongs to. Formatting leaves it where it is, so the rule is off by default.",
        bad: "if (x)\n{\n    println x\n}",
        good: "if (x) {\n    println x\n}",
        fixable: true,
    },
    Rule {
        name: "BracesForMethod",
        default: false,
        description: "a method or constructor whose `{` isn't on the line its declaration ends on",
        why: "A house style: the brace ends the line it belongs to. Formatting leaves it where it is, so the rule is off by default.",
        bad: "def f(x)\n{\n    println x\n}",
        good: "def f(x) {\n    println x\n}",
        fixable: true,
    },
    Rule {
        name: "BracesForTryCatchFinally",
        default: false,
        description: "a `try` whose `{` isn't on its line",
        why: "A house style: the brace ends the line it belongs to. Formatting leaves it where it is, so the rule is off by default.",
        bad: "try\n{\n    f()\n} finally {\n    g()\n}",
        good: "try {\n    f()\n} finally {\n    g()\n}",
        fixable: true,
    },
    Rule {
        name: "ElseBlockBraces",
        default: false,
        description: "an `else` without braces; not `else if`",
        why: "A second statement added below looks like part of the `else` and isn't. Many projects allow the short form, so the rule is off by default.",
        bad: "if (x) {\n    f()\n} else\n    g()",
        good: "if (x) {\n    f()\n} else {\n    g()\n}",
        fixable: true,
    },
    Rule {
        name: "ForStatementBraces",
        default: false,
        description: "a `for` loop without braces",
        why: "A second statement added below looks like part of the loop and isn't. Many projects allow the short form, so the rule is off by default.",
        bad: "for (x in xs)\n    println x",
        good: "for (x in xs) {\n    println x\n}",
        fixable: true,
    },
    Rule {
        name: "IfStatementBraces",
        default: false,
        description: "an `if` without braces",
        why: "A second statement added below looks like part of the `if` and isn't. Many projects allow the short form, `if (!x) return`, so the rule is off by default.",
        bad: "if (x)\n    println x",
        good: "if (x) {\n    println x\n}",
        fixable: true,
    },
    Rule {
        name: "WhileStatementBraces",
        default: false,
        description: "a `while` loop without braces",
        why: "A second statement added below looks like part of the loop and isn't. Many projects allow the short form, so the rule is off by default.",
        bad: "while (x.next())\n    println x",
        good: "while (x.next()) {\n    println x\n}",
        fixable: true,
    },
];

const SAME_LINE: Opt = Opt {
    name: "sameLine",
    default: Preset::Bool(true),
    about: "`false`: ask for the `{` on a line of its own instead",
};

const fn part(name: &'static str, about: &'static str) -> Opt {
    let default = Preset::Flag;
    Opt {
        name,
        default,
        about,
    }
}

pub(super) const OPTIONS: &[RuleOptions] = &[
    RuleOptions {
        rule: "BracesForClass",
        options: &[SAME_LINE],
    },
    RuleOptions {
        rule: "BracesForForLoop",
        options: &[SAME_LINE],
    },
    RuleOptions {
        rule: "BracesForIfElse",
        options: &[
            SAME_LINE,
            Opt {
                name: "validateElse",
                default: Preset::Bool(false),
                about: "look at `else` as well",
            },
            part(
                "elseOnSameLineAsClosingBrace",
                "with `validateElse`: whether `else` goes on the line of the `}` before it; as `sameLine` unless set",
            ),
            part(
                "elseOnSameLineAsOpeningBrace",
                "with `validateElse`: whether the `{` goes on the line of the `else`; as `sameLine` unless set",
            ),
        ],
    },
    RuleOptions {
        rule: "BracesForMethod",
        options: &[
            SAME_LINE,
            Opt {
                name: "allowBraceOnNextLineForMultilineDeclarations",
                default: Preset::Bool(false),
                about: "with `sameLine`: leave a `{` on a line of its own after a declaration of several lines",
            },
        ],
    },
    RuleOptions {
        rule: "BracesForTryCatchFinally",
        options: &[
            SAME_LINE,
            Opt {
                name: "validateCatch",
                default: Preset::Bool(false),
                about: "look at `catch` as well",
            },
            part(
                "catchOnSameLineAsClosingBrace",
                "with `validateCatch`: whether `catch` goes on the line of the `}` before it; as `sameLine` unless set",
            ),
            part(
                "catchOnSameLineAsOpeningBrace",
                "with `validateCatch`: whether the `{` goes on the line of the `catch`; as `sameLine` unless set",
            ),
            Opt {
                name: "validateFinally",
                default: Preset::Bool(false),
                about: "look at `finally` as well",
            },
            part(
                "finallyOnSameLineAsClosingBrace",
                "with `validateFinally`: whether `finally` goes on the line of the `}` before it; as `sameLine` unless set",
            ),
            part(
                "finallyOnSameLineAsOpeningBrace",
                "with `validateFinally`: whether the `{` goes on the line of the `finally`; as `sameLine` unless set",
            ),
        ],
    },
    RuleOptions {
        rule: "ElseBlockBraces",
        options: &[Opt {
            name: "bracesRequiredForElseIf",
            default: Preset::Bool(false),
            about: "report `else if` as well, without a fix",
        }],
    },
];

/// Whether `rule` is one of the module's.
pub(super) fn holds(rule: &str) -> bool {
    RULES.iter().any(|r| r.name == rule)
}

/// Whether the fix of `rule` puts braces around a statement.
pub(super) fn adds_braces(rule: &str) -> bool {
    holds(rule) && rule.ends_with("Braces")
}

/// The two braces in `with`, the text of such a fix.
pub(super) fn added(with: &str) -> Vec<Range<usize>> {
    let open = with.len() - with.trim_start().len();
    let close = with.trim_end().len();
    vec![open..open + 1, close - 1..close]
}

/// Whether two things go on one line: a keyword and the `}` before it, a `{` and what is
/// before it. `None` where the rule doesn't look.
type SameLine = Option<bool>;

/// What the options say of an `else`, a `catch` or a `finally`.
#[derive(Clone, Copy)]
struct Part {
    closing: SameLine,
    opening: SameLine,
}

struct Style<'o> {
    options: &'o Options,
    class: bool,
    method: bool,
    long_methods: bool,
    for_loop: bool,
    if_block: bool,
    try_block: bool,
    otherwise: Part,
    catch: Part,
    finally: Part,
}

impl<'o> Style<'o> {
    fn new(options: &'o Options) -> Style<'o> {
        let same = |rule| options.bool(rule, "sameLine");
        let part = |rule, look, closing, opening| {
            let line = |name| {
                let set = options.flag(rule, name).unwrap_or_else(|| same(rule));
                options.bool(rule, look).then_some(set)
            };
            Part {
                closing: line(closing),
                opening: line(opening),
            }
        };
        Style {
            options,
            class: same("BracesForClass"),
            method: same("BracesForMethod"),
            long_methods: options.bool(
                "BracesForMethod",
                "allowBraceOnNextLineForMultilineDeclarations",
            ),
            for_loop: same("BracesForForLoop"),
            if_block: same("BracesForIfElse"),
            try_block: same("BracesForTryCatchFinally"),
            otherwise: part(
                "BracesForIfElse",
                "validateElse",
                "elseOnSameLineAsClosingBrace",
                "elseOnSameLineAsOpeningBrace",
            ),
            catch: part(
                "BracesForTryCatchFinally",
                "validateCatch",
                "catchOnSameLineAsClosingBrace",
                "catchOnSameLineAsOpeningBrace",
            ),
            finally: part(
                "BracesForTryCatchFinally",
                "validateFinally",
                "finallyOnSameLineAsClosingBrace",
                "finallyOnSameLineAsOpeningBrace",
            ),
        }
    }
}

/// `kinds`: the name of each node's kind, in the order of `lines.nodes`.
pub(super) fn check(
    options: &Options,
    lines: &Lines,
    kinds: &[(&'static str, u16)],
    v: &mut Vec<Violation>,
) {
    let style = Style::new(options);
    // where the statements without braces around the node end
    let mut open = Vec::new();
    // where the class bodies, blocks and closures around the node end, and the kind of what
    // a class body is the body of, with an enum's name
    let mut bodies: Vec<(usize, &str, &str)> = Vec::new();
    let mut owner = ("", "");
    for (&n, (kind, _)) in lines.nodes.iter().zip(kinds) {
        while open.pop_if(|end| *end <= n.start_byte()).is_some() {}
        while bodies.pop_if(|b| b.0 <= n.start_byte()).is_some() {}
        let reports = v.len();
        match *kind {
            "block" | "closure" => bodies.push((n.end_byte(), "block", "")),
            "class_body" | "enum_body" => bodies.push((n.end_byte(), owner.0, owner.1)),
            "enum_constant" | "object_creation_expression" => owner = (*kind, ""),
            "if_statement" => if_else(lines, n, &style, &mut open, v),
            "for_statement" | "for_in_statement" | "while_statement" => {
                let Some((before, body)) = body(n, "body") else {
                    continue;
                };
                let is_while = *kind == "while_statement";
                if body.kind() != "block" {
                    let rule = if is_while {
                        "WhileStatementBraces"
                    } else {
                        "ForStatementBraces"
                    };
                    unbraced(lines, n, before, body, rule, &mut open, v);
                } else if !is_while {
                    let same = Some(style.for_loop);
                    place(lines, n, before, body, "BracesForForLoop", same, v);
                }
            }
            "try_statement" => try_catch(lines, n, &style, v),
            "method_declaration" | "constructor_declaration" => {
                let Some((before, body)) = body(n, "body") else {
                    continue;
                };
                let within = bodies.last().map_or(("", ""), |b| (b.1, b.2));
                // the grammar reads `a b(c) { }` in a method as one too, where it is a call
                if within.0 == "block" {
                    continue;
                }
                // the grammar reads some constants with a body as a constructor
                if *kind == "constructor_declaration"
                    && within.0 == "enum_declaration"
                    && within.1 != super::themes::name_of(lines.src, n)
                {
                    continue;
                }
                let several = n.start_position().row < before.end_position().row;
                if !(style.method && style.long_methods && several) {
                    let name = n.child_by_field_name("name").unwrap_or(n);
                    let same = Some(style.method);
                    place(lines, name, before, body, "BracesForMethod", same, v);
                }
                // Groovy 2 wants the brace of a constant's method on its line
                if within.0 == "enum_constant" && !style.method {
                    v[reports..].iter_mut().for_each(|r| r.fix = None);
                }
            }
            k if super::themes::is_type(k) || k == "annotation_type_declaration" => {
                owner = (k, super::themes::name_of(lines.src, n));
                if let Some((before, body)) = body(n, "body")
                    && (style.class || k != "annotation_type_declaration")
                {
                    let name = n.child_by_field_name("name").unwrap_or(n);
                    let same = Some(style.class);
                    place(lines, name, before, body, "BracesForClass", same, v);
                }
                // in a class, Groovy 3+ reads `trait A` as a field where a line ends after it
                if k == "trait_declaration" && !bodies.is_empty() {
                    v[reports..].iter_mut().for_each(|r| r.fix = None);
                }
            }
            _ => {}
        }
    }
}

/// The field `name` of `n`, with the token or node before it, comments aside.
fn body<'t>(n: Node<'t>, name: &str) -> Option<(Node<'t>, Node<'t>)> {
    let mut c = n.walk();
    let mut before = None;
    let mut more = c.goto_first_child();
    while more {
        if c.field_name() == Some(name) {
            return Some((before?, c.node()));
        }
        if !kind::is(c.node(), kind::COMMENT) {
            before = Some(c.node());
        }
        more = c.goto_next_sibling();
    }
    None
}

fn if_else(lines: &Lines, n: Node, style: &Style, open: &mut Vec<usize>, v: &mut Vec<Violation>) {
    let rule = "BracesForIfElse";
    let Some((paren, then)) = body(n, "consequence") else {
        return;
    };
    let braces = then.kind() == "block";
    if braces {
        place(lines, n, paren, then, rule, Some(style.if_block), v);
    } else {
        unbraced(lines, n, paren, then, "IfStatementBraces", open, v);
    }
    let Some((word, other)) = body(n, "alternative") else {
        return;
    };
    if word.kind() != "else" {
        return;
    }
    if braces {
        place(lines, word, then, word, rule, style.otherwise.closing, v);
    }
    match other.kind() {
        "block" => place(lines, word, word, other, rule, style.otherwise.opening, v),
        "if_statement" => {
            if (style.options).bool("ElseBlockBraces", "bracesRequiredForElseIf") {
                let message = "The else has no braces".to_string();
                v.push(at(word, "ElseBlockBraces", message));
            }
        }
        _ => unbraced(lines, word, word, other, "ElseBlockBraces", open, v),
    }
}

fn try_catch(lines: &Lines, n: Node, style: &Style, v: &mut Vec<Violation>) {
    let rule = "BracesForTryCatchFinally";
    let mut c = n.walk();
    let mut before = None;
    for k in n.children(&mut c).filter(|k| !kind::is(*k, kind::COMMENT)) {
        let part = match k.kind() {
            "block" => {
                if let Some(before) = before {
                    place(lines, n, before, k, rule, Some(style.try_block), v);
                }
                None
            }
            "catch_clause" => Some(style.catch),
            "finally_clause" => Some(style.finally),
            _ => None,
        };
        if let (Some(part), Some(before)) = (part, before)
            && let Some(word) = k.child(0)
            && let Some((last, block)) = body(k, "body")
        {
            place(lines, word, before, word, rule, part.closing, v);
            place(lines, word, last, block, rule, part.opening, v);
        }
        before = Some(k);
    }
}

/// A brace and the token beside it, `before` and `after`, that aren't on one line where the
/// rule wants them there, or are where it doesn't. The report goes on the start of `of`.
fn place(
    lines: &Lines,
    of: Node,
    before: Node,
    after: Node,
    rule: &'static str,
    same: SameLine,
    v: &mut Vec<Violation>,
) {
    let row = before.end_position().row;
    let is = row == after.start_position().row;
    let Some(same) = same.filter(|&same| same != is) else {
        return;
    };
    let gap = before.end_byte()..after.start_byte();
    let with = if same {
        " ".to_string()
    } else {
        format!(
            "{}{}",
            lines.eol(row),
            lines.indent(of.start_position().row)
        )
    };
    let fix = (lines.src[gap.clone()].trim().is_empty()).then_some(Edit { range: gap, with });
    let of = of.child(0).filter(|k| !k.is_named()).unwrap_or(of);
    let word = match rule {
        "BracesForClass" => "class",
        "BracesForMethod" => "method",
        _ => &lines.src[of.byte_range()],
    };
    // the `}` before an `else`, or the `{` after one
    let brace = if after.child_count() == 0 { '}' } else { '{' };
    let message = if same {
        format!("The `{brace}` isn't on the line of the {word}")
    } else {
        format!("The `{brace}` is on the line of the {word}")
    };
    v.push(Violation {
        fix,
        ..at(of, rule, message)
    });
}

/// `body`, the statement without braces of `n`, which is an `if`, a loop or an `else`. It comes
/// after `before`.
fn unbraced(
    lines: &Lines,
    n: Node,
    before: Node,
    body: Node,
    rule: &'static str,
    open: &mut Vec<usize>,
    v: &mut Vec<Violation>,
) {
    open.push(body.end_byte());
    let otherwise = rule == "IfStatementBraces" && n.child_by_field_name("alternative").is_some();
    let fix = (open.len() <= MAX_NESTED)
        .then(|| braces(lines, before, body, otherwise))
        .flatten();
    let word = n.child(0).unwrap_or(n);
    let message = format!("The {} has no braces", &lines.src[word.byte_range()]);
    v.push(Violation {
        fix,
        ..at(word, rule, message)
    });
}

/// The edit that puts `body` in braces. `None` where that isn't safe or can't be told: an
/// empty statement, a declaration (which a block would hide from the code after it), a label,
/// and a line with more on it that would have to move. `otherwise`: an `else` comes after it.
fn braces(lines: &Lines, before: Node, body: Node, otherwise: bool) -> Option<Edit> {
    let src = lines.src;
    if matches!(
        body.kind(),
        ";" | "local_variable_declaration" | "multi_assignment_declaration" | "labeled_statement"
    ) {
        return None;
    }
    // what is on the line after `at`
    let rest = |at: usize| src[at..].trim_start_matches([' ', '\t', '\r']);
    let ends = |r: &str| r.is_empty() || r.starts_with('\n') || r.starts_with("//");
    let is_else = |r: &str| otherwise && r.starts_with("else");
    let mut end = body.end_byte();
    // the grammar reads some commands, `println x`, as two statements
    while !ends(rest(end)) && !is_else(rest(end)) && !rest(end).starts_with([';', '}']) {
        if rest(end).starts_with("/*") {
            return None;
        }
        let next = lines.nodes.partition_point(|n| n.start_byte() < end);
        end = lines.nodes.get(next)?.end_byte().max(end + 1);
    }
    let semicolon = rest(end).strip_prefix(';').map(|r| src.len() - r.len());
    let row = before.end_position().row;
    let indent = lines.indent(row);
    let start = before.end_byte();
    let eol = lines.eol(row);
    if body.start_position().row > row {
        end = semicolon.unwrap_or(end);
        if ends(rest(end)) {
            // a comment beside the statement stays there
            let line = src[end..].find('\n').map_or(src.len(), |i| end + i);
            end += src[end..line].trim_end().len();
        } else if !is_else(rest(end)) {
            return None;
        }
        let mut with = format!(" {{{}{eol}{indent}}}", &src[start..end]);
        if otherwise {
            let after = src[end..].trim_start();
            if after.starts_with("else") {
                end = src.len() - after.len();
                with.push(' ');
            }
        }
        return Some(Edit {
            range: start..end,
            with,
        });
    }
    if let Some(after) = semicolon
        && (ends(rest(after)) || rest(after).starts_with('}') || is_else(src[after..].trim_start()))
    {
        end = after;
    }
    let from = src.len() - src[start..].trim_start().len();
    let with = if src[from..end].contains('\n') {
        let code = lines.set_apart(from..end, row, indent);
        format!(" {{{code}{eol}{indent}}}")
    } else {
        format!(" {{ {} }}", &src[from..end])
    };
    Some(Edit {
        range: start..end,
        with,
    })
}

#[cfg(test)]
mod tests {
    use super::super::layout::tests::{fixed, fixed_with};
    use super::super::themes::tests::lines;
    use crate::scaling::assert_scales_up_to as scales;

    const IF: &str = "IfStatementBraces";
    const ELSE: &str = "ElseBlockBraces";
    const FOR: &str = "ForStatementBraces";
    const WHILE: &str = "WhileStatementBraces";
    const ADD: [&str; 4] = [IF, ELSE, FOR, WHILE];

    fn adds(src: &str, to: &str) {
        assert_eq!(fixed(src, &ADD).as_deref(), Some(to), "{src:?}");
        // what comes out is settled, and what formatting leaves
        assert_eq!(fixed(to, &ADD), None, "{to:?}");
    }

    #[test]
    fn braces_around_a_statement() {
        adds("if (a) b()\n", "if (a) { b() }\n");
        adds(
            "if (a) return\n[1].each { }\n",
            "if (a) { return }\n[1].each { }\n",
        );
        adds("if (a) b(); else c();\n", "if (a) { b(); } else { c(); }\n");
        adds("if (a) b(); c()\n", "if (a) { b() }; c()\n");
        adds("x.each { if (it) y() }\n", "x.each { if (it) { y() } }\n");
        adds(
            "if (a)\n    b()\nelse\n    c()\n",
            "if (a) {\n    b()\n} else {\n    c()\n}\n",
        );
        adds(
            "  if (a) // d\n    // e\n    b(); // f\n  // g\n  else /* h */\n    c()\n",
            "  if (a) { // d\n    // e\n    b(); // f\n  }\n  // g\n  else { /* h */\n    c()\n  }\n",
        );
        adds(
            "if (a)\r\n  b()\r\nc()\r\n",
            "if (a) {\r\n  b()\r\n}\r\nc()\r\n",
        );
        adds(
            "while (a.next())\n    b()\nfor (int i = 0; i < 2; i++) c()\n",
            "while (a.next()) {\n    b()\n}\nfor (int i = 0; i < 2; i++) { c() }\n",
        );
        // the last line has no line break
        adds("if (a)\n  b()", "if (a) {\n  b()\n}");
    }

    #[test]
    fn commands_the_grammar_splits() {
        adds("if (a) println x\n", "if (a) { println x }\n");
        adds("if (a) foo bar baz\n", "if (a) { foo bar baz }\n");
        adds("for (x in xs) println x\n", "for (x in xs) { println x }\n");
        adds(
            "for (x in xs)\n    println x\nb()\n",
            "for (x in xs) {\n    println x\n}\nb()\n",
        );
    }

    #[test]
    fn a_statement_of_several_lines_goes_on_its_own() {
        adds(
            "if (a) b {\n    c()\n}\n",
            "if (a) {\n    b {\n        c()\n    }\n}\n",
        );
        adds(
            "if (a) return b(c,\n                d) // e\n",
            "if (a) {\n    return b(c,\n                d)\n} // e\n",
        );
        adds("if (a) b '''\nc\n'''\n", "if (a) {\n    b '''\nc\n'''\n}\n");
    }

    #[test]
    fn a_dangling_else_stays_with_its_if() {
        adds(
            "if (a) if (b) c() else d()\n",
            "if (a) { if (b) { c() } else { d() } }\n",
        );
        adds(
            "if (a)\n    if (b)\n        c()\n    else\n        d()\n",
            "if (a) {\n    if (b) {\n        c()\n    } else {\n        d()\n    }\n}\n",
        );
        adds(
            "if (a) {\n    for (x in b) if (x) c()\n} else d()\n",
            "if (a) {\n    for (x in b) { if (x) { c() } }\n} else { d() }\n",
        );
    }

    #[test]
    fn what_only_gets_a_report() {
        for src in [
            "if (a) int b = 1\n",
            "if (a) b: while (c) { d() }\n",
            "if (a)\n    b(); c()\n",
            "if (a) b() /* c */\n",
        ] {
            let n = lines(src, IF).len();
            assert_eq!(n, 1, "{src:?}");
            assert_eq!(fixed(src, &[IF]), None, "{src:?}");
        }
        for src in [
            "if (a) { }\n",
            "if (a) { b() } else if (c) { d() } else { e() }\n",
            "for (x in xs) { }\nwhile (a) { }\ndo b() while (a)\n",
            "def x = a ? b : c\n",
        ] {
            for rule in ADD {
                assert!(lines(src, rule).is_empty(), "{rule}: {src:?}");
            }
        }
        let chain = "if (a) { b() } else if (c) { d() }\n";
        let lint = "ElseBlockBraces = { bracesRequiredForElseIf = true }";
        let cfg = crate::config::Config::parse(&format!("[lint]\n{lint}")).unwrap();
        let cx = crate::lint::Context::new(|_| None).with_options(&cfg.options);
        let path = std::path::Path::new("A.groovy");
        let vs = crate::lint::lint_opt_in(path, chain, None, &cx).unwrap();
        let found: Vec<_> = vs.iter().filter(|v| v.rule == ELSE).collect();
        assert_eq!(found.len(), 1);
        assert!(found[0].fix.is_none());
    }

    #[test]
    fn where_the_brace_goes() {
        let next = "class A\n{\n    A()\n    {\n    }\n    def f(int a,\n          int b) throws C\n    {\n        if (a)\n        {\n            b()\n        }\n        else\n        {\n            c()\n        }\n        for (x in b)\n        {\n        }\n        try\n        {\n        }\n        catch (D d)\n        {\n        }\n        finally\n        {\n        }\n    }\n}\n";
        let same = "class A {\n    A() {\n    }\n    def f(int a,\n          int b) throws C {\n        if (a) {\n            b()\n        } else {\n            c()\n        }\n        for (x in b) {\n        }\n        try {\n        } catch (D d) {\n        } finally {\n        }\n    }\n}\n";
        let rules = [
            "BracesForClass",
            "BracesForMethod",
            "BracesForIfElse",
            "BracesForForLoop",
            "BracesForTryCatchFinally",
        ];
        let lint = |same: bool| {
            format!(
                "BracesForClass = {{ sameLine = {same} }}\nBracesForMethod = {{ sameLine = {same} }}\nBracesForForLoop = {{ sameLine = {same} }}\nBracesForIfElse = {{ sameLine = {same}, validateElse = true }}\nBracesForTryCatchFinally = {{ sameLine = {same}, validateCatch = true, validateFinally = true }}"
            )
        };
        assert_eq!(fixed_with(&lint(true), next, &rules).as_deref(), Some(same));
        assert_eq!(fixed_with(&lint(true), same, &rules), None);
        assert_eq!(
            fixed_with(&lint(false), same, &rules).as_deref(),
            Some(next)
        );
        assert_eq!(fixed_with(&lint(false), next, &rules), None);
        // `else`, `catch` and `finally` only when asked
        let left = "if (a) {\n}\nelse\n{\n}\ntry {\n}\ncatch (b)\n{\n}\nfinally\n{\n}\n";
        assert_eq!(fixed(left, &rules), None);
        // each side of an `else` on its own
        let lint =
            "BracesForIfElse = { validateElse = true, elseOnSameLineAsClosingBrace = false }";
        assert_eq!(
            fixed_with(lint, "if (a) {\n} else\n{\n}\n", &rules).as_deref(),
            Some("if (a) {\n}\nelse {\n}\n")
        );
        // a comment in between keeps the brace where it is
        let comment = "if (a) // b\n{\n}\n";
        assert_eq!(lines(comment, "BracesForIfElse"), [1]);
        assert_eq!(fixed(comment, &rules), None);
        // without braces, or without a body, there is nothing to place
        let none = "if (a)\n  b()\nfor (x in c)\n  d()\ninterface E {\n  int f()\n}\n";
        assert!(rules.iter().all(|r| lines(none, r).is_empty()));
        let long = "def f(a,\n      b)\n{\n}\ndef g(a)\n{\n}\n";
        let allow = "BracesForMethod = { allowBraceOnNextLineForMultilineDeclarations = true }";
        assert_eq!(
            fixed_with(allow, long, &rules).as_deref(),
            Some("def f(a,\n      b)\n{\n}\ndef g(a) {\n}\n")
        );
    }

    #[test]
    fn a_brace_that_would_change_what_the_code_is_stays() {
        let class = "BracesForClass = { sameLine = false }";
        let method = "BracesForMethod = { sameLine = false }";
        let moves = |toml: &str, src: &str| {
            let rule = toml.split(' ').next().unwrap();
            let cfg = crate::config::Config::parse(&format!("[lint]\n{toml}")).unwrap();
            let cx = crate::lint::Context::new(|_| None).with_options(&cfg.options);
            let path = std::path::Path::new("A.groovy");
            let vs = crate::lint::lint_opt_in(path, src, None, &cx).unwrap();
            let vs = vs.iter().filter(|v| v.rule == rule);
            vs.map(|v| v.fix.is_some()).collect::<Vec<_>>()
        };
        // a field `B` of the type `trait` on Groovy 3+, either way
        assert_eq!(moves(class, "class A {\n  trait B { }\n}\n"), [true, false]);
        assert_eq!(
            moves("BracesForClass = true", "class A {\n  trait B\n  { }\n}\n"),
            [false]
        );
        assert_eq!(
            moves(class, "trait B { }\nclass A { class C { } }\n"),
            [true; 3]
        );
        // Groovy 2.4 doesn't parse it in a constant
        assert_eq!(
            moves(
                method,
                "enum A {\n  B { int f() { new C() { int g() { 1 } } } };\n  int h() { 1 }\n}\n"
            ),
            [false, true, true]
        );
        // two constants, of which the grammar reads the second as a constructor
        let src = "enum F {\n  G() { def a = 1\n    int f() { 1 }\n  },\n  H() { def a = 1\n    int f() { 1 }\n  }\n}\n";
        assert_eq!(moves(method, src), [false]);
        assert_eq!(moves(method, "enum F { G; F() { } }\n"), [true]);
        // calls, for all the grammar says
        let src = "f {\n  a b(true) { c() }\n}\ndef g() { a b(d) { c() } }\n";
        assert_eq!(moves(method, src), [true]);
    }

    #[test]
    fn linear_time() {
        let lint = |src: &str| {
            crate::lint::lint(src).expect("parses");
        };
        // nested, the fixes past the first few wait
        let nested = |n: usize| lint(&("if (a)\n".repeat(n) + "b()\n"));
        scales("nested ifs", nested, 50, 800, 4, 8);
        let row = |n: usize| lint(&("if (a) b(); else c(); ".repeat(n) + "\n"));
        scales("ifs in a line", row, 250, 16_000, 4, 8);
        let commands = |n: usize| lint(&"if (a) foo bar baz\n".repeat(n));
        scales("commands", commands, 250, 16_000, 4, 8);
        let chain = |n: usize| lint(&("if (a) b()\n".to_string() + &"else if (a) b()\n".repeat(n)));
        scales("else ifs", chain, 50, 800, 4, 8);
    }
}
