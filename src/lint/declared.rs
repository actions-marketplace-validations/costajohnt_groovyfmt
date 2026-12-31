//! The fixes for declarations of variables. An unused one goes, or leaves the call that gave it
//! its value. `def x = 'a'`, for the rules that want a type, becomes `String x = 'a'`.
//!
//! Both are only for what this file shows to be the same afterwards; the rest is reported.

use super::ast::{Lazy, annotations, is_comment, operator, unparen, variables};
use super::shorter::{MOST_CODE, number_type};
use super::themes::{conditions, is_dropped_before, is_type, name_of, type_name};
use super::{Edit, has_interpolation, import_has, import_name, own_lines};
use crate::text;
use std::cell::{OnceCell, RefCell};
use std::collections::{HashMap, HashSet};
use std::ops::Range;
use std::path::Path;
use std::rc::Rc;
use tree_sitter::Node;

/// How many variables of one name `Fixes::class` looks at for the one that is read.
const MOST_AROUND: usize = 100;

/// What a string, number, list or map without anything to work out is made of.
fn is_constant(src: &str, n: Node) -> bool {
    match n.kind() {
        "boolean_literal" | "null_literal" | "number_literal" => true,
        // the grammar's `$name` is ASCII only
        "string_literal" => {
            !has_interpolation(n) && (text(n, src).starts_with('\'') || !text(n, src).contains('$'))
        }
        "unary_expression" => {
            operator(n) == "-"
                && n.child_by_field_name("operand")
                    .is_some_and(|x| x.kind() == "number_literal")
        }
        _ => false,
    }
}

/// Whether working out `value` does nothing but make it: constants, closures, and lists and maps
/// of these.
fn only_makes(src: &str, value: Node) -> bool {
    let mut open = vec![value];
    while let Some(n) = open.pop() {
        match n.kind() {
            _ if is_constant(src, n) => {}
            "closure" => {}
            "list_literal" | "map_literal" => {
                let mut c = n.walk();
                open.extend(n.named_children(&mut c));
            }
            "map_entry" => {
                let part = |f| n.child_by_field_name(f);
                let (Some(key), Some(value)) = (part("key"), part("value")) else {
                    return false;
                };
                if key.kind() != "identifier" && !is_constant(src, key) {
                    return false;
                }
                open.push(value);
            }
            _ => return false,
        }
    }
    true
}

/// The class of what a literal makes, with nothing in it to work out for a string or number.
fn class_of(src: &str, value: Node) -> Option<&'static str> {
    Some(match value.kind() {
        "list_literal" => "List",
        "map_literal" => "Map",
        "null_literal" => return None,
        "binary_expression" => {
            return class_of(src, first_added(value)?).filter(|c| stays(c));
        }
        _ if !is_constant(src, value) => return None,
        "string_literal" => "String",
        "boolean_literal" => "Boolean",
        "unary_expression" => {
            // `-2147483648` is an Integer, and without the `-` a Long
            let digits = text(value.child_by_field_name("operand")?, src);
            let longest = digits.ends_with(|c: char| c.is_ascii_digit())
                && matches!(number_type(digits)?, "Long" | "BigInteger");
            number_type(digits).filter(|_| !longest)?
        }
        _ => number_type(text(value, src))?,
    })
}

/// `a` of `a + b + c`, which is `(a + b) + c`.
fn first_added(value: Node) -> Option<Node> {
    let mut first = value;
    while first.kind() == "binary_expression" {
        first = (first.child_by_field_name("left")).filter(|_| operator(first) == "+")?;
    }
    Some(first)
}

/// Whether `x + y` is of the class of `x` whatever `y` is.
fn stays(class: &str) -> bool {
    matches!(class, "String" | "Map")
}

/// What the file assigns to a name.
#[derive(Default)]
struct Assigned {
    /// The class of the values.
    class: Option<&'static str>,
    /// Whether there is one of another class, or not known.
    other: bool,
    /// Whether there is an `x += y`.
    added: bool,
}

/// What the declarations of a name in the file say of it.
#[derive(Default)]
struct Name {
    /// The class of the values it is declared with. `None` when that isn't known of each, or
    /// they differ, or something other than a variable has the name.
    class: Option<&'static str>,
    /// Where one of its variables can be read, in the order in which they start.
    scopes: Vec<Range<usize>>,
}

const PRIMITIVES: &[&str] = &[
    "boolean", "byte", "char", "short", "int", "long", "float", "double",
];
const NUMBERS: &[&str] = &[
    "byte",
    "short",
    "int",
    "long",
    "float",
    "double",
    "Byte",
    "Short",
    "Integer",
    "Long",
    "Float",
    "Double",
    "BigInteger",
    "BigDecimal",
    "Number",
];

/// What is asked of a file at most once, for its first report that may have a fix.
#[derive(Default)]
pub(super) struct Fixes<'t> {
    /// The classes the file declares or imports by name, and whether it imports all of some
    /// package, which can have a `List` of its own.
    classes: OnceCell<(HashSet<&'t str>, bool)>,
    /// Whether something may read the code as a tree: `macro { def x = 1 }`.
    is_read: OnceCell<bool>,
    /// Whether some of it may be compiled statically.
    is_static: OnceCell<bool>,
    /// Whether a call can be a condition: in a Spock specification or for Geb.
    has_conditions: OnceCell<bool>,
    conditions: OnceCell<Vec<Range<usize>>>,
    /// The named nodes of each block that was asked about, by its id.
    blocks: RefCell<HashMap<usize, Rc<[Node<'t>]>>>,
    /// The names that get a value after their declaration.
    assigned: OnceCell<HashMap<&'t str, Assigned>>,
    names: OnceCell<HashMap<&'t str, Name>>,
}

impl<'t> Fixes<'t> {
    /// Whether `name` is the JDK's class of that name. `nodes`: at least the file's classes.
    fn is_jdk(&self, src: &'t str, root: Node<'t>, nodes: &[Node<'t>], name: &str) -> bool {
        let (known, stars) = self.classes.get_or_init(|| {
            let types = nodes.iter().filter(|n| is_type(n.kind()));
            let mut known: HashSet<&str> = types.map(|n| name_of(src, *n)).collect();
            let mut stars = false;
            for n in root.named_children(&mut root.walk()) {
                if n.kind() != "import_declaration" {
                    continue;
                }
                if import_has(n, ".*") {
                    stars |= !import_has(n, "static")
                        && !matches!(import_name(n, src).0.as_str(), "java.util" | "java.io");
                } else {
                    let alias = n.child_by_field_name("alias").map(|a| text(a, src));
                    known.insert(alias.unwrap_or_else(|| import_name(n, src).1));
                }
            }
            (known, stars)
        });
        !known.contains(name) && !(*stars && matches!(name, "List" | "Map" | "Collection"))
    }

    fn is_read(&self, src: &str) -> bool {
        *self
            .is_read
            .get_or_init(|| has_one(src, &["macro", "AstBuilder"]))
    }

    /// The fix of an unused variable: its declaration `d` goes, or of `def x = f()` all but the
    /// call. `scope`: the block, closure or switch around it. `in_method`: whether the closest
    /// of the methods and closures around is a method. `nodes`: at least all of the file's blocks,
    /// closures and classes.
    pub fn unused(
        &self,
        path: &Path,
        src: &'t str,
        (root, nodes): (Node<'t>, &[Node<'t>]),
        d: Node<'t>,
        scope: Node<'t>,
        in_method: bool,
    ) -> Option<Edit> {
        let [(_, value)] = variables(d)[..] else {
            return None;
        };
        // a template of Nextflow's can read the variables of its process
        if d.byte_range().len() > MOST_CODE
            || crate::nextflow::is_script(path)
            || !annotations(src, d).is_empty()
            || !matches!(scope.kind(), "block" | "closure")
            || self.is_read(src)
        {
            return None;
        }
        let of_type = d.child_by_field_name("type").map(|t| type_name(src, t));
        let of_type = of_type.as_deref().filter(|t| !matches!(*t, "def" | "var"));
        match value {
            Some(call) if matches!(call.kind(), "method_invocation" | "command_chain") => {
                // another type casts the value, which can fail
                (of_type.is_none_or(|t| t == "Object")
                    && starts_a_statement(text(call, src))
                    && ends_its_line(&src[d.end_byte()..])
                    && !has_comment(d, call.start_byte())
                    && self.after(scope, d).is_some()
                    && !self.may_be_condition(src, nodes, d, in_method))
                .then(|| Edit {
                    range: d.byte_range(),
                    with: src[call.start_byte()..d.end_byte()].to_string(),
                })
            }
            _ => {
                let gone = value.is_none_or(|v| {
                    only_makes(src, v) && of_type.is_none_or(|t| self.takes(src, root, nodes, t, v))
                });
                let line = (gone && !has_comment(d, d.end_byte()))
                    .then(|| own_lines(src, d))
                    .flatten()?;
                (!follows_comment(&src[..line.range.start])
                    && is_dropped_before(self.after(scope, d)?))
                .then_some(line)
            }
        }
    }

    /// The named nodes after `d` in `scope`. `None` when `d` is deeper in it, as in
    /// `if (a) def x = 1`.
    fn after(
        &self,
        scope: Node<'t>,
        d: Node<'t>,
    ) -> Option<impl Iterator<Item = Node<'t>> + use<'t>> {
        let mut blocks = self.blocks.borrow_mut();
        let all = blocks
            .entry(scope.id())
            .or_insert_with(|| scope.named_children(&mut scope.walk()).collect());
        let all = all.clone();
        let i = all.binary_search_by_key(&d.start_byte(), |n| n.start_byte());
        let i = i.ok().filter(|i| all[*i] == d)?;
        Some((i + 1..all.len()).map(move |j| all[j]))
    }

    /// Whether a variable of type `t` takes the constant, list or map `value` as it is, or as
    /// another number.
    fn takes(
        &self,
        src: &'t str,
        root: Node<'t>,
        nodes: &[Node<'t>],
        t: &str,
        value: Node,
    ) -> bool {
        if value.kind() == "null_literal" {
            return !PRIMITIVES.contains(&t);
        }
        let Some(class) = class_of(src, value) else {
            return t == "Object" || (t == "Closure" && value.kind() == "closure");
        };
        let fits = t == "Object"
            || t == class
            || (t == "boolean" && class == "Boolean")
            || (t == "Collection" && class == "List")
            || (NUMBERS.contains(&t) && NUMBERS.contains(&class));
        fits && self.is_jdk(src, root, nodes, t)
    }

    /// Whether Spock or Geb would take a call in place of the declaration `d` for a condition: in
    /// `then:`, or in a closure, which can be that of `with` or `waitFor`.
    fn may_be_condition(&self, src: &str, nodes: &[Node], d: Node, in_method: bool) -> bool {
        // the file need not name either: the class can extend one of the project's
        let words = [
            "Spec",
            "spock",
            "geb",
            "then:",
            "expect:",
            "waitFor",
            "static at",
        ];
        let known = || has_one(src, &words);
        if !*self.has_conditions.get_or_init(known) {
            return false;
        }
        let all = self
            .conditions
            .get_or_init(|| conditions(src, nodes.iter().copied()));
        let i = all.partition_point(|r| r.end <= d.start_byte());
        !in_method || all.get(i).is_some_and(|r| r.start <= d.start_byte())
    }

    /// `class_of`, also for `x + y` when the file shows the class of `x`.
    /// `nodes`: all of the file's.
    fn class(
        &self,
        src: &'t str,
        tree: &Lazy<'t>,
        nodes: &[Node<'t>],
        value: Node<'t>,
    ) -> Option<&'static str> {
        let first = first_added(value)?;
        if value == first || first.kind() != "identifier" {
            return class_of(src, value);
        }
        let name = text(first, src);
        let names = self.names.get_or_init(|| names(src, tree, nodes));
        let known = names.get(name)?;
        let class = known.class.filter(|c| stays(c))?;
        let at = first.start_byte();
        let next = known.scopes.partition_point(|s| s.start <= at);
        // names with many variables in one another aren't worth a longer look
        let mut seen = known.scopes[..next].iter().rev().take(MOST_AROUND);
        (seen.any(|s| at < s.end) && self.keeps(src, nodes, name, class)).then_some(class)
    }

    /// Whether every value the file assigns to a `name` is of `class`.
    fn keeps(&self, src: &'t str, nodes: &[Node<'t>], name: &str, class: &str) -> bool {
        let all = self.assigned.get_or_init(|| assigned(src, nodes));
        all.get(name).is_none_or(|a| {
            !a.other && a.class.is_none_or(|c| c == class) && (!a.added || stays(class))
        })
    }

    /// `def x = 'a'` as `String x = 'a'`, when nothing of another class is ever assigned to an
    /// `x`. The value is then of that class all along, as it is without the type.
    /// `nodes`: all of the file's.
    pub fn typed(
        &self,
        path: &Path,
        src: &'t str,
        tree: &Lazy<'t>,
        nodes: &[Node<'t>],
        d: Node<'t>,
    ) -> Option<Edit> {
        // Nextflow's own parser only takes `def`
        if d.kind() != "local_variable_declaration"
            || crate::nextflow::is_script(path)
            || d.child_by_field_name("type").is_some()
            || !annotations(src, d).is_empty()
        {
            return None;
        }
        let all = variables(d);
        let class = self.class(src, tree, nodes, all.first()?.1?)?;
        let same = |v: &Option<Node<'t>>| {
            v.is_some_and(|v| self.class(src, tree, nodes, v) == Some(class))
        };
        if !all.iter().all(|(_, v)| same(v))
            // there the type of `[]` is worked out from what it is used for
            || *self.is_static.get_or_init(|| has_one(src, &["CompileStatic", "TypeChecked"]))
            || self.is_read(src)
            || !self.is_jdk(src, *nodes.first()?, nodes, class)
        {
            return None;
        }
        if !(all.iter()).all(|(name, _)| self.keeps(src, nodes, text(*name, src), class)) {
            return None;
        }
        let mut c = d.walk();
        let mut before = None;
        let first = d.children(&mut c).find(|k| {
            let found = k.kind() == "variable_declarator";
            if !found {
                before = Some(*k);
            }
            found
        })?;
        let (before, at) = (before?, first.start_byte());
        match text(before, src) {
            "def" | "var" => Some(Edit {
                range: before.byte_range(),
                with: class.to_string(),
            }),
            "final" => Some(Edit {
                range: at..at,
                with: format!("{class} "),
            }),
            _ => None,
        }
    }
}

fn has_one(src: &str, words: &[&str]) -> bool {
    words.iter().any(|w| src.contains(w))
}

/// `Fixes::assigned`.
fn assigned<'t>(src: &'t str, nodes: &[Node<'t>]) -> HashMap<&'t str, Assigned> {
    let mut all: HashMap<&str, Assigned> = HashMap::new();
    for n in nodes {
        let field = match n.kind() {
            "assignment_expression" | "multi_assignment_expression" => "left",
            "update_expression" | "unary_update_expression" => "operand",
            _ => continue,
        };
        let value = n
            .child_by_field_name("right")
            .filter(|_| n.kind() == "assignment_expression");
        let mut c = n.walk();
        for x in n.children_by_field_name(field, &mut c).map(unparen) {
            if x.kind() != "identifier" {
                continue;
            }
            let of_name = all.entry(text(x, src)).or_default();
            match (value, operator(*n)) {
                (Some(_), "+=") => of_name.added = true,
                (Some(v), "=") => {
                    let class = class_of(src, v);
                    of_name.other |=
                        class.is_none() || of_name.class.is_some_and(|c| Some(c) != class);
                    of_name.class = class;
                }
                _ => of_name.other = true,
            }
        }
    }
    all
}

/// `Fixes::names`.
fn names<'t>(src: &'t str, tree: &Lazy<'t>, nodes: &[Node<'t>]) -> HashMap<&'t str, Name> {
    let mut all: HashMap<&str, Name> = HashMap::new();
    let mut add = |name, class, scope: Option<Range<usize>>| {
        let known = all.entry(name);
        let known = known
            .and_modify(|n: &mut Name| n.class = n.class.filter(|c| Some(*c) == class))
            .or_insert_with(|| Name {
                class,
                scopes: Vec::new(),
            });
        known.scopes.extend(scope);
    };
    for &n in nodes {
        match n.kind() {
            "local_variable_declaration" => {
                // a method doesn't see the variables of its script
                let around = tree.parent(n).filter(|p| p.kind() != "source_file");
                let of_type = n.child_by_field_name("type").map(|t| type_name(src, t));
                let plain = annotations(src, n).is_empty();
                for (name, value) in variables(n) {
                    // a `String x` without a value is null, and `null + y` another class
                    let class = value
                        .and_then(|v| class_of(src, v))
                        .filter(|c| plain && of_type.as_deref().is_none_or(|t| t == *c));
                    add(
                        text(name, src),
                        class,
                        around.map(|p| n.end_byte()..p.end_byte()),
                    );
                }
            }
            "multi_assignment_declaration" | "field_declaration" => {
                for (name, _) in variables(n) {
                    add(text(name, src), None, None);
                }
            }
            "for_in_statement" => {
                for f in ["variable", "index"] {
                    if let Some(x) = n.child_by_field_name(f) {
                        add(text(x, src), None, None);
                    }
                }
            }
            "formal_parameter"
            | "closure_parameter"
            | "catch_formal_parameter"
            | "resource"
            | "type_pattern"
            | "instanceof_expression"
            | "enum_constant"
            | "record_component" => add(name_of(src, n), None, None),
            _ => {}
        }
    }
    for n in all.values_mut() {
        n.scopes.sort_by_key(|s| s.start);
    }
    all
}

/// Whether the call `t`, the value of a variable, is read as the same call where a statement
/// starts: it begins with a name and goes on right after it, or with a closure.
fn starts_a_statement(t: &str) -> bool {
    let end = t
        .find(|c: char| !(c.is_alphanumeric() || matches!(c, '_' | '$')))
        .unwrap_or(t.len());
    let (name, rest) = t.split_at(end);
    // `load 'a'`, `tool type: 'b'`
    let next = rest.trim_start_matches(' ');
    let key = next.find(|c: char| !(c.is_alphanumeric() || c == '_'));
    let command = next.len() < rest.len()
        && (next.starts_with(['\'', '"'])
            || key.is_some_and(|k| k > 0 && next[k..].starts_with(": ")));
    let goes_on = command
        || rest.starts_with(['.', '(']) && !rest.starts_with("..")
        || rest.starts_with("?.")
        || next.starts_with('{');
    // a mock can take its type or name from the variable
    let other = ["Mock", "Stub", "Spy"].iter().any(|m| name.ends_with(m))
        || matches!(
            name,
            "yield" | "record" | "sealed" | "permits" | "trait" | "module"
        )
        || (matches!(name, "this" | "super") && !rest.starts_with(['.', '?']));
    goes_on && !other && name.starts_with(|c: char| c.is_alphabetic() || c == '_')
}

/// Whether only a comment, or the end of the block, follows on the line: `foo(1) bar` is one call.
fn ends_its_line(after: &str) -> bool {
    let rest = after.trim_start_matches([' ', '\t', '\r']);
    rest.is_empty() || rest.starts_with(['\n', ';', '}']) || rest.starts_with("//")
}

/// Whether a comment in `d` starts before the byte `end`.
fn has_comment(d: Node, end: usize) -> bool {
    let mut found = false;
    crate::preorder(d, |n| {
        found |= n.start_byte() < end && is_comment(n);
        !found && n.start_byte() < end
    });
    found
}

/// Whether the line before is a comment, which may be on what comes next.
fn follows_comment(before: &str) -> bool {
    let line = before
        .trim_end_matches(['\n', '\r'])
        .len()
        .max(before.len().saturating_sub(2));
    let line = before[..line].rsplit('\n').next().unwrap_or("").trim();
    line.contains("//") || line.ends_with("*/")
}

/// `lint::rewritten` for the rules here: all but the call is taken.
pub(super) fn rewritten(rule: &str, e: &Edit) -> Option<super::Rewritten> {
    let kept = rule == "UnusedVariable" && !e.with.is_empty();
    let taken = e.range.len().checked_sub(e.with.len())?;
    kept.then(|| (std::iter::once(0..taken).collect(), Vec::new()))
}

#[cfg(test)]
mod tests {
    use crate::lint::themes::tests::lines;
    use crate::lint::unnecessary::tests::{fixed, fixes, reports_only};
    use crate::scaling::assert_scales_up_to;

    const UNUSED: &str = "UnusedVariable";
    const TYPE: &str = "VariableTypeRequired";

    /// `line` in a method, before another statement.
    fn method(line: &str) -> String {
        format!("def f(p) {{\n    {line}\n    g(p)\n}}\n")
    }

    #[test]
    fn a_value_without_effect_goes_with_its_variable() {
        let gone = "def f(p) {\n    g(p)\n}\n";
        for line in [
            "def x",
            "String x",
            "int x",
            "def x = 1",
            "def x = -1.5",
            "def x = 'a $b'",
            "def x = \"a\"",
            "def x = null",
            "Foo x = null",
            "def x = [1, 'a', [b: 2, 'c': [:]], { g(it) }]",
            "def x = { g(it) }",
            "Closure x = { g(it) }",
            "final x = true;",
            "final String x = 'a'",
            "boolean x = true",
            "Long x = 1",
            "double x = 1",
            "List<String> x = ['a']",
            "Map x = [:]",
            "Object x = [:]",
            "def x = [\n        1,\n        2,\n    ]",
            "def private x = 1",
            "def static x",
            "def final String x = 'a'",
            "def private static final Map x = [:]",
            "private def x = 1",
            "private String x",
            "static final A.B x",
        ] {
            assert_eq!(
                fixed(&method(line), UNUSED),
                (gone.into(), vec![]),
                "{line}"
            );
        }
    }

    #[test]
    fn a_call_stays_without_its_variable() {
        for (line, call) in [
            ("def x = foo()", "foo()"),
            ("def x = foo(1, /* why */ 2)", "foo(1, /* why */ 2)"),
            ("def x = foo(1).bar { 2 } // why", "foo(1).bar { 2 } // why"),
            ("final x = foo { 1 }", "foo { 1 }"),
            ("Object x = p?.foo(1); h()", "p?.foo(1); h()"),
            ("def x = p.a.foo(1)", "p.a.foo(1)"),
            ("def x = this.foo(1)", "this.foo(1)"),
            ("def x = Foo.bar(\n        1)", "Foo.bar(\n        1)"),
            ("def x = load 'a'", "load 'a'"),
            ("def private x = foo()", "foo()"),
            ("static def x = foo(1)", "foo(1)"),
            ("def x = tool type: 'a', name: p", "tool type: 'a', name: p"),
        ] {
            fixes(UNUSED, &[(&method(line), &method(call))]);
        }
    }

    #[test]
    fn unused_variables_that_stay() {
        for line in [
            // the value is worked out, which can fail or do something
            "def x = p.a",
            "def x = p[0]",
            "def x = p + 1",
            "def x = \"a${p}\"",
            "def x = [p]",
            "def x = [(p): 1]",
            "def x = [*: p]",
            "def x = new Foo()",
            "def x = p as Foo",
            // as is the cast
            "String x = foo()",
            "int x = null",
            "int x = 'a'",
            "Foo x = [1, 2]",
            "Foo x = [a: 1]",
            "String x = 1",
            "Set x = [1]",
            "Runnable x = { 1 }",
            "File x = 'a'",
            // no statement, or another one
            "def x = [1].foo()",
            "def x = 'a'.foo()",
            "def x = (p).foo()",
            "def x = new Foo().bar()",
            "def x = !foo()",
            "def x = Mock(Foo)",
            "def x = foo (p)",
            // the comments may be on the variable
            "// why\n    def x = 1",
            "/* why */\n    def x = 1",
            "def x = 1 // why",
            "def x = [1, /* why */ 2]",
            "def x = 1; g()",
            "def x = /* why */ foo()",
            "def /* why */ x = foo()",
            "def x /* why */ = foo()",
            "def x = // why\n        foo()",
        ] {
            reports_only(UNUSED, &[&method(line)]);
        }
        reports_only(
            UNUSED,
            &[
                // `List` can be another class
                "import a.List\ndef f() {\n    List x = [1]\n    g()\n}\n",
                "import a.*\ndef f() {\n    List x = [1]\n    g()\n}\n",
                "class List { }\ndef f() {\n    List x = [1]\n    g()\n}\n",
                // a label, a macro
                "def f() {\n    a: def x = 1\n    g()\n}\n",
                "def f() {\n    def a = macro { g() }\n    a.g()\n    def x = 1\n    g()\n}\n",
                "def f() {\n    switch (a) {\n        case 1:\n            def x = 1\n            g()\n    }\n    h()\n}\n",
            ],
        );
    }

    #[test]
    fn conditions() {
        // without its variable the call is a condition of Spock's or Geb's
        let spec = |line: &str| {
            format!(
                "class A extends Specification {{\n    def 'a b'() {{\n        {line}\n        g()\n    }}\n}}\n"
            )
        };
        for line in [
            "then:\n        def x = foo()",
            "expect:\n        def x = foo()",
            "when:\n        with(a) {\n            def x = foo()\n            g()\n        }",
        ] {
            reports_only(UNUSED, &[&spec(line)]);
        }
        reports_only(
            UNUSED,
            &[
                "class A extends B {\n    def 'a'() {\n        then:\n        g()\n        def x = foo()\n        g()\n    }\n}\n",
                "class A extends B {\n    static at = {\n        def x = foo()\n        g()\n    }\n}\n",
            ],
        );
        fixes(
            UNUSED,
            &[(
                &spec("when:\n        g()\n        def x = foo()"),
                &spec("when:\n        g()\n        foo()"),
            )],
        );
    }

    #[test]
    fn literals_give_the_type() {
        for (line, typed) in [
            ("def x = 'a'", "String x = 'a'"),
            ("var x = 1", "Integer x = 1"),
            ("final x = 1L", "final Long x = 1L"),
            ("def x = -1", "Integer x = -1"),
            ("def x = -2147483649L", "Long x = -2147483649L"),
            ("final def x = 1.5", "final BigDecimal x = 1.5"),
            ("def x = 1d, y = 2.0d", "Double x = 1d, y = 2.0d"),
            (
                "def x = false\n    x = true",
                "Boolean x = false\n    x = true",
            ),
            ("def x = [p]", "List x = [p]"),
            ("def x = [a: p]", "Map x = [a: p]"),
            ("def x = ''\n    x += p", "String x = ''\n    x += p"),
            ("def x = 'a' + p + 1", "String x = 'a' + p + 1"),
            (
                "def y = [a: 1]\n    def x = y + p",
                "Map y = [a: 1]\n    Map x = y + p",
            ),
        ] {
            fixes(TYPE, &[(&method(line), &method(typed))]);
        }
    }

    /// `def private x`, `def static x`, `def final A.B x` (#472).
    #[test]
    fn modifiers_beside_def() {
        const DEF: &str = "NoDef";
        // nothing else in it is without a type
        let method = |line| method(line).replace("def f(p)", "void f(Foo p)");
        for line in [
            "def private x = 'a'\n    h(x)",
            "def static x\n    h(x)",
            "def private String x = 'a'\n    h(x)",
            "def final A.B x = p.a\n    h(x)",
            "private def x = p.a\n    h(x)",
            "private String x\n    h(x)",
        ] {
            assert_eq!(lines(&method(line), UNUSED), [], "{line}");
        }
        // the type is `A.B`, and `String` is no variable
        for line in [
            "def private String x = 'a'",
            "def final A.B x = p.a",
            "def final String x = 'a'",
            "def final String x",
            "private static def List<String> x = []",
            // #480
            "private String x",
            "static List<String> x, y = []",
        ] {
            assert_eq!(lines(&method(line), TYPE), [], "{line}");
            assert_eq!(lines(&method(line), DEF), [], "{line}");
        }
        for rule in [TYPE, DEF] {
            for (line, typed) in [
                ("def final x = 'a'", "def final String x = 'a'"),
                ("static def x = 'a'", "static String x = 'a'"),
                ("def static final x = 1", "def static final Integer x = 1"),
            ] {
                fixes(rule, &[(&method(line), &method(typed))]);
            }
            for line in ["def private x = 'a'", "def static x", "def private x = p"] {
                reports_only(rule, &[&method(line)]);
            }
        }
        reports_only(UNUSED, &[&method("def final A.B x = p.a")]);
    }

    #[test]
    fn variables_whose_type_is_not_sure() {
        for line in [
            "def x = null",
            "def x = p",
            "def x = foo()",
            "def x = \"a${p}\"",
            "def x = 'a'\n    x = p",
            "def x = 'a'\n    x = null",
            "def x = 1\n    x += p",
            "def x = 1\n    x++",
            "def x = [1]\n    x += p",
            "def x = 'a'\n    (x, p) = p",
            "def x = 'a'\n    h { x = p }",
            "def x = 1 + 2",
            "def x = -2147483648",
            "def x = -9223372036854775808",
            "def x = [1] + p",
            "def x = p + 'a'",
            // null + p
            "String y = null\n    def x = y + p",
            "String y\n    def x = y + p",
            "@Foo def x = 'a'",
        ] {
            reports_only(TYPE, &[&method(line)]);
        }
        reports_only(
            TYPE,
            &[
                "import a.Map\ndef x = [:]\n",
                "import a.*\ndef x = [:]\n",
                "@CompileStatic\nclass A { def f() { def x = []\n x << 1 } }\n",
                // another `y`, of another class or out of sight
                "def y = 'a'\ndef f() { def x = y + 1\n x }\n"
                    .replace("def y", "String y")
                    .as_str(),
                "def f(y) { def x = y + 1\n x }\ndef g() { String y = 'a'\n y }\n",
            ],
        );
    }

    #[test]
    fn these_fixes_are_linear() {
        for (what, line) in [
            ("unused variables", "    def x# = [1]\n    def y# = foo()\n"),
            (
                "literals",
                "    def x# = 'a'\n    x# += 'b'\n    def y# = x# + 'c'\n    z = y#\n",
            ),
            (
                "one name",
                "    if (a) { def x = 'a'\n x += 'b'\n def y = x + 'c'\n z = y }\n",
            ),
        ] {
            for rule in [UNUSED, TYPE] {
                let cfg =
                    crate::config::Config::parse(&format!("[lint]\n{rule} = true\n")).unwrap();
                let run = |n: usize| {
                    let body: String = (0..n).map(|i| line.replace('#', &i.to_string())).collect();
                    let src = format!("def f() {{\n{body}    g()\n}}\n");
                    let cx = crate::lint::Context::new(|_| None).for_config(&cfg);
                    let path = std::path::Path::new("A.groovy");
                    let _ = std::hint::black_box(crate::lint::lint_opt_in(path, &src, None, &cx));
                };
                assert_scales_up_to(what, run, 100, 1_600, 4, 8);
            }
        }
        // a sum of many, and blocks in one another
        let sum = |n: usize| {
            let src = format!(
                "def f() {{\n    def x = 'a'{}\n    g(x)\n}}\n",
                " + b".repeat(n)
            );
            std::hint::black_box(crate::lint::themes::tests::lines(&src, TYPE));
        };
        assert_scales_up_to("a long sum", sum, 100, 1_600, 4, 8);
        let nested = |n: usize| {
            let open =
                "    if (a) {\n    def x = 'a'\n    def y = x + 'b'\n    g(y)\n    def z = foo()\n";
            let src = format!("def f() {{\n{}{}}}\n", open.repeat(n), "}\n".repeat(n));
            std::hint::black_box(crate::lint::themes::tests::lines(&src, TYPE));
            std::hint::black_box(crate::lint::themes::tests::lines(&src, UNUSED));
        };
        assert_scales_up_to("blocks in blocks", nested, 25, 400, 4, 8);
    }
}
