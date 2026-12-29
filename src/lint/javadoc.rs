//! The rules on Javadoc comments: empty lines, and tags without what they are to tell.
//!
//! As CodeNarc does, they look only at a comment whose `/**` is alone on its line, and in it
//! only at the lines with a `*`, up to the first one without. Each rule reports the first
//! place in a comment. Its fix is on the whole comment and does all the places of that rule,
//! so that the fixes of two rules in one comment are made one after the other.

use super::options::{Opt, Options, Preset, RuleOptions};
use super::themes::On;
use super::{Edit, Rule, Violation, quoted};
use crate::text;
use std::ops::Range;
use tree_sitter::Node;

/// Declares a rule on an empty tag, which only differ in the tag.
macro_rules! empty_tag {
    ($name:literal, $tag:literal, $good:literal) => {
        Rule {
            name: $name,
            default: false,
            description: concat!("a `", $tag, "` with nothing after it on its line, in a Javadoc comment"),
            why: "The tag tells the reader nothing. It is often what an editor put there, never filled in.",
            bad: concat!("/**\n * Adds an order.\n *\n * ", $tag, "\n */\ndef add(order) { }"),
            good: concat!("/**\n * Adds an order.\n *\n * ", $tag, " ", $good, "\n */\ndef add(order) { }"),
            fixable: true,
        }
    };
}

/// The same for one that names something and doesn't say what it is.
macro_rules! missing_description {
    ($name:literal, $tag:literal, $of:literal, $good:literal) => {
        Rule {
            name: $name,
            default: false,
            description: concat!(
                "a `",
                $tag,
                "` with only a name after it on its line, in a Javadoc comment"
            ),
            why: "The name is in the code already. What the reader wants to know is what it means.",
            bad: concat!(
                "/**\n * Adds an order.\n *\n * ",
                $tag,
                " ",
                $of,
                "\n */\ndef add(order) { }"
            ),
            good: concat!(
                "/**\n * Adds an order.\n *\n * ",
                $tag,
                " ",
                $of,
                " ",
                $good,
                "\n */\ndef add(order) { }"
            ),
            fixable: false,
        }
    };
}

pub(super) const RULES: &[Rule] = &[
    // Javadoc (src/lint/javadoc.rs)
    Rule {
        name: SEVERAL,
        default: false,
        description: "two or more empty lines in a row in a Javadoc comment",
        why: "One empty line sets paragraphs apart as well.",
        bad: "/**\n * Adds an order.\n *\n *\n * It is sent the next day.\n */\ndef add(order) { }",
        good: "/**\n * Adds an order.\n *\n * It is sent the next day.\n */\ndef add(order) { }",
        fixable: true,
    },
    empty_tag!("JavadocEmptyAuthorTag", "@author", "Ann"),
    empty_tag!(
        "JavadocEmptyExceptionTag",
        "@exception",
        "IOException if it can't be saved"
    ),
    Rule {
        name: FIRST,
        default: false,
        description: "a Javadoc comment that starts with an empty line",
        why: "The line says nothing, and moves the text away from the start of the comment.",
        bad: "/**\n *\n * Adds an order.\n */\ndef add(order) { }",
        good: "/**\n * Adds an order.\n */\ndef add(order) { }",
        fixable: true,
    },
    Rule {
        name: LAST,
        default: false,
        description: "a Javadoc comment that ends with an empty line",
        why: "The line says nothing, and moves the text away from the code it is about.",
        bad: "/**\n * Adds an order.\n *\n */\ndef add(order) { }",
        good: "/**\n * Adds an order.\n */\ndef add(order) { }",
        fixable: true,
    },
    empty_tag!("JavadocEmptyParamTag", "@param", "order what was ordered"),
    empty_tag!(
        "JavadocEmptyReturnTag",
        "@return",
        "the number of the order"
    ),
    empty_tag!("JavadocEmptySeeTag", "@see", "Order"),
    empty_tag!("JavadocEmptySinceTag", "@since", "1.2"),
    empty_tag!(
        "JavadocEmptyThrowsTag",
        "@throws",
        "IOException if it can't be saved"
    ),
    empty_tag!("JavadocEmptyVersionTag", "@version", "1.2"),
    missing_description!(
        "JavadocMissingExceptionDescription",
        "@exception",
        "IOException",
        "if it can't be saved"
    ),
    missing_description!(
        "JavadocMissingParamDescription",
        "@param",
        "order",
        "what was ordered"
    ),
    missing_description!(
        "JavadocMissingThrowsDescription",
        "@throws",
        "IOException",
        "if it can't be saved"
    ),
];

const SEVERAL: &str = "JavadocConsecutiveEmptyLines";
const FIRST: &str = "JavadocEmptyFirstLine";
const LAST: &str = "JavadocEmptyLastLine";

/// The tag of each rule on an empty one, and of each on one without a description.
const EMPTY: &[(&str, &str)] = &[
    ("JavadocEmptyAuthorTag", "@author"),
    ("JavadocEmptyExceptionTag", "@exception"),
    ("JavadocEmptyParamTag", "@param"),
    ("JavadocEmptyReturnTag", "@return"),
    ("JavadocEmptySeeTag", "@see"),
    ("JavadocEmptySinceTag", "@since"),
    ("JavadocEmptyThrowsTag", "@throws"),
    ("JavadocEmptyVersionTag", "@version"),
];
const MISSING: &[(&str, &str)] = &[
    ("JavadocMissingExceptionDescription", "@exception"),
    ("JavadocMissingParamDescription", "@param"),
    ("JavadocMissingThrowsDescription", "@throws"),
];

const MULTILINE: &str = "allowMultiline";

/// The option of the rule on a tag.
const fn on_tag(rule: &'static str) -> RuleOptions {
    RuleOptions {
        rule,
        options: &[Opt {
            name: MULTILINE,
            default: Preset::Bool(false),
            about: "leave a tag alone whose text starts on the line after it",
        }],
    }
}

pub(super) const OPTIONS: &[RuleOptions] = &[
    on_tag("JavadocEmptyAuthorTag"),
    on_tag("JavadocEmptyExceptionTag"),
    on_tag("JavadocEmptyParamTag"),
    on_tag("JavadocEmptyReturnTag"),
    on_tag("JavadocEmptySeeTag"),
    on_tag("JavadocEmptySinceTag"),
    on_tag("JavadocEmptyThrowsTag"),
    on_tag("JavadocEmptyVersionTag"),
    on_tag("JavadocMissingExceptionDescription"),
    on_tag("JavadocMissingParamDescription"),
    on_tag("JavadocMissingThrowsDescription"),
];

/// What stands where the lines of a comment may be an example, which empty lines and tags
/// can be part of.
const EXAMPLES: &[&str] = &["<pre", "```", "{@snippet", "{code", "----"];

/// What a line of a comment holds.
#[derive(Clone, Copy, PartialEq)]
enum Has<'s> {
    /// Not even a `*`.
    Nothing,
    /// A `*` alone.
    Star,
    /// A block tag, and all that follows it on the line.
    Tag(&'s str, &'s str),
    Text,
    /// The `*/`.
    End,
    /// Text without a `*` before it, where CodeNarc stops.
    Bare,
}

struct Line<'s> {
    /// Its bytes in the comment, with the line break.
    range: Range<usize>,
    has: Has<'s>,
}

/// White space as Java's regular expressions have it.
fn space(c: char) -> bool {
    matches!(c, ' ' | '\t'..='\r')
}

/// The lines of the comment `t` after its `/**`, if that is alone on its line.
fn lines(t: &str) -> Option<Vec<Line<'_>>> {
    let rest = t.strip_prefix("/**")?;
    let mut at = t.len() - rest.len() + rest.find('\n')? + 1;
    if !t[3..at].trim_matches(space).is_empty() {
        return None;
    }
    let mut all = Vec::new();
    for l in t[at..].split_inclusive('\n') {
        let trimmed = l.trim_matches(space);
        let has = match trimmed.strip_prefix('*') {
            None if trimmed.is_empty() => Has::Nothing,
            None => Has::Bare,
            Some("/") => Has::End,
            Some(after) => {
                let after = after.trim_start_matches(space);
                match after.split_once(space) {
                    _ if after.is_empty() => Has::Star,
                    _ if !after.starts_with('@') => Has::Text,
                    Some((tag, more)) => Has::Tag(tag, more.trim_start_matches(space)),
                    None => Has::Tag(after, ""),
                }
            }
        };
        all.push(Line {
            range: at..at + l.len(),
            has,
        });
        at += l.len();
    }
    Some(all)
}

/// A comment, and which rules look at it.
struct Comment<'s, 'c> {
    node: Node<'s>,
    text: &'s str,
    lines: Vec<Line<'s>>,
    /// How many of them come before the first that is `Bare`.
    known: usize,
    options: &'c Options,
}

/// `nodes`: all of the file's, in preorder; `kinds`: the name of each one's kind.
pub(super) fn check(
    src: &str,
    on: On,
    options: &Options,
    nodes: &[Node],
    kinds: &[(&'static str, u16)],
    v: &mut Vec<Violation>,
) {
    let wanted: Vec<&'static str> = RULES
        .iter()
        .map(|r| r.name)
        .filter(|r| !on.is_off(r))
        .collect();
    for (&node, (kind, _)) in nodes.iter().zip(kinds) {
        if *kind != "groovydoc_comment" {
            continue;
        }
        let text = text(node, src);
        let Some(lines) = lines(text) else { continue };
        let known = lines.iter().take_while(|l| l.has != Has::Bare).count();
        let c = Comment {
            node,
            text,
            lines,
            known,
            options,
        };
        for rule in &wanted {
            v.extend(c.look(rule));
        }
    }
}

impl Comment<'_, '_> {
    /// What `rule` reports.
    fn look(&self, rule: &'static str) -> Option<Violation> {
        let lines = &self.lines[..self.known];
        // the lines with a `*`, each with its place
        let mut starred = lines
            .iter()
            .enumerate()
            .filter(|(_, l)| l.has != Has::Nothing)
            .map(|(i, l)| (i, l.has))
            .peekable();
        let tag = |of: &[(&str, &'static str)]| of.iter().find(|(r, _)| *r == rule).map(|t| t.1);
        if let Some(tag) = tag(EMPTY) {
            let (i, _) = starred.find(|&(i, has)| {
                has == Has::Tag(tag, "") && !(self.multiline(rule) && self.goes_on(i))
            })?;
            let fix = || self.without_tag(tag, i);
            return Some(self.report(
                rule,
                Some(i),
                format!("The Javadoc tag {tag} is empty"),
                fix,
            ));
        }
        if let Some(tag) = tag(MISSING) {
            let (i, name) = starred.find_map(|(i, has)| match has {
                Has::Tag(t, name)
                    if t == tag
                        && !name.is_empty()
                        && !name.contains(space)
                        && !(self.multiline(rule) && self.goes_on(i)) =>
                {
                    Some((i, name))
                }
                _ => None,
            })?;
            let message = format!("The Javadoc doesn't say what {tag} {} is", quoted(name));
            return Some(self.report(rule, Some(i), message, || None));
        }
        match rule {
            SEVERAL => {
                let (i, _) = std::iter::from_fn(|| {
                    let (_, has) = starred.next()?;
                    let next = starred.peek().copied();
                    Some(next.filter(|n| has == Has::Star && n.1 == Has::Star))
                })
                .flatten()
                .next()?;
                let message = "The Javadoc has several empty lines in a row".into();
                Some(self.report(rule, Some(i), message, || self.without_repeats()))
            }
            FIRST => {
                starred.next().filter(|(_, has)| *has == Has::Star)?;
                let message = "The Javadoc starts with an empty line".into();
                // the ones after it that are empty too
                let end = lines.iter().take_while(|l| is_empty(l.has)).count();
                Some(self.report(rule, None, message, || self.without(|i| i < end)))
            }
            LAST => {
                let last = starred
                    .take_while(|(_, has)| *has != Has::End)
                    .last()
                    .filter(|(_, has)| *has == Has::Star)?;
                let end = lines.iter().position(|l| l.has == Has::End)?;
                let empty = lines[..end].iter().rev().take_while(|l| is_empty(l.has));
                let from = end - empty.count();
                let message = "The Javadoc ends with an empty line".into();
                let fix = || self.without(|i| (from..end).contains(&i));
                Some(self.report(rule, Some(last.0), message, fix))
            }
            _ => None,
        }
    }

    fn multiline(&self, rule: &'static str) -> bool {
        self.options.bool(rule, MULTILINE)
    }

    /// Whether the line after line `i` has text.
    fn goes_on(&self, i: usize) -> bool {
        self.lines.get(i + 1).is_some_and(|l| l.has == Has::Text)
    }

    /// A report on line `i`, or on the `/**`.
    fn report(
        &self,
        rule: &'static str,
        i: Option<usize>,
        message: String,
        fix: impl FnOnce() -> Option<String>,
    ) -> Violation {
        let start = self.node.start_position();
        let (row, col, of) = match i {
            None => (start.row, start.column, 0..3),
            Some(i) => {
                let line = &self.lines[i].range;
                let t = &self.text[line.clone()];
                let from = line.start + t.len() - t.trim_start_matches(space).len();
                let to = line.start + t.trim_end_matches(space).len();
                (start.row + 1 + i, from - line.start, from..to)
            }
        };
        let base = self.node.start_byte();
        Violation {
            line: row + 1,
            col: col + 1,
            end_line: row + 1,
            end_col: col + of.len() + 1,
            rule,
            message,
            fix: fix().map(|with| Edit {
                range: self.node.byte_range(),
                with,
            }),
            span: base + of.start..base + of.end,
            owner: None,
            method_line: None,
        }
    }

    /// The comment without the lines that `goes` says.
    fn without(&self, goes: impl Fn(usize) -> bool) -> Option<String> {
        let first = self.lines.first()?.range.start;
        let mut out = String::with_capacity(self.text.len());
        out.push_str(&self.text[..first]);
        for (i, l) in self.lines.iter().enumerate() {
            if !goes(i) {
                out.push_str(&self.text[l.range.clone()]);
            }
        }
        Some(out)
    }

    fn has_example(&self) -> bool {
        EXAMPLES.iter().any(|e| self.text.contains(e))
    }

    /// The comment with one of the empty lines in each row.
    fn without_repeats(&self) -> Option<String> {
        if self.has_example() {
            return None;
        }
        let mut goes = vec![false; self.lines.len()];
        let mut after_empty = false;
        for (l, goes) in self.lines[..self.known].iter().zip(&mut goes) {
            match l.has {
                Has::Nothing => {}
                Has::Star => *goes = std::mem::replace(&mut after_empty, true),
                _ => after_empty = false,
            }
        }
        self.without(|i| goes[i])
    }

    /// The comment without each empty `tag`, if there is nothing below the one on line `at`
    /// that belongs to it. The empty lines that would then come first, last or in a row go
    /// with it.
    fn without_tag(&self, tag: &str, at: usize) -> Option<String> {
        if self.has_example() {
            return None;
        }
        let mut goes = vec![false; self.lines.len()];
        // from the end up, whether the lines below have something for a tag here
        let mut taken = true;
        for (i, l) in self.lines.iter().enumerate().rev() {
            match l.has {
                Has::Nothing | Has::Star => {}
                Has::Text | Has::Bare => taken = true,
                Has::End => taken = false,
                Has::Tag(t, more) => {
                    goes[i] = t == tag && more.is_empty() && !taken;
                    taken = false;
                }
            }
        }
        if !goes[at] {
            return None;
        }
        // the places of the lines that stay so far, with the empty ones at the end
        let mut empty = Vec::new();
        let (mut first, mut cut) = (true, false);
        for i in 0..self.lines.len() {
            if goes[i] {
                cut = true;
            } else if is_empty(self.lines[i].has) {
                empty.push(i);
            } else {
                if cut {
                    // one stays between two texts, as before the tag that went
                    let stay = usize::from(!first && self.lines[i].has != Has::End);
                    empty.drain(..stay.min(empty.len()));
                    for &e in &empty {
                        goes[e] = true;
                    }
                }
                empty.clear();
                (first, cut) = (false, false);
            }
        }
        self.without(|i| goes[i])
    }
}

fn is_empty(has: Has) -> bool {
    matches!(has, Has::Nothing | Has::Star)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fix::{Fix, fix};
    use crate::lint::options::tests::lines as with;
    use crate::lint::themes::tests::lines;
    use std::path::Path;

    /// `src` after `--fix` with only `rules` on.
    fn fixed(src: &str, rules: &[&str]) -> String {
        let mut cfg = "[lint]\nextends = []\n".to_string();
        for r in rules {
            cfg += &format!("{r} = true\n");
        }
        let cfg = crate::config::Config::parse(&cfg).unwrap();
        let cx = crate::lint::Context::new(|_| None).for_config(&cfg);
        let wanted = |v: &Violation, _: &str| cfg.rule_enabled(v.rule);
        match fix(Path::new("A.groovy"), src, None, &cx, wanted) {
            Fix::Fixed(out, _) => out,
            Fix::Nothing => src.into(),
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

    fn all() -> Vec<&'static str> {
        RULES.iter().map(|r| r.name).collect()
    }

    fn comment(body: &str) -> String {
        format!("/**\n{body} */\ndef a\n")
    }

    #[test]
    fn empty_lines() {
        let src = "/**\n *\n * a\n *\n *\n * b\n *\n *\n *\n */\ndef a\n";
        assert_eq!(lines(src, FIRST), [1]);
        assert_eq!(lines(src, SEVERAL), [5]);
        assert_eq!(lines(src, LAST), [9]);
        assert_eq!(fixed(src, &[FIRST]), src.replacen(" *\n", "", 1));
        assert_eq!(
            fixed(src, &[SEVERAL]),
            "/**\n *\n * a\n *\n * b\n *\n */\ndef a\n"
        );
        assert_eq!(
            fixed(src, &[LAST]),
            "/**\n *\n * a\n *\n *\n * b\n */\ndef a\n"
        );
        let clean = "/**\n * a\n *\n * b\n */\ndef a\n";
        assert_eq!(fixed(src, &all()), clean);
        assert_eq!(
            fixed(&src.replace('\n', "\r\n"), &all()),
            clean.replace('\n', "\r\n")
        );
        // with spaces after the `*`, and a line without one between
        let src = "/** \t\n * \n\n * a\n * \n\n *\t\n * b\n *  \n\n */\ndef a\n";
        assert_eq!(lines(src, FIRST), [1]);
        assert_eq!(lines(src, SEVERAL), [7]);
        assert_eq!(lines(src, LAST), [9]);
        assert_eq!(
            fixed(src, &all()),
            "/** \t\n * a\n * \n\n * b\n */\ndef a\n"
        );
        // nothing but empty lines
        let src = comment(" *\n *\n");
        for (rule, line) in [(FIRST, 1), (SEVERAL, 3), (LAST, 3)] {
            assert_eq!(lines(&src, rule), [line], "{rule}");
        }
        assert_eq!(fixed(&src, &all()), "/**\n */\ndef a\n");
    }

    #[test]
    fn comments_that_no_rule_looks_at() {
        let body = " *\n *\n * @param\n * @param x\n *\n */\ndef a\n";
        for start in ["/*\n", "/***\n", "/** a\n", "/**\n a\n", "/** */ /*\n"] {
            let src = format!("{start}{body}");
            for rule in all() {
                assert_eq!(lines(&src, rule), [], "{rule}: {src}");
            }
        }
        // in a string, and on one line
        for src in [
            "def s = '''\n/**\n *\n *\n * @param\n *\n */\n'''\n",
            "/** */\ndef a\n",
            "/***/\ndef a\n",
            "/** @param */\ndef a\n",
            "/**/\ndef a\n",
        ] {
            for rule in all() {
                assert_eq!(lines(src, rule), [], "{rule}: {src}");
            }
        }
        // up to a line without a `*`
        let src = "/**\n * a\n   b\n *\n *\n * @see\n *\n */\ndef a\n";
        for rule in all() {
            assert_eq!(lines(src, rule), [], "{rule}");
        }
    }

    #[test]
    fn empty_tags() {
        for (rule, tag) in EMPTY {
            let src = comment(&format!(" * a\n *\n * {tag}\n * @x y\n * {tag} \n"));
            assert_eq!(lines(&src, rule), [4], "{rule}");
            assert_eq!(
                fixed(&src, &[rule]),
                comment(" * a\n *\n * @x y\n"),
                "{rule}"
            );
            for body in [
                format!(" * {tag} a\n"),
                format!(" * {tag}s\n"),
                format!(" * a {tag}\n"),
                format!(" * {{{tag}}}\n"),
            ] {
                assert_eq!(lines(&comment(&body), rule), [], "{rule}: {body}");
            }
        }
        let rule = "JavadocEmptyReturnTag";
        let same = |body: &str| {
            let src = comment(body);
            assert_eq!(lines(&src, rule).len(), 1, "{body}");
            assert_eq!(fixed(&src, &[rule]), src);
        };
        // the text below belongs to the tag, or may be an example
        same(" * a\n * @return\n *   b\n");
        same(" * a\n * @return\n *\n * b\n");
        same(" * a\n * @return\n b\n");
        same(" * <pre>\n * @return\n * </pre>\n");
        // the empty lines around it go where they would be too many
        for (body, out) in [
            (" * a\n *\n * @return\n", " * a\n"),
            (" * a\n * @return\n *\n", " * a\n"),
            (" * @return\n *\n * @see b\n", " * @see b\n"),
            (
                " * a\n *\n * @return\n *\n * @see b\n",
                " * a\n *\n * @see b\n",
            ),
            (" * a\n * @return\n * @see b\n", " * a\n * @see b\n"),
            (" * a\n * @return\n *\n * @see b\n", " * a\n *\n * @see b\n"),
            (" *\n * @return\n", ""),
            // these had nothing to do with it
            (
                " *\n * a\n *\n *\n * b\n * @return\n * @see c\n",
                " *\n * a\n *\n *\n * b\n * @see c\n",
            ),
        ] {
            assert_eq!(fixed(&comment(body), &[rule]), comment(out), "{body}");
        }
        // one that can go and one that can't
        let src = comment(" * @return\n * @return\n * a\n");
        assert_eq!(fixed(&src, &[rule]), comment(" * @return\n * a\n"));
    }

    /// Every fix in one comment, which each take a round.
    #[test]
    fn all_fixes_in_one_comment() {
        let tags: String = EMPTY
            .iter()
            .map(|(_, t)| format!(" * {t}\n *\n *\n"))
            .collect();
        let src = comment(&format!(" *\n * a\n{tags}"));
        assert_eq!(fixed(&src, &all()), comment(" * a\n"));
    }

    #[test]
    fn missing_descriptions() {
        for (rule, tag) in MISSING {
            let src = comment(&format!(" * {tag} a b\n * {tag} <T>  \n * {tag} c\n"));
            assert_eq!(lines(&src, rule), [3], "{rule}");
            for body in [
                format!(" * {tag} a - b\n"),
                format!(" * {tag}\n"),
                format!(" * {tag}\n *\n"),
                format!(" * {tag}s a\n"),
            ] {
                assert_eq!(lines(&comment(&body), rule), [], "{rule}: {body}");
            }
        }
    }

    #[test]
    fn text_on_the_next_line() {
        let to = "{ allowMultiline = true }";
        for (rule, tag) in EMPTY.iter().chain(MISSING) {
            let name = if rule.contains("Missing") { " a" } else { "" };
            let of = |next: &str| {
                let src = comment(&format!(" * {tag}{name}\n{next}"));
                assert_eq!(lines(&src, rule), [2], "{rule}: {next}");
                with("A.groovy", &src, rule, to)
            };
            assert_eq!(of(" *   b\n"), [], "{rule}");
            for next in ["", " * @see b\n", " *\n * b\n", "\n * b\n"] {
                assert_eq!(of(next), [2], "{rule}: {next}");
            }
            // the first one has its text, the second doesn't
            let next = format!(" * b\n * {tag}{name}\n");
            assert_eq!(of(&next), [4], "{rule}");
        }
    }

    /// Comments made of every few lines there are, each fixed by all rules, by one and then
    /// the others, and formatted before and after.
    #[test]
    fn fixes_go_together_and_with_the_formatter() {
        let kinds = [
            " *\n",
            " * a\n",
            " * @param\n",
            " * @return\n",
            " * @param b\n",
            "\n",
            " c\n",
        ];
        let rules = all();
        for i in 0..kinds.len().pow(4) {
            let body: String = (0..4)
                .map(|k| kinds[i / kinds.len().pow(k) % kinds.len()])
                .collect();
            let src = format!("class A {{\n    /**\n{body} */\n    def a\n}}\n");
            let out = fixed(&src, &rules);
            assert_eq!(fixed(&out, &rules), out, "{src}");
            // what is left has a report without a fix, or none
            let words = |s: &str| -> Vec<String> {
                let words = s.split_whitespace().filter(|w| *w != "*");
                words.map(str::to_string).collect()
            };
            let kept = |s: &str| {
                let mut w = words(s);
                w.retain(|w| !w.starts_with("@param") && !w.starts_with("@return"));
                w
            };
            assert_eq!(kept(&out), kept(&src), "{src}");
            let tidy = format(&out);
            assert_eq!(fixed(&tidy, &rules), tidy, "{src}");
            assert_eq!(format(&fixed(&format(&src), &rules)), tidy, "{src}");
        }
    }

    #[test]
    fn a_long_comment_takes_linear_time() {
        for unit in [
            " *\n",
            "\n",
            " * a\n",
            " * @param\n",
            " * @param a\n",
            " * @return\n * a\n",
            " a\n",
            " * a *\n *\n",
            " * <pre>\n",
            " * @param\n *\n * @see\n * @param a\n\n * a\n *\n *\n",
        ] {
            let run = |n: usize| {
                std::hint::black_box(crate::lint::lint(&comment(&unit.repeat(n))).expect("parses"));
            };
            crate::scaling::assert_scales_up_to(unit, run, 1_000, 64_000, 4, 8);
            let run = |n: usize| {
                let src = comment(unit).repeat(n);
                std::hint::black_box(crate::lint::lint(&src).expect("parses"));
            };
            crate::scaling::assert_scales_up_to(unit, run, 250, 16_000, 4, 8);
        }
        // a long tag, many tags after it, and empty lines after those
        let run = |n: usize| {
            let tags = " * @param\n".repeat(n);
            let src = comment(&format!(
                " * @param {}\n{tags}{}",
                "a".repeat(n),
                " *\n".repeat(n)
            ));
            std::hint::black_box(crate::lint::lint(&src).expect("parses"));
        };
        crate::scaling::assert_scales_up_to("all", run, 250, 16_000, 4, 8);
        // with every fix
        let run = |n: usize| {
            let body = " *\n *\n * @see\n * a\n * @param\n * @return\n".repeat(n);
            std::hint::black_box(fixed(&comment(&body), &all()));
        };
        crate::scaling::assert_scales_up_to("fixes", run, 60, 1_000, 4, 8);
    }
}
