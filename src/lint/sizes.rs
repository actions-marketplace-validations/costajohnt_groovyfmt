//! What is too long, too deep or does too much, as CodeNarc's rules of the same names measure
//! it. All are off by default: the limits are a project's own choice.
//!
//! CyclomaticComplexity and AbcMetric count what GMetrics does, which CodeNarc asks.

use super::ast::{annotations, first_named, has_modifier, named, operator, params, unparen};
use super::options::{Look, Opt, Options, Preset, RuleOptions, Run};
use super::pattern::spend_for;
use super::themes::{On, is_type, name_of};
use super::{Rule, Violation, at, quoted};
use crate::text;
use std::borrow::Cow;
use std::collections::HashMap;
use tree_sitter::Node;

pub(super) const RULES: &[Rule] = &[
    Rule {
        name: "AbcMetric",
        default: false,
        description: "a method, or the average of a class, with an ABC score over 60: assignments, branches (calls and property reads) and conditions, counted and put together as the length of a vector",
        why: "A method that does this much is hard to read and to test. Move parts of it to methods of their own.",
        bad: "def ship(order) {\n    def items = order.items\n    if (items && order.paid) {\n        def box = pack(items)\n        send(box, order.address)\n    }\n}",
        good: "def ship(order) {\n    if (order.ready) {\n        send(pack(order))\n    }\n}",
        fixable: false,
    },
    Rule {
        name: "ClassSize",
        default: false,
        description: "a class with more than 1000 lines",
        why: "A class this long mostly has several jobs. Split it by them.",
        bad: "class Mailer {\n    void send() {\n        post()\n    }\n    void print() {\n        paper()\n    }\n}",
        good: "class Mailer {\n    void send() {\n        post()\n    }\n}",
        fixable: false,
    },
    Rule {
        name: "CyclomaticComplexity",
        default: false,
        description: "a method, or the average of a class, with a cyclomatic complexity over 20: one, and one more for each `if`, loop, `case`, `catch`, `&&`, `||`, `?:` and `?.`",
        why: "Each of these is another way through the code, which a reader has to follow and a test has to take.",
        bad: "def price(order) {\n    if (order.gift || order.sample) {\n        return 0\n    }\n    order.member ? order.net : order.gross\n}",
        good: "def price(order) {\n    order.member ? order.net : order.gross\n}",
        fixable: false,
    },
    Rule {
        name: "LineLength",
        default: false,
        description: "a line with more than 120 characters, or more than `max_line_length` where that is set, other than an `import` or `package`",
        why: "A long line doesn't fit next to another file. With `max_line_length` the formatter wraps the lines it can, and this rule reports the rest.",
        bad: "def message = 'the order could not be shipped'",
        good: "def message = 'not shipped'",
        fixable: false,
    },
    Rule {
        name: "MethodCount",
        default: false,
        description: "a class or script with more than 30 methods",
        why: "A class with this many methods mostly has several jobs. Split it by them.",
        bad: "class Mailer {\n    void send() { }\n    void print() { }\n    void log() { }\n}",
        good: "class Mailer {\n    void send() { }\n}",
        fixable: false,
    },
    Rule {
        name: "MethodSize",
        default: false,
        description: "a method or constructor with more than 100 lines",
        why: "A method this long can't be seen whole. Move parts of it to methods of their own.",
        bad: "void send(mail) {\n    open()\n    write(mail.head)\n    write(mail.body)\n    close()\n}",
        good: "void send(mail) {\n    post(mail)\n}",
        fixable: false,
    },
    Rule {
        name: "NestedBlockDepth",
        default: false,
        description: "a block, loop, `case`, `catch` or closure in more than 5 others",
        why: "To know when the innermost code runs, a reader has to keep every condition around it in mind.",
        bad: "orders.each { order ->\n    if (order.open) {\n        order.items.each { item ->\n            pack(item)\n        }\n    }\n}",
        good: "orders.findAll { it.open }.each { order ->\n    order.items.each { item ->\n        pack(item)\n    }\n}",
        fixable: false,
    },
    Rule {
        name: "ParameterCount",
        default: false,
        description: "a method or constructor with more than 5 parameters",
        why: "At a call, a reader can't tell which argument is which, and two of a type are easily swapped. Pass an object that holds them.",
        bad: "void send(String to, String from, String title, String text, int tries, boolean now) {\n    post()\n}",
        good: "void send(Mail mail, int tries) {\n    post()\n}",
        fixable: false,
    },
];

const fn most(name: &'static str, default: i64, about: &'static str) -> Opt {
    Opt {
        name,
        default: Preset::Int(default),
        about,
    }
}

const fn flag(name: &'static str, default: bool, about: &'static str) -> Opt {
    Opt {
        name,
        default: Preset::Bool(default),
        about,
    }
}

const IGNORED_METHODS: Opt = Opt {
    name: "ignoreMethodNames",
    default: Preset::Names(""),
    about: "methods to leave alone",
};

pub(super) const OPTIONS: &[RuleOptions] = &[
    RuleOptions {
        rule: "AbcMetric",
        options: &[
            most("maxMethodAbcScore", 60, "the highest score of a method"),
            most(
                "maxClassAverageMethodAbcScore",
                60,
                "the highest average of a class's methods; 0 for any",
            ),
            most(
                "maxClassAbcScore",
                0,
                "the highest score of a class; 0 for any",
            ),
            IGNORED_METHODS,
        ],
    },
    RuleOptions {
        rule: "ClassSize",
        options: &[most("maxLines", 1000, "the most lines of a class")],
    },
    RuleOptions {
        rule: "CyclomaticComplexity",
        options: &[
            most(
                "maxMethodComplexity",
                20,
                "the highest complexity of a method",
            ),
            most(
                "maxClassAverageMethodComplexity",
                20,
                "the highest average of a class's methods; 0 for any",
            ),
            most(
                "maxClassComplexity",
                0,
                "the highest complexity of a class; 0 for any",
            ),
            IGNORED_METHODS,
        ],
    },
    RuleOptions {
        rule: "LineLength",
        options: &[
            most("length", 120, "the most characters of a line"),
            flag(
                "ignoreImportStatements",
                true,
                "whether to leave out `import` lines",
            ),
            flag(
                "ignorePackageStatements",
                true,
                "whether to leave out `package` lines",
            ),
            Opt {
                name: "ignoreLineRegex",
                default: Preset::Regex(""),
                about: "leave out the lines that match as a whole",
            },
        ],
    },
    RuleOptions {
        rule: "MethodCount",
        options: &[most("maxMethods", 30, "the most methods of a class")],
    },
    RuleOptions {
        rule: "MethodSize",
        options: &[
            most("maxLines", 100, "the most lines of a method"),
            IGNORED_METHODS,
        ],
    },
    RuleOptions {
        rule: "NestedBlockDepth",
        options: &[
            most("maxNestedBlockDepth", 5, "the deepest nesting"),
            Opt {
                name: "ignoreRegex",
                default: Preset::Regex(".*(b|B)uilder"),
                about: "calls to leave alone with all that is in them, by the whole name of what they are on",
            },
        ],
    },
    RuleOptions {
        rule: "ParameterCount",
        options: &[
            most("maxParameters", 5, "the most parameters of a method"),
            flag(
                "ignoreOverriddenMethods",
                true,
                "whether to leave out methods with `@Override`",
            ),
        ],
    },
];

const LINES: On = On::of(&["LineLength"]);
const NESTING: On = On::of(&["NestedBlockDepth"]);
const METRICS: On = On::of(&["AbcMetric", "CyclomaticComplexity"]);
const DECLARATIONS: On = On::of(&[
    "AbcMetric",
    "ClassSize",
    "CyclomaticComplexity",
    "MethodCount",
    "MethodSize",
    "ParameterCount",
]);

/// `nodes`: every node of the file, in preorder.
pub(super) fn check(on: On, nodes: &[Node], run: &mut Run, v: &mut Vec<Violation>) {
    if on.any(LINES) {
        run.each("LineLength", v, lines);
    }
    if on.any(NESTING) {
        run.each("NestedBlockDepth", v, |look, options, v| {
            nesting(look.src, options, nodes, v);
        });
    }
    if on.any(DECLARATIONS) {
        let found = Found::new(run.look.src, nodes, on.any(METRICS));
        for rule in RULES.iter().filter(|r| on.any(On::of(&[r.name]))) {
            run.each(rule.name, v, |_, o, v| match rule.name {
                "ClassSize" => found.class_sizes(o, v),
                "MethodCount" => found.method_counts(o, v),
                "MethodSize" => found.method_sizes(o, v),
                "ParameterCount" => found.parameter_counts(o, v),
                "AbcMetric" => found.metric(&ABC, o, v),
                "CyclomaticComplexity" => found.metric(&COMPLEXITY, o, v),
                _ => {}
            });
        }
    }
}

fn lines(look: &mut Look, options: &Options, v: &mut Vec<Violation>) {
    const RULE: &str = "LineLength";
    let src = look.src;
    let most = options.int(RULE, "length");
    let tab = options.tab();
    let imports = options.bool(RULE, "ignoreImportStatements");
    let packages = options.bool(RULE, "ignorePackageStatements");
    let ignored = options.regex(RULE, "ignoreLineRegex");
    // each line is read once
    let all = src.len() + src.matches('\n').count();
    let ignored = ignored.map(|c| c.pattern);
    let ignored = ignored.filter(|re| look.may_read(0, re.work(all), RULE, re.text()));
    let mut start = 0;
    for (row, line) in src.split('\n').enumerate() {
        let from = start;
        start += line.len() + 1;
        let line = line.strip_suffix('\r').unwrap_or(line);
        if line.len() * tab <= most {
            continue;
        }
        let mut width = 0;
        let mut over = None;
        for (i, c) in line.char_indices() {
            width += if c == '\t' { tab } else { 1 };
            if width > most && over.is_none() {
                over = Some(i);
            }
        }
        let Some(over) = over else { continue };
        let first = line.trim_start();
        if (imports && first.starts_with("import "))
            || (packages && first.starts_with("package "))
            || ignored.is_some_and(|re| re.matches(line))
        {
            continue;
        }
        if v.len() == look.reports {
            look.too_many(from, RULE);
            return;
        }
        v.push(Violation {
            line: row + 1,
            col: over + 1,
            end_line: row + 1,
            end_col: line.len() + 1,
            rule: RULE,
            message: format!("the line has {width} characters (at most {most})"),
            fix: None,
            span: from + over..from + line.len(),
            owner: None,
            method_line: None,
        });
    }
}

fn nesting(src: &str, options: &Options, nodes: &[Node], v: &mut Vec<Violation>) {
    const RULE: &str = "NestedBlockDepth";
    let most = options.int(RULE, "maxNestedBlockDepth");
    // a config can ask for this pass a hundred times
    if !spend_for(RULE, nodes.len() * 10) {
        return;
    }
    let ignored = options.regex(RULE, "ignoreRegex");
    // where each block around the node ends, with how deep the code in it is
    let mut around: Vec<(usize, usize)> = Vec::new();
    // what the code before had to say of a node, by its id: whether it counts as a block
    let mut known: HashMap<usize, bool> = HashMap::new();
    let mut skip = 0;
    for &n in nodes {
        if n.start_byte() < skip {
            continue;
        }
        while around.pop_if(|(end, _)| *end <= n.start_byte()).is_some() {}
        let depth = around.last().map_or(0, |a| a.1);
        let counts = match n.kind() {
            "if_statement" => {
                for part in ["consequence", "alternative"] {
                    if let Some(b) = n.child_by_field_name(part)
                        && b.kind() == "block"
                    {
                        known.insert(b.id(), true);
                    }
                }
                false
            }
            "try_statement" | "finally_clause" => {
                if let Some(b) = n.child_by_field_name("body") {
                    known.insert(b.id(), true);
                }
                false
            }
            // Groovy takes the braces after a label for a block
            "labeled_statement" => {
                if let Some(s) = n.child_by_field_name("statement")
                    && let Some(b) = s.named_child(0).filter(|b| b.kind() == "closure")
                {
                    known.insert(b.id(), false);
                }
                false
            }
            // a field's own closure is like a method
            "field_declaration" => {
                for (_, value) in functions(n) {
                    known.insert(value.id(), false);
                }
                false
            }
            "class_body" | "enum_body" => {
                around.push((n.end_byte(), 0));
                false
            }
            "method_invocation" | "command_chain" => {
                if let Some(re) = ignored
                    && on_what(src, n).is_some_and(|name| re.matches(&name))
                {
                    skip = n.end_byte();
                }
                false
            }
            "block" => known.remove(&n.id()).unwrap_or(false),
            "closure" | "lambda_expression" => known.remove(&n.id()).unwrap_or(true),
            "catch_clause"
            | "while_statement"
            | "for_statement"
            | "for_in_statement"
            | "switch_case"
            | "switch_arrow_case"
            | "synchronized_statement" => true,
            _ => false,
        };
        if !counts {
            continue;
        }
        let depth = depth + 1;
        if depth > most {
            // the brace or keyword: the whole of it is mostly many lines
            let message = format!("this is nested {depth} deep (at most {most})");
            v.push(at(n.child(0).unwrap_or(n), RULE, message));
        }
        around.push((n.end_byte(), depth));
    }
}

/// The name of what `call` is on, if it has one: `builder` in `builder.a { }`, `a.b.builder`
/// in `a.b.builder.c { }`, `newBuilder` in `newBuilder().a { }` and `Builder` in
/// `new Builder().a { }`. Of a very long one, its end.
fn on_what<'t>(src: &'t str, call: Node) -> Option<Cow<'t, str>> {
    let called = call
        .child_by_field_name("function")
        .or_else(|| call.child_by_field_name("receiver"))?;
    let on = called.child_by_field_name("object")?;
    let name = match on.kind() {
        "identifier" | "field_access" | "safe_navigation_expression" => on,
        "method_invocation" => {
            let f = on.child_by_field_name("function")?;
            let member = ["field", "property"];
            let member = member.iter().find_map(|m| f.child_by_field_name(m));
            member.or_else(|| (f.kind() == "identifier").then_some(f))?
        }
        "object_creation_expression" => {
            let t = on.child_by_field_name("type")?;
            t.child_by_field_name("base").unwrap_or(t)
        }
        _ => return None,
    };
    // each call of a chain is on all of the chain before it
    let name = text(name, src);
    let mut from = name.len().saturating_sub(255);
    while !name.is_char_boundary(from) {
        from += 1;
    }
    let name = &name[from..];
    Some(if name.contains(char::is_whitespace) {
        name.split_whitespace().collect::<String>().into()
    } else {
        name.into()
    })
}

/// The closures and lambdas that are the values of the fields `d` declares, with the names.
fn functions(d: Node) -> Vec<(Node, Node)> {
    let mut c = d.walk();
    d.named_children(&mut c)
        .filter(|k| k.kind() == "variable_declarator")
        .filter_map(|k| {
            Some((
                k.child_by_field_name("name")?,
                k.child_by_field_name("value")?,
            ))
        })
        .filter(|(_, value)| matches!(value.kind(), "closure" | "lambda_expression"))
        .collect()
}

/// A class, a script or an anonymous class.
struct Class<'t> {
    /// `None` for an anonymous class or a script.
    name: Option<&'t str>,
    script: bool,
    /// Where to report it.
    at: Node<'t>,
    lines: usize,
    methods: usize,
}

struct Method<'t> {
    name: &'t str,
    at: Node<'t>,
    constructor: bool,
    lines: usize,
    parameters: usize,
    overrides: bool,
}

/// The code of a method, of a field that is a closure, or of a script.
struct Code<'t> {
    /// `run` for a script's, as in Groovy.
    name: &'t str,
    /// `None` for a script without any so far.
    at: Option<Node<'t>>,
    class: usize,
    count: Count,
}

/// What the metrics count.
#[derive(Clone, Copy, Default)]
struct Count {
    /// The ABC metric's.
    assignments: usize,
    branches: usize,
    conditions: usize,
    /// The ways through the code, but for the first.
    ways: usize,
}

impl Count {
    fn add(&mut self, c: Count) {
        self.assignments += c.assignments;
        self.branches += c.branches;
        self.conditions += c.conditions;
        self.ways += c.ways;
    }
}

/// What the part of the code being read belongs to.
#[derive(Clone, Copy)]
struct Scope {
    end: usize,
    /// Its place in `Found::classes`.
    class: usize,
    /// Its place in `Found::code`, if it is in any.
    code: Option<usize>,
}

/// What a file declares, with its measures.
struct Found<'t> {
    /// The script first.
    classes: Vec<Class<'t>>,
    methods: Vec<Method<'t>>,
    code: Vec<Code<'t>>,
}

/// A metric on methods, and on classes as the total and the average of theirs. A score is in
/// tenths.
struct Metric {
    rule: &'static str,
    what: &'static str,
    max_method: &'static str,
    max_average: &'static str,
    max_class: &'static str,
    score: fn(Count) -> u64,
    /// The average score of so many methods, from what they count together.
    average: fn(Count, usize) -> u64,
    /// The score of so many methods together.
    total: fn(Count, usize) -> u64,
}

const COMPLEXITY: Metric = Metric {
    rule: "CyclomaticComplexity",
    what: "a cyclomatic complexity",
    max_method: "maxMethodComplexity",
    max_average: "maxClassAverageMethodComplexity",
    max_class: "maxClassComplexity",
    score: |c| 10 * (c.ways as u64 + 1),
    average: |c, methods| rounded(10 * (c.ways + methods), methods) as u64,
    total: |c, methods| 10 * (c.ways + methods) as u64,
};

const ABC: Metric = Metric {
    rule: "AbcMetric",
    what: "an ABC score",
    max_method: "maxMethodAbcScore",
    max_average: "maxClassAverageMethodAbcScore",
    max_class: "maxClassAbcScore",
    score: magnitude,
    // GMetrics rounds the average of each count
    average: |c, methods| {
        magnitude(Count {
            assignments: rounded(c.assignments, methods),
            branches: rounded(c.branches, methods),
            conditions: rounded(c.conditions, methods),
            ways: 0,
        })
    },
    total: |c, _| magnitude(c),
};

/// `n / by`, a half up.
fn rounded(n: usize, by: usize) -> usize {
    (2 * n + by) / (2 * by)
}

fn magnitude(c: Count) -> u64 {
    let square = |n: usize| (n as f64).powi(2);
    let sum = square(c.assignments) + square(c.branches) + square(c.conditions);
    (sum.sqrt() * 10.0).round() as u64
}

/// A score as a message has it: `20` or `20.5`.
fn shown(tenths: u64) -> String {
    match tenths % 10 {
        0 => format!("{}", tenths / 10),
        t => format!("{}.{t}", tenths / 10),
    }
}

impl<'t> Found<'t> {
    fn new(src: &'t str, nodes: &[Node<'t>], metrics: bool) -> Found<'t> {
        let root = nodes[0];
        let rows = |n: Node| n.end_position().row - n.start_position().row + 1;
        let mut found = Found {
            classes: vec![Class {
                name: None,
                script: true,
                at: root,
                lines: 0,
                methods: 0,
            }],
            methods: Vec::new(),
            code: vec![Code {
                name: "run",
                at: None,
                class: 0,
                count: Count::default(),
            }],
        };
        let mut around = vec![Scope {
            end: usize::MAX,
            class: 0,
            code: Some(0),
        }];
        // the scopes that a node before them opens, by the id of their node
        let mut opens: HashMap<usize, (usize, Option<usize>)> = HashMap::new();
        for &n in &nodes[1..] {
            while around.pop_if(|s| s.end <= n.start_byte()).is_some() {}
            let Some(&here) = around.last() else { break };
            let kind = n.kind();
            let mut enter = |class, code| {
                around.push(Scope {
                    end: n.end_byte(),
                    class,
                    code,
                });
            };
            let name = n.child_by_field_name("name");
            match kind {
                "import_declaration" | "package_declaration" | "annotation" => {
                    enter(here.class, None);
                }
                "enum_constant" | "object_creation_expression" => {
                    if let Some(body) = n.child_by_field_name("body") {
                        opens.insert(body.id(), (found.classes.len(), None));
                        found.classes.push(Class {
                            name: None,
                            script: false,
                            at: name.or_else(|| n.child(0)).unwrap_or(n),
                            lines: rows(n),
                            methods: 0,
                        });
                    }
                }
                "field_declaration" => {
                    enter(here.class, None);
                    for (name, value) in functions(n) {
                        opens.insert(value.id(), (here.class, Some(found.code.len())));
                        found.add_code(src, name, here.class);
                    }
                }
                "method_declaration" | "constructor_declaration" => {
                    enter(here.class, None);
                    let class = &mut found.classes[here.class];
                    let own = name_of(src, n).trim_matches(['\'', '"']);
                    // a method without a type or `def` reads as a constructor
                    let constructor =
                        kind == "constructor_declaration" && class.name.is_some_and(|c| c == own);
                    if !constructor {
                        if class.script && class.methods == 0 {
                            class.at = name.unwrap_or(n);
                        }
                        class.methods += 1;
                    }
                    let name = name.unwrap_or(n);
                    found.methods.push(Method {
                        name: own,
                        at: name,
                        constructor,
                        lines: rows(n),
                        parameters: params(n).len(),
                        overrides: annotations(src, n).contains(&"Override"),
                    });
                    if let Some(body) = n.child_by_field_name("body") {
                        opens.insert(body.id(), (here.class, Some(found.code.len())));
                        found.add_code(src, name, here.class);
                    }
                }
                _ if is_type(kind) || kind == "annotation_type_declaration" => {
                    enter(found.classes.len(), None);
                    found.classes.push(Class {
                        name: Some(name_of(src, n)),
                        script: false,
                        at: name.unwrap_or(n),
                        lines: rows(n),
                        methods: 0,
                    });
                }
                "block" | "closure" | "lambda_expression" | "class_body" => {
                    if let Some((class, code)) = opens.remove(&n.id()) {
                        enter(class, code);
                    }
                }
                _ => {}
            }
            if metrics && let Some(code) = around.last().and_then(|s| s.code) {
                let code = &mut found.code[code];
                if !super::ast::is_comment(n) {
                    code.at.get_or_insert(n);
                }
                code.count.add(count(src, n));
            }
        }
        found
    }

    fn add_code(&mut self, src: &'t str, name: Node<'t>, class: usize) {
        self.code.push(Code {
            name: text(name, src).trim_matches(['\'', '"']),
            at: Some(name),
            class,
            count: Count::default(),
        });
    }

    fn class_sizes(&self, o: &Options, v: &mut Vec<Violation>) {
        let most = o.int("ClassSize", "maxLines");
        // the script's own class has no lines of its own
        for c in self.classes[1..].iter().filter(|c| c.lines > most) {
            let message = format!("{} has {} lines (at most {most})", c.shown(), c.lines);
            v.push(at(c.at, "ClassSize", message));
        }
    }

    fn method_counts(&self, o: &Options, v: &mut Vec<Violation>) {
        let most = o.int("MethodCount", "maxMethods");
        for c in self.classes.iter().filter(|c| c.methods > most) {
            let message = format!("{} has {} methods (at most {most})", c.shown(), c.methods);
            v.push(at(c.at, "MethodCount", message));
        }
    }

    fn method_sizes(&self, o: &Options, v: &mut Vec<Violation>) {
        let most = o.int("MethodSize", "maxLines");
        for m in self.methods.iter().filter(|m| m.lines > most) {
            // CodeNarc's name for a constructor
            let name = if m.constructor { "<init>" } else { m.name };
            if !o.names("MethodSize", "ignoreMethodNames", name) {
                let message = format!("{} has {} lines (at most {most})", m.shown(), m.lines);
                v.push(at(m.at, "MethodSize", message));
            }
        }
    }

    fn parameter_counts(&self, o: &Options, v: &mut Vec<Violation>) {
        let most = o.int("ParameterCount", "maxParameters");
        let overriding = !o.bool("ParameterCount", "ignoreOverriddenMethods");
        for m in &self.methods {
            if m.parameters > most && (overriding || !m.overrides) {
                let n = m.parameters;
                let message = format!("{} has {n} parameters (at most {most})", m.shown());
                v.push(at(m.at, "ParameterCount", message));
            }
        }
    }

    fn metric(&self, m: &Metric, o: &Options, v: &mut Vec<Violation>) {
        let most = o.int(m.rule, m.max_method);
        let over = |tenths: u64, most: usize| tenths > (most as u64).saturating_mul(10);
        // by class: how many methods, and what they count together
        let mut classes = vec![(0, Count::default()); self.classes.len()];
        for c in &self.code {
            let Some(place) = c.at else { continue };
            let class = &mut classes[c.class];
            class.0 += 1;
            class.1.add(c.count);
            let score = (m.score)(c.count);
            let constructor = self.classes[c.class].name == Some(c.name);
            let name = if constructor { "<init>" } else { c.name };
            if over(score, most) && !o.names(m.rule, "ignoreMethodNames", name) {
                let what = if c.class == 0 && c.name == "run" {
                    "the script".to_string()
                } else {
                    format!("{} {}", kind_of(constructor), quoted(c.name))
                };
                let message = format!("{what} has {} of {} (at most {most})", m.what, shown(score));
                v.push(at(place, m.rule, message));
            }
        }
        let (average, total) = (o.int(m.rule, m.max_average), o.int(m.rule, m.max_class));
        for (class, (methods, count)) in self.classes.iter().zip(classes).skip(1) {
            if methods == 0 {
                continue;
            }
            for (which, most, score) in [
                (" on average", average, (m.average)(count, methods)),
                (" in total", total, (m.total)(count, methods)),
            ] {
                if most > 0 && over(score, most) {
                    let (class_name, what) = (class.shown(), m.what);
                    let score = shown(score);
                    let message =
                        format!("{class_name} has {what} of {score}{which} (at most {most})");
                    v.push(at(class.at, m.rule, message));
                }
            }
        }
    }
}

impl Class<'_> {
    fn shown(&self) -> String {
        match self.name {
            Some(name) => format!("the class {}", quoted(name)),
            None if self.script => "the script".into(),
            None => "the anonymous class".into(),
        }
    }
}

fn kind_of(constructor: bool) -> &'static str {
    if constructor {
        "the constructor"
    } else {
        "the method"
    }
}

impl Method<'_> {
    fn shown(&self) -> String {
        format!("{} {}", kind_of(self.constructor), quoted(self.name))
    }
}

/// What `n` alone adds to the metrics of the code it is in.
fn count(src: &str, n: Node) -> Count {
    let field = |name| n.child_by_field_name(name);
    // a condition that is only a variable
    let single =
        |c: Option<Node>| usize::from(c.is_some_and(|c| unparen(c).kind() == "identifier"));
    let mut c = Count::default();
    match n.kind() {
        "assignment_expression" => {
            let op = operator(n);
            c.assignments = usize::from(op != "**=");
            c.ways = usize::from(op == "?=");
        }
        "update_expression"
        | "unary_update_expression"
        | "multi_assignment_expression"
        | "resource" => c.assignments = 1,
        "multi_assignment_declaration" => {
            c.assignments = usize::from(!has_modifier(n, "final"));
        }
        "local_variable_declaration" if !has_modifier(n, "final") => {
            let mut k = n.walk();
            let names = n.children_by_field_name("name", &mut k).count();
            let mut k = n.walk();
            let declarators = n
                .named_children(&mut k)
                .filter(|d| d.kind() == "variable_declarator");
            c.assignments = names + declarators.count();
        }
        // `a.b()` is a call, and not a property read as well
        "method_invocation" | "command_chain" => {
            let on = field("function").or_else(|| field("receiver"));
            // the grammar's reading of `(int) (a + b)`
            let cast = |f: Node| {
                f.kind() == "parenthesized_expression" && is_primitive(text(unparen(f), src))
            };
            c.branches = usize::from(!on.is_some_and(|f| reads(f.kind()) || cast(f)));
        }
        // `a b c d`, which the grammar takes for four statements, and `String var` for two
        "expression_statement" => {
            let word = n
                .named_child(0)
                .filter(|k| k.kind() == "identifier" && n.end_byte() == k.end_byte());
            let next = src[n.end_byte()..]
                .trim_start_matches([' ', '\t'])
                .chars()
                .next();
            if let Some(word) = word
                && next.is_some_and(|x| x.is_alphanumeric() || matches!(x, '_' | '$' | '"' | '\''))
            {
                let word = text(word, src);
                if word.starts_with(char::is_uppercase) || is_primitive(word) {
                    c.assignments = 1;
                } else {
                    c.branches = 1;
                }
            }
        }
        "object_creation_expression" => c.branches = 1,
        "field_access" => c.branches = 1,
        // `$a.b.c`, which is one word to the grammar
        "gstring_dollar_interpolation" => c.branches = text(n, src).matches('.').count(),
        "safe_navigation_expression"
        | "safe_chain_dot_expression"
        | "safe_subscript_expression" => {
            c.branches = 1;
            c.ways = 1;
        }
        "spread_dot_expression" => {
            c.branches = 1;
            // `a*.b()` is no more than a call
            let called = src[n.end_byte()..].trim_start().starts_with(['(', '{']);
            c.ways = usize::from(!called);
        }
        "binary_expression" => match operator(n) {
            "<" | ">" | "<=" | ">=" | "==" | "!=" => c.conditions = 1,
            "&&" | "||" => {
                c.conditions = single(field("left")) + single(field("right"));
                c.ways = 1;
            }
            _ => {}
        },
        "logical_implication_expression" => {
            c.conditions = single(field("left")) + single(field("right"));
            c.ways = 1;
        }
        "spaceship_expression"
        | "identity_expression"
        | "membership_expression"
        | "instanceof_expression"
        | "regex_find_expression"
        | "regex_match_expression" => c.conditions = 1,
        "unary_expression" if operator(n) == "!" => c.conditions = single(field("operand")),
        "ternary_expression" => {
            c.conditions = 1 + single(field("condition"));
            c.ways = 1;
        }
        "elvis_expression" => {
            c.conditions = 1 + single(field("value"));
            c.ways = 1;
        }
        "if_statement" => {
            c.conditions = single(field("condition")) + usize::from(field("alternative").is_some());
            c.ways = 1;
        }
        "while_statement" | "do_while_statement" => {
            c.conditions = single(field("condition"));
            c.ways = 1;
        }
        "for_statement" | "for_in_statement" => c.ways = 1,
        "assert_statement" => c.conditions = single(first_named(n)),
        "switch_case" | "switch_arrow_case" => {
            let mut k = n.walk();
            c.ways = n.children_by_field_name("value", &mut k).count();
            c.conditions = c.ways;
        }
        "switch_default" => c.conditions = usize::from(first_named(n).is_some()),
        "try_statement" => c.conditions = 1,
        // one for each type
        "catch_clause" => {
            let of = field("parameter").and_then(|p| p.child_by_field_name("type"));
            c.ways = of
                .filter(|t| t.kind() == "multi_type")
                .map_or(1, |t| named(t).len());
            c.conditions = c.ways;
        }
        _ => {}
    }
    c
}

fn is_primitive(name: &str) -> bool {
    matches!(
        name,
        "boolean" | "byte" | "char" | "short" | "int" | "long" | "float" | "double"
    )
}

/// The kinds that read a property, or name the method in a call.
fn reads(kind: &str) -> bool {
    matches!(
        kind,
        "field_access"
            | "safe_navigation_expression"
            | "safe_chain_dot_expression"
            | "spread_dot_expression"
    )
}

#[cfg(test)]
mod tests {
    use crate::lint::options::tests::{found, lines};

    fn at(src: &str, rule: &str, to: &str) -> Vec<usize> {
        lines("a/Mail.groovy", src, rule, to)
    }

    /// The score in the first report of `rule` on `code` as a method, in tenths.
    fn score(rule: &str, to: &str, code: &str) -> u64 {
        let src = format!("class A {{\n  def m() {{\n    {code}\n  }}\n}}\n");
        let v = found("A.groovy", &src, rule, to);
        let Some((_, message)) = v.first() else {
            return 0;
        };
        let score = message
            .split(" of ")
            .nth(1)
            .and_then(|m| m.split(' ').next());
        (score.unwrap().parse::<f64>().unwrap() * 10.0).round() as u64
    }

    #[test]
    fn metrics_count_what_gmetrics_does() {
        // both from CodeNarc 3.7.0's reports on the same methods
        for (code, abc, complexity) in [
            ("a?.b()", 10, 20),
            ("a*.b()", 10, 10),
            ("a*.b", 10, 20),
            ("a.b.c()", 20, 10),
            ("a.@b", 0, 10),
            ("a.&b", 0, 10),
            ("a b", 10, 10),
            ("a b, c", 10, 10),
            ("a b { }", 20, 10),
            ("a[1]", 0, 10),
            ("a?[1]", 10, 20),
            ("new A()", 10, 10),
            ("a += 1", 10, 10),
            ("a ?= 1", 10, 20),
            ("def x", 10, 10),
            ("int x\n b", 10, 10),
            ("(int) (a.b)", 10, 10),
            ("final x = 1", 0, 10),
            ("int x = 1, y", 20, 10),
            ("def (x, y) = [1, 2]", 10, 10),
            ("a++", 10, 10),
            ("--a", 10, 10),
            ("a ?: b", 20, 20),
            ("a ? b : c", 20, 20),
            ("if (a) b", 10, 20),
            ("if (a == 1) { } else { }", 20, 20),
            ("if (a) { } else if (b) { } else { }", 40, 30),
            ("while (!a) { }", 10, 20),
            ("do { } while (a)", 10, 20),
            ("for (x in y) { }", 0, 20),
            ("for (int i = 0; i < 1; i++) { }", 22, 20),
            (
                "switch (a) { case 1: b; case 2: break; default: c }",
                30,
                30,
            ),
            ("try { } catch (A | B e) { }", 30, 30),
            ("try { } finally { }", 10, 10),
            ("a && b && c", 30, 30),
            ("a && (b || c)", 30, 30),
            ("a && b()", 14, 20),
            ("!(a && b)", 20, 20),
            ("assert a", 10, 10),
            ("a !instanceof B", 10, 10),
            ("a ==~ b", 10, 10),
            ("a <=> b", 10, 10),
            ("a as B", 0, 10),
            ("a.b = 2", 14, 10),
            ("\"$a ${a.b}\"", 10, 10),
            ("a.each { b -> if (b) { c() } }", 22, 20),
            ("a ? 1 : b ? 2 : 3", 40, 30),
            ("return a?.b?.c", 20, 30),
            // a string's path, and an annotation, which isn't run
            ("\"$a.b.c\"", 20, 10),
            ("@A({ a && b }) def x", 10, 10),
            // CodeNarc visits the first part of `?:` twice, and counts it twice
            ("a?.b ?: c", 14, 30),
        ] {
            let to = "{ maxMethodAbcScore = 0 }";
            assert_eq!(score("AbcMetric", to, code), abc, "ABC of {code}");
            let to = "{ maxMethodComplexity = 0 }";
            let of = score("CyclomaticComplexity", to, code);
            assert_eq!(of, complexity, "complexity of {code}");
        }
    }

    #[test]
    fn metrics_of_classes_and_scripts() {
        let src = "import a.B
if (a) { b() }
def m() { if (a) { b() } }
class K {
  def c = { if (a) { b() } }
  def d = b()
  K() { a() }
  void z(int i) { }
  abstract void q()
  def e = new Object() { void inner() { if (a) { } } }
}
";
        let rule = "CyclomaticComplexity";
        let of = |to: &str| found("A.groovy", src, rule, to);
        let found = of("{ maxMethodComplexity = 1, ignoreMethodNames = \"inner\" }");
        let messages: Vec<&str> = found.iter().map(|v| v.1.as_str()).collect();
        assert_eq!(
            messages,
            vec![
                "the script has a cyclomatic complexity of 2 (at most 1)",
                "the method m has a cyclomatic complexity of 2 (at most 1)",
                "the method c has a cyclomatic complexity of 2 (at most 1)",
            ]
        );
        assert_eq!(found[0].0, 2);
        // c 2, K 1, z 1
        let class = of("{ maxClassAverageMethodComplexity = 1, maxClassComplexity = 3 }");
        assert_eq!(
            class,
            vec![
                (
                    4,
                    "the class K has a cyclomatic complexity of 1.3 on average (at most 1)".into()
                ),
                (
                    4,
                    "the class K has a cyclomatic complexity of 4 in total (at most 3)".into()
                ),
                (
                    10,
                    "the anonymous class has a cyclomatic complexity of 2 on average (at most 1)"
                        .into()
                ),
            ]
        );
        let abc = "{ maxMethodAbcScore = 0, ignoreMethodNames = \"<init>\" }";
        assert_eq!(at(src, "AbcMetric", abc), vec![2, 3, 5, 10]);
        assert_eq!(
            at("def m() { }\n", rule, "{ maxMethodComplexity = 0 }"),
            vec![1]
        );
    }

    #[test]
    fn long_and_wide() {
        let src = "class A {
  @Override
  void a(b, c) {
  }
  A(b, c) { }
  void d(b,
         c) {
    x = { e, f -> }
  }
  def e(b) { new Object() {
    void g() { }
  } }
}
enum E {
  X { void h() { } }
  void i() { }
}
def j(a, b) { }
";
        assert_eq!(at(src, "ClassSize", "{ maxLines = 3 }"), vec![1, 14]);
        assert_eq!(at(src, "MethodSize", "{ maxLines = 2 }"), vec![3, 6, 10]);
        assert_eq!(
            at(
                src,
                "MethodSize",
                "{ maxLines = 0, ignoreMethodNames = \"?,<init>\" }"
            ),
            vec![]
        );
        assert_eq!(
            at(src, "MethodCount", "{ maxMethods = 0 }"),
            vec![1, 10, 14, 15, 18]
        );
        assert_eq!(at(src, "MethodCount", "{ maxMethods = 1 }"), vec![1]);
        assert_eq!(
            at(src, "ParameterCount", "{ maxParameters = 1 }"),
            vec![5, 6, 18]
        );
        let to = "{ maxParameters = 1, ignoreOverriddenMethods = false }";
        assert_eq!(at(src, "ParameterCount", to), vec![3, 5, 6, 18]);
    }

    #[test]
    fn blocks_in_blocks() {
        let deep = |code: &str| {
            let to = "{ maxNestedBlockDepth = 0 }";
            let v = found("A.groovy", code, "NestedBlockDepth", to);
            let depth = |m: &str| m.split(' ').nth(3).unwrap().parse::<usize>().unwrap();
            v.iter().map(|v| depth(&v.1)).collect::<Vec<_>>()
        };
        for (code, want) in [
            ("def f() { a() }", vec![]),
            ("if (a) { b() } else { c() }", vec![1, 1]),
            ("if (a) b(); else c()", vec![]),
            ("if (a) { } else if (b) { c { } }", vec![1, 1, 2]),
            ("for (x in y) z()", vec![1]),
            ("for (x in y) { while (a) { b() } }", vec![1, 2]),
            (
                "try { a() } catch (E e) { b { } } finally { }",
                vec![1, 1, 2, 1],
            ),
            (
                "switch (a) { case 1: b { }\n break\n default: c { } }",
                vec![1, 2, 1],
            ),
            ("synchronized (a) { }", vec![1]),
            // as in CodeNarc, `do` and `default` are none, nor is a plain block
            ("do { q { } } while (a)", vec![1]),
            ("label: { c { } }", vec![1]),
            // a method, a class and a field's closure start again
            (
                "class A { def f = { a { } }\n def g = [{ }]\n static { if (a) { } } }",
                vec![1, 1, 1],
            ),
            ("a { new B() { void m() { if (a) { } } } }", vec![1, 1]),
            // builders
            ("builder.x { y { } }", vec![]),
            ("a.b.myBuilder.x { y { } }", vec![]),
            ("new MarkupBuilder().x { y { } }", vec![]),
            ("a.xmlBuilder().x { y { } }", vec![]),
            ("builder.x 1, { y { } }", vec![]),
            ("foo.x(builder.y { z { } }) { }", vec![1]),
            ("builders.x { }", vec![1]),
            // no method `fileTree` that starts again (#345)
            ("a { delete fileTree(b) { c { } } }", vec![1, 2, 3]),
        ] {
            assert_eq!(deep(code), want, "{code}");
        }
        let to = "{ maxNestedBlockDepth = 0, ignoreRegex = \"\" }";
        assert_eq!(at("builder.x { }", "NestedBlockDepth", to), vec![1]);
    }

    #[test]
    fn long_lines() {
        let long = "x".repeat(41);
        let src = format!(
            "package {long}\nimport {long}\r\n\tdef {long}\r\n// é{}\n{long}\n",
            "é".repeat(35)
        );
        let rule = "LineLength";
        assert_eq!(at(&src, rule, "{ length = 40 }"), vec![3, 5]);
        assert_eq!(at(&src, rule, "true"), vec![]);
        let v = found("A.groovy", &src, rule, "{ length = 44 }");
        assert_eq!(
            v,
            vec![(3, "the line has 46 characters (at most 44)".to_string())]
        );
        let to = "{ length = 40, ignoreImportStatements = false, ignorePackageStatements = false, ignoreLineRegex = \"x+\" }";
        assert_eq!(at(&src, rule, to), vec![1, 2, 3]);
        // the formatter's limit, with its idea of a tab, unless the rule has its own
        let with = |lint: &str| {
            let cfg = format!("max_line_length = 45\nindent = 8\n[lint]\n{lint}");
            let cfg = crate::config::Config::parse(&cfg).unwrap();
            let cx = crate::lint::Context::new(|_| None).with_options(&cfg.options);
            let v = crate::lint::lint_opt_in(std::path::Path::new("A.groovy"), &src, None, &cx)
                .unwrap();
            let v = v.into_iter().filter(|v| v.rule == rule);
            v.map(|v| (v.line, v.col, v.message)).collect::<Vec<_>>()
        };
        let want = "the line has 53 characters (at most 45)".to_string();
        assert_eq!(with("LineLength = true"), vec![(3, 39, want)]);
        assert_eq!(with("LineLength = { length = 46 }"), vec![]);
        assert_eq!(with("LineLength = [{ length = 46 }, { }]").len(), 1);
        let cfg = crate::config::Config::parse("max_line_length = 45\n[lint]\nLineLength = true")
            .unwrap();
        assert!(cfg.options.shown(rule).unwrap().contains("length = 45"));
    }

    #[test]
    fn linear_in_the_file() {
        let all = "{ maxLines = 1 }";
        for (what, open, middle, close, max) in [
            ("blocks", "if (a) {\n", "a()\n", "}\n", 1_600),
            ("closures", "a.b {\n", "a()\n", "}\n", 1_600),
            ("classes", "class A {\n def f() {\n } \n", "", "}\n", 1_600),
            ("a chain", "a.b { }.", "a()\n", "", 1_000),
            ("operators", "a && ", "a()\n", "", 320),
        ] {
            let run = |n: usize| {
                let src = format!("{}{middle}{}", open.repeat(n), close.repeat(n));
                for (rule, to) in [
                    ("NestedBlockDepth", "true"),
                    ("AbcMetric", "true"),
                    ("CyclomaticComplexity", "true"),
                    ("ClassSize", all),
                    ("MethodSize", all),
                ] {
                    std::hint::black_box(at(&src, rule, to));
                }
            };
            crate::scaling::assert_scales_up_to(what, run, max / 16, max, 4, 8);
        }
        let run = |n: usize| {
            let src = format!("x = [{}]\n", "a.b { }, ".repeat(n));
            assert_eq!(
                at(&src, "NestedBlockDepth", "{ maxNestedBlockDepth = 0 }").len(),
                n
            );
            assert_eq!(at(&src, "LineLength", "true").len(), 1);
        };
        crate::scaling::assert_scales_up_to("a long line", run, 500, 16_000, 4, 8);
    }
}
