//! CodeNarc's rules on the same literal written more than once. A pass of its own, which runs
//! only when one of them is on, and not in a test file.

use super::options::{Opt, Options, Preset, RuleOptions};
use super::themes::On;
use super::{Rule, Violation, at, quoted};
use crate::{kind, text};
use std::borrow::Cow;
use std::collections::{HashMap, HashSet};
use std::hash::{DefaultHasher, Hash, Hasher};
use tree_sitter::Node;

pub(super) const RULES: &[Rule] = &[
    // Duplicates (src/lint/duplicates.rs)
    Rule {
        name: "DuplicateListLiteral",
        default: false,
        description: "a list of constants that the file already has; not in a test",
        why: "A constant would give the list a name and one place to change it. Lists that are the same by chance are common, so the rule is off by default.",
        bad: "a(['x', 'y'])\nb(['x', 'y'])",
        good: "def axes = ['x', 'y']\na(axes)\nb(axes)",
        fixable: false,
    },
    Rule {
        name: "DuplicateMapLiteral",
        default: false,
        description: "a map of constants, or named arguments that are, that the file already has; not in a test",
        why: "A constant would give the map a name and one place to change it. Maps that are the same by chance are common, so the rule is off by default.",
        bad: "a([x: 1, y: 2])\nb([x: 1, y: 2])",
        good: "def origin = [x: 1, y: 2]\na(origin)\nb(origin)",
        fixable: false,
    },
    Rule {
        name: "DuplicateNumberLiteral",
        default: false,
        description: "a number other than 0 and 1 that the class, or the script, already has; not in a test, an annotation or the value of a static field",
        why: "A constant would say what the number means. Numbers that are the same by chance are common, so the rule is off by default.",
        bad: "wait(30)\nretry(30)",
        good: "def seconds = 30\nwait(seconds)\nretry(seconds)",
        fixable: false,
    },
    Rule {
        name: "DuplicateStringLiteral",
        default: false,
        description: "a string that the class, or the script, already has; not in a test, an annotation or the value of a static field, nor an empty one",
        why: "A constant gives the text one place to change it, and a typo becomes an error. Most scripts repeat some strings, so the rule is off by default.",
        bad: "a('name')\nb('name')",
        good: "def key = 'name'\na(key)\nb(key)",
        fixable: false,
    },
];

const LISTS: On = On::of(&["DuplicateListLiteral"]);
const MAPS: On = On::of(&["DuplicateMapLiteral"]);
const NUMBERS: On = On::of(&["DuplicateNumberLiteral"]);
const STRINGS: On = On::of(&["DuplicateStringLiteral"]);

pub(super) const OPTIONS: &[RuleOptions] = &[
    RuleOptions {
        rule: "DuplicateNumberLiteral",
        options: &[
            Opt {
                name: "ignoreNumbers",
                default: Preset::List("0,1"),
                about: "numbers to leave alone, separated by commas",
            },
            Opt {
                name: "duplicateNumberMinimumValue",
                default: Preset::Int(0),
                about: "the smallest number to report; 0 for all, those below 0 too",
            },
        ],
    },
    RuleOptions {
        rule: "DuplicateStringLiteral",
        options: &[
            Opt {
                name: "ignoreStrings",
                default: Preset::List(""),
                about: "strings to leave alone, separated by `ignoreStringsDelimiter`, with the spaces around them",
            },
            Opt {
                name: "ignoreStringsDelimiter",
                default: Preset::Text(","),
                about: "what separates the strings in `ignoreStrings`",
            },
            Opt {
                name: "duplicateStringMinimumLength",
                default: Preset::Int(0),
                about: "the fewest characters of a string to report",
            },
        ],
    },
];

pub(super) fn holds(rule: &str) -> bool {
    RULES.iter().any(|r| r.name == rule)
}

/// What a number or string is, however it is written.
#[derive(Clone, PartialEq, Eq, Hash)]
enum Constant<'t> {
    Number(Cow<'t, str>),
    Text(&'t str),
}

/// A class: the kind of its declaration, where its body ends and the constants found so far.
struct Class<'t> {
    kind: &'static str,
    end: usize,
    seen: HashSet<Constant<'t>>,
}

struct Pass<'t, 'o> {
    src: &'t str,
    on: On,
    /// Numbers and strings to leave alone.
    ignored: HashSet<Constant<'o>>,
    least: f64,
    shortest: usize,
    /// The classes around the node, the script itself first.
    classes: Vec<Class<'t>>,
    v: &'o mut Vec<Violation>,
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
    if on.any(LISTS) || on.any(MAPS) {
        collections(src, on, nodes, kinds, v);
    }
    if !on.any(NUMBERS) && !on.any(STRINGS) {
        return;
    }
    // a set is made of each list, which is counted with the patterns: a list too long for that
    // is taken to hold everything
    let option = |rule, name| {
        let text = options.text(rule, name).unwrap_or_default();
        let may = super::pattern::spend_for(rule, text.len().saturating_mul(16));
        (if may { text } else { "" }, may)
    };
    let (numbers, few) = option("DuplicateNumberLiteral", "ignoreNumbers");
    let numbers = numbers
        .split(',')
        .map(|t| Constant::Number(t.trim().into()));
    let (strings, short) = option("DuplicateStringLiteral", "ignoreStrings");
    let (delimiter, _) = option("DuplicateStringLiteral", "ignoreStringsDelimiter");
    let strings: Vec<&str> = match delimiter {
        "" => vec![strings],
        d => strings.split(d).collect(),
    };
    let strings = strings.into_iter().chain([""]).map(Constant::Text);
    let mut p = Pass {
        src,
        on,
        ignored: numbers.chain(strings).collect(),
        least: match options.int("DuplicateNumberLiteral", "duplicateNumberMinimumValue") {
            n if few => n as f64,
            _ => f64::INFINITY,
        },
        shortest: match options.int("DuplicateStringLiteral", "duplicateStringMinimumLength") {
            n if short => n,
            _ => usize::MAX,
        },
        classes: vec![Class {
            kind: "script",
            end: usize::MAX,
            seen: HashSet::new(),
        }],
        v,
    };
    let mut skip = 0;
    let mut owner = "";
    for (&n, (kind, _)) in nodes.iter().zip(kinds) {
        if n.start_byte() < skip {
            continue;
        }
        while p.classes.pop_if(|c| c.end <= n.start_byte()).is_some() {}
        match *kind {
            "annotation" => skip = n.end_byte(),
            "class_body" | "enum_body" => p.classes.push(Class {
                kind: owner,
                end: n.end_byte(),
                seen: HashSet::new(),
            }),
            k if super::themes::is_type(k) => owner = k,
            _ => {
                if matches!(*kind, "object_creation_expression" | "enum_constant") {
                    owner = kind;
                }
                p.uses(n, kind);
            }
        }
    }
}

impl<'t> Pass<'t, '_> {
    /// The constants that are operands, arguments or elements of `n`, before those further in.
    fn uses(&mut self, n: Node<'t>, kind: &str) {
        let fields: &[&str] = match kind {
            "argument_list" | "list_literal" => {
                let mut c = n.walk();
                for a in n.named_children(&mut c) {
                    self.constant(a, false);
                }
                return;
            }
            "command_chain" => {
                let mut c = n.walk();
                for a in n.children_by_field_name("argument", &mut c) {
                    self.constant(a, false);
                }
                return;
            }
            "local_variable_declaration" | "field_declaration" => {
                let fixed = kind == "field_declaration" && self.is_static(n);
                let mut c = n.walk();
                let mut more = c.goto_first_child();
                while more {
                    // `int a = 1, b = 2` has its values beside the names
                    let d = c.node();
                    let value = match c.field_name() {
                        Some("value") => Some(d),
                        _ if d.kind() == "variable_declarator" => d.child_by_field_name("value"),
                        _ => None,
                    };
                    if let Some(value) = value {
                        self.constant(value, fixed);
                    }
                    more = c.goto_next_sibling();
                }
                return;
            }
            "return_statement" => {
                let mut c = n.walk();
                if let Some(value) = n
                    .named_children(&mut c)
                    .find(|c| !kind::is(*c, kind::COMMENT))
                {
                    self.constant(value, false);
                }
                return;
            }
            "method_invocation" => {
                let object = n.child_by_field_name("function");
                if let Some(object) = object.and_then(|f| f.child_by_field_name("object")) {
                    self.constant(object, false);
                }
                return;
            }
            "assignment_expression" | "binary_expression" => &["left", "right"],
            "membership_expression" => &["element", "collection"],
            "subscript_expression" => &["object", "index"],
            "elvis_expression" => &["value", "default"],
            "map_entry" | "named_argument" => &["value"],
            _ => return,
        };
        for f in fields {
            if let Some(value) = n.child_by_field_name(f) {
                self.constant(value, false);
            }
        }
    }

    fn is_static(&self, field: Node) -> bool {
        super::ast::has_modifier(field, "static")
            || self
                .classes
                .last()
                .is_some_and(|c| c.kind == "interface_declaration")
    }

    /// Reports `n` if it is a constant that the class has already, unless it is the value of a
    /// static field, which is where a constant belongs.
    fn constant(&mut self, n: Node<'t>, fixed: bool) {
        let n = super::ast::unparen(n);
        let Some(c) = constant(n, self.src) else {
            return;
        };
        let (on, rule, what) = match &c {
            Constant::Number(_) => (NUMBERS, "DuplicateNumberLiteral", "number"),
            Constant::Text(_) => (STRINGS, "DuplicateStringLiteral", "string"),
        };
        if !self.on.any(on) || self.ignored.contains(&c) {
            return;
        }
        let Some(class) = self.classes.last_mut() else {
            return;
        };
        let written = text(n, self.src);
        let line = written.lines().next().unwrap_or("");
        // CodeNarc leaves them out, for the numbers the compiler gives the constants
        if class.kind == "enum_declaration" && what == "number" && written.ends_with(['l', 'L']) {
            return;
        }
        let enough = match &c {
            Constant::Number(t) => {
                self.least == 0.0 || t.parse().is_ok_and(|x: f64| x >= self.least)
            }
            Constant::Text(t) => self.shortest == 0 || length(t) >= self.shortest,
        };
        if !class.seen.insert(c) && !fixed && enough {
            self.v.push(at(
                n,
                rule,
                format!("The {what} `{}` is a duplicate", quoted(line)),
            ));
        }
    }
}

/// How many characters the string written as `t` has: an escape is one.
fn length(t: &str) -> usize {
    let mut chars = t.chars();
    let mut n = 0;
    while let Some(c) = chars.next() {
        if c == '\\' {
            chars.next();
        }
        n += 1;
    }
    n
}

fn constant<'t>(n: Node, src: &'t str) -> Option<Constant<'t>> {
    match n.kind() {
        "number_literal" => Some(Constant::Number(number(text(n, src)))),
        "unary_expression" => {
            let operand = n.child_by_field_name("operand")?;
            let sign = text(n.child(0)?, src);
            if operand.kind() != "number_literal" || !matches!(sign, "-" | "+") {
                return None;
            }
            let value = number(text(operand, src));
            Some(Constant::Number(match sign {
                "-" => format!("-{value}").into(),
                _ => value,
            }))
        }
        "string_literal" if !super::general::has_interpolation(n) => {
            let t = text(n, src);
            let quotes = [
                ("'''", "'''"),
                ("\"\"\"", "\"\"\""),
                ("$/", "/$"),
                ("'", "'"),
                ("\"", "\""),
                ("/", "/"),
            ];
            let inner = |(open, close): (&str, &str)| {
                t.strip_prefix(open).and_then(|t| t.strip_suffix(close))
            };
            quotes.into_iter().find_map(inner).map(Constant::Text)
        }
        _ => None,
    }
}

/// The number written as `t` as Java prints it, but for a decimal's exponent and last zeros.
fn number(t: &str) -> Cow<'_, str> {
    let lower = |c: char| c.is_ascii_uppercase() || c == '_';
    let t: Cow<str> = match t.contains(lower) {
        true => t.to_ascii_lowercase().replace('_', "").into(),
        false => t.into(),
    };
    let radix = match t.as_bytes() {
        [b'0', b'x', ..] => 16,
        [b'0', b'b', ..] => 2,
        [b'0', b'0'..=b'7', ..] if !t.contains(['.', 'e']) => 8,
        _ => 10,
    };
    let suffix: &[char] = match radix {
        16 => &['l', 'g', 'i'],
        _ => &['l', 'g', 'i', 'd', 'f'],
    };
    let digits = t.trim_end_matches(suffix);
    if radix != 10
        && let Ok(value) = u128::from_str_radix(&digits[if radix == 8 { 1 } else { 2 }..], radix)
    {
        return value.to_string().into();
    }
    match t {
        Cow::Borrowed(t) => t.trim_end_matches(suffix).into(),
        Cow::Owned(ref t) => t.trim_end_matches(suffix).to_string().into(),
    }
}

/// DuplicateListLiteral and DuplicateMapLiteral: those of constants, compared by hash.
fn collections(
    src: &str,
    on: On,
    nodes: &[Node],
    kinds: &[(&'static str, u16)],
    v: &mut Vec<Violation>,
) {
    // from the last node to the first, so that what a list holds comes before the list
    let mut hashes: HashMap<usize, u64> = HashMap::new();
    let mut found = Vec::new();
    for (&n, (kind, _)) in nodes.iter().zip(kinds).rev() {
        let list = *kind == "list_literal";
        if !list && !matches!(*kind, "map_literal" | "argument_list" | "command_chain") {
            continue;
        }
        let mut h = DefaultHasher::new();
        list.hash(&mut h);
        let mut c = n.walk();
        let items = n
            .named_children(&mut c)
            .filter(|c| !kind::is(*c, kind::COMMENT));
        let (mut end, mut constants) = (None, true);
        for item in items {
            let of = |n| hash_of(n, src, &hashes);
            let hash = match (list, item.kind()) {
                (true, _) => of(item),
                (_, "map_entry" | "named_argument") => {
                    let key = item.child_by_field_name("key");
                    let key = key.and_then(|k| match k.kind() {
                        // `a: 1` is `'a': 1`
                        "identifier" => Some(hash(&Constant::Text(text(k, src)))),
                        _ => of(k),
                    });
                    let value = item.child_by_field_name("value").and_then(of);
                    key.zip(value).map(|both| hash(&both))
                }
                (_, "spread_map_entry") => None,
                // the other arguments of a call aren't part of its map
                _ if *kind != "map_literal" => continue,
                _ => None,
            };
            end = Some(item.end_byte());
            match hash {
                Some(one) => one.hash(&mut h),
                None => {
                    constants = false;
                    break;
                }
            }
        }
        if constants {
            let hash = h.finish();
            if matches!(*kind, "list_literal" | "map_literal") {
                hashes.insert(n.id(), hash);
            }
            if let Some(end) = end {
                found.push((n, list, hash, end));
            }
        }
    }
    let mut annotations = nodes
        .iter()
        .zip(kinds)
        .filter(|(_, (k, _))| *k == "annotation")
        .peekable();
    let mut annotated = 0;
    let mut seen = HashSet::new();
    // what a duplicate holds isn't reported again
    let mut inside = [0, 0];
    for (n, list, hash, last) in found.into_iter().rev() {
        while let Some((a, _)) = annotations.next_if(|(a, _)| a.start_byte() <= n.start_byte()) {
            annotated = annotated.max(a.end_byte());
        }
        let end = &mut inside[usize::from(list)];
        if !on.any(if list { LISTS } else { MAPS }) || n.start_byte() < annotated.max(*end) {
            continue;
        }
        if !seen.insert((list, hash)) {
            *end = last;
            let (rule, message) = match list {
                true => (
                    "DuplicateListLiteral",
                    "The file already has a list with these elements",
                ),
                false => (
                    "DuplicateMapLiteral",
                    "The file already has a map with these entries",
                ),
            };
            v.push(at(n, rule, message.into()));
        }
    }
}

fn hash(of: &impl Hash) -> u64 {
    let mut h = DefaultHasher::new();
    of.hash(&mut h);
    h.finish()
}

/// Of an element, key or value that is a constant, or a list or map of them.
fn hash_of(n: Node, src: &str, collections: &HashMap<usize, u64>) -> Option<u64> {
    let n = super::ast::unparen(n);
    match n.kind() {
        "list_literal" | "map_literal" => collections.get(&n.id()).copied(),
        "boolean_literal" | "null_literal" => Some(hash(&text(n, src))),
        "field_access" => {
            let t = text(n, src);
            matches!(t, "Boolean.TRUE" | "Boolean.FALSE").then(|| hash(&t))
        }
        _ => constant(n, src).map(|c| hash(&c)),
    }
}

#[cfg(test)]
mod tests {
    use super::super::themes::tests::{lines, lines_in};
    use crate::scaling::assert_scales_up_to as scales;
    use std::path::Path;

    const LIST: &str = "DuplicateListLiteral";
    const MAP: &str = "DuplicateMapLiteral";
    const NUMBER: &str = "DuplicateNumberLiteral";
    const STRING: &str = "DuplicateStringLiteral";

    /// How often `rule` reports each line of `src` when `[lint]` says `rule = { to }`.
    fn with(to: &str, rule: &str, src: &str) -> Vec<usize> {
        let cfg = crate::config::Config::parse(&format!("[lint]\n{rule} = {{ {to} }}")).unwrap();
        let cx = crate::lint::Context::new(|_| None).with_options(&cfg.options);
        let vs = crate::lint::lint_opt_in(Path::new("A.groovy"), src, None, &cx).unwrap();
        let vs = vs.iter().filter(|v| v.rule == rule);
        vs.map(|v| v.line).collect()
    }

    // most of the lines below are ones CodeNarc was run on
    #[test]
    fn a_list_too_long_to_read_leaves_everything_alone() {
        let list = "a,".repeat(super::super::pattern::MOST_WORK / 16 / 2 + 1);
        let src = "f('b', 'b', 2, 2)\n";
        for (rule, option) in [
            ("DuplicateStringLiteral", "ignoreStrings"),
            ("DuplicateNumberLiteral", "ignoreNumbers"),
        ] {
            let run = |list: &str| {
                let text = format!("[lint]\nextends = []\n{rule} = {{ {option} = '{list}' }}\n");
                let cfg = crate::config::Config::parse(&text).unwrap();
                let cx = crate::lint::Context::new(|_| None).for_config(&cfg);
                let vs = crate::lint::lint_opt_in(Path::new("A.groovy"), src, None, &cx).unwrap();
                let vs = vs.into_iter().filter(|v| v.rule == rule);
                vs.map(|v| v.message).collect::<Vec<_>>()
            };
            assert!(matches!(&run("a,")[..], [m] if m.contains("is a duplicate")));
            let long = run(&list);
            assert!(
                matches!(&long[..], [m] if m.contains("too much work")),
                "{long:?}"
            );
        }
    }

    #[test]
    fn strings() {
        for (src, at) in [
            ("f(a: 1, b: 'n')\nf(a: 1, b: 'n')\n", vec![2]),
            ("f 'a', 'a', 'b'\nf 'b'\n", vec![1, 2]),
            ("x['a'] = 5\nx['a'] = 6\n", vec![2]),
            ("new A('b')\nthis.f(\"b\")\n", vec![2]),
            (
                "def f() { return 'a' }\ndef g() { return ('a') }\n",
                vec![2],
            ),
            (
                "y = 'a' + /a/ + $/a/$ + '''a''' + \"\"\"a\"\"\"\n",
                vec![1, 1, 1, 1],
            ),
            ("def x = 'a'\ndef y = 'a'\nx = 'a'\n", vec![2, 3]),
            ("'a'.b()\n'a'.c()\n", vec![2]),
            ("'a' ?: 'a'\n", vec![1]),
            ("if (a == 'b') { } else if (c == 'b') { }\n", vec![1]),
            ("a in ['b', 'b']\n", vec![1]),
            ("enum A { B('c'), D('c') }\n", vec![1]),
            ("class A { String b = 'c'; def d = 'c' }\n", vec![1]),
            // a static field gives the string a name; what repeats it is reported
            (
                "class A {\n  static b = 'c'\n  static d = 'c'\n  def e = 'c'\n}\n",
                vec![4],
            ),
        ] {
            assert_eq!(lines(src, STRING), at, "{src:?}");
        }
        for src in [
            "f('')\nf('')\n",
            "f(\"$a\")\nf(\"$a\")\n",
            "f('a')\nclass A { def b = 'a'; def c = new D() { def e = 'a' } }\nclass F { def b = 'a' }\n",
            "interface A { String B = 'c'; String D = 'c' }\n",
            "@A('b') def c = 1\n@A(['b', 'b']) def d = 1\n",
            "a ? 'b' : 'b'\n",
            "def f() { 'a' }\ndef g() { 'a' }\n",
            "def f(a = 'b', c = 'b') { }\n",
            "switch (a) { case 'b': break; case 'c': f('b') }\n",
            "[a: 1, 'a': 2, (a): 3]\n",
            "f('1')\nf(1)\n",
        ] {
            assert!(lines(src, STRING).is_empty(), "{src:?}");
        }
        let src = "f('a', 'a')\n";
        assert_eq!(lines_in("src/A.groovy", src, STRING), [1]);
        assert!(lines_in("src/ATest.groovy", src, STRING).is_empty());
        let src = "f('ab', 'ab')\nf(' c', ' c')\nf('d,', 'd,')\n";
        assert_eq!(with("ignoreStrings = 'ab, c'", STRING, src), [3]);
        assert_eq!(
            with(
                "ignoreStrings = 'd,|ab', ignoreStringsDelimiter = '|'",
                STRING,
                src
            ),
            [2]
        );
        let src = "f('ab', 'ab')\nf('abc', 'abc')\nf('\\n\\n', '\\n\\n')\n";
        assert_eq!(with("duplicateStringMinimumLength = 3", STRING, src), [2]);
    }

    #[test]
    fn numbers() {
        for (src, at) in [
            (
                "f 99, 99L\nf 0x63\nf 9_9G\nf 0143\nf 0b1100011\n",
                vec![1, 2, 3, 4, 5],
            ),
            ("f(98.0d, 98.0f, 98.0)\n", vec![1, 1]),
            ("f(-7, -7)\nf(+7, 7)\n", vec![1, 2]),
            ("f(0xbeef, 0xBEEF)\n", vec![1]),
            ("a << 50 << 50\n", vec![1]),
            (
                "int a = 5, b = 5\nfinal long c = 5\ndef (d, e) = [5, 6]\n",
                vec![1, 2, 3],
            ),
        ] {
            assert_eq!(lines(src, NUMBER), at, "{src:?}");
        }
        for src in [
            "f(0, 0, 1, 1, 0L, 1L)\n",
            "f(7, -7)\n",
            "f(98, 98.0)\n",
            "f(-(7), 7)\nf(8, -(8))\n",
            "enum A { B(7L), C(7L) }\n",
            "f('7', 7)\n",
        ] {
            assert!(lines(src, NUMBER).is_empty(), "{src:?}");
        }
        let src = "f(0, 0)\nf(5, 5)\nf(12.5, 12.5)\nf(-3, -3)\n";
        assert_eq!(lines(src, NUMBER), [2, 3, 4]);
        assert_eq!(with("ignoreNumbers = '5, -3'", NUMBER, src), [1, 3]);
        assert_eq!(with("duplicateNumberMinimumValue = 6", NUMBER, src), [3]);
    }

    #[test]
    fn lists() {
        for (src, at) in [
            (
                "a = [1, null, Boolean.FALSE, 'x', true]\nb = [1, null,\n Boolean.FALSE, \"x\", true]\n",
                vec![2],
            ),
            ("a = [1, [3, 4]]\nb = [1, [3,4]]\n", vec![2]),
            ("a = [123, [3, 4]]\nb = [99, [3, 4]]\n", vec![2]),
            ("a = [1, [b: 2], []]\nb = [1, ['b': 2], []]\n", vec![2]),
            ("a = [/* b */ 1]\nb = [(1)]\n", vec![2]),
            ("a = [c, [1]]\nb = [c, [1]]\n", vec![2]),
            (
                "class A { def a = [1] }\nclass B { def a = [1] }\n",
                vec![2],
            ),
        ] {
            assert_eq!(lines(src, LIST), at, "{src:?}");
        }
        for src in [
            "a = []\nb = []\n",
            "a = [1, 2]\nb = [2, 1]\nc = [1]\nd = [1, 2, 3]\n",
            "a = [[1], 2]\nb = [1, 2]\n",
            "a = ['b', c]\nb = ['b', c]\n",
            "a = [7 + 5]\nb = [7 + 5]\n",
            "a = ['1']\nb = [1]\n",
            "a = ['true']\nb = [true]\n",
            "a = [\"$b\"]\nb = [\"$b\"]\n",
            "@A(['b']) def c = 1\n@A(['b']) def d = 1\n",
        ] {
            assert!(lines(src, LIST).is_empty(), "{src:?}");
        }
        assert!(lines_in("ASpec.groovy", "a = [1]\nb = [1]\n", LIST).is_empty());
    }

    #[test]
    fn maps() {
        for (src, at) in [
            // a closure after them isn't in the map
            (
                "f(a: 1) { }\nf(a: 1, { g(b: 2) })\nf a: 1, { g(b: 2) }\n",
                vec![2, 3, 3],
            ),
            ("a = [b: 1, c: null]\nb = ['b': 1, \"c\": null]\n", vec![2]),
            ("a = [b: 1, c: [x: 3]]\nb = [b: 1, c: [x: 3]]\n", vec![2]),
            ("a = [b: 1, c: [x: 3]]\nb = [b: 2, c: [x: 3]]\n", vec![2]),
            (
                "a = [(4): 4, (true): [1]]\nb = [4: 4, (true): [1]]\n",
                vec![2],
            ),
            (
                "f(a: 1, b: 'c')\nf(a: 1, b: 'c')\ng('d', a: 1, b: 'c')\nh = [a: 1, b: 'c']\ni a: 1, b: 'c'\nj 'd', a: 1, b: 'c'\n",
                vec![2, 3, 4, 5, 6],
            ),
        ] {
            assert_eq!(lines(src, MAP), at, "{src:?}");
        }
        for src in [
            "a = [:]\nb = [:]\n",
            "f()\nf()\nf(1)\nf(1)\ng 1\ng 1\n",
            "a = [b: 1]\nb = [c: 1]\nc = [b: 2]\nd = [b: 1, c: 1]\n",
            "a = [(b): 1]\nb = [(b): 1]\n",
            "a = [b: c]\nb = [b: c]\n",
            "a = [*: b, c: 1]\nb = [*: b, c: 1]\n",
            "@A(b = 1, c = 2) def c = 1\n@A(b = 1, c = 2) def d = 1\n",
        ] {
            assert!(lines(src, MAP).is_empty(), "{src:?}");
        }
    }

    #[test]
    fn a_fix_may_change_what_is_a_duplicate() {
        use super::super::layout::tests::fixed_with;
        let on = "DuplicateStringLiteral = true\nImplicitReturnStatement = true";
        let src = "def a = 'b'\nString f() { 'b' }\n";
        let to = "def a = 'b'\nString f() { return 'b' }\n";
        let fixed = fixed_with(on, src, &["ImplicitReturnStatement"]);
        assert_eq!(fixed.as_deref(), Some(to));
        assert_eq!((lines(src, STRING), lines(to, STRING)), (vec![], vec![2]));
    }

    #[test]
    fn long_literals_are_cut_in_messages() {
        let long = "a".repeat(10_000);
        for src in [
            format!("f('{long}', '{long}')\n"),
            format!("f(['{long}'], ['{long}'])\n"),
        ] {
            let vs = crate::lint::lint(&src).unwrap();
            let vs: Vec<_> = vs
                .iter()
                .filter(|v| v.rule.starts_with("Duplicate"))
                .collect();
            assert!(!vs.is_empty());
            assert!(vs.iter().all(|v| v.message.len() < 200));
        }
    }

    #[test]
    fn linear_time() {
        let lint = |src: String| {
            crate::lint::lint(&src).expect("parses");
        };
        let row = |n: usize| lint(format!("f({})\n", "'a', 7, [1], [b: 1], ".repeat(n) + "1"));
        scales("arguments", row, 250, 8_000, 4, 8);
        let nested =
            |n: usize| lint("a = ".to_string() + &"[1, ".repeat(n) + "1" + &"]".repeat(n) + "\n");
        scales("lists in lists", nested, 50, 1_600, 4, 8);
        let classes = |n: usize| lint("class A { def a = 'b'; def c = 'b' }\n".repeat(n));
        scales("classes", classes, 250, 8_000, 4, 8);
        let sum = |n: usize| lint(format!("a = 'b'{}\n", " + 'b'".repeat(n)));
        scales("operands", sum, 50, 1_600, 4, 8);
    }
}
