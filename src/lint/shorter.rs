//! The rules of CodeNarc's `unnecessary` ruleset on calls, casts and literals that have a
//! shorter form with the same meaning.
//!
//! The shorter form often means the same only for some receivers, and a type is only known
//! here where the file declares it, so most of these rules fix just the cases that are sure.
//! What was run on Groovy 2.4, 3, 4 and 5 to know that is in the tests.

use super::ast::{is_comment, is_path, operator};
use super::general::{import_has, import_name, import_property_names};
use super::options::{Opt, Preset, RuleOptions};
use super::themes::{
    Cx, arguments, block_statements, called, closure_parameters, name_of, named_types, type_name,
};
use super::{Edit, Rule, Violation, at, has_interpolation, quoted};
use crate::text;
use std::cell::{Cell, OnceCell, RefCell};
use std::collections::{HashMap, HashSet};
use tree_sitter::Node;

pub(super) const RULES: &[Rule] = &[
    // Unnecessary calls and literals (src/lint/shorter.rs)
    Rule {
        name: "UnnecessaryBigDecimalInstantiation",
        default: false,
        description: "`new BigDecimal(...)` of a string constant with a `.`, or of a double constant",
        why: "`1.5` is a BigDecimal in Groovy already.",
        bad: "def rate = new BigDecimal('1.50')",
        good: "def rate = 1.50",
        fixable: true,
    },
    Rule {
        name: "UnnecessaryBigIntegerInstantiation",
        default: false,
        description: "`new BigInteger(...)` of a string constant",
        why: "`42G` is a BigInteger in Groovy.",
        bad: "def max = new BigInteger('42')",
        good: "def max = 42G",
        fixable: true,
    },
    Rule {
        name: "UnnecessaryBooleanInstantiation",
        default: false,
        description: "`new Boolean(...)`, or `Boolean.valueOf` of a constant",
        why: "`true` and `false` are objects in Groovy already, and another Boolean of the same value isn't identical to them. Java has deprecated the constructor.",
        bad: "def done = new Boolean(true)",
        good: "def done = true",
        fixable: true,
    },
    Rule {
        name: "UnnecessaryCallForLastElement",
        default: false,
        description: "`xs[xs.size() - 1]`, `xs.get(xs.size() - 1)` or `xs[xs.length - 1]`",
        why: "`xs[-1]` is the last element, and `xs.last()` says so in words.",
        bad: "List<String> names = load()\nprintln names[names.size() - 1]",
        good: "List<String> names = load()\nprintln names[-1]",
        fixable: true,
    },
    Rule {
        name: "UnnecessaryCallToSubstring",
        default: false,
        description: "`s.substring(0)`",
        why: "It returns the whole string. A second argument may be missing.",
        bad: "def start = name.substring(0)",
        good: "def start = name.substring(0, 3)",
        fixable: false,
    },
    Rule {
        name: "UnnecessaryCast",
        default: false,
        description: "a cast of a literal to the type it has (`(int) 1`, `[] as List`), or of `new X()` to `X`",
        why: "The value is of that type already.",
        bad: "def names = [] as List",
        good: "def names = []",
        fixable: true,
    },
    Rule {
        name: "UnnecessaryCollectCall",
        default: false,
        description: "`xs.collect { it.y }` or `xs.collect { it.f(...) }` whose closure is only that",
        why: "`xs*.y` says the same. For a map, whose entries `collect` gives to the closure, or for null, it does not, so there is no fix.",
        bad: "def names = people.collect { it.name }",
        good: "def names = people*.name",
        fixable: false,
    },
    Rule {
        name: "UnnecessaryDotClass",
        default: false,
        description: "`Foo.class`; not on a name in capitals that may be a constant, unless the file imports or declares it",
        why: "In Groovy the name of a class is the class.",
        bad: "def types = [String.class, Integer.class]",
        good: "def types = [String, Integer]",
        fixable: true,
    },
    Rule {
        name: "UnnecessaryDoubleInstantiation",
        default: false,
        description: "`new Double(...)` of a string or double constant",
        why: "`1.5d` is a Double in Groovy. Java has deprecated the constructor.",
        bad: "def rate = new Double('1.5')",
        good: "def rate = 1.5d",
        fixable: true,
    },
    Rule {
        name: "UnnecessaryFail",
        default: false,
        description: "`fail()` without a message in a `catch`, in a test class",
        why: "It hides the exception and where it came from. Without the `catch` the test fails too, and shows both.",
        bad: "class OrderTest {\n    void testSave() {\n        try {\n            save(order)\n        } catch (IOException e) {\n            fail()\n        }\n    }\n}",
        good: "class OrderTest {\n    void testSave() {\n        save(order)\n    }\n}",
        fixable: false,
    },
    Rule {
        name: "UnnecessaryFloatInstantiation",
        default: false,
        description: "`new Float(...)` of a string or float constant",
        why: "`1.5f` is a Float in Groovy. Java has deprecated the constructor.",
        bad: "def rate = new Float('1.5')",
        good: "def rate = 1.5f",
        fixable: true,
    },
    Rule {
        name: "UnnecessaryGetter",
        default: false,
        description: "`x.getY()`, or `x.isY()`; not `getClass()`, `isEmpty()`, a call on `super`, or one in a class with a field `y`",
        why: "Groovy reads it as the property `x.y`. That isn't always the same: a Map looks up a key, and a class can have both a field and a getter. So the rule is off by default, and the fix is only for files, URLs, threads and exceptions.",
        bad: "File file = find()\nprintln file.getName()",
        good: "File file = find()\nprintln file.name",
        fixable: true,
    },
    Rule {
        name: "UnnecessaryInstantiationToGetClass",
        default: false,
        description: "`new X().getClass()`",
        why: "`X` is the class, without an object made for nothing.",
        bad: "def type = new Order().getClass()",
        good: "def type = Order",
        fixable: false,
    },
    Rule {
        name: "UnnecessaryIntegerInstantiation",
        default: false,
        description: "`new Integer(...)` of a string or integer constant",
        why: "`42` is an Integer in Groovy already. Java has deprecated the constructor.",
        bad: "def max = new Integer('42')",
        good: "def max = 42",
        fixable: true,
    },
    Rule {
        name: "UnnecessaryLongInstantiation",
        default: false,
        description: "`new Long(...)` of a string or long constant",
        why: "`42L` is a Long in Groovy already. Java has deprecated the constructor.",
        bad: "def max = new Long('42')",
        good: "def max = 42L",
        fixable: true,
    },
    Rule {
        name: "UnnecessaryObjectReferences",
        default: false,
        description: "more than five statements in a row that call a method of the same variable, or set a property of it",
        why: "A `with { }` block names the variable once. Many find the repeated name clearer, so the rule is off by default.",
        bad: "p.first = 'Ann'\np.last = 'Lee'\np.age = 30\np.city = 'Oslo'\np.phone = '555'\np.email = 'a@b.c'",
        good: "p.with {\n    first = 'Ann'\n    last = 'Lee'\n    age = 30\n    city = 'Oslo'\n    phone = '555'\n    email = 'a@b.c'\n}",
        fixable: false,
    },
    Rule {
        name: "UnnecessaryPackageReference",
        default: false,
        description: "a class with its package (`java.util.Date`) when Groovy imports the package by default or the file imports the class; not in a `.gradle` file, nor where another class of the same name is imported or declared",
        why: "The simple name is enough.",
        bad: "def now = new java.lang.StringBuilder()",
        good: "def now = new StringBuilder()",
        fixable: true,
    },
    Rule {
        name: "UnnecessaryParenthesesForMethodCallWithClosure",
        default: false,
        description: "empty parentheses before the only argument, a closure: `xs.each() { }`",
        why: "The closure is the argument with or without them.",
        bad: "orders.each() { ship(it) }",
        good: "orders.each { ship(it) }",
        fixable: true,
    },
    Rule {
        name: "UnnecessarySafeNavigationOperator",
        default: false,
        description: "`?.` after a literal, `new X()`, `this` or `super`",
        why: "None of these is ever null.",
        bad: "def name = new Order()?.name",
        good: "def name = new Order().name",
        fixable: true,
    },
    Rule {
        name: "UnnecessarySetter",
        default: false,
        description: "a statement `x.setY(z)`; not a call on `super`, one in a class with a field `y`, or one without a receiver in a closure or script",
        why: "Groovy reads `x.y = z` as the same call. That isn't always so: a Map gets a key, and a class can have both a field and a setter. So the rule is off by default and has no fix.",
        bad: "order.setPaid(true)",
        good: "order.paid = true",
        fixable: false,
    },
    Rule {
        name: "UnnecessaryStringInstantiation",
        default: false,
        description: "`new String(...)` of a constant",
        why: "The constant is a String already.",
        bad: "def name = new String('Ann')",
        good: "def name = 'Ann'",
        fixable: true,
    },
    Rule {
        name: "UnnecessaryToString",
        default: false,
        description: "`toString()` on a string, on what is added to a string constant or interpolated in a string, or on the value of a String variable or field",
        why: "Groovy makes a string of it in all these places. For a collection or null the text can differ (`null` stays null in a String variable), so only a call on a string constant is fixed.",
        bad: "def name = 'Ann'.toString()",
        good: "def name = 'Ann'",
        fixable: true,
    },
];

pub(super) const OPTIONS: &[RuleOptions] = &[
    RuleOptions {
        rule: "UnnecessaryGetter",
        options: &[
            Opt {
                name: "checkIsMethods",
                default: Preset::Bool(true),
                about: "also report `x.isY()`",
            },
            Opt {
                name: "ignoreMethodNames",
                default: Preset::Names(""),
                about: "getters to leave alone",
            },
        ],
    },
    RuleOptions {
        rule: "UnnecessaryObjectReferences",
        options: &[Opt {
            name: "maxReferencesAllowed",
            default: Preset::Int(5),
            about: "how many statements in a row may use the same variable",
        }],
    },
    RuleOptions {
        rule: "UnnecessaryToString",
        options: &[Opt {
            name: "checkAssignments",
            default: Preset::Bool(true),
            about: "also report `String s = x.toString()`",
        }],
    },
];

/// What these rules look up more than once in a file, worked out the first time.
#[derive(Default)]
pub(super) struct Facts<'t> {
    /// The type of each variable, field and parameter, by its name; `None` for a name with
    /// declarations that differ in it, or one without a type.
    types: OnceCell<HashMap<&'t str, Option<String>>>,
    /// The names of the classes in the file.
    classes: OnceCell<HashSet<&'t str>>,
    /// The packages of which the file imports every class.
    stars: OnceCell<Vec<&'t str>>,
    /// Whether the compiler picks methods and fields by the types in the code.
    is_static: OnceCell<bool>,
    /// Whether the file asks if two objects are the same one.
    by_identity: OnceCell<bool>,
    /// The end of the last closure that sets up a Spock mock, in bytes.
    mock_end: Cell<usize>,
    chains: RefCell<HashSet<usize>>,
    /// The names that static imports and assignments give a value.
    set: OnceCell<HashSet<String>>,
    /// The classes the file declares with a parent that isn't an exception by its name.
    other_parents: OnceCell<HashSet<&'t str>>,
    /// The packages of the file's imports.
    packages: OnceCell<HashSet<String>>,
}

impl<'t> Facts<'t> {
    /// Whether the file says anywhere but in a comment that it is compiled statically.
    pub fn is_static(&self, cx: &Cx<'t, '_>) -> bool {
        *self.is_static.get_or_init(|| {
            ["CompileStatic", "TypeChecked"].iter().any(|w| {
                let count = |text: &str| text.matches(w).count();
                cx.src.contains(w) && {
                    let comments = cx.comments().iter();
                    count(cx.src) > comments.map(|c| count(&cx.src[c.clone()])).sum()
                }
            })
        })
    }

    fn by_identity(&self, cx: &Cx) -> bool {
        *self.by_identity.get_or_init(|| {
            [
                ".is(",
                ".is ",
                "===",
                "!==",
                "dentity",
                "Weak",
                "synchronized",
                "assertSame",
                "assertNotSame",
                "sameInstance",
            ]
            .iter()
            .any(|w| cx.src.contains(w))
        })
    }

    pub fn classes(&self, cx: &Cx<'t, '_>) -> &HashSet<&'t str> {
        self.classes.get_or_init(|| {
            cx.all()
                .filter(|n| super::themes::is_type(n.kind()))
                .map(|n| name_of(cx.src, n))
                .collect()
        })
    }

    pub fn stars(&self, cx: &Cx<'t, '_>) -> &[&'t str] {
        self.stars.get_or_init(|| {
            cx.all()
                .filter(|n| n.kind() == "import_declaration")
                .filter_map(|n| {
                    let t = text(n, cx.src).trim_end_matches([';', ' ']);
                    let t = t.strip_suffix(".*")?;
                    t.rsplit(char::is_whitespace).next()
                })
                .collect()
        })
    }

    /// The binary expressions and calls that are part of a chain already looked at.
    pub fn chained(&self, n: Node) -> bool {
        self.chains.borrow().contains(&n.id())
    }

    pub fn chain(&self, n: Node) {
        self.chains.borrow_mut().insert(n.id());
    }

    /// The type that every declaration of `name` in the file gives it.
    pub fn type_of(&self, cx: &Cx<'t, '_>, name: &str) -> Option<&str> {
        self.declared_as(cx, name)
            .filter(|t| !t.starts_with("new "))
    }

    /// The same, or `new X` when every declaration is `def name = new X(...)`. The variable
    /// can get another value later.
    pub fn declared_as(&self, cx: &Cx<'t, '_>, name: &str) -> Option<&str> {
        self.declarations(cx).get(name)?.as_deref()
    }

    fn declarations(&self, cx: &Cx<'t, '_>) -> &HashMap<&'t str, Option<String>> {
        self.types.get_or_init(|| {
            let mut all: HashMap<&'t str, Option<String>> = HashMap::new();
            let mut add = |name: &'t str, t: Option<Node>, value: Option<Node>| {
                let made = value
                    .filter(|x| x.kind() == "object_creation_expression")
                    .and_then(|x| x.child_by_field_name("type"));
                let t = match (t, made) {
                    (None, Some(made)) => Some(format!("new {}", type_name(cx.src, made))),
                    _ => t.map(|t| type_name(cx.src, t)),
                };
                all.entry(name)
                    .and_modify(|known| {
                        if *known != t {
                            *known = None;
                        }
                    })
                    .or_insert(t);
            };
            crate::preorder(cx.root(), |n| {
                let t = n.child_by_field_name("type");
                match n.kind() {
                    "local_variable_declaration"
                    | "field_declaration"
                    | "multi_assignment_declaration" => {
                        let mut c = n.walk();
                        let mut all: Vec<Node> = n
                            .named_children(&mut c)
                            .filter(|d| d.kind() == "variable_declarator")
                            .collect();
                        if all.is_empty() {
                            all.push(n);
                        }
                        for d in all {
                            add(name_of(cx.src, d), t, d.child_by_field_name("value"));
                        }
                    }
                    "formal_parameter"
                    | "closure_parameter"
                    | "catch_formal_parameter"
                    | "resource"
                    | "type_pattern"
                    | "enum_constant"
                    | "record_component"
                    | "instanceof_expression" => add(name_of(cx.src, n), t, None),
                    "for_in_statement" => {
                        for field in ["variable", "index"] {
                            if let Some(x) = n.child_by_field_name(field) {
                                add(text(x, cx.src), t.filter(|_| field == "variable"), None);
                            }
                        }
                    }
                    _ => {}
                }
                true
            });
            all
        })
    }

    /// Whether the file gives a value the name `name`: a variable, field, parameter or enum
    /// constant, a static import, a getter `getName()`, or what an assignment sets.
    fn has_value(&self, cx: &Cx<'t, '_>, name: &str) -> bool {
        let set = self.set.get_or_init(|| {
            let mut set = HashSet::new();
            crate::preorder(cx.root(), |n| {
                match n.kind() {
                    "import_declaration" if import_has(n, "static") => {
                        set.insert(import_name(n, cx.src).1.to_string());
                        set.extend(import_property_names(n, cx.src));
                    }
                    "assignment_expression" => {
                        let left = n
                            .child_by_field_name("left")
                            .filter(|l| l.kind() == "identifier");
                        set.extend(left.map(|l| text(l, cx.src).to_string()));
                    }
                    "multi_assignment_expression" => {
                        let names = n.named_children(&mut n.walk()).collect::<Vec<_>>();
                        let names = names.iter().filter(|x| x.kind() == "identifier");
                        set.extend(names.map(|x| text(*x, cx.src).to_string()));
                    }
                    _ => {}
                }
                true
            });
            set
        });
        let mut letters = name.chars();
        let property: String = letters
            .next()
            .into_iter()
            .flat_map(char::to_uppercase)
            .chain(letters)
            .collect();
        self.declarations(cx).contains_key(name)
            || set.contains(name)
            || cx.has_method(&format!("get{property}"))
            || cx.has_method(&format!("is{property}"))
    }

    /// Whether the file declares a class `name` that isn't an exception by its parent's name.
    fn other_parent(&self, cx: &Cx<'t, '_>, name: &str) -> bool {
        let all = self.other_parents.get_or_init(|| {
            let types = cx.all().filter(|n| super::themes::is_type(n.kind()));
            let other = types.filter(|n| {
                let parents = named_types(cx.src, *n, "superclass");
                let known = |p: &String| {
                    ["Exception", "Error", "Throwable"]
                        .iter()
                        .any(|e| p.ends_with(e))
                };
                !parents.iter().all(known)
                    || (parents.is_empty()
                        && !named_types(cx.src, *n, "super_interfaces").is_empty())
            });
            other.map(|n| name_of(cx.src, n)).collect()
        });
        all.contains(name)
    }

    /// The packages the file imports a class from.
    fn packages(&self, cx: &Cx<'t, '_>) -> &HashSet<String> {
        self.packages.get_or_init(|| {
            cx.all()
                .filter(|n| n.kind() == "import_declaration" && !import_has(*n, "static"))
                .filter_map(|n| {
                    let full = import_name(n, cx.src).0;
                    if import_has(n, ".*") {
                        Some(full)
                    } else {
                        full.rsplit_once('.').map(|(p, _)| p.to_string())
                    }
                })
                .collect()
        })
    }
}

/// Every rule here, on one node.
pub(super) fn node<'t>(cx: &Cx<'t, '_>, kind: &str, n: Node<'t>, v: &mut Vec<Violation>) {
    match kind {
        "object_creation_expression" => {
            instantiation(cx, n, v);
        }
        "method_invocation" | "command_chain" => {
            mocks(cx, n);
            if let Some((on, name)) = called(cx.src, n) {
                call(cx, n, on, name, v);
                if cx.statement(n).is_some() || is_command_statement(cx, n) {
                    setter(cx, n, on, name, v);
                }
            }
        }
        "field_access" => {
            dot_class(cx, n, v);
            package_in_path(cx, n, v);
        }
        "qualified_type" => package_in_type(cx, n, v),
        "safe_navigation_expression" => safe_navigation(cx, n, v),
        "cast_expression" | "parenthesized_type_cast" => cast(cx, n, v),
        "subscript_expression" => {
            let part = |f| n.child_by_field_name(f);
            if let (Some(x), Some(i)) = (part("object"), part("index")) {
                last_element(cx, n, x, i, v);
            }
        }
        "local_variable_declaration" | "field_declaration" => string_from_call(cx, n, v),
        "binary_expression" => added_to_string(cx, n, v),
        "gstring_brace_interpolation" => {
            if let Some(x) = n
                .child_by_field_name("value")
                .filter(|x| is_to_string(cx, *x))
            {
                v.push(at(x, "UnnecessaryToString", TO_STRING.into()));
            }
        }
        "block" | "closure" | "source_file" => references(cx, n, v),
        "catch_clause" => fail(cx, n, v),
        _ => {}
    }
}

/// Whether `n` is a statement like `a.b 1`, which has no node around it.
fn is_command_statement(cx: &Cx, n: Node) -> bool {
    n.kind() == "command_chain"
        && cx.parent(n).is_some_and(|p| {
            matches!(
                p.kind(),
                "source_file" | "block" | "closure" | "if_statement"
            )
        })
}

/// The deletion of the bytes of `range`.
fn delete(range: std::ops::Range<usize>) -> Edit {
    Edit {
        range,
        with: String::new(),
    }
}

/// The most code a fix moves. Code nested in one another would otherwise each have a
/// copy of all that is in it.
pub(super) const MOST_CODE: usize = 4000;

/// `edit`, which is inside `n`, as an edit of all of `n`: the tree has to keep its shape
/// around an edit. `None` when `n` is long.
pub(super) fn in_place(cx: &Cx, n: Node, edit: Edit) -> Option<Edit> {
    (n.byte_range().len() <= MOST_CODE).then(|| Edit {
        with: format!(
            "{}{}{}",
            &cx.src[n.start_byte()..edit.range.start],
            edit.with,
            &cx.src[edit.range.end..n.end_byte()]
        ),
        range: n.byte_range(),
    })
}

/// Whether any expression can take the place of `n`, as nothing binds tighter around it.
pub(super) fn is_whole(cx: &Cx, n: Node) -> bool {
    cx.parent(n).is_some_and(|p| {
        matches!(
            p.kind(),
            "argument_list"
                | "list_literal"
                | "map_entry"
                | "named_argument"
                | "assignment_expression"
                | "variable_declarator"
                | "local_variable_declaration"
                | "field_declaration"
                | "return_statement"
                | "formal_parameter"
                | "closure_parameter"
        ) && !(p.kind() == "map_entry" && p.child_by_field_name("key") == Some(n))
    })
}

/// Whether something is read from or called on `n`.
fn is_receiver(cx: &Cx, n: Node) -> bool {
    cx.parent(n).is_some_and(|p| {
        p.child_by_field_name("object") == Some(n)
            || p.child_by_field_name("function") == Some(n)
            || p.child_by_field_name("receiver") == Some(n)
    })
}

/// The class a number literal makes, by its suffix or its size.
pub(super) fn number_type(t: &str) -> Option<&'static str> {
    let t = t.replace('_', "");
    let hex = t.starts_with("0x") || t.starts_with("0X");
    Some(match t.chars().last()? {
        'l' | 'L' => "Long",
        'i' | 'I' => "Integer",
        'g' | 'G' if hex || t[..t.len() - 1].bytes().all(|b| b.is_ascii_digit()) => "BigInteger",
        'g' | 'G' => "BigDecimal",
        'd' | 'D' if !hex => "Double",
        'f' | 'F' if !hex => "Float",
        _ if !hex && t.contains(['.', 'e', 'E']) => "BigDecimal",
        _ if t.starts_with('0') && t.len() > 1 => return None,
        _ if t.parse::<i32>().is_ok() => "Integer",
        _ if t.parse::<i64>().is_ok() => "Long",
        _ => "BigInteger",
    })
}

/// The literal that makes the same number as `new class('t')`. `None` when that isn't sure:
/// leading zeros, exponents, a number too large.
fn number(class: &str, t: &str) -> Option<String> {
    let digits = t.strip_prefix('-').unwrap_or(t);
    let (whole, part) = match digits.split_once('.') {
        Some((w, p)) => (w, Some(p)),
        None => (digits, None),
    };
    let zero = !digits.contains(|c| matches!(c, '1'..='9'));
    let in_range = |x: f64| x.is_finite() && (zero || x != 0.0);
    let plain = |d: &str| !d.is_empty() && d.len() <= 100 && d.bytes().all(|b| b.is_ascii_digit());
    if !plain(whole) || (whole.len() > 1 && whole.starts_with('0')) || !part.is_none_or(plain) {
        return None;
    }
    match (class, part) {
        ("Integer", None) => t.parse::<i32>().is_ok().then(|| t.to_string()),
        ("Long", None) => t.parse::<i64>().is_ok().then(|| format!("{t}L")),
        ("BigInteger", None) => Some(format!("{t}G")),
        ("BigDecimal", Some(_)) => Some(t.to_string()),
        // before Groovy 4 `-0d` is 0.0
        ("Double" | "Float", _) if zero && t.starts_with('-') => None,
        // `new Float('1' + '0' * 40)` is Infinity, and `1000...f` doesn't compile
        ("Double", _) => in_range(t.parse::<f64>().ok()?).then(|| format!("{t}d")),
        ("Float", _) => in_range(t.parse::<f32>().ok()?.into()).then(|| format!("{t}f")),
        _ => None,
    }
}

const NUMBERS: &[(&str, &str, &str)] = &[
    (
        "BigDecimal",
        "java.math",
        "UnnecessaryBigDecimalInstantiation",
    ),
    (
        "BigInteger",
        "java.math",
        "UnnecessaryBigIntegerInstantiation",
    ),
    ("Double", "java.lang", "UnnecessaryDoubleInstantiation"),
    ("Float", "java.lang", "UnnecessaryFloatInstantiation"),
    ("Integer", "java.lang", "UnnecessaryIntegerInstantiation"),
    ("Long", "java.lang", "UnnecessaryLongInstantiation"),
];

/// `new X('...')` where a literal does.
fn instantiation(cx: &Cx, n: Node, v: &mut Vec<Violation>) {
    let src = cx.src;
    let Some(t) = n.child_by_field_name("type") else {
        return;
    };
    // a long type name is none of these
    if n.child_by_field_name("body").is_some() || t.byte_range().len() > 40 {
        return;
    }
    let (t, args) = (type_name(src, t), arguments(n));
    let [arg] = args[..] else { return };
    let quoted = || super::ast::plain_quoted(src, arg);
    let is_constant = matches!(
        arg.kind(),
        "string_literal" | "number_literal" | "boolean_literal"
    ) && !has_interpolation(arg);
    if cx.is_jdk(&t, "java.lang", "Boolean") {
        let value = match arg.kind() {
            "boolean_literal" => Some(text(arg, src).to_string()),
            _ => quoted().filter(|s| s == "true" || s == "false"),
        };
        instead(cx, n, "UnnecessaryBooleanInstantiation", value, v);
    } else if cx.is_jdk(&t, "java.lang", "String") {
        if is_constant {
            let same = (arg.kind() == "string_literal").then(|| delete_around(n, arg));
            literal(cx, n, "UnnecessaryStringInstantiation", same, v);
        }
    } else if let Some((class, _, rule)) = NUMBERS
        .iter()
        .find(|(class, package, _)| cx.is_jdk(&t, package, class))
    {
        let negative = arg.kind() == "unary_expression" && operator(arg) == "-";
        let digits = if negative {
            arg.child_by_field_name("operand").unwrap_or(arg)
        } else {
            arg
        };
        let value = if digits.kind() == "number_literal" {
            match (*class, number_type(text(digits, src))) {
                // `new BigDecimal(0.1d)` is 0.1000000000000000055...
                ("BigDecimal", Some("Double")) => None,
                (_, made)
                    if made == Some(*class) && *class != "BigDecimal" && *class != "BigInteger" =>
                {
                    Some(text(arg, src).to_string())
                }
                _ => return,
            }
        } else if is_constant && arg.kind() == "string_literal" {
            let s = quoted();
            if *class == "BigDecimal" && s.as_ref().is_some_and(|s| !s.contains('.')) {
                return;
            }
            s.and_then(|s| number(class, &s))
        } else {
            return;
        };
        let sign = value.as_ref().is_some_and(|s| s.starts_with('-'));
        let value = value.filter(|_| !sign || is_whole(cx, n));
        instead(cx, n, rule, value, v);
    }
}

/// The two halves of `n` around `inner`, both to be deleted: as one edit, `inner` alone.
fn delete_around(n: Node, inner: Node) -> (std::ops::Range<usize>, std::ops::Range<usize>) {
    (n.byte_range(), inner.byte_range())
}

/// A report on `n`, which `value` can take the place of.
fn instead(cx: &Cx, n: Node, rule: &'static str, value: Option<String>, v: &mut Vec<Violation>) {
    let facts = cx.shorter();
    // `xs.remove(new Integer(1))` removes the 1, and compiled statically `xs.remove(1)`
    // what is at 1
    let sure = !facts.is_static(cx)
        && !facts.by_identity(cx)
        && !cx.has_comment(n.byte_range())
        && !is_receiver(cx, n);
    let message = match &value {
        Some(value) => format!("{} says the same", quoted(value)),
        None => "A constant does here, without a constructor".into(),
    };
    v.push(Violation {
        fix: value.filter(|_| sure).map(|with| Edit {
            range: n.byte_range(),
            with,
        }),
        ..at(n, rule, message)
    });
}

/// `instead` for a string, which may be long, so that the message doesn't hold it.
fn literal(
    cx: &Cx,
    n: Node,
    rule: &'static str,
    same: Option<(std::ops::Range<usize>, std::ops::Range<usize>)>,
    v: &mut Vec<Violation>,
) {
    let sure = !cx.shorter().by_identity(cx) && !cx.has_comment(n.byte_range());
    v.push(Violation {
        fix: same.filter(|_| sure).map(|(range, inner)| Edit {
            range,
            with: cx.src[inner].to_string(),
        }),
        ..at(n, rule, "The constant is a String already".into())
    });
}

/// Notes the closure of a Spock mock, in which `getX()` can stand for the method.
fn mocks(cx: &Cx, n: Node) {
    let Some(f) = n.child_by_field_name("function") else {
        return;
    };
    if f.kind() == "identifier" && matches!(text(f, cx.src), "Mock" | "Spy" | "Stub") {
        let args = arguments(n);
        if (2..=3).contains(&args.len()) && args.last().is_some_and(|a| a.kind() == "closure") {
            let end = &cx.shorter().mock_end;
            end.set(end.get().max(n.end_byte()));
        }
    }
}

/// The rules on a call of the method `name`.
fn call(cx: &Cx, n: Node, on: Option<Node>, name: &str, v: &mut Vec<Violation>) {
    empty_parentheses(cx, n, on, name, v);
    let args = || arguments(n);
    match (name, on) {
        ("valueOf", Some(x)) if cx.is_jdk(text(x, cx.src), "java.lang", "Boolean") => {
            if let [a] = args()[..]
                && a.kind() == "boolean_literal"
            {
                let value = Some(text(a, cx.src).to_string());
                instead(cx, n, "UnnecessaryBooleanInstantiation", value, v);
            }
        }
        ("substring", Some(_)) => {
            if let [a] = args()[..]
                && text(a, cx.src) == "0"
            {
                v.push(at(
                    n,
                    "UnnecessaryCallToSubstring",
                    "substring(0) is the whole string; is a second argument missing?".into(),
                ));
            }
        }
        ("get" | "getAt", Some(x)) => {
            if let [a] = args()[..] {
                last_element(cx, n, x, a, v);
            }
        }
        ("getClass", Some(x)) if x.kind() == "object_creation_expression" => {
            // an anonymous class is another one
            if args().is_empty() && x.child_by_field_name("body").is_none() {
                v.push(at(
                    n,
                    "UnnecessaryInstantiationToGetClass",
                    "The name of the class is the class; this makes an object for nothing".into(),
                ));
            }
        }
        ("collect", Some(_)) => collect(cx, n, v),
        ("toString", Some(x)) if x.kind() == "string_literal" && args().is_empty() => {
            let plain = !has_interpolation(x);
            if plain {
                v.push(Violation {
                    fix: without_call(cx, x, n),
                    ..at(n, "UnnecessaryToString", "This is a String already".into())
                });
            }
        }
        _ => getter(cx, n, on, name, v),
    }
}

/// The property that `getName` or `isName` reads, or `setName` sets, `after` those letters:
/// `name`, but `URL` for `getURL`.
fn property(after: &str) -> Option<String> {
    let mut c = after.chars();
    let first = c.next().filter(|c| c.is_uppercase())?;
    Some(if c.next().is_some_and(char::is_uppercase) {
        after.to_string()
    } else {
        first.to_lowercase().chain(after.chars().skip(1)).collect()
    })
}

/// Types whose getters are also properties, and that no Map, category or field of the same
/// name comes before, with these getters. A subclass can have others that aren't properties: a
/// `void getX()`, a `def isX()` or, on Groovy 4 and later, a `Boolean isX()`.
const WITH_PROPERTIES: &[(&str, &str, &[&str])] = &[
    (
        "java.io",
        "File",
        &[
            "getAbsoluteFile",
            "getAbsolutePath",
            "getBytes",
            "getCanonicalFile",
            "getCanonicalPath",
            "getFreeSpace",
            "getName",
            "getParent",
            "getParentFile",
            "getPath",
            "getText",
            "getTotalSpace",
            "getUsableSpace",
            "isAbsolute",
            "isDirectory",
            "isFile",
            "isHidden",
        ],
    ),
    (
        "java.net",
        "URI",
        &[
            "getAuthority",
            "getFragment",
            "getHost",
            "getPath",
            "getPort",
            "getQuery",
            "getRawAuthority",
            "getRawFragment",
            "getRawPath",
            "getRawQuery",
            "getRawSchemeSpecificPart",
            "getRawUserInfo",
            "getScheme",
            "getSchemeSpecificPart",
            "getUserInfo",
            "isAbsolute",
            "isOpaque",
        ],
    ),
    (
        "java.net",
        "URL",
        &[
            "getAuthority",
            "getBytes",
            "getContent",
            "getDefaultPort",
            "getFile",
            "getHost",
            "getPath",
            "getPort",
            "getProtocol",
            "getQuery",
            "getRef",
            "getText",
            "getUserInfo",
        ],
    ),
    (
        "java.lang",
        "Thread",
        &[
            "getContextClassLoader",
            "getId",
            "getName",
            "getPriority",
            "getStackTrace",
            "getState",
            "getThreadGroup",
            "getUncaughtExceptionHandler",
            "isAlive",
            "isDaemon",
            "isInterrupted",
        ],
    ),
    ("java.lang", "Throwable", OF_THROWABLE),
];

const OF_THROWABLE: &[&str] = &[
    "getCause",
    "getLocalizedMessage",
    "getMessage",
    "getStackTrace",
    "getSuppressed",
];

/// UnnecessaryGetter.
fn getter(cx: &Cx, n: Node, on: Option<Node>, name: &str, v: &mut Vec<Violation>) {
    let after = match (name.strip_prefix("get"), name.strip_prefix("is")) {
        (Some(after), _) => after,
        (_, Some(after))
            if name != "isEmpty" && cx.options.bool("UnnecessaryGetter", "checkIsMethods") =>
        {
            after
        }
        _ => return,
    };
    let Some(p) = property(after) else { return };
    let empty = n.kind() == "method_invocation"
        && n.child_by_field_name("closure").is_none()
        && arguments(n).is_empty();
    if !empty
        || name == "getClass"
        || on.is_some_and(|x| text(x, cx.src) == "super")
        || n.start_byte() < cx.shorter().mock_end.get()
        || cx.own_field(&p)
        || cx
            .options
            .names("UnnecessaryGetter", "ignoreMethodNames", name)
    {
        return;
    }
    let facts = cx.shorter();
    let known = on.filter(|x| x.kind() == "identifier").is_some_and(|x| {
        let of = text(x, cx.src);
        let t = facts.type_of(cx, of).filter(|_| cx.sees_declaration(of));
        t.is_some_and(|t| {
            WITH_PROPERTIES.iter().any(|(package, class, getters)| {
                getters.contains(&name) && cx.is_jdk(t, package, class)
            })
                // of an exception of the project the field would come first in its own class
                || (t.ends_with("Exception") || t.ends_with("Error"))
                    && OF_THROWABLE.contains(&name)
                    && !facts.other_parent(cx, t)
                    && !t.contains('|')
                    && !facts.is_static(cx)
        })
    });
    let called = cx.parent(n).is_some_and(|up| {
        matches!(up.kind(), "method_invocation" | "command_chain") && up.child(0) == Some(n)
    });
    let member = n.child_by_field_name("function").and_then(|f| {
        f.child_by_field_name("field")
            .or(f.child_by_field_name("property"))
    });
    let fix = member.filter(|_| known && !called);
    v.push(Violation {
        fix: fix.and_then(|m| {
            let range = m.start_byte()..n.end_byte();
            let with = p.clone();
            in_place(cx, n, Edit { range, with })
        }),
        ..at(
            n,
            "UnnecessaryGetter",
            format!(
                "{}() can be read as the property {}",
                quoted(name),
                quoted(&p)
            ),
        )
    });
}

/// UnnecessarySetter, on a call that is a statement.
fn setter(cx: &Cx, x: Node, on: Option<Node>, name: &str, v: &mut Vec<Violation>) {
    let Some(after) = name.strip_prefix("set") else {
        return;
    };
    let Some(p) = property(after) else { return };
    let in_capitals = after.chars().count() > 1 && after.chars().all(|c| !c.is_lowercase());
    let args = arguments(x);
    let [arg] = args[..] else { return };
    let own = match on {
        Some(o) => text(o, cx.src) == "this",
        None => true,
    };
    // without a receiver it may be the closure's delegate that has it, or the script
    let elsewhere =
        on.is_none() && (cx.class().is_none() || cx.frame().is_none_or(|f| f.kind() == "closure"));
    if in_capitals
        || matches!(arg.kind(), "named_argument" | "map_entry" | "closure")
        || text(arg, cx.src).starts_with('*')
        || on.is_some_and(|o| text(o, cx.src) == "super")
        || elsewhere
        || cx.own_field(&p)
        || (own && cx.has_static_method(name))
    {
        return;
    }
    v.push(at(
        x,
        "UnnecessarySetter",
        format!(
            "{}(...) can be written as {} = ...",
            quoted(name),
            quoted(&p)
        ),
    ));
}

/// Whether `t` may be the name of a constant rather than of a class.
fn in_capitals(t: &str) -> bool {
    t.len() > 1 && !t.contains(char::is_lowercase)
}

/// UnnecessaryDotClass.
fn dot_class(cx: &Cx, n: Node, v: &mut Vec<Violation>) {
    let src = cx.src;
    let part = |f| n.child_by_field_name(f);
    let (Some(x), Some(field)) = (part("object"), part("field")) else {
        return;
    };
    if text(field, src) != "class" {
        return;
    }
    let name = match x.kind() {
        "identifier" => text(x, src),
        "field_access" => x.child_by_field_name("field").map_or("", |f| text(f, src)),
        _ => return,
    };
    let known = cx.imported_as(name).is_some()
        || cx.shorter().classes(cx).contains(name)
        || matches!(name, "URL" | "URI" | "UUID");
    if !name.starts_with(char::is_uppercase)
        || (in_capitals(name) && !known)
        || (x.kind() == "identifier" && cx.sees_declaration(name))
    {
        return;
    }
    // `(Foo) x` is a cast, `Foo.name` a property of Foo, and `Foo <` starts a generic type
    let sure = x.byte_range().len() <= LONGEST_PATH
        && is_class(cx, x, name)
        && (is_whole(cx, n)
            || cx.parent(n).is_some_and(|p| {
                matches!(
                    p.kind(),
                    "binary_expression" | "expression_statement" | "command_chain"
                ) && !src[n.end_byte()..].trim_start().starts_with(['<', '['])
            }));
    let rest = x.end_byte()..n.end_byte();
    v.push(Violation {
        fix: (sure && !cx.has_comment(rest.clone()))
            .then(|| delete(rest))
            .and_then(|e| in_place(cx, n, e)),
        ..at(
            n,
            "UnnecessaryDotClass",
            format!("{} is the class without .class", quoted(name)),
        )
    });
}

/// What the names of packages start with.
const PACKAGE_STARTS: &[&str] = &[
    "com", "dev", "edu", "gov", "groovy", "groovyx", "io", "jakarta", "java", "javax", "net", "org",
];

/// Whether the path `x`, which ends in `name`, is a class as far as the file shows, not an enum
/// constant, field or property.
fn is_class(cx: &Cx, x: Node, name: &str) -> bool {
    let facts = cx.shorter();
    if !is_path(x) || facts.has_value(cx, name) {
        return false;
    }
    let Some(before) = x.child_by_field_name("object") else {
        return true;
    };
    let before: Vec<&str> = text(before, cx.src).split('.').map(str::trim).collect();
    // `java.util.Date`, though `config.app.Main` can be a property, or `Outer.Inner`
    (before.iter().all(|p| p.starts_with(char::is_lowercase))
        && (facts.packages(cx).contains(&before.join("."))
            || (before.len() > 1 && PACKAGE_STARTS.contains(&before[0])))
        && !facts.has_value(cx, before[0]))
        || [before[before.len() - 1], name]
            .iter()
            .all(|c| facts.classes(cx).contains(c))
}

/// The packages Groovy imports by default.
const DEFAULT_PACKAGES: &[&str] = &[
    "java.io",
    "java.lang",
    "java.net",
    "java.util",
    "groovy.lang",
    "groovy.util",
];

/// The longest package or path the rules look through, so that a chain of thousands of
/// names isn't read again at each of them.
const LONGEST_PATH: usize = 200;

/// UnnecessaryPackageReference for the class `name` of `package`.
fn package(cx: &Cx, n: Node, package: &str, name: Node, v: &mut Vec<Violation>) {
    let facts = cx.shorter();
    let class = text(name, cx.src);
    let package: String = package.split_whitespace().collect();
    if cx.is_gradle() || facts.classes(cx).contains(class) {
        return;
    }
    let imported = cx.imported_as(class);
    let this_one =
        imported.is_some_and(|full| full.rsplit_once('.').is_some_and(|(p, _)| p == package));
    let of_all = || {
        let star = |p: &str| facts.stars(cx).contains(&p);
        // another package imported whole may have a class of the name
        let others = facts
            .stars(cx)
            .iter()
            .any(|s| *s != package && !DEFAULT_PACKAGES.contains(s));
        let default = DEFAULT_PACKAGES.contains(&package.as_str())
            || (package == "java.math" && matches!(class, "BigDecimal" | "BigInteger"));
        (default || star(&package)) && !others
    };
    if !(this_one || (imported.is_none() && of_all())) {
        return;
    }
    // a class of the file's own package comes before one that Groovy imports
    let sure = this_one || (package == "java.lang" && JAVA_LANG.contains(&class));
    let before = n.start_byte()..name.start_byte();
    let variable = cx.sees_declaration(class);
    v.push(Violation {
        fix: (sure && !variable && !cx.has_comment(before.clone()))
            .then(|| delete(before))
            .and_then(|e| in_place(cx, n, e)),
        ..at(
            n,
            "UnnecessaryPackageReference",
            format!("{} needs no package here", quoted(class)),
        )
    });
}

/// Classes of `java.lang` that no project has another of.
const JAVA_LANG: &[&str] = &[
    "Boolean",
    "Class",
    "Double",
    "Exception",
    "Float",
    "IllegalArgumentException",
    "IllegalStateException",
    "Integer",
    "Long",
    "Math",
    "Number",
    "Object",
    "Runnable",
    "RuntimeException",
    "String",
    "StringBuffer",
    "StringBuilder",
    "System",
    "Thread",
    "Throwable",
];

fn package_in_type(cx: &Cx, n: Node, v: &mut Vec<Violation>) {
    let Some(name) = n
        .named_child_count()
        .checked_sub(1)
        .and_then(|i| n.named_child(u32::try_from(i).ok()?))
    else {
        return;
    };
    let before = cx.src[n.start_byte()..name.start_byte()].trim_end();
    if let Some(p) = before.strip_suffix('.')
        && p.len() <= LONGEST_PATH
    {
        package(cx, n, p, name, v);
    }
}

fn package_in_path(cx: &Cx, n: Node, v: &mut Vec<Violation>) {
    let part = |f| n.child_by_field_name(f);
    if let (Some(p), Some(name)) = (part("object"), part("field"))
        && p.byte_range().len() <= LONGEST_PATH
        && text(name, cx.src).starts_with(char::is_uppercase)
        && is_path(p)
    {
        let first = text(p, cx.src).split('.').next().unwrap_or("").trim();
        if !cx.sees_declaration(first) {
            package(cx, n, text(p, cx.src), name, v);
        }
    }
}

/// UnnecessarySafeNavigationOperator.
fn safe_navigation(cx: &Cx, n: Node, v: &mut Vec<Violation>) {
    let Some(x) = n.child_by_field_name("object") else {
        return;
    };
    let never_null = match x.kind() {
        "identifier" => matches!(text(x, cx.src), "this" | "super"),
        "string_literal" => !has_interpolation(x),
        "list_literal"
        | "map_literal"
        | "object_creation_expression"
        | "number_literal"
        | "boolean_literal"
        | "null_literal" => true,
        "this" | "super" => true,
        _ => false,
    };
    let mut c = n.walk();
    let Some(op) = n.children(&mut c).find(|k| k.kind() == "?.") else {
        return;
    };
    if never_null {
        // `1.x` would be read as a number
        let sure = !matches!(x.kind(), "number_literal" | "null_literal");
        v.push(Violation {
            fix: sure
                .then(|| Edit {
                    range: op.byte_range(),
                    with: ".".into(),
                })
                .and_then(|e| in_place(cx, n, e)),
            ..at(
                n,
                "UnnecessarySafeNavigationOperator",
                "What comes before ?. is always the same here, so a plain . does".into(),
            )
        });
    }
}

/// Whether the class `t` is surely one of the JDK: a common one of `java.lang`, or imported from
/// `java` or `javax`.
fn is_of_jdk(cx: &Cx, t: &str) -> bool {
    let full = cx.imported_as(t).unwrap_or(t);
    full.starts_with("java.")
        || full.starts_with("javax.")
        || JAVA_LANG.iter().any(|c| cx.is_jdk(t, "java.lang", c))
}

/// UnnecessaryCast.
fn cast(cx: &Cx, n: Node, v: &mut Vec<Violation>) {
    let part = |f| n.child_by_field_name(f);
    let (Some(t), Some(x)) = (part("type"), part("value")) else {
        return;
    };
    let written = text(t, cx.src);
    if written.len() > 200 {
        return;
    }
    let to = type_name(cx.src, t);
    let is_jdk = |package, name| cx.is_jdk(&to, package, name);
    let has = match x.kind() {
        "string_literal" if !has_interpolation(x) => is_jdk("java.lang", "String"),
        "number_literal" => match number_type(text(x, cx.src)) {
            Some("Integer") if to == "int" => true,
            Some("Long") if to == "long" => true,
            Some(made @ ("BigDecimal" | "BigInteger")) => is_jdk("java.math", made),
            Some(made) => is_jdk("java.lang", made),
            None => false,
        },
        "list_literal" => is_jdk("java.util", "List"),
        "map_literal" => is_jdk("java.util", "Map"),
        "object_creation_expression" => {
            x.child_by_field_name("body").is_none()
                && x.child_by_field_name("type")
                    .is_some_and(|made| type_name(cx.src, made) == to)
        }
        _ => false,
    };
    if !has {
        return;
    }
    let before = n.kind() == "parenthesized_type_cast";
    let gone = if before {
        n.start_byte()..x.start_byte()
    } else {
        x.end_byte()..n.end_byte()
    };
    // `return(int) 1`
    let joins = before
        && cx.src[..n.start_byte()]
            .ends_with(|c: char| c.is_alphanumeric() || c == '_' || c == '$');
    // compiled statically, `[1]` is a List<Integer> and `1` an int, and a method is picked by that
    let made = x
        .child_by_field_name("type")
        .filter(|_| x.kind() == "object_creation_expression");
    let same_type = !cx.shorter().is_static(cx)
        || matches!(to.as_str(), "int" | "long" | "String")
        || made.is_some_and(|made| made.kind() != "generic_type");
    // `f([1] as List)` can call another `f` than `f([1])`, whose argument is an ArrayList, and
    // `new Foo() as Foo` calls an `asType` of Foo
    let same_call = match x.kind() {
        "list_literal" | "map_literal" => !cx
            .parent(n)
            .is_some_and(|p| matches!(p.kind(), "argument_list" | "binary_expression")),
        _ => made.is_none() || before || is_of_jdk(cx, &to),
    };
    let sure = same_type
        && same_call
        && t.kind() != "generic_type"
        && !(before && is_receiver(cx, n))
        && (is_whole(cx, n)
            || cx
                .parent(n)
                .is_some_and(|p| p.kind() == "binary_expression"))
        && !cx.has_comment(gone.clone());
    v.push(Violation {
        fix: sure
            .then(|| Edit {
                range: gone,
                with: if joins { " ".into() } else { String::new() },
            })
            .and_then(|e| in_place(cx, n, e)),
        ..at(
            n,
            "UnnecessaryCast",
            format!("The value is of the type {} already", quoted(&to)),
        )
    });
}

/// UnnecessaryCallForLastElement: what is read from `x` at the index `i`.
fn last_element(cx: &Cx, n: Node, x: Node, i: Node, v: &mut Vec<Violation>) {
    let src = cx.src;
    let part = |f| i.child_by_field_name(f);
    let (Some(l), Some(r)) = (part("left"), part("right")) else {
        return;
    };
    if i.kind() != "binary_expression"
        || operator(i) != "-"
        || text(r, src) != "1"
        || x.byte_range().len() > LONGEST_PATH
        || !is_path(x)
    {
        return;
    }
    let of_x = |o: Option<Node>| o.is_some_and(|o| text(o, src) == text(x, src));
    let by_size = called(src, l).is_some_and(|(on, name)| {
        name == "size" && l.child_by_field_name("closure").is_none() && of_x(on)
    }) && arguments(l).is_empty();
    let by_length = l.kind() == "field_access"
        && l.child_by_field_name("field")
            .is_some_and(|f| text(f, src) == "length")
        && of_x(l.child_by_field_name("object"));
    if !by_size && !by_length {
        return;
    }
    let is_list = || {
        let name = text(x, src);
        let t = cx.shorter().type_of(cx, name);
        // `xs` is read once then, not twice
        cx.is_local(x, name)
            && t.is_some_and(|t| {
                ["List", "ArrayList", "LinkedList"]
                    .iter()
                    .any(|c| cx.is_jdk(t, "java.util", c))
            })
    };
    let sure = by_size
        && n.kind() == "subscript_expression"
        && x.kind() == "identifier"
        && is_list()
        && !cx.has_comment(i.byte_range());
    v.push(Violation {
        fix: sure.then(|| Edit {
            range: i.byte_range(),
            with: "-1".into(),
        }),
        ..at(
            n,
            "UnnecessaryCallForLastElement",
            "The last element is at [-1], or last()".into(),
        )
    });
}

/// UnnecessaryCollectCall.
fn collect(cx: &Cx, n: Node, v: &mut Vec<Violation>) {
    let src = cx.src;
    let args = arguments(n);
    let [closure] = args[..] else { return };
    if closure.kind() != "closure" {
        return;
    }
    let name = match closure_parameters(src, closure)[..] {
        [] => "it",
        [p] => p,
        _ => return,
    };
    let all: Vec<Node> = block_statements(closure)
        .into_iter()
        .filter(|s| s.kind() != "closure_parameters")
        .collect();
    let [s] = all[..] else { return };
    let x = matches!(s.kind(), "expression_statement" | "return_statement")
        .then(|| s.named_child(0))
        .flatten();
    let Some(x) = x else { return };
    let (on, rest) = match x.kind() {
        "field_access" => (x.child_by_field_name("object"), None),
        "method_invocation" => match called(src, x) {
            Some((on, _)) => (on, Some(arguments(x))),
            None => return,
        },
        _ => return,
    };
    if on.is_none_or(|o| o.kind() != "identifier" || text(o, src) != name) {
        return;
    }
    // the most nodes to look through for another use, so that nested calls stay cheap
    let mut left = 200;
    let mut used = false;
    for a in rest.into_iter().flatten() {
        crate::preorder(a, |k| {
            left -= 1;
            used |= left == 0 || (k.kind() == "identifier" && text(k, src) == name);
            !used
        });
        if used {
            return;
        }
    }
    v.push(at(
        n,
        "UnnecessaryCollectCall",
        "This can be written with the spread operator, *.".into(),
    ));
}

const TO_STRING: &str = "Groovy makes a string of the value here without toString()";

/// Whether `x` is a call `y.toString()`.
fn is_to_string(cx: &Cx, x: Node) -> bool {
    x.kind() == "method_invocation"
        && called(cx.src, x).is_some_and(|(on, name)| on.is_some() && name == "toString")
        && arguments(x).is_empty()
}

/// The fix that leaves `on` of the call `n`, `on.toString()`.
fn without_call(cx: &Cx, on: Node, n: Node) -> Option<Edit> {
    let call = on.end_byte()..n.end_byte();
    if cx.has_comment(call.clone()) {
        return None;
    }
    in_place(cx, n, delete(call))
}

/// UnnecessaryToString on the value of a String variable or field.
fn string_from_call(cx: &Cx, n: Node, v: &mut Vec<Violation>) {
    let Some(t) = n
        .child_by_field_name("type")
        .filter(|t| t.byte_range().len() <= 20)
    else {
        return;
    };
    if !cx.is_jdk(&type_name(cx.src, t), "java.lang", "String")
        || !cx.options.bool("UnnecessaryToString", "checkAssignments")
    {
        return;
    }
    let mut c = n.walk();
    let mut values: Vec<Node> = n.children_by_field_name("value", &mut c).collect();
    values.extend(
        n.named_children(&mut c)
            .filter(|d| d.kind() == "variable_declarator")
            .filter_map(|d| d.child_by_field_name("value")),
    );
    for x in values.into_iter().filter(|x| is_to_string(cx, *x)) {
        // `'a'.toString()` is reported as a call
        let Some(on) = called(cx.src, x).and_then(|(on, _)| on) else {
            continue;
        };
        let string = on.kind() == "string_literal";
        if string && !has_interpolation(on) {
            continue;
        }
        v.push(Violation {
            // a string is never null, as another value may be: `null.toString()` is "null"
            fix: string.then(|| without_call(cx, on, x)).flatten(),
            ..at(x, "UnnecessaryToString", TO_STRING.into())
        });
    }
}

/// UnnecessaryToString in `'a' + x.toString()`.
fn added_to_string(cx: &Cx, n: Node, v: &mut Vec<Violation>) {
    let part = |f| n.child_by_field_name(f);
    if operator(n) == "+"
        && part("left").is_some_and(|l| l.kind() == "string_literal" && !has_interpolation(l))
        && let Some(r) = part("right").filter(|r| is_to_string(cx, *r))
    {
        v.push(at(r, "UnnecessaryToString", TO_STRING.into()));
    }
}

/// UnnecessaryObjectReferences, on the statements of a block.
fn references(cx: &Cx, block: Node, v: &mut Vec<Violation>) {
    let most = cx
        .options
        .int("UnnecessaryObjectReferences", "maxReferencesAllowed");
    let mut last = "";
    let mut count = 0;
    let mut c = block.walk();
    for mut s in block.named_children(&mut c).filter(|s| !is_comment(*s)) {
        // Spock's `when: a.b()`; a `with` can't go past the label, so the count starts there
        while let Some(x) = s
            .child_by_field_name("statement")
            .filter(|_| s.kind() == "labeled_statement")
        {
            (s, last, count) = (x, "", 0);
        }
        let of = match s.kind() {
            "expression_statement" => s.named_child(0),
            "command_chain" => Some(s),
            _ => None,
        };
        let of = of
            .and_then(|x| match x.kind() {
                "method_invocation" | "command_chain" => called(cx.src, x)?.0,
                "assignment_expression" => {
                    let l = x.child_by_field_name("left")?;
                    l.child_by_field_name("object")
                        .filter(|_| l.kind() == "field_access")
                }
                _ => None,
            })
            .filter(|o| o.kind() == "identifier")
            .map_or("", |o| text(o, cx.src));
        // a class has no `with` that shortens calls of its static methods
        if of.is_empty() || matches!(of, "this" | "super") || of.starts_with(char::is_uppercase) {
            (last, count) = ("", 0);
        } else if of != last {
            (last, count) = (of, 1);
        } else {
            count += 1;
            if count > most {
                v.push(at(
                    s,
                    "UnnecessaryObjectReferences",
                    format!(
                        "Many statements in a row use {}; a with block names it once",
                        quoted(of)
                    ),
                ));
            }
        }
    }
}

/// UnnecessaryParenthesesForMethodCallWithClosure.
fn empty_parentheses(cx: &Cx, n: Node, on: Option<Node>, name: &str, v: &mut Vec<Violation>) {
    let part = |f| n.child_by_field_name(f);
    let (Some(f), Some(args), Some(closure)) =
        (part("function"), part("arguments"), part("closure"))
    else {
        return;
    };
    let between = f.end_byte()..closure.start_byte();
    let blank: String = cx.src[between.clone()]
        .chars()
        .filter(|c| !c.is_whitespace())
        .take(3)
        .collect();
    if args.named_child_count() > 0 || blank != "()" {
        return;
    }
    // `Foo { }`, `this { }` and the half of a command are read in other ways
    let sure = !name.starts_with(char::is_uppercase)
        && !matches!(name, "this" | "super")
        && !(on.is_none() && cx.parent(n).is_some_and(|p| p.kind() == "command_chain"));
    v.push(Violation {
        fix: sure
            .then(|| Edit {
                range: between,
                with: " ".into(),
            })
            .and_then(|e| {
                // `f { }` is a command to the grammar, and `f() { }` is not
                if on.is_some() {
                    Some(e)
                } else {
                    in_place(cx, n, e)
                }
            }),
        ..at(
            args,
            "UnnecessaryParenthesesForMethodCallWithClosure",
            "The closure needs no empty parentheses before it".into(),
        )
    });
}

/// UnnecessaryFail.
fn fail(cx: &Cx, n: Node, v: &mut Vec<Violation>) {
    let in_test = cx.classes().any(|c| {
        let name = name_of(cx.src, c);
        ["Test", "Tests", "TestCase", "Spec"]
            .iter()
            .any(|e| name.ends_with(e))
    });
    let Some(body) = n.child_by_field_name("body").filter(|_| in_test) else {
        return;
    };
    for s in block_statements(body) {
        let Some(x) = s
            .named_child(0)
            .filter(|_| s.kind() == "expression_statement")
        else {
            continue;
        };
        if let Some((on, "fail")) = called(cx.src, x)
            && on.is_none_or(|o| matches!(text(o, cx.src), "this" | "Assert"))
            && arguments(x).is_empty()
        {
            v.push(at(
                x,
                "UnnecessaryFail",
                "This hides the exception; let it go up, and the test fails with it".into(),
            ));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{number, number_type, property};
    use crate::config::Config;
    use crate::lint::themes::tests::{lines, lines_in, walk};
    use crate::lint::unnecessary::tests::{fixed, fixes, reports_only, silent};
    use std::path::Path;

    #[test]
    fn numbers() {
        for (t, class) in [
            ("1", Some("Integer")),
            ("2147483648", Some("Long")),
            ("9223372036854775808", Some("BigInteger")),
            ("1_000", Some("Integer")),
            ("1L", Some("Long")),
            ("1i", Some("Integer")),
            ("1G", Some("BigInteger")),
            ("1.5G", Some("BigDecimal")),
            ("0x1F", None),
            ("0xFG", Some("BigInteger")),
            ("010", None),
            ("1.5", Some("BigDecimal")),
            ("1e3", Some("BigDecimal")),
            ("1.5d", Some("Double")),
            ("1f", Some("Float")),
        ] {
            assert_eq!(number_type(t), class, "{t}");
        }
        for (class, t, literal) in [
            ("Integer", "42", Some("42")),
            ("Integer", "-42", Some("-42")),
            ("Integer", "042", None),
            ("Integer", "2147483648", None),
            ("Integer", "+4", None),
            ("Integer", " 4", None),
            ("Integer", "1.0", None),
            ("Long", "42", Some("42L")),
            ("BigInteger", "42", Some("42G")),
            ("BigDecimal", "1.50", Some("1.50")),
            ("BigDecimal", "1e3", None),
            ("BigDecimal", "1.", None),
            ("Double", "1", Some("1d")),
            ("Double", "NaN", None),
            ("Float", "1.5", Some("1.5f")),
        ] {
            assert_eq!(number(class, t).as_deref(), literal, "{class} {t}");
        }
        assert_eq!(property("Name").as_deref(), Some("name"));
        assert_eq!(property("URL").as_deref(), Some("URL"));
        assert_eq!(property("X").as_deref(), Some("x"));
        assert_eq!(property("ting"), None);
        assert_eq!(property(""), None);
    }

    #[test]
    fn instantiation() {
        for (rule, before, after) in [
            ("UnnecessaryIntegerInstantiation", "new Integer('5')", "5"),
            (
                "UnnecessaryIntegerInstantiation",
                "new java.lang.Integer(5)",
                "5",
            ),
            ("UnnecessaryIntegerInstantiation", "new Integer(-5)", "-5"),
            ("UnnecessaryLongInstantiation", "new Long(\"5\")", "5L"),
            ("UnnecessaryLongInstantiation", "new Long(5L)", "5L"),
            ("UnnecessaryFloatInstantiation", "new Float('1.5')", "1.5f"),
            ("UnnecessaryDoubleInstantiation", "new Double(1.5d)", "1.5d"),
            (
                "UnnecessaryBigIntegerInstantiation",
                "new BigInteger('5')",
                "5G",
            ),
            (
                "UnnecessaryBigDecimalInstantiation",
                "new BigDecimal('1.50')",
                "1.50",
            ),
            (
                "UnnecessaryBooleanInstantiation",
                "new Boolean('true')",
                "true",
            ),
            (
                "UnnecessaryBooleanInstantiation",
                "Boolean.valueOf(false)",
                "false",
            ),
            ("UnnecessaryStringInstantiation", "new String('a')", "'a'"),
            (
                "UnnecessaryStringInstantiation",
                "new String()",
                "new String()",
            ),
        ] {
            fixes(
                rule,
                &[(&format!("x = {before}\n"), &format!("x = {after}\n"))],
            );
            fixes(
                rule,
                &[(&format!("f({before}, 1)\n"), &format!("f({after}, 1)\n"))],
            );
            if before != after {
                if rule != "UnnecessaryStringInstantiation" {
                    // `remove(5)` takes the index when it is compiled statically
                    let src =
                        format!("@CompileStatic class A {{ def f(x) {{ x.remove({before}) }} }}\n");
                    reports_only(rule, &[&src]);
                }
                reports_only(rule, &[&format!("assert !x.is({before})\n")]);
            }
        }
        for (rule, src) in [
            // the constructor takes the double as it is: 0.1000000000000000055...
            (
                "UnnecessaryBigDecimalInstantiation",
                "x = new BigDecimal(0.1d)\n",
            ),
            (
                "UnnecessaryIntegerInstantiation",
                "x = new Integer('abc')\n",
            ),
            (
                "UnnecessaryIntegerInstantiation",
                "x = new Integer('5').toString()\n",
            ),
            (
                "UnnecessaryIntegerInstantiation",
                "x = y - new Integer('-5')\n",
            ),
            ("UnnecessaryBooleanInstantiation", "x = new Boolean(y)\n"),
            (
                "UnnecessaryBooleanInstantiation",
                "x = new Boolean('yes')\n",
            ),
        ] {
            reports_only(rule, &[src]);
        }
        for (rule, src) in [
            (
                "UnnecessaryBigDecimalInstantiation",
                "x = new BigDecimal('1')\n",
            ),
            (
                "UnnecessaryBigDecimalInstantiation",
                "x = new BigDecimal(1)\n",
            ),
            (
                "UnnecessaryBigIntegerInstantiation",
                "x = new BigInteger('f', 16)\n",
            ),
            ("UnnecessaryIntegerInstantiation", "x = new Integer(y)\n"),
            (
                "UnnecessaryIntegerInstantiation",
                "import a.Integer\nx = new Integer(1)\n",
            ),
            (
                "UnnecessaryIntegerInstantiation",
                "x = new Integer(\"$y\")\n",
            ),
            ("UnnecessaryLongInstantiation", "x = new Long(5)\n"),
            (
                "UnnecessaryBooleanInstantiation",
                "x = Boolean.valueOf(y)\n",
            ),
            ("UnnecessaryStringInstantiation", "x = new String(y)\n"),
            ("UnnecessaryStringInstantiation", "x = new String(\"$y\")\n"),
            (
                "UnnecessaryStringInstantiation",
                "x = new String('a', 'UTF-8')\n",
            ),
        ] {
            silent(rule, &[src]);
        }
    }

    #[test]
    fn last_element() {
        let rule = "UnnecessaryCallForLastElement";
        fixes(
            rule,
            &[(
                "def f(List<String> a) {\n  g(a[a.size() - 1])\n  a[a.size() - 1] = 2\n}\n",
                "def f(List<String> a) {\n  g(a[-1])\n  a[-1] = 2\n}\n",
            )],
        );
        reports_only(
            rule,
            &[
                // it may be a Map, whose key -1 this would be
                "def f(a) { a[a.size() - 1] }\n",
                "def f(List a) { a.get(a.size() - 1) }\n",
                "def f(String[] a) { a[a.length - 1] }\n",
                "def f(List a) { b[b.size() - 1] }\n",
                "class A { List a }\nclass B { def f() { a[a.size() - 1] } }\n",
                "def f(List a) { }\ndef g(Map a) { a[a.size() - 1] }\n",
            ],
        );
        silent(
            rule,
            &[
                "def f(List a) { a[b.size() - 1] }\n",
                "def f(List a) { a[a.size() - 2] }\n",
                "def f(List a) { a[a.size() + 1] }\n",
                "def f(List a) { a[a.size()] }\n",
                "def f(List a) { a().b[a().b.size() - 1] }\n",
            ],
        );
    }

    #[test]
    fn small_calls() {
        reports_only("UnnecessaryCallToSubstring", &["x = a.substring(0)\n"]);
        silent(
            "UnnecessaryCallToSubstring",
            &[
                "x = a.substring(1)\n",
                "x = a.substring(0, 1)\n",
                "x = substring(0)\n",
            ],
        );
        reports_only(
            "UnnecessaryInstantiationToGetClass",
            &["x = new A(1).getClass()\n"],
        );
        silent(
            "UnnecessaryInstantiationToGetClass",
            &["x = new A() { }.getClass()\n", "x = a.getClass()\n"],
        );
        reports_only(
            "UnnecessaryCollectCall",
            &[
                "x = xs.collect { it.b }\n",
                "x = xs.collect { a -> a.b(1, c) }\n",
                "x = xs.collect({ return it.b() })\n",
            ],
        );
        silent(
            "UnnecessaryCollectCall",
            &[
                "x = xs.collect { it.b.c }\n",
                "x = xs.collect { it.b(it) }\n",
                "x = xs.collect { a, b -> a.c }\n",
                "x = xs.collect { b.c }\n",
                "x = xs.collect { it }\n",
                "x = xs.collect { f(); it.b }\n",
                "x = xs.collect([]) { it.b }\n",
                "x = collect { it.b }\n",
                "x = xs.each { it.b }\n",
            ],
        );
        let test = |c: &str| {
            format!("class {c} {{ def f() {{ try {{ a() }} catch (E e) {{ fail() }} }} }}\n")
        };
        assert_eq!(lines(&test("ATest"), "UnnecessaryFail"), [1]);
        assert_eq!(lines(&test("A"), "UnnecessaryFail"), []);
        silent(
            "UnnecessaryFail",
            &[
                "class ATest { def f() { try { a() } catch (E e) { fail('no') } } }\n",
                "class ATest { def f() { try { a(); fail() } catch (E e) { } } }\n",
                "class ATest { def f() { try { a() } catch (E e) { b.fail() } } }\n",
            ],
        );
    }

    #[test]
    fn cast() {
        let rule = "UnnecessaryCast";
        fixes(
            rule,
            &[
                ("x = (int) 5\n", "x = 5\n"),
                ("x = 5L as long\n", "x = 5L\n"),
                ("x = (String) 'a'\n", "x = 'a'\n"),
                ("x = [[] as List, [:] as Map]\n", "x = [[], [:]]\n"),
                (
                    "def f() { return(String)'a' }\n",
                    "def f() { return 'a' }\n",
                ),
                ("x = (A) new A(1)\n", "x = new A(1)\n"),
                ("x = 1 + (int) 2\n", "x = 1 + 2\n"),
                ("def f(x = (int) 2) { }\n", "def f(x = 2) { }\n"),
            ],
        );
        reports_only(
            rule,
            &[
                "x = (List<String>) []\n",
                "x = ((List) []).b\n",
                "x = (List) /* why */ []\n",
            ],
        );
        silent(
            rule,
            &[
                "x = (long) 5\n",
                "x = 5 as BigDecimal\n",
                "x = [] as Set\n",
                "x = [] as String[]\n",
                "x = (String) \"a$b\"\n",
                "x = (String) a\n",
                "x = [a: 1] as A\n",
                "x = (B) new A()\n",
                "x = (A) new A() { }\n",
                "x = 'a' as char\n",
            ],
        );
    }

    #[test]
    fn dot_class() {
        let rule = "UnnecessaryDotClass";
        fixes(
            rule,
            &[
                (
                    "f(A.class, b: org.b.C.class)\nx = [A.class]\n@F(A.class) class B { }\n",
                    "f(A, b: org.b.C)\nx = [A]\n@F(A) class B { }\n",
                ),
                ("assert x == A.class\n", "assert x == A\n"),
                ("import a.DAO\nf(DAO.class)\n", "import a.DAO\nf(DAO)\n"),
                ("f(URL.class)\n", "f(URL)\n"),
            ],
        );
        reports_only(
            rule,
            &[
                // a property of A, not of its class
                "x = A.class.name\n",
                "x = A.class.getName()\n",
                "x = (A.class) + 1\n",
                "x = A.class[0]\n",
                "f(A /* b */.class)\n",
            ],
        );
        silent(
            rule,
            &[
                "x = a.class\n",
                "x = FOO.class\n",
                "x = A.FOO.class\n",
                "x = A.b.class\n",
                "def f(A) { A.class }\n",
                "x = A.classes\n",
                "x = int.class\n",
            ],
        );
    }

    #[test]
    fn getters() {
        let rule = "UnnecessaryGetter";
        fixes(
            rule,
            &[
                (
                    "def f(File a, URL b) {\n  g(a.getName(), b.getHost().size(), a.isDirectory(), a?.getPath())\n}\n",
                    "def f(File a, URL b) {\n  g(a.name, b.host.size(), a.directory, a?.path)\n}\n",
                ),
                (
                    "try { a() } catch (IOException e) { b(e.getMessage()) }\n",
                    "try { a() } catch (IOException e) { b(e.message) }\n",
                ),
                (
                    "class A { File a; def f() { a.getName() } }\n",
                    "class A { File a; def f() { a.name } }\n",
                ),
            ],
        );
        reports_only(
            rule,
            &[
                "x = a.getB()\n",
                "x = a.getURL()\n",
                "x = a.isB()\n",
                "x = getB()\n",
                "def f(Map a) { a.getB() }\n",
                // called, the property would be a closure
                "def f(File a) { a.getB()(1) }\n",
                "class A { File a }\nclass B { def f() { a.getName() } }\n",
                "import b.File\ndef f(File a) { a.getName() }\n",
                "def f(File a) { }\ndef g(a) { a.getName() }\n",
                "@CompileStatic class A { def f(AException e) { e.getB() } }\n",
                "try { a } catch (A | BException e) { e.getB() }\n",
            ],
        );
        silent(
            rule,
            &[
                "x = a.getB(1)\n",
                "x = a.getB { }\n",
                "x = a.getClass()\n",
                "x = a.get()\n",
                "x = a.is()\n",
                "x = a.isEmpty()\n",
                "x = a.getting()\n",
                "x = a.issue()\n",
                "class A { def b; def f() { x.getB() } }\n",
                "class A { def f() { super.getB() } }\n",
                "x = Mock(A) { getB() >> 1 }\n",
            ],
        );
        let with = |options: &str, src: &str| {
            let cfg = Config::parse(&format!("[lint]\n{rule} = {{ {options} }}\n")).unwrap();
            let cx = crate::lint::Context::new(|_| None).for_config(&cfg);
            let vs = crate::lint::lint_with(Path::new("A.groovy"), src, &cx).unwrap();
            vs.iter().filter(|v| v.rule == rule).count()
        };
        assert_eq!(
            with("checkIsMethods = false", "x = a.isB() + a.getB()\n"),
            1
        );
        assert_eq!(
            with("ignoreMethodNames = 'getB,x*'", "x = a.getB() + a.getC()\n"),
            1
        );
    }

    #[test]
    fn setters() {
        let rule = "UnnecessarySetter";
        reports_only(
            rule,
            &[
                "a.setB(1)\n",
                "xs.each { it.setB(1) }\n",
                "class A { def f() { setB(1) } }\n",
                "a.setB 1\n",
                "a.setB b\n",
                "class A { def f() { setB b.c } }\n",
            ],
        );
        silent(
            rule,
            &[
                "a.setB(1, 2)\n",
                "a.setB()\n",
                "a.setURL(1)\n",
                "a.setup(1)\n",
                "x = a.setB(1)\n",
                "a.setB(1).setC(2).d()\n",
                "a.setB(c: 1)\n",
                "a.setB { }\n",
                "a.setB(*x)\n",
                "setB(1)\n",
                "class A { def f() { a { setB(1) } } }\n",
                "class A { def b; def f() { setB(1) } }\n",
                "class A { def f() { super.setB(1) } }\n",
                "class A { static setB(x) { }\n def f() { setB(1) } }\n",
            ],
        );
    }

    #[test]
    fn references() {
        let rule = "UnnecessaryObjectReferences";
        let run = |one: &str, n: usize| format!("def f() {{\n{}}}\n", format!("{one}\n").repeat(n));
        assert_eq!(lines(&run("a.b()", 5), rule), []);
        assert_eq!(lines(&run("a.b()", 7), rule), [7, 8]);
        assert_eq!(lines(&run("a.b = 1", 6), rule), [7]);
        assert_eq!(lines(&"a.b 1\n".repeat(6), rule), [6]);
        for other in [
            "A.b()",
            "this.b()",
            "b()",
            "a.b.c()",
            "x = a.b()",
            "if (a) { a.b() }",
        ] {
            assert_eq!(lines(&run(other, 8), rule), [], "{other}");
        }
        assert_eq!(lines(&run("a.b()\nc.b()", 8), rule), []);
        assert_eq!(lines(&run("a.b()\n// why", 6), rule), [12]);
        // the statement after a label counts, and those before it don't
        let labels = format!("{0}when:\n{0}then: {0}", "a.b()\n".repeat(6));
        assert_eq!(lines(&labels, rule), [6, 13, 19]);
        assert_eq!(lines(&"when: a.b()\n".repeat(8), rule), []);
        let cfg = Config::parse(&format!(
            "[lint]\n{rule} = {{ maxReferencesAllowed = 2 }}\n"
        ))
        .unwrap();
        let cx = crate::lint::Context::new(|_| None).for_config(&cfg);
        let vs = crate::lint::lint_with(Path::new("A.groovy"), &run("a.b()", 4), &cx).unwrap();
        assert_eq!(vs.iter().filter(|v| v.rule == rule).count(), 2);
    }

    #[test]
    fn packages() {
        let rule = "UnnecessaryPackageReference";
        fixes(
            rule,
            &[
                (
                    "java.lang.String a = java.lang.Math.max(1, 2)\n",
                    "String a = Math.max(1, 2)\n",
                ),
                (
                    "import a.b.C\nclass D extends a.b.C { a.b.C e = new a.b.C() }\n",
                    "import a.b.C\nclass D extends C { C e = new C() }\n",
                ),
            ],
        );
        reports_only(
            rule,
            &[
                // the file's package may have a class List
                "java.util.List a = []\n",
                "def f(java.io.File a) { }\n",
                "x = java.util.Collections.emptyList()\n",
                "x = new java.math.BigDecimal(1)\n",
                "import a.b.*\nx = new a.b.C()\n",
            ],
        );
        silent(
            rule,
            &[
                "java.sql.Date a = b\n",
                "java.util.concurrent.TimeUnit a = b\n",
                "java.util.Map.Entry a = b\n",
                "import java.sql.Date\njava.util.Date a = b\n",
                "import java.awt.*\njava.util.List a = b\n",
                "class Date { java.util.Date a }\n",
                "import java.util.concurrent.TimeUnit\nx = 1\n",
                "x = a.b.C\n",
                "def java = 1\nx = java.util.Date\n",
            ],
        );
        assert_eq!(
            lines_in("build.gradle", "x = new java.util.Date()\n", rule),
            []
        );
    }

    #[test]
    fn closures_and_null() {
        let rule = "UnnecessaryParenthesesForMethodCallWithClosure";
        fixes(
            rule,
            &[
                (
                    "a.b() { c }\nd() {\n  e ( ) { f }\n}\n",
                    "a.b { c }\nd {\n  e { f }\n}\n",
                ),
                ("x = a.b(){ c }.d() { e }\n", "x = a.b { c }.d { e }\n"),
            ],
        );
        reports_only(rule, &["A() { c }\n"]);
        silent(
            rule,
            &[
                "a.b(1) { c }\n",
                "a.b(/* why */) { c }\n",
                "a.b { c }\n",
                "a.b({ c })\n",
                "x = new A() { }\n",
                "def f() { c }\n",
            ],
        );
        let rule = "UnnecessarySafeNavigationOperator";
        fixes(
            rule,
            &[(
                "x = [new A()?.b, 'a'?.b(), [1]?.c, [a: 1]?.d]\nclass B { def f() { this?.g } }\n",
                "x = [new A().b, 'a'.b(), [1].c, [a: 1].d]\nclass B { def f() { this.g } }\n",
            )],
        );
        reports_only(rule, &["x = 1?.b\n", "x = null?.b\n"]);
        silent(
            rule,
            &[
                "x = a?.b\n",
                "x = a()?.b\n",
                "x = \"$a\"?.b\n",
                "x = new A().b\n",
            ],
        );
    }

    #[test]
    fn to_string() {
        let rule = "UnnecessaryToString";
        fixes(
            rule,
            &[
                ("x = 'a'.toString().b\n", "x = 'a'.b\n"),
                ("String a = \"$b\".toString()\n", "String a = \"$b\"\n"),
                (
                    "class A { private String a = \"x${b.c()}\".toString(), d }\n",
                    "class A { private String a = \"x${b.c()}\", d }\n",
                ),
            ],
        );
        reports_only(
            rule,
            &[
                "String a = b.toString()\n",
                "class A { String a = b.toString() }\n",
                "x = 'a' + b.toString()\n",
                "x = \"a${b.toString()}\"\n",
                "String a = \"$b\"/* why */.toString()\n",
            ],
        );
        silent(
            rule,
            &[
                "def a = b.toString()\n",
                "x = \"$a\".toString()\n",
                "x = a + b.toString()\n",
                "x = \"a$c\" + b.toString()\n",
                "String a = b.toString(1)\n",
                "String a = toString()\n",
                "String a = b.toString().c()\n",
            ],
        );
        let cfg = Config::parse(&format!(
            "[lint]\n{rule} = {{ checkAssignments = false }}\n"
        ))
        .unwrap();
        let cx = crate::lint::Context::new(|_| None).for_config(&cfg);
        let src = "String a = b.toString()\nx = 'a' + b.toString()\n";
        let vs = crate::lint::lint_with(Path::new("A.groovy"), src, &cx).unwrap();
        let at: Vec<usize> = vs
            .iter()
            .filter(|v| v.rule == rule)
            .map(|v| v.line)
            .collect();
        assert_eq!(at, [2]);
    }

    #[test]
    fn fixes_meet() {
        // one inside the other
        assert_eq!(
            fixed(
                "a.b() { c.d() { new E()?.f } }\n",
                "UnnecessaryParenthesesForMethodCallWithClosure"
            )
            .0,
            "a.b { c.d { new E()?.f } }\n"
        );
    }

    #[test]
    fn these_rules_are_linear() {
        for (what, open, close) in [
            ("closures", "a.collect() { it.b(c.toString(), ", ") }"),
            ("calls", "a.getB(new Integer('1'), ", ")"),
            ("subscripts", "a[a.size() - 1 + ", "]"),
            ("casts", "(List) [", "]"),
        ] {
            let run = |n: usize| {
                std::hint::black_box(walk(&format!(
                    "x = {}1{}\n",
                    open.repeat(n),
                    close.repeat(n)
                )));
            };
            crate::scaling::assert_scales_up_to(what, run, 25, 400, 4, 8);
        }
        for (what, one) in [
            ("a chain of getters", ".getB()?.c() { }"),
            ("a path", ".b.C.class"),
        ] {
            let run = |n: usize| {
                std::hint::black_box(walk(&format!("x = a{}\n", one.repeat(n))));
            };
            crate::scaling::assert_scales_up_to(what, run, 50, 800, 4, 8);
        }
        for (what, one) in [
            ("statements", "a.setB(new java.util.Date()); f.getName(); "),
            (
                "declarations",
                "File f = new File('a'); f.getName(); String s = f.toString(); ",
            ),
            ("lines", "x = a.B.class\ny = a[a.size() - 1]\n"),
        ] {
            let run = |n: usize| {
                std::hint::black_box(walk(&format!("def f() {{\n{}\n}}\n", one.repeat(n))));
            };
            crate::scaling::assert_scales_up_to(what, run, 250, 8_000, 4, 8);
        }
        // the file's own exception, whose parent is asked for at each getter
        let run = |n: usize| {
            let calls = "  e.getMessage()\n".repeat(n);
            let src = format!(
                "class ParseError extends IOException {{ }}\ndef f(ParseError e) {{\n{calls}}}\n"
            );
            std::hint::black_box(walk(&src));
        };
        crate::scaling::assert_scales_up_to("own exceptions", run, 250, 8_000, 4, 8);
    }

    // each of these gave another value, or did not compile, on one of Groovy 2.4, 3, 4 and 5

    #[test]
    fn only_getters_of_the_jdk_are_fixed() {
        reports_only(
            "UnnecessaryGetter",
            &[
                // `Boolean isRetryable()`, `def isRetryable()` and `void getThings()` are no
                // properties, and beside `String getFatal()` `e.fatal` isn't `isFatal()`
                "def f(OddException e) { e.isRetryable() }\n",
                "def f(OddError e) { e.getThings() }\n",
                "def f(OddException e) { e.isFatal() }\n",
                "def f(Thread t) { t.isOdd() }\n",
                "def f(Throwable t) { t.getCode() }\n",
                "class File { }\ndef f(File x) { x.getName() }\n",
            ],
        );
        fixes(
            "UnnecessaryGetter",
            &[
                (
                    "def f(OddException e) { e.getMessage() + e.getCause() }\n",
                    "def f(OddException e) { e.message + e.cause }\n",
                ),
                (
                    "def f(Thread t) { t.isAlive() }\n",
                    "def f(Thread t) { t.alive }\n",
                ),
            ],
        );
    }

    #[test]
    fn a_constant_is_no_class() {
        reports_only(
            "UnnecessaryDotClass",
            &[
                "enum Color { Red }\ng(Color.Red.class)\n",
                "enum Color { Red\n  static f() { [Red.class] } }\n",
                "class Outer { static final Default = 'text' }\ndef x = [Outer.Default.class]\n",
                "def x = [A.W.class]\n",
                "def x = [config.Main.class]\n",
                "def config = f()\ndef x = [config.app.Main.class]\n",
                "class P { static final Default = 'x' }\nclass Q extends P { def f() { [Default.class] } }\n",
            ],
        );
        fixes(
            "UnnecessaryDotClass",
            &[
                (
                    "def x = [java.util.Date.class, Date.class]\n",
                    "def x = [java.util.Date, Date]\n",
                ),
                (
                    "class A { static class B { } }\ndef x = [A.B.class]\n",
                    "class A { static class B { } }\ndef x = [A.B]\n",
                ),
            ],
        );
    }

    #[test]
    fn another_class_of_the_same_name() {
        silent(
            "UnnecessaryCast",
            &[
                "class Map { def a }\ndef x = [a: 1] as Map\n",
                "import java.util.concurrent.ConcurrentHashMap as Map\ndef x = [a: 1] as Map\n",
                "import java.util.LinkedList as List\ndef x = [1] as List\n",
                "class Integer { }\ndef x = 1 as Integer\n",
            ],
        );
        silent(
            "UnnecessaryBooleanInstantiation",
            &["class Boolean { static valueOf(x) { 2 } }\ndef x = Boolean.valueOf(true)\n"],
        );
        fixes(
            "UnnecessaryCast",
            &[(
                "import java.util.List\nList x = [1] as List\n",
                "import java.util.List\nList x = [1]\n",
            )],
        );
    }

    #[test]
    fn casts_that_static_compilation_reads() {
        let class = |s: &str| {
            format!(
                "import groovy.transform.CompileStatic\n@CompileStatic\nclass A {{\n  def g() {{ {s} }}\n}}\n"
            )
        };
        for s in [
            "f([1, 2] as List)",
            "f((Map) [a: 1])",
            "return (List) [1]",
            "f((Integer) 1)",
            "f((Long) 1L)",
            "f((Box) new Box<>())",
        ] {
            reports_only("UnnecessaryCast", &[&class(s)]);
        }
        for (s, want) in [
            ("f((int) 1)", "f(1)"),
            ("f((String) 'a')", "f('a')"),
            ("f((Box) new Box())", "f(new Box())"),
        ] {
            fixes("UnnecessaryCast", &[(&class(s), &class(want))]);
        }
    }

    #[test]
    fn negative_zero() {
        for (rule, class) in [
            ("UnnecessaryDoubleInstantiation", "Double"),
            ("UnnecessaryFloatInstantiation", "Float"),
        ] {
            for zero in ["-0", "-0.0", "-0.00"] {
                reports_only(rule, &[&format!("def x = new {class}('{zero}')\n")]);
            }
        }
        fixes(
            "UnnecessaryDoubleInstantiation",
            &[("def x = new Double('-0.5')\n", "def x = -0.5d\n")],
        );
    }

    #[test]
    fn a_list_from_a_getter() {
        // `xs` is read twice, and `xs[-1]` reads it once
        reports_only(
            "UnnecessaryCallForLastElement",
            &[
                "class A {\n  List xs\n  List getXs() { n++; xs }\n  def f() { g { xs[xs.size() - 1] } }\n}\n",
            ],
        );
    }

    #[test]
    fn values_with_the_name_of_a_class() {
        reports_only(
            "UnnecessaryDotClass",
            &[
                "class A {\n  def getConfig() { c }\n  def f() { g(config.app.Main.class) }\n}\n",
                "config = [app: [Main: 'text']]\ng(config.app.Main.class)\n",
                "Conf = 'text'\ng(Conf.class)\n",
                "import static java.math.RoundingMode.UP as Up\ng(Up.class)\n",
                "class P { static getOther() { 1 } }\nclass Q extends P { def f() { g(Other.class) } }\n",
            ],
        );
        fixes(
            "UnnecessaryDotClass",
            &[
                (
                    "import acme.tools.Saw\ng(acme.tools.Hammer.class, Saw.class)\n",
                    "import acme.tools.Saw\ng(acme.tools.Hammer, Saw)\n",
                ),
                ("g(org.acme.Main.class)\n", "g(org.acme.Main)\n"),
            ],
        );
    }

    #[test]
    fn casts_that_pick_a_method() {
        reports_only(
            "UnnecessaryCast",
            &[
                "o((List) [1])\n",
                "o([1] as List)\n",
                "o((Map) [a: 1])\n",
                "x = y << ([1] as List)\n",
                // Foo may have an `asType`
                "x = new Foo() as Foo\n",
            ],
        );
        fixes(
            "UnnecessaryCast",
            &[
                ("x = (Foo) new Foo()\n", "x = new Foo()\n"),
                (
                    "x = new StringBuilder() as StringBuilder\n",
                    "x = new StringBuilder()\n",
                ),
                ("x = (List) [1]\n", "x = [1]\n"),
            ],
        );
    }

    #[test]
    fn numbers_out_of_range() {
        for (class, t) in [
            ("Float", "99999999999999999999999999999999999999999999"),
            (
                "Float",
                "0.00000000000000000000000000000000000000000000000001",
            ),
        ] {
            assert_eq!(number(class, t), None, "{class} {t}");
        }
        assert_eq!(number("Float", "0.0").as_deref(), Some("0.0f"));
        assert_eq!(
            number("Double", "99999999999999999999999999999999999999999999").as_deref(),
            Some("99999999999999999999999999999999999999999999d")
        );
    }

    #[test]
    fn an_error_that_is_a_map() {
        let src = |parent: &str| {
            format!("class ParseError {parent} {{ }}\ndef f(ParseError e) {{ e.getMessage() }}\n")
        };
        reports_only(
            "UnnecessaryGetter",
            &[&src("extends HashMap"), &src("implements Map")],
        );
        let want = src("extends IOException").replace("getMessage()", "message");
        fixes("UnnecessaryGetter", &[(&src("extends IOException"), &want)]);
    }
}
