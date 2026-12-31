//! What a project doesn't want in its code, or wants in every file, as its config says: rules
//! named after CodeNarc's that do nothing without an option. A config can have several of
//! one rule, `IllegalRegex = [{ ... }, { ... }]` (`Options::each`).

use super::ast::{annotations, first_named, has_modifier};
use super::general::{dotted, import_has, import_name};
use super::options::{Look, Opt, Options, Preset, RuleOptions, Run};
use super::pattern::{MORE_BREAKS, Pattern, Reach, spend_for};
use super::themes::{LONGEST_NAME, On, name_of};
use super::{Rule, Violation, at, quoted};
use crate::text;
use std::borrow::Cow;
use std::ops::Range;
use tree_sitter::Node;

pub(super) const RULES: &[Rule] = &[
    Rule {
        name: "IllegalClassMember",
        default: false,
        description: "a field, property or method with modifiers that the options rule out, in the classes or files they name; without both the rule does nothing",
        why: "Some classes should have no state of their own, or no public fields: a service that every request shares, for one.",
        bad: "class MailService {\n    private int sent\n}",
        good: "class MailService {\n    private static final int LIMIT = 5\n}",
        fixable: false,
    },
    Rule {
        name: "IllegalClassReference",
        default: false,
        description: "a class that the `classNames` option lists, by the name the code has for it; without that option the rule does nothing",
        why: "It keeps a class that is on its way out, or that belongs to another part of the project, from being used again.",
        bad: "import org.example.old.Mailer\n\nnew Mailer().send()",
        good: "import org.example.Mailer\n\nnew Mailer().send()",
        fixable: false,
    },
    Rule {
        name: "IllegalPackageReference",
        default: false,
        description: "an import from, or a class written with, a package that the `packageNames` option lists; without that option the rule does nothing",
        why: "It keeps one part of a project from using another's insides, or a library that is on its way out.",
        bad: "import org.example.internal.Queue\n\nnew Queue().poll()",
        good: "import org.example.Queue\n\nnew Queue().poll()",
        fixable: false,
    },
    Rule {
        name: "IllegalRegex",
        default: false,
        description: "code that the regular expression in the `regex` option matches, once for each line; without that option the rule does nothing",
        why: "For what a project doesn't want in its code and no rule knows of.",
        bad: "def total = 1 // XXX count them",
        good: "def total = count()",
        fixable: false,
    },
    Rule {
        name: "IllegalString",
        default: false,
        description: "a file with the text in the `string` option in it, reported where it is first; without that option the rule does nothing",
        why: "For what a project doesn't want in its code and no rule knows of.",
        bad: "def host = 'test.example.org'",
        good: "def host = config.host",
        fixable: false,
    },
    Rule {
        name: "IllegalSubclass",
        default: false,
        description: "a class that extends one that the `superclassNames` option lists; without that option the rule does nothing",
        why: "It keeps new classes from building on a base class that is on its way out.",
        bad: "class OrderTest extends GroovyTestCase {\n    int count\n}",
        good: "class OrderTest {\n    int count\n}",
        fixable: false,
    },
    Rule {
        name: "RequiredRegex",
        default: false,
        description: "a file without a match for the regular expression in the `regex` option; without that option the rule does nothing",
        why: "For what a project wants in every file, such as a license header.",
        bad: "def total = count()",
        good: "// Copyright 2026 Example\ndef total = count()",
        fixable: false,
    },
    Rule {
        name: "RequiredString",
        default: false,
        description: "a file without the text in the `string` option; without that option the rule does nothing",
        why: "For what a project wants in every file, such as a license header.",
        bad: "def total = count()",
        good: "// SPDX-License-Identifier: MIT\ndef total = count()",
        fixable: false,
    },
];

const fn names(name: &'static str, about: &'static str) -> Opt {
    Opt {
        name,
        default: Preset::Names(""),
        about,
    }
}

const fn modifiers(name: &'static str, about: &'static str) -> Opt {
    Opt {
        name,
        default: Preset::Modifiers,
        about,
    }
}

const fn regex(about: &'static str) -> Opt {
    Opt {
        name: "regex",
        default: Preset::Regex(""),
        about,
    }
}

const fn string(about: &'static str) -> Opt {
    Opt {
        name: "string",
        default: Preset::Text(""),
        about,
    }
}

pub(super) const OPTIONS: &[RuleOptions] = &[
    RuleOptions {
        rule: "IllegalClassMember",
        options: &[
            modifiers("illegalFieldModifiers", "what no field may have"),
            modifiers(
                "allowedFieldModifiers",
                "what every field has to have one of",
            ),
            modifiers("illegalPropertyModifiers", "what no property may have"),
            modifiers(
                "allowedPropertyModifiers",
                "what every property has to have one of",
            ),
            modifiers("illegalMethodModifiers", "what no method may have"),
            modifiers(
                "allowedMethodModifiers",
                "what every method has to have one of",
            ),
            names("ignoreMethodNames", "methods to leave alone"),
            names(
                "ignoreMethodsWithAnnotationNames",
                "annotations whose methods to leave alone",
            ),
        ],
    },
    RuleOptions {
        rule: "IllegalClassReference",
        options: &[names(
            "classNames",
            "classes, with the package where the code has it",
        )],
    },
    RuleOptions {
        rule: "IllegalPackageReference",
        options: &[names("packageNames", "packages")],
    },
    RuleOptions {
        rule: "IllegalRegex",
        options: &[regex("what no part of a file may match")],
    },
    RuleOptions {
        rule: "IllegalString",
        options: &[string("what no file may have in it")],
    },
    RuleOptions {
        rule: "IllegalSubclass",
        options: &[names(
            "superclassNames",
            "classes, with the package where the code has it",
        )],
    },
    RuleOptions {
        rule: "RequiredRegex",
        options: &[regex("what some part of every file has to match")],
    },
    RuleOptions {
        rule: "RequiredString",
        options: &[string("what every file has to have in it")],
    },
];

const TEXTS: On = On::of(&[
    "IllegalRegex",
    "IllegalString",
    "RequiredRegex",
    "RequiredString",
]);
const REFERENCES: On = On::of(&["IllegalClassReference", "IllegalPackageReference"]);
const SUBCLASSES: On = On::of(&["IllegalSubclass"]);
const MEMBERS: On = On::of(&["IllegalClassMember"]);

/// `nodes`: every node of the file, in preorder.
pub(super) fn check(on: On, nodes: &[Node], run: &mut Run, v: &mut Vec<Violation>) {
    let is_on = |rule| on.any(On::of(&[rule]));
    if on.any(TEXTS) {
        for (rule, required) in [("IllegalRegex", false), ("RequiredRegex", true)] {
            if is_on(rule) {
                run.each(rule, v, |look, o, v| matches(look, rule, required, o, v));
            }
        }
        for (rule, required) in [("IllegalString", false), ("RequiredString", true)] {
            if is_on(rule) {
                run.each(rule, v, |look, o, v| strings(look, rule, required, o, v));
            }
        }
    }
    if on.any(REFERENCES) {
        let mut found = None;
        for (rule, option, what) in [
            ("IllegalClassReference", "classNames", "class"),
            ("IllegalPackageReference", "packageNames", "package"),
        ] {
            if !is_on(rule) {
                continue;
            }
            run.each(rule, v, |look, o, v| {
                if !o.is_set(rule, option) {
                    return;
                }
                for r in found.get_or_insert_with(|| references(look.src, nodes[0])) {
                    let named = |name: &&str| o.names(rule, option, name);
                    let illegal = if what == "class" {
                        // of `a.b.C.D`, the class rather than its package
                        let is_class = |name: &&str| {
                            let last = name.rsplit('.').next().unwrap_or("");
                            last.starts_with(char::is_uppercase) && named(name)
                        };
                        let of_class = r.classes().find(is_class);
                        of_class.or_else(|| r.classes().find(named))
                    } else {
                        r.packages().find(named)
                    };
                    if let Some(name) = illegal {
                        let message = format!("the {what} {} isn't allowed here", quoted(name));
                        v.push(at(r.node, rule, message));
                    }
                }
            });
        }
    }
    if on.any(SUBCLASSES) {
        run.each("IllegalSubclass", v, |look, o, v| {
            subclasses(look.src, nodes, o, v)
        });
    }
    if on.any(MEMBERS) {
        run.each("IllegalClassMember", v, |look, o, v| {
            members(look.src, nodes, o, v)
        });
    }
}

/// `rule` for the lines in which a match of a regular expression starts, or for a file without
/// one.
fn matches(
    look: &mut Look,
    rule: &'static str,
    required: bool,
    o: &Options,
    v: &mut Vec<Violation>,
) {
    let Some(re) = o.regex(rule, "regex").map(|c| c.pattern) else {
        return;
    };
    let src = look.src;
    let shown = quoted(re.text());
    // a line break that `^` and `$` don't know: the text ends there, or can't be read at all
    let other = src.find(MORE_BREAKS).filter(|_| re.by_lines());
    let src = match other {
        Some(_) if re.reach() == Reach::End => "",
        Some(at) => &src[..at],
        None => src,
    };
    if required {
        if look.may_read(0, re.work(src.len()), rule, re.text()) && !re.finds(src) {
            if other.is_some() {
                look.other_break(src.len(), rule, re.text());
                return;
            }
            v.push(missing(
                rule,
                format!("nothing in the file matches {shown}"),
            ));
        }
        return;
    }
    search(re, src, look, rule, v);
    if other.is_some() {
        look.other_break(src.len(), rule, re.text());
    }
}

/// Reports what matches `re` in `src`.
fn search(re: &Pattern, src: &str, look: &mut Look, rule: &'static str, v: &mut Vec<Violation>) {
    let shown = quoted(re.text());
    // One match for each line, so that a line is searched once however long it is and however
    // much in it matches.
    let by_line = re.reach() == Reach::Line;
    let lines = src.matches('\n').count();
    if !look.may_read(0, re.work(src.len() + lines), rule, re.text()) {
        return;
    }
    let mut longest = None;
    // where the search goes on; the line that is in starts at `start` and is number `line`
    let (mut from, mut start, mut line) = (0, 0, 1);
    loop {
        let end = if by_line {
            src[from..].find('\n').map_or(src.len(), |i| from + i)
        } else {
            src.len()
        };
        let text = &src[..end];
        let text = text.strip_suffix('\r').filter(|_| by_line).unwrap_or(text);
        let found = re.find_at(text, from, text.len() == src.len());
        if found.is_none() && !by_line {
            return;
        }
        if let Some(m) = &found {
            if v.len() == look.reports {
                look.too_many(m.start, rule);
                return;
            }
            // each byte is passed once: `from` never goes back
            let between = src[from..m.start].bytes().enumerate();
            for (i, _) in between.filter(|(_, b)| *b == b'\n') {
                (start, line) = (from + i + 1, line + 1);
            }
            let message = format!("this matches {shown}, which isn't allowed");
            v.push(on_line(src, m.clone(), start, line, rule, message));
        }
        // after the match, and not in the line it starts in
        let (at, after) = found.map_or((from, end), |m| (m.start, m.end));
        let Some(next) = src[at..].find('\n').map(|i| at + i + 1) else {
            return;
        };
        (start, line, from) = (next, line + 1, next);
        for (i, _) in src[next..after.max(next)]
            .bytes()
            .enumerate()
            .filter(|(_, b)| *b == b'\n')
        {
            (start, line) = (next + i + 1, line + 1);
        }
        from = from.max(after);
        // What is read from where the match starts on can be read again: a pattern such as
        // `a[^b]*b|a` can go on to the end for each match, only to take the `a`. Up to there,
        // the text is read once.
        if !by_line {
            let most = *longest.get_or_insert_with(|| re.longest(src));
            let longer = src[at..after].chars().count() > most;
            debug_assert!(!longer, "{shown} has a match of over {most} characters");
            let most = if longer { src.len() } else { most };
            longest = Some(most);
            if !look.may_read(from, re.work(most.min(src.len() - at)), rule, re.text()) {
                return;
            }
        }
    }
}

/// `rule` for a text that is in `src`, or that isn't.
fn strings(
    look: &mut Look,
    rule: &'static str,
    required: bool,
    o: &Options,
    v: &mut Vec<Violation>,
) {
    let Some(want) = o.text(rule, "string") else {
        return;
    };
    let src = look.src;
    if !look.may_read(0, src.len() / 4, rule, want) {
        return;
    }
    // the config's line breaks match a file's of either kind
    let crlf = want.replace("\r\n", "\n").replace('\n', "\r\n");
    let found = src
        .find(want)
        .map(|i| i..i + want.len())
        .or_else(|| src.find(&crlf).map(|i| i..i + crlf.len()));
    let shown = quoted(want);
    match found {
        Some(range) if !required => {
            let message = format!("the text {shown} isn't allowed");
            let before = &src[..range.start];
            let line = before.matches('\n').count() + 1;
            let start = before.rfind('\n').map_or(0, |i| i + 1);
            v.push(on_line(src, range, start, line, rule, message));
        }
        None if required => {
            v.push(missing(
                rule,
                format!("the file doesn't have the text {shown}"),
            ));
        }
        _ => {}
    }
}

/// A report of what a file doesn't have, at its start.
fn missing(rule: &'static str, message: String) -> Violation {
    Violation {
        line: 1,
        col: 1,
        end_line: 1,
        end_col: 1,
        rule,
        message,
        fix: None,
        span: 0..0,
        owner: None,
        method_line: None,
    }
}

/// A report of the part of `range` in the line it starts in: that is number `line` and starts
/// at byte `start`.
fn on_line(
    src: &str,
    range: Range<usize>,
    start: usize,
    line: usize,
    rule: &'static str,
    message: String,
) -> Violation {
    let first = src[range.clone()].find(['\r', '\n']);
    let end = first.map_or(range.end, |i| range.start + i);
    Violation {
        line,
        col: range.start - start + 1,
        end_line: line,
        end_col: end - start + 1,
        rule,
        message,
        fix: None,
        span: range.start..end,
        owner: None,
        method_line: None,
    }
}

/// Code that names a class or something in it.
pub(super) struct Reference<'t> {
    pub node: Node<'t>,
    name: Cow<'t, str>,
    kind: Kind,
}

#[derive(PartialEq)]
enum Kind {
    /// The name of a class.
    Class,
    /// Names with dots between them in an expression: a class may end at any.
    Path,
    /// What an import with a `*` is from.
    Package,
}

impl Reference<'_> {
    /// The names in it that may be a class.
    pub fn classes(&self) -> impl Iterator<Item = &str> {
        let whole = (self.kind != Kind::Package).then_some(&*self.name);
        self.starts().chain(whole)
    }

    /// The names in it that may be a package.
    fn packages(&self) -> impl Iterator<Item = &str> {
        let class = self.name.rfind('.').map(|dot| &self.name[..dot]);
        let whole = match self.kind {
            Kind::Class => class,
            Kind::Package => Some(&*self.name),
            Kind::Path => None,
        };
        self.starts().chain(whole)
    }

    /// Each start of a path that ends before a dot.
    fn starts(&self) -> impl Iterator<Item = &str> {
        let path = (self.kind == Kind::Path).then_some(&*self.name);
        let dots = path.into_iter().flat_map(|p| p.match_indices('.'));
        dots.map(|(dot, _)| &self.name[..dot])
    }
}

/// The names of nodes that name something else than a class: what is declared, a label, a
/// key, a method or a property.
const OTHER_NAMES: &[&str] = &[
    "name", "label", "key", "field", "property", "method", "function", "receiver", "alias",
    "variable", "index",
];

/// The names of classes in the file, as the code has them. One of over 255 bytes is none.
pub(super) fn references<'t>(src: &'t str, root: Node<'t>) -> Vec<Reference<'t>> {
    let mut found = Vec::new();
    let mut add = |node: Node<'t>, name: Cow<'t, str>, kind| {
        if name.len() <= LONGEST_NAME && !name.is_empty() {
            found.push(Reference { node, name, kind });
        }
    };
    let plain = |s: &'t str| -> Cow<'t, str> {
        if s.contains(char::is_whitespace) {
            s.split_whitespace().collect::<String>().into()
        } else {
            s.into()
        }
    };
    // the last property read that is of something else than names, and where that ends:
    // the ones in it are too, up to there
    let mut other = (0, 0);
    let mut c = root.walk();
    loop {
        let n = c.node();
        let role = c.field_name().unwrap_or("");
        let down = match n.kind() {
            "package_declaration" => false,
            "import_declaration" => {
                let name = import_name(n, src).0;
                let of = n.child_by_field_name("name").unwrap_or(n);
                match (import_has(n, "static"), import_has(n, ".*")) {
                    (false, false) | (true, true) => add(of, name.into(), Kind::Class),
                    (false, true) => add(of, name.into(), Kind::Package),
                    (true, false) => {
                        let class = name.rsplit_once('.').map_or("", |(class, _)| class);
                        add(of, class.to_string().into(), Kind::Class);
                    }
                }
                false
            }
            // an annotation's
            "qualified_name" => {
                add(n, dotted(n, src).into(), Kind::Class);
                false
            }
            "type_identifier" | "qualified_type" => {
                add(n, plain(text(n, src)), Kind::Class);
                false
            }
            "field_access" if n.start_byte() != other.0 || n.end_byte() <= other.1 => {
                let mut on = n;
                while on.kind() == "field_access"
                    && let Some(o) = on.child_by_field_name("object")
                {
                    on = o;
                }
                if on.kind() == "identifier" {
                    // the last name of `a.B.c()` is the method's
                    let path = match role {
                        "function" | "receiver" => n.child_by_field_name("object").unwrap_or(n),
                        _ => n,
                    };
                    add(path, plain(text(path, src)), Kind::Path);
                    false
                } else {
                    other = (n.start_byte(), on.end_byte());
                    true
                }
            }
            "identifier" => {
                if !OTHER_NAMES.contains(&role) {
                    // `$a.b` in a string is one word, with the `$`
                    let name = text(n, src);
                    let name = name
                        .strip_prefix('$')
                        .filter(|_| role == "value")
                        .unwrap_or(name);
                    add(n, name.into(), Kind::Path);
                }
                false
            }
            _ => true,
        };
        if down && c.goto_first_child() {
            continue;
        }
        while !c.goto_next_sibling() {
            if !c.goto_parent() {
                return found;
            }
        }
    }
}

fn subclasses(src: &str, nodes: &[Node], o: &Options, v: &mut Vec<Violation>) {
    const RULE: &str = "IllegalSubclass";
    if !o.is_set(RULE, "superclassNames") || !spend_for(RULE, nodes.len() * 5) {
        return;
    }
    for &n in nodes {
        let parent = match n.kind() {
            "superclass" => first_named(n),
            // an anonymous class
            "object_creation_expression" if n.child_by_field_name("body").is_some() => {
                n.child_by_field_name("type")
            }
            _ => None,
        };
        let Some(mut parent) = parent else { continue };
        if let Some(base) = parent.child_by_field_name("base") {
            parent = base;
        }
        let name: String = text(parent, src).split_whitespace().collect();
        if o.names(RULE, "superclassNames", &name) {
            let message = format!("a class can't extend {} here", quoted(&name));
            v.push(at(parent, RULE, message));
        }
    }
}

/// The modifiers that IllegalClassMember knows, each a bit in this order.
pub(super) const MODIFIERS: &[&str] = &[
    "public",
    "protected",
    "private",
    "static",
    "final",
    "volatile",
    "transient",
];
const PUBLIC: u8 = 1;
const PRIVATE: u8 = 1 << 2;
const VISIBILITY: u8 = 0b111;
const STATIC_FINAL: u8 = 0b11000;

/// The modifiers `d` is written with.
fn modifiers_of(d: Node) -> u8 {
    let bits = MODIFIERS.iter().enumerate();
    bits.filter(|(_, m)| has_modifier(d, m))
        .fold(0, |all, (i, _)| all | 1 << i)
}

/// `bits` in words.
fn words(bits: u8) -> String {
    let words = MODIFIERS.iter().enumerate();
    let words = words.filter(|(i, _)| bits & 1 << i != 0).map(|(_, m)| *m);
    words.collect::<Vec<_>>().join(" ")
}

fn members(src: &str, nodes: &[Node], o: &Options, v: &mut Vec<Violation>) {
    const RULE: &str = "IllegalClassMember";
    // as in CodeNarc, only where the config says which classes it is for
    if ![
        "applyToClassNames",
        "applyToFileNames",
        "applyToFilesMatching",
    ]
    .iter()
    .any(|to| o.is_set(RULE, to))
    {
        return;
    }
    // a config can ask for this pass a hundred times
    if !spend_for(RULE, nodes.len() * 45) {
        return;
    }
    let mut report = |name: Node, what: &str, bits: u8, illegal: &'static str, allowed| {
        let has = |any: &[u8]| any.iter().any(|m| bits & m == *m);
        let is = format!("the {what} {} is {}", quoted(text(name, src)), words(bits));
        if has(o.modifiers(RULE, illegal)) {
            v.push(at(name, RULE, format!("{is}, which {illegal} rules out")));
        }
        let any = o.modifiers(RULE, allowed);
        if !any.is_empty() && !has(any) {
            let message = format!("{is}, which {allowed} doesn't have");
            v.push(at(name, RULE, message));
        }
    };
    // where the types around the node end, with whether each is an interface, and its name
    let mut around: Vec<(usize, bool, &str)> = Vec::new();
    for &n in nodes {
        while around.pop_if(|a| a.0 <= n.start_byte()).is_some() {}
        let kind = n.kind();
        match kind {
            "class_body" | "enum_body" if around.last().is_none_or(|a| a.0 != n.end_byte()) => {
                around.push((n.end_byte(), false, ""));
            }
            "interface_declaration" | "annotation_type_declaration" => {
                around.push((n.end_byte(), true, name_of(src, n)));
            }
            _ if super::themes::is_type(kind) => {
                around.push((n.end_byte(), false, name_of(src, n)));
            }
            "field_declaration" => {
                let interface = around.last().is_some_and(|a| a.1);
                let mut bits = modifiers_of(n);
                if interface {
                    bits |= PUBLIC | STATIC_FINAL;
                }
                let property = bits & VISIBILITY == 0;
                let mut c = n.walk();
                for d in n.named_children(&mut c) {
                    let Some(name) = d.child_by_field_name("name") else {
                        continue;
                    };
                    if d.kind() != "variable_declarator" {
                        continue;
                    }
                    let of_field = ("illegalFieldModifiers", "allowedFieldModifiers");
                    if property {
                        let own = ("illegalPropertyModifiers", "allowedPropertyModifiers");
                        report(name, "property", bits | PUBLIC, own.0, own.1);
                        // Groovy keeps its value in a private field
                        report(name, "field", bits | PRIVATE, of_field.0, of_field.1);
                    } else {
                        report(name, "field", bits, of_field.0, of_field.1);
                    }
                }
            }
            "method_declaration" | "constructor_declaration" => {
                let own = name_of(src, n);
                // a method without a type or `def` reads as a constructor
                if kind == "constructor_declaration" && around.last().is_some_and(|a| a.2 == own) {
                    continue;
                }
                let Some(name) = n.child_by_field_name("name") else {
                    continue;
                };
                let ignored = |option, name: &str| o.names(RULE, option, name);
                if ignored("ignoreMethodNames", own.trim_matches(['\'', '"']))
                    || annotations(src, n)
                        .iter()
                        .any(|a| ignored("ignoreMethodsWithAnnotationNames", a))
                {
                    continue;
                }
                let mut bits = modifiers_of(n);
                if bits & VISIBILITY == 0 {
                    bits |= PUBLIC;
                }
                let of_method = ("illegalMethodModifiers", "allowedMethodModifiers");
                report(name, "method", bits, of_method.0, of_method.1);
            }
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use crate::lint::options::tests::{found, lines};

    fn at(src: &str, rule: &str, to: &str) -> Vec<usize> {
        lines("a/Mail.groovy", src, rule, to)
    }

    #[test]
    fn classes_and_packages_by_any_name_for_them() {
        let src = "package a.b
import com.x.Foo
import com.x.sub.*
import static com.x.Bar.baz
import static com.x.Baz.*
class A extends com.x.Sup implements Foo {
  Foo[] foos
  @Foo void m(List<Foo> a) throws Foo {
    def b = a as com.x.D
    com . x . St.call()
    x(com.x.St.LIMIT, Foo.bar(), \"$Foo.LIMIT\")
    try { } catch (Foo e) { }
    a.Foo()
    Foo()
    x(Foo: 1, b: a.Foo)
    def Foo = [Foo: 1]
    a.b().com.x.St.c
  }
}
";
        let classes = |names: &str| {
            let to = format!("{{ classNames = \"{names}\" }}");
            at(src, "IllegalClassReference", &to)
        };
        assert_eq!(classes("Foo"), vec![6, 7, 8, 8, 8, 11, 11, 12]);
        assert_eq!(classes("com.x.*"), vec![2, 4, 5, 6, 9, 10, 11]);
        assert_eq!(classes("com.x.St"), vec![10, 11]);
        assert_eq!(classes("St,com.x,com"), vec![10, 11]);
        let packages = |names: &str| {
            let to = format!("{{ packageNames = \"{names}\" }}");
            at(src, "IllegalPackageReference", &to)
        };
        assert_eq!(packages("com.x"), vec![2, 4, 5, 6, 9, 10, 11]);
        assert_eq!(packages("com.x.sub"), vec![3]);
        // a call on something is on no package, and `St` is a class
        assert_eq!(packages("St,a"), vec![15]);
        let to = "{ classNames = \"com.x.*\" }";
        let v = found("A.groovy", src, "IllegalClassReference", to);
        assert_eq!(v[5].1, "the class com.x.St isn't allowed here");
        for rule in ["IllegalClassReference", "IllegalPackageReference"] {
            assert_eq!(at(src, rule, "true"), vec![], "{rule}");
        }
    }

    #[test]
    fn parents_of_classes() {
        let src = "class A extends Old { }\nclass B extends a.Old<C> { }\nx = new Old() { }\nnew Old()\nclass C implements Old { }\ninterface D extends Old { }\n";
        let rule = "IllegalSubclass";
        assert_eq!(at(src, rule, "{ superclassNames = \"Old\" }"), vec![1, 3]);
        assert_eq!(at(src, rule, "{ superclassNames = \"a.*\" }"), vec![2]);
        assert_eq!(at(src, rule, "true"), vec![]);
    }

    #[test]
    fn modifiers_of_members() {
        let src = "class Mail {
  def prop
  static propS
  private int priv
  protected static final int PSF = 1
  def m1() { }
  private static m2() { }
  @Ok private m3() { }
  private Mail() { }
}
interface Post {
  int LIMIT = 1
  void send()
}
";
        let rule = "IllegalClassMember";
        let with = |options: &str| {
            let to = format!("{{ applyToClassNames = \"*\", {options} }}");
            at(src, rule, &to)
        };
        assert_eq!(with("illegalFieldModifiers = \"private\""), vec![2, 3, 4]);
        assert_eq!(
            with("allowedFieldModifiers = \"private, static final\""),
            vec![]
        );
        assert_eq!(
            with("illegalFieldModifiers = \"static final\""),
            vec![5, 12]
        );
        assert_eq!(with("illegalPropertyModifiers = \"static\""), vec![3]);
        assert_eq!(with("allowedPropertyModifiers = \"static\""), vec![2]);
        assert_eq!(with("illegalMethodModifiers = \"private\""), vec![7, 8]);
        assert_eq!(with("allowedMethodModifiers = \"private\""), vec![6, 13]);
        assert_eq!(
            with(
                "illegalMethodModifiers = \"private\", ignoreMethodNames = \"m2\", ignoreMethodsWithAnnotationNames = \"Ok\""
            ),
            vec![]
        );
        // without the classes or files it is for, it does nothing
        assert_eq!(
            at(src, rule, "{ illegalFieldModifiers = \"private\" }"),
            vec![]
        );
        assert_eq!(at(src, rule, "{ applyToFileNames = \"*\" }"), vec![]);
        let v = found(
            "A.groovy",
            src,
            rule,
            "{ applyToClassNames = \"Mail\", illegalMethodModifiers = \"static\" }",
        );
        let message = "the method m2 is private static, which illegalMethodModifiers rules out";
        assert_eq!(v, vec![(7, message.to_string())]);
    }

    #[test]
    fn texts() {
        let src = "// Copyright\r\nclass A {\r\n  def a = 'TODO' // TODO\r\n}\r\n";
        for (rule, to, want) in [
            ("IllegalRegex", "{ regex = 'TODO' }", vec![3]),
            ("IllegalRegex", r"{ regex = '\{\s+def' }", vec![2]),
            ("IllegalRegex", "{ regex = '(?m)^class.*$' }", vec![2]),
            ("IllegalRegex", "{ regex = '^class' }", vec![]),
            ("IllegalRegex", r"{ regex = '\}\s*$' }", vec![4]),
            ("RequiredRegex", "{ regex = '(?i)copyright' }", vec![]),
            ("RequiredRegex", "{ regex = 'License' }", vec![1]),
            ("IllegalString", "{ string = \"TODO\" }", vec![3]),
            ("IllegalString", "{ string = \"A {\\n  def\" }", vec![2]),
            ("RequiredString", "{ string = \"A {\\r\\n  def\" }", vec![]),
            ("RequiredString", "{ string = \"License\" }", vec![1]),
            ("IllegalRegex", "true", vec![]),
            ("RequiredRegex", "true", vec![]),
            ("IllegalString", "true", vec![]),
            ("RequiredString", "true", vec![]),
        ] {
            assert_eq!(at(src, rule, to), want, "{rule} = {to}");
        }
    }

    #[test]
    fn a_match_for_each_line() {
        let line = "é a = [b, 'c'] // x\n";
        let src = format!("{}\n\n{{\n{}}}\n", line.repeat(15), "\n".repeat(9)).repeat(4);
        let crlf = src.replace('\n', "\r\n");
        for re in [
            "a",
            "(?:)",
            "x*",
            r"\s+=",
            r"\bb\b",
            r"(?m)^\s*$",
            r"(?m)x$",
            r"\{\s*\}",
            "[^a]b",
            r"x\s+é",
            r"\}\s*\z",
            "(?s)b.*?c",
            "(?s)b.*c",
            "^é",
        ] {
            for src in [&src, &crlf] {
                let whole = regex_lite::RegexBuilder::new(re).crlf(true).build();
                let whole = whole.unwrap();
                let row = |i: usize| src[..i].matches('\n').count() + 1;
                // where Java's `find()`, one after another, has the first of a line
                let (mut want, mut from) = (Vec::new(), 0);
                while let Some(m) = whole.find_at(src, from) {
                    // no line starts at the end
                    let end = m.start() == src.len() && re.starts_with("(?m)^");
                    if want.last() != Some(&row(m.start())) && !end {
                        want.push(row(m.start()));
                    }
                    let c = src[m.end()..].chars().next().map_or(1, char::len_utf8);
                    from = m.end() + if m.is_empty() { c } else { 0 };
                    if from > src.len() {
                        break;
                    }
                }
                let to = format!("{{ regex = '{re}' }}");
                assert_eq!(at(src, "IllegalRegex", &to), want, "{re}");
            }
        }
        let v = found(
            "A.groovy",
            "a = 1\nb = [\n  2]\n",
            "IllegalRegex",
            r"{ regex = '\[\s+\d' }",
        );
        assert_eq!(v.len(), 1);
    }

    #[test]
    fn line_breaks_that_a_pattern_does_not_know() {
        let at = |src: &str, re: &str| {
            let v = found(
                "A.groovy",
                src,
                "IllegalRegex",
                &format!("{{ regex = '{re}' }}"),
            );
            let shown = |v: &(usize, String)| (v.0, v.1.starts_with("not looked for"));
            v.iter().map(shown).collect::<Vec<_>>()
        };
        let src = "a = 1\ns = 'x\u{2028}y'\na = 2\n";
        assert_eq!(at(src, "(?m)^a"), [(1, false), (2, true)]);
        assert_eq!(at(src, "a ="), [(1, false), (3, false)]);
        assert_eq!(at(src, "x.y"), []);
        // blank lines, and none after the last line break
        assert_eq!(at("a = 1\n\nb = 2\n", "(?m)^$"), [(2, false)]);
        assert_eq!(at("a = 1\n\nb = 2\n", r"(?m)^\s*$"), [(2, false)]);
        let need = |src| found("A.groovy", src, "RequiredRegex", "{ regex = '(?m)^b$' }");
        assert!(need("a = 1\nb\ns = 'x\u{2028}y'\n").is_empty());
        let v = need("s = 'x\u{2028}y'\nb\n");
        assert!(v.len() == 1 && v[0].1.contains("U+2028"), "{v:?}");
    }

    #[test]
    fn no_pattern_takes_long() {
        let src = "a = 1\n".repeat(20_000);
        // against the time of something else, as a machine can be slow
        let parse = crate::scaling::cost(&|_| drop(crate::parse(&src)), 0, 1);
        for re in crate::lint::pattern::tests::made(200) {
            let cfg = format!("[lint]\nIllegalRegex = {{ regex = {:?} }}", re.text());
            let Ok(cfg) = crate::config::Config::parse(&cfg) else {
                panic!("{cfg}")
            };
            // a hundredth of what a file has
            let search = |_| {
                crate::lint::pattern::start_with(crate::lint::pattern::MOST_WORK / 100);
                let mut run = crate::lint::options::Run::new(
                    std::path::Path::new("A.groovy"),
                    &src,
                    &cfg.options,
                );
                let mut v = Vec::new();
                run.each("IllegalRegex", &mut v, |look, o, v| {
                    super::matches(look, "IllegalRegex", false, o, v);
                });
            };
            let time = crate::scaling::cost(&search, 0, 1);
            assert!(
                time < parse * 20,
                "{}: {time:?}, a parse {parse:?}",
                re.text()
            );
        }
    }

    #[test]
    fn searches_have_a_limit_and_say_so() {
        let cut = "not looked for ";
        // a long pattern counts for more
        let long = format!(r"(?:x{}){{9}}|a\s?", "[a-z][^a]".repeat(40));
        let to = format!(
            r"[{{ regex = '{long}' }}, {{ regex = 'c', violationMessage = 'no c' }}, {{ regex = '\s+c', applyToClassNames = 'B' }}]"
        );
        let src = "a()\n".repeat(10_000);
        let v = found("A.groovy", &src, "IllegalRegex", &to);
        let reports = v.iter().filter(|v| !v.1.starts_with(cut)).count();
        assert!((40..2_000).contains(&reports), "{reports}");
        let mut lines = v.iter().filter(|v| v.1.starts_with(cut)).map(|v| v.0);
        assert!(lines.any(|line| line == reports + 1));
        // the same for the rules after it
        for (rule, to) in [
            ("RequiredRegex", "{ regex = 'c' }"),
            ("IllegalString", "{ string = 'c' }"),
            ("RequiredString", "{ string = 'c' }"),
        ] {
            let all = format!("{{ regex = '{long}' }}, {{ regex = 'c|a\\s?' }}, ").repeat(50);
            // what is left is less than all of these take
            let to = format!("{to}, ").repeat(100);
            let cfg = format!("[lint]\n{rule} = [{to}]\nIllegalRegex = [{all}]");
            let cfg = crate::config::Config::parse(&cfg).unwrap();
            let cx = crate::lint::Context::new(|_| None).with_options(&cfg.options);
            let v = crate::lint::lint_with(std::path::Path::new("A.groovy"), &src, &cx).unwrap();
            assert!(
                v.iter()
                    .any(|v| v.rule == rule && v.message.starts_with(cut)),
                "{rule}"
            );
        }
        // ordinary ones are far from it
        let src = "def a = [1, 2] // TODO\n".repeat(2_000);
        let v = found(
            "A.groovy",
            &src,
            "IllegalRegex",
            r"{ regex = '\s*//\s*TODO' }",
        );
        assert_eq!(v.len(), 2_000);
    }

    #[test]
    fn reports_have_a_limit_and_say_so() {
        let src = "a()\n".repeat(2_000);
        for rule in ["IllegalRegex = [", "LineLength = ["] {
            let to = if rule.starts_with('I') {
                "{ regex = 'a' }, "
            } else {
                "{ length = 0 }, "
            };
            let (name, _) = rule.split_once(' ').unwrap();
            let name = crate::lint::RULES
                .iter()
                .find(|r| r.name == name)
                .unwrap()
                .name;
            let v = found("A.groovy", &src, name, &format!("[{}]", to.repeat(100)));
            assert!((100_000..100_100).contains(&v.len()), "{}", v.len());
            assert!(v.iter().any(|v| v.1.starts_with("not looked further ")));
        }
    }

    #[test]
    fn linear_in_the_file() {
        let to = "{ classNames = \"Foo\" }";
        for (what, open, close, max) in [
            ("a chain", ".a", "", 4_000),
            ("a chain on a call", ".a().a.a", "", 1_000),
            ("calls in calls", ".b(Foo", ")", 1_600),
        ] {
            let run = |n: usize| {
                let src = format!("x = c(){}{}\n", open.repeat(n), close.repeat(n));
                std::hint::black_box(at(&src, "IllegalClassReference", to));
            };
            crate::scaling::assert_scales_up_to(what, run, max / 16, max, 4, 8);
        }
        let run = |n: usize| {
            let src = format!("x = [{}]\n", "Foo.a.b, ".repeat(n));
            assert_eq!(at(&src, "IllegalClassReference", to).len(), n);
            assert_eq!(at(&src, "IllegalRegex", "{ regex = 'Foo' }").len(), 1);
        };
        crate::scaling::assert_scales_up_to("a long line", run, 500, 8_000, 4, 8);
        // matches all over a line, reading on to its end for each, and over many lines
        let to = r"[{ regex = 'a[^b\n]*b|a' }, { regex = 'a.*b' }, { regex = 'a.*b|a' }, { regex = '[^b]b' }]";
        for (what, end) in [("matches in a line", " "), ("matches in lines", "\n")] {
            let run = |n: usize| {
                let src = format!("x = [{end}{}1]\n", format!("a,{end}").repeat(n));
                std::hint::black_box(at(&src, "IllegalRegex", to));
            };
            crate::scaling::assert_scales_up_to(what, run, 500, 8_000, 4, 8);
        }
        let to = "{ applyToClassNames = \"*\", illegalFieldModifiers = \"static\" }";
        let run = |n: usize| {
            let src = "class A { ".repeat(n) + "static int a; " + &"}".repeat(n);
            assert_eq!(at(&src, "IllegalClassMember", to).len(), 1);
        };
        crate::scaling::assert_scales_up_to("classes in classes", run, 100, 1_600, 4, 8);
    }
}
