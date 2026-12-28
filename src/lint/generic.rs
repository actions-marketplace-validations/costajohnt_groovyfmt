//! What a project doesn't want in its code, or wants in every file, as its config says: rules
//! named after CodeNarc's that do nothing without an option. A config can have several of
//! one rule, `IllegalRegex = [{ ... }, { ... }]` (`Options::each`).

use super::ast::{annotations, has_modifier};
use super::general::{dotted, import_has, import_name};
use super::options::{Opt, Options, Preset, RuleOptions, Run};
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
        description: "code that the regular expression in the `regex` option matches; without that option the rule does nothing",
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
                run.each(rule, v, |src, o, v| matches(src, rule, required, o, v));
            }
        }
        for (rule, required) in [("IllegalString", false), ("RequiredString", true)] {
            if is_on(rule) {
                run.each(rule, v, |src, o, v| strings(src, rule, required, o, v));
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
            run.each(rule, v, |src, o, v| {
                if !o.is_set(rule, option) {
                    return;
                }
                for r in found.get_or_insert_with(|| references(src, nodes[0])) {
                    let named = |name: &str| o.names(rule, option, name);
                    let illegal = if what == "class" {
                        r.classes().find(|name| named(name))
                    } else {
                        r.packages().find(|name| named(name))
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
        run.each("IllegalSubclass", v, |src, o, v| {
            subclasses(src, nodes, o, v)
        });
    }
    if on.any(MEMBERS) {
        run.each("IllegalClassMember", v, |src, o, v| {
            members(src, nodes, o, v)
        });
    }
}

/// The most of a file, in bytes, that IllegalRegex reads for one pattern: a pattern can take
/// all of the rest of the file to find that nothing more matches, and so for each match.
const MOST_READ: usize = 50 << 20;

/// `rule` for the places in `src` that a regular expression matches, or for one that matches
/// none.
fn matches(src: &str, rule: &'static str, required: bool, o: &Options, v: &mut Vec<Violation>) {
    let Some(re) = o.regex(rule, "regex") else {
        return;
    };
    let shown = quoted(re.text());
    if required {
        if !re.finds(src) {
            let message = format!("nothing in the file matches {shown}");
            v.push(missing(rule, message));
        }
        return;
    }
    let most = (MOST_READ / src.len().max(1)).max(50);
    let mut place = Place::new(src);
    for range in re.places(src).take(most) {
        v.push(place.at(
            range,
            rule,
            format!("this matches {shown}, which isn't allowed"),
        ));
    }
}

/// `rule` for a text that is in `src`, or that isn't.
fn strings(src: &str, rule: &'static str, required: bool, o: &Options, v: &mut Vec<Violation>) {
    let Some(want) = o.text(rule, "string") else {
        return;
    };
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
            v.push(Place::new(src).at(range, rule, message));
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
    }
}

/// Turns ranges of a text, asked for in order, into lines and columns.
struct Place<'t> {
    src: &'t str,
    row: usize,
    /// Where that row starts.
    start: usize,
}

impl<'t> Place<'t> {
    fn new(src: &'t str) -> Place<'t> {
        Place {
            src,
            row: 0,
            start: 0,
        }
    }

    fn at(&mut self, range: Range<usize>, rule: &'static str, message: String) -> Violation {
        let to = |start: &mut usize, row: &mut usize, byte: usize| {
            while let Some(i) = self.src[*start..byte].find('\n') {
                *start += i + 1;
                *row += 1;
            }
            (*row + 1, byte - *start + 1)
        };
        let (line, col) = to(&mut self.start, &mut self.row, range.start);
        // only the first line of a match of several: two can't overlap, but the next one's
        // start is looked for from here
        let first = self.src[range.clone()].find(['\r', '\n']);
        let end = first.map_or(range.end, |i| range.start + i);
        Violation {
            line,
            col,
            end_line: line,
            end_col: col + (end - range.start),
            rule,
            message,
            fix: None,
            span: range.start..end,
            owner: None,
        }
    }
}

/// Code that names a class or something in it.
struct Reference<'t> {
    node: Node<'t>,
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
    fn classes(&self) -> impl Iterator<Item = &str> {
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
fn references<'t>(src: &'t str, root: Node<'t>) -> Vec<Reference<'t>> {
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
                    add(n, text(n, src).into(), Kind::Path);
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
    if !o.is_set(RULE, "superclassNames") {
        return;
    }
    for &n in nodes {
        let parent = match n.kind() {
            "superclass" => n.named_child(0),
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
