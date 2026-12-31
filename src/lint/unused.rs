//! UnusedPrivateField, UnusedPrivateMethod and UnusedVariable (CodeNarc's `unused` rules).
//!
//! A name counts as used when it appears anywhere it could be read: as an identifier, or as
//! a word in any string (`"$x"`, `getProperty('x')`, `@MethodSource('x')`, a template the
//! grammar left as text). Comments don't count. That over-counts (another variable of the
//! same name elsewhere also counts), which only ever hides a report, never invents one.
//! Every occurrence is indexed once, so the rules stay linear in the file's size: a local's
//! uses are found by binary search over the positions of its name.

use super::ast::{
    Lazy, annotations, first_named, has_modifier, is_method, types_around, variables,
};
use super::jenkins::is_environment_entry;
use super::options::{Opt, Options, Preset, RuleOptions};
use super::{Rule, Violation, at, quoted, words};
use crate::text;
use std::cell::LazyCell;
use std::collections::{HashMap, HashSet};
use std::path::Path;
use tree_sitter::Node;

pub(super) const RULES: &[Rule] = &[
    // Unused code (src/lint/unused.rs)
    Rule {
        name: "UnusedPrivateField",
        default: true,
        description: "a private field whose name appears nowhere else in the file, nor in another file of the project that names its class (not one with an annotation, serialVersionUID, in a class whose annotation reads fields, or a `...Extension` in one with `@ExtendWith`)",
        why: "A private field nothing reads is dead state: left over from a refactoring, or a sign that the code meant to use it doesn't. A private member used only by a DSL script run with the class as its delegate (a `DelegatingScript`, a builder) looks unused here; mark it `@SuppressWarnings('UnusedPrivateField')` (or the class, for all of them), since removing it breaks the script. A method at the top level of a `.gradle` script is also its project's, which another build script can call (`rootProject.f()`), so one whose name another `.gradle` script of the project mentions is not reported.",
        bad: "class Client {\n    private int retries = 3\n    def get(url) { url.toURL().text }\n}",
        good: "class Client {\n    def get(url) { url.toURL().text }\n}",
        fixable: false,
    },
    Rule {
        name: "UnusedPrivateMethod",
        default: true,
        description: "a private method whose name appears nowhere else in the file (for getX/isX/setX, nor the property x), nor in another file of the project that names its class",
        why: "A private method nothing calls is dead code that still has to be read and maintained. A private member used only by a DSL script run with the class as its delegate (a `DelegatingScript`, a builder) looks unused here; mark it `@SuppressWarnings('UnusedPrivateMethod')` (or the class, for all of them), since removing it breaks the script.",
        bad: "class Client {\n    def get(url) { url.toURL().text }\n    private String trimmed(s) { s.trim() }\n}",
        good: "class Client {\n    def get(url) { url.toURL().text }\n}",
        fixable: false,
    },
    Rule {
        name: "UnusedVariable",
        default: true,
        description: "a local variable whose name never appears after its declaration in its block (not a script's top-level variable, `_`, `ignored`, Spock's `E e = thrown()`, an annotated one, a template's `modelTypes = { String title }`, an entry of a Jenkins pipeline's `environment { }`, or a `def (a, b)` tuple)",
        why: "A variable nothing reads is dead code, or the sign of a typo: the code meant to use it and uses something else.",
        bad: "def total(items) {\n    def count = items.size()\n    items.sum()\n}",
        good: "def total(items) {\n    items.sum()\n}",
        fixable: true,
    },
];

pub(super) const OPTIONS: &[RuleOptions] = &[
    RuleOptions {
        rule: "UnusedPrivateField",
        options: &[
            Opt {
                name: "ignoreFieldNames",
                default: Preset::Names(""),
                about: "fields to leave alone, besides `serialVersionUID` and `serialPersistentFields`",
            },
            Opt {
                name: "ignoreClassesAnnotatedWithNames",
                default: Preset::Names(""),
                about: "annotations whose classes to leave alone, besides `Entity` and the others that read fields",
            },
        ],
    },
    RuleOptions {
        rule: "UnusedVariable",
        options: &[Opt {
            name: "ignoreVariableNames",
            default: Preset::Names(""),
            about: "variables to leave alone, besides `_`, `ignore` and `ignored`",
        }],
    },
];

/// The node kinds `check` looks at: declarations and scopes.
pub(super) const KINDS: &[&str] = &[
    "field_declaration",
    "method_declaration",
    "constructor_declaration",
    "local_variable_declaration",
    "block",
    "closure",
    "switch_block",
    "switch_case",
    "lambda_expression",
    // `ast::TYPES`
    "class_declaration",
    "interface_declaration",
    "trait_declaration",
    "enum_declaration",
    "record_declaration",
    "annotation_type_declaration",
    "object_creation_expression",
    "enum_constant",
];

/// The kinds of the nodes that can reach a member by a computed name.
pub(super) const DYNAMIC: &[&str] = &[
    "quoted_identifier",
    "method_invocation",
    "subscript_expression",
];

/// The kinds of the nodes that can hold a name: identifiers, and the text of strings.
pub(super) const LEAVES: &[&str] = &[
    "identifier",
    "type_identifier",
    "string_fragment",
    "string_literal",
    "gstring_dollar_interpolation",
];

/// Where a name appears, and whether that can be a local variable of that name.
pub(super) struct Place {
    at: usize,
    local: bool,
}

/// Whether the name at `src[from..to]` can't be a local variable: it is what comes after a
/// `.` (`x.name`, `x?.name`, `x.&name`, `x.@name`) or `::`, or the key of a map entry or named
/// argument (`[name: 1]`, `f(name: 1)`). Read from the text, as a tree node's parent takes a walk
/// from the root. In doubt it can be: after `f name: 1` the text is that of `case name:`.
fn is_member_or_key(src: &str, from: usize, to: usize) -> bool {
    // on the same line: the line above can be a comment that ends with a full stop
    let before = src[..from].trim_end_matches([' ', '\t']);
    let member = before.strip_suffix(['&', '@']).unwrap_or(before);
    if member.ends_with('.') && !member.ends_with("..") || before.ends_with("::") {
        return true;
    }
    let after = src[to..].trim_start();
    after.starts_with(':')
        && !after.starts_with("::")
        && before.trim_end().ends_with(['[', '(', ','])
}

/// Byte offsets of each `wanted` name wherever it appears as a word outside comments, in
/// order. A filter on (length, first byte) keeps most words from being hashed at all.
pub(super) fn index(
    src: &str,
    leaves: &[Node],
    wanted: Vec<String>,
) -> HashMap<String, Vec<Place>> {
    let mut maybe = [0u64; 256];
    for w in wanted.iter().filter(|w| !w.is_empty()) {
        maybe[usize::from(w.as_bytes()[0])] |= 1 << w.len().min(63);
    }
    let might = |w: &str| maybe[usize::from(w.as_bytes()[0])] & (1 << w.len().min(63)) != 0;
    let mut idx: HashMap<String, Vec<Place>> =
        wanted.into_iter().map(|w| (w, Vec::new())).collect();
    for n in leaves {
        // the source is already valid UTF-8, so slice it instead of re-checking each name
        let Some(t) = src.get(n.byte_range()) else {
            continue;
        };
        if t.is_empty() {
            continue;
        }
        let k = n.kind();
        // the grammar's `$name` is ASCII only: `$gr` in `"$grün"`. Groovy goes on with letters and
        // not with `²` or `½`, which Rust counts as numbers like the digits of other scripts: in
        // `"$grün²"` it reads `grün`. So the name counts up to the first of those too.
        let rest = &src[n.end_byte()..];
        if k != "string_fragment"
            && n.child_count() == 0
            && rest.starts_with(|c: char| !c.is_ascii())
        {
            let start = t
                .rfind(|c: char| !(c.is_alphanumeric() || c == '_'))
                .map_or(0, |i| i + 1);
            let end = |more: fn(char) -> bool| {
                n.end_byte() + rest.find(|c| !more(c)).unwrap_or(rest.len())
            };
            let from = n.start_byte() + start;
            let letters = end(|c| c.is_alphabetic() || c.is_ascii_digit() || c == '_');
            let all = end(|c| c.is_alphanumeric() || c == '_');
            for to in [letters, all] {
                if to > n.end_byte()
                    && might(&src[from..to])
                    && let Some(ps) = idx.get_mut(&src[from..to])
                    && ps.last().is_none_or(|p| p.at != from)
                {
                    ps.push(Place {
                        at: from,
                        local: t.contains('$') || !is_member_or_key(src, from, to),
                    });
                }
            }
        }
        if k == "identifier" || k == "type_identifier" {
            // the whole name, which can hold `$` (`$foo`, `a$b`)
            if might(t)
                && let Some(ps) = idx.get_mut(t)
            {
                ps.push(Place {
                    at: n.start_byte(),
                    local: !is_member_or_key(src, n.start_byte(), n.start_byte() + t.len()),
                });
            }
            if !t.contains('$') {
                continue;
            }
        } else if n.child_count() != 0 {
            // a string with parts: its fragments and names come on their own
            continue;
        }
        for w in words(t) {
            if might(w)
                && let Some(ps) = idx.get_mut(w)
            {
                ps.push(Place {
                    at: n.start_byte() + (w.as_ptr() as usize - t.as_ptr() as usize),
                    local: true,
                });
            }
        }
    }
    idx
}

/// Occurrences of `name` in `range`, other than at `except`.
pub(super) fn uses(
    idx: &HashMap<String, Vec<Place>>,
    name: &str,
    range: std::ops::Range<usize>,
    except: usize,
) -> usize {
    let ps = within(idx, name, range);
    ps.iter().filter(|p| p.at != except).count()
}

fn within<'a>(
    idx: &'a HashMap<String, Vec<Place>>,
    name: &str,
    range: std::ops::Range<usize>,
) -> &'a [Place] {
    idx.get(name).map_or(&[], |ps| {
        let lo = ps.partition_point(|p| p.at < range.start);
        let hi = ps.partition_point(|p| p.at < range.end);
        &ps[lo..hi]
    })
}

/// Methods Java serialization, Groovy's MOP or a framework call by name.
const CALLED_BY_NAME: &[&str] = &[
    "methodMissing",
    "propertyMissing",
    "invokeMethod",
    "getProperty",
    "setProperty",
    "readObject",
    "writeObject",
    "readResolve",
    "writeReplace",
    "readObjectNoData",
    // Spock fixture methods, private or not
    "setup",
    "cleanup",
    "setupSpec",
    "cleanupSpec",
    // GPars actor lifecycle methods
    "afterStart",
    "afterStop",
    "onInterrupt",
    "onTimeout",
    "onException",
];

/// Calls that reach a member through a name computed at run time.
const DYNAMIC_CALLS: &[&str] = &[
    "getProperty",
    "setProperty",
    "invokeMethod",
    "hasProperty",
    "respondsTo",
    "getMetaProperty",
    "getAt",
];

/// A string with nothing interpolated.
fn plain_string(n: Node) -> bool {
    n.kind() == "string_literal" && !super::has_interpolation(n)
}

/// The literal starts of member names the file computes at run time: `groupBy_` for
/// `this."groupBy_${kind}"`, and `""` (any name) for `getProperty(name)`,
/// `invokeMethod(n, a)` or `this[name]` with a name that isn't a plain string. A private
/// member whose name starts with one of them may be used.
fn dynamic_prefixes(src: &str, nodes: &[Node]) -> Vec<String> {
    let mut out = Vec::new();
    for n in nodes {
        match n.kind() {
            "quoted_identifier" if super::has_interpolation(*n) => {
                let t = text(*n, src).trim_start_matches(['"', '\'', '/']);
                out.push(t[..t.find('$').unwrap_or(t.len())].to_string());
            }
            "method_invocation" => {
                // `"parse_$kind"(x)`
                if let Some(f) = n.child_by_field_name("function")
                    && f.kind() == "string_literal"
                    && super::has_interpolation(f)
                {
                    let t = text(f, src).trim_start_matches(['"', '\'', '/']);
                    out.push(t[..t.find('$').unwrap_or(t.len())].to_string());
                }
                let f = n
                    .child_by_field_name("function")
                    .map_or("", |f| text(f, src));
                let first = n.child_by_field_name("arguments").and_then(first_named);
                if DYNAMIC_CALLS.contains(&f.rsplit('.').next().unwrap_or(""))
                    && !first.is_some_and(plain_string)
                {
                    out.push(String::new());
                }
            }
            "subscript_expression"
                if n.child_by_field_name("object")
                    .is_some_and(|o| text(o, src) == "this")
                    && !n.child_by_field_name("index").is_some_and(plain_string) =>
            {
                out.push(String::new())
            }
            _ => {}
        }
    }
    out
}

/// Groovy's operator methods and the tokens that call them: `this << x` calls a private
/// `leftShift`, `a + b` a `plus`. No tokens: called without one (`obj(x)`, `if (obj)`).
const OPERATOR_METHODS: &[(&str, &[&str])] = &[
    ("plus", &["+", "+="]),
    ("minus", &["-", "-="]),
    ("multiply", &["*", "*="]),
    ("div", &["/", "/="]),
    ("mod", &["%", "%="]),
    ("remainder", &["%", "%="]),
    ("power", &["**", "**="]),
    ("or", &["|", "|="]),
    ("and", &["&", "&="]),
    ("xor", &["^", "^="]),
    ("next", &["++"]),
    ("previous", &["--"]),
    ("getAt", &["[", "?["]),
    ("putAt", &["["]),
    ("leftShift", &["<<", "<<="]),
    ("rightShift", &[">>", ">>="]),
    ("rightShiftUnsigned", &[">>>", ">>>="]),
    ("isCase", &["in", "case"]),
    ("isNotCase", &["!in"]),
    ("asType", &["as"]),
    ("compareTo", &["<=>", "<", ">", "<=", ">="]),
    ("equals", &["==", "!="]),
    ("negative", &["-"]),
    ("positive", &["+"]),
    ("bitwiseNegate", &["~"]),
    ("call", &[]),
    ("asBoolean", &[]),
];

/// Where each operator is in a file, in order.
type Operators = HashMap<&'static str, Vec<usize>>;

fn operators(root: Node) -> Operators {
    let mut out = Operators::new();
    for op in OPERATOR_METHODS.iter().flat_map(|(_, ops)| *ops) {
        out.insert(op, Vec::new());
    }
    crate::preorder(root, |n| {
        if !n.is_named()
            && let Some(places) = out.get_mut(n.kind())
        {
            places.push(n.start_byte());
        }
        true
    });
    out
}

/// Whether `name` is an operator method whose operator appears in `class` (or that needs
/// none). Any use of the operator counts, on whatever operand: that only hides a report.
fn operator_used(
    name: &str,
    class: Node,
    operators: &impl std::ops::Deref<Target = Operators>,
) -> bool {
    let Some((_, ops)) = OPERATOR_METHODS.iter().find(|(m, _)| *m == name) else {
        return false;
    };
    ops.is_empty()
        || ops.iter().any(|op| {
            let places = &operators[op];
            let next = places.partition_point(|&at| at < class.start_byte());
            places.get(next).is_some_and(|&at| at < class.end_byte())
        })
}

/// Class annotations whose transforms read private fields (`includeFields`, JPA entities,
/// builders), as CodeNarc ignores `@Entity` classes.
fn reads_fields(src: &str, options: &Options, class: Node) -> bool {
    let mut c = class.walk();
    class.children(&mut c).any(|a| {
        a.kind() == "annotation" && {
            let t = text(a, src);
            let name = a.child_by_field_name("name").map_or("", |x| text(x, src));
            let name = name.rsplit('.').next().unwrap_or(name);
            t.contains("includeFields")
                || [
                    "Entity",
                    "Embeddable",
                    "MappedSuperclass",
                    "Document",
                    "Builder",
                ]
                .contains(&name)
                || options.names(
                    "UnusedPrivateField",
                    "ignoreClassesAnnotatedWithNames",
                    name,
                )
        }
    })
}

/// Whether the field `d` declares one of JUnit 5's extensions, by the name of its type.
fn is_extension(src: &str, d: Node) -> bool {
    d.child_by_field_name("type").is_some_and(|t| {
        let t = t.child_by_field_name("base").unwrap_or(t);
        text(t, src).ends_with("Extension")
    })
}

/// `nodes`, `leaves` and `dynamic`: the nodes of the kinds in `KINDS`, `LEAVES` and `DYNAMIC`,
/// in preorder.
#[allow(clippy::too_many_arguments)] // what a file is, and what the config says
pub(super) fn check<'t>(
    path: &Path,
    src: &'t str,
    tree: &Lazy<'t>,
    nodes: &[Node<'t>],
    leaves: &[Node],
    dynamic: &[Node],
    options: &Options,
    v: &mut Vec<Violation>,
) {
    // declarations, and the scope of each local: the innermost enclosing block, closure,
    // lambda or switch, found with a stack over the preorder (tree-sitter's `parent()` walks
    // down from the root, so climbing parents would be quadratic in nesting depth)
    let mut decls = Vec::new();
    let mut scopes: Vec<Node> = Vec::new();
    let mut scope_of = HashMap::new();
    // the methods and closures around, by where they end, and whether it is a closure
    let mut functions: Vec<(usize, bool)> = Vec::new();
    // the last statement of each method (not `void`), closure and lambda body: its value is
    // the one returned. Not for Spock's feature (`def "adds"()`) and fixture methods, whose
    // value nothing reads.
    let mut returned = HashSet::new();
    let around = LazyCell::new(|| types_around(nodes));
    let operators = LazyCell::new(|| operators(tree.root()));
    // the declarations of templates' models, and the labels of `case`s
    let (mut modelled, mut labels) = (HashSet::new(), Vec::new());
    for n in nodes.iter().copied() {
        while scopes
            .last()
            .is_some_and(|s| s.end_byte() <= n.start_byte())
        {
            scopes.pop();
        }
        while functions.last().is_some_and(|f| f.0 <= n.start_byte()) {
            functions.pop();
        }
        match n.kind() {
            "method_declaration" | "constructor_declaration" => {
                functions.push((n.end_byte(), false));
            }
            "closure" | "lambda_expression" => functions.push((n.end_byte(), true)),
            _ => {}
        }
        let body = match n.kind() {
            "method_declaration" | "constructor_declaration"
                if (n.kind() == "method_declaration" || is_method(src, n, &around))
                    && n.child_by_field_name("return_type")
                        .is_none_or(|t| text(t, src) != "void")
                    && n.child_by_field_name("name").is_some_and(|m| {
                        m.kind() == "identifier"
                            && !matches!(
                                text(m, src),
                                "setup" | "cleanup" | "setupSpec" | "cleanupSpec"
                            )
                    }) =>
            {
                n.child_by_field_name("body")
            }
            "closure" => Some(n),
            "lambda_expression" => n
                .child_by_field_name("body")
                .filter(|b| b.kind() == "block"),
            _ => None,
        };
        returned.extend(body.and_then(last_statement));
        match n.kind() {
            "field_declaration" | "method_declaration" => decls.push(n),
            "constructor_declaration" if is_method(src, n, &around) => decls.push(n),
            "local_variable_declaration" => {
                decls.push(n);
                // `None` at a script's top level
                let in_method = functions.last().is_some_and(|f| !f.1);
                scope_of.insert(n.id(), scopes.last().map(|s| (*s, in_method)));
            }
            "block" | "closure" | "switch_block" | "lambda_expression" => {
                scopes.push(n);
                if n.kind() == "closure" {
                    modelled.extend(model(src, tree, n));
                }
            }
            "switch_case" => {
                let mut c = n.walk();
                let colon = n.children(&mut c).find(|k| k.kind() == ":");
                labels.extend(colon.map(|k| n.start_byte()..k.end_byte()));
            }
            _ => {}
        }
    }
    // an annotation (`@Field`, `@Delegate`, `@Autowired`, `@Shared`, `@Provides`) can mean
    // something reads it by reflection or a transform rewrites it
    decls.retain(|d| {
        (if d.kind() == "local_variable_declaration" {
            scope_of.get(&d.id()).is_some_and(Option::is_some) && !modelled.contains(&d.id())
        } else {
            has_modifier(*d, "private")
        }) && annotations(src, *d)
            .iter()
            .all(|a| matches!(*a, "SuppressWarnings" | "Deprecated"))
    });
    if decls.is_empty() {
        return;
    }
    let idx = index(src, leaves, wanted(src, &decls));
    // the `name` of `case 1, name:` is no key, as that of `f(1, name: 2)` is
    let read = |p: &Place| {
        let before = labels.partition_point(|l| l.start <= p.at);
        p.local || before > 0 && p.at < labels[before - 1].end
    };
    let all = 0..src.len();
    // only private members need it, so only worked out for a file that has one
    let prefixes = std::cell::OnceCell::new();
    let maybe_dynamic = |name: &str| {
        prefixes
            .get_or_init(|| {
                // `metaClass` can add or reach any member by name
                if src.contains("metaClass") {
                    vec![String::new()]
                } else {
                    dynamic_prefixes(src, dynamic)
                }
            })
            .iter()
            .any(|p: &String| name.starts_with(p.as_str()))
    };
    // of each class with a private field, whether something reads its fields
    let mut read_fields = HashMap::new();
    let fixes = super::declared::Fixes::default();
    // of each with a private field that is an extension, whether it has `@ExtendWith`, whose
    // extension can look for such fields
    let mut extended = HashMap::new();
    for d in decls {
        match d.kind() {
            "field_declaration" => {
                if !has_modifier(d, "private")
                    || around.get(&d.id()).is_some_and(|c| {
                        *read_fields
                            .entry(c.id())
                            .or_insert_with(|| reads_fields(src, options, *c))
                            || is_extension(src, d)
                                && *extended
                                    .entry(c.id())
                                    .or_insert_with(|| annotations(src, *c).contains(&"ExtendWith"))
                    })
                {
                    continue;
                }
                for (name, at_node) in declarators(src, d) {
                    if !matches!(name, "serialVersionUID" | "serialPersistentFields")
                        && uses(&idx, name, all.clone(), at_node.start_byte()) == 0
                        && !maybe_dynamic(name)
                        && !options.names("UnusedPrivateField", "ignoreFieldNames", name)
                    {
                        v.push(Violation {
                            owner: owner(src, tree, d),
                            ..at(
                                at_node,
                                "UnusedPrivateField",
                                format!(
                                    "The private field {name} is never used; remove it, or use it",
                                    name = quoted(name)
                                ),
                            )
                        });
                    }
                }
            }
            "method_declaration" | "constructor_declaration" => {
                let Some(n) = d
                    .child_by_field_name("name")
                    .filter(|n| n.kind() == "identifier")
                else {
                    continue;
                };
                let name = text(n, src);
                if !has_modifier(d, "private") || CALLED_BY_NAME.contains(&name) || {
                    // a script's method can be called from all of it
                    let class = around.get(&d.id());
                    let body = class.and_then(|c| c.child_by_field_name("body"));
                    operator_used(name, body.unwrap_or_else(|| tree.root()), &operators)
                } {
                    continue;
                }
                // `getFoo()` / `isFoo()` / `setFoo(x)` are also called as the property `foo`
                let property_uses: usize = property_names(name)
                    .iter()
                    .map(|p| uses(&idx, p, all.clone(), usize::MAX))
                    .sum();
                if uses(&idx, name, all.clone(), n.start_byte()) + property_uses == 0
                    && !maybe_dynamic(name)
                {
                    v.push(Violation {
                        owner: owner(src, tree, d),
                        ..at(
                            n,
                            "UnusedPrivateMethod",
                            format!(
                                "The private method {name} is never called; remove it, or call it",
                                name = quoted(name)
                            ),
                        )
                    });
                }
            }
            _ => {
                if let Some(&Some((scope, in_method))) = scope_of.get(&d.id()) {
                    let end = scope.end_byte();
                    let is_read =
                        |name: &str, after| within(&idx, name, after..end).iter().any(read);
                    let from = v.len();
                    local(src, is_read, d, returned.contains(&d.id()), options, v);
                    // asked last, for the few that would be reported
                    if v.len() > from && is_environment_entry(src, tree, d) {
                        v.truncate(from);
                    }
                    // of `def a = 1, b = 2` neither goes
                    if let [x] = &mut v[from..] {
                        x.fix = fixes.unused(path, src, (tree.root(), nodes), d, scope, in_method);
                    }
                }
            }
        }
    }
}

/// The name of the class, trait, enum, interface or record declaring `d`.
fn owner(src: &str, tree: &Lazy, d: Node) -> Option<String> {
    for x in tree.above(d) {
        if matches!(
            x.kind(),
            "class_declaration"
                | "trait_declaration"
                | "enum_declaration"
                | "interface_declaration"
                | "record_declaration"
        ) {
            return x
                .child_by_field_name("name")
                .map(|n| text(n, src).to_string());
        }
    }
    None
}

/// The names the declarations could be used by: each name, and for `getX` / `isX` / `setX`
/// the property `x` and `X`.
fn wanted(src: &str, decls: &[Node]) -> Vec<String> {
    let mut out = Vec::new();
    for d in decls {
        match d.kind() {
            "field_declaration" | "local_variable_declaration" => {
                out.extend(declarators(src, *d).into_iter().map(|(n, _)| n.to_string()))
            }
            _ => {
                let name = d.child_by_field_name("name").map_or("", |n| text(n, src));
                out.push(name.to_string());
                out.extend(property_names(name));
            }
        }
    }
    out
}

/// `Foo` for `getFoo`, `isFoo` and `setFoo`. Any rest counts, as Groovy also reads
/// `get_foo` as `_foo`, `getaB` as `aB` and `getÄpfel` as `äpfel` (#181).
fn property(name: &str) -> Option<&str> {
    ["get", "is", "set"]
        .iter()
        .find_map(|p| name.strip_prefix(p))
        .filter(|r| !r.is_empty())
}

/// The names accessor `name` is read under as a property: `foo` and `Foo` for `getFoo`,
/// `SCOPES` for `getSCOPES` (Groovy leaves a name whose first two letters are capitals as
/// it is, #181). Groovy accepts only some of them for a given name; extras just keep it.
pub(crate) fn property_names(name: &str) -> Vec<String> {
    property(name).map_or_else(Vec::new, |p| vec![lcfirst(p), p.to_string()])
}

pub(super) fn lcfirst(s: &str) -> String {
    let mut c = s.chars();
    c.next()
        .map_or_else(String::new, |f| f.to_lowercase().chain(c).collect())
}

/// The names a field or local declaration declares, with the node of each name.
pub(super) fn declarators<'a>(src: &'a str, d: Node<'a>) -> Vec<(&'a str, Node<'a>)> {
    let names = variables(d).into_iter().map(|(n, _)| n);
    names.map(|n| (text(n, src), n)).collect()
}

/// UnusedVariable: a local whose name never appears after its declaration, its own value
/// included, in its scope (the enclosing
/// block, closure or switch): `is_read` says whether it does after an offset. `_`, `ignore` and `ignored` are exempt, as
/// is Spock's `E e = thrown()`; so are tuple declarations
/// (`def (a, b) = f()`), where an unused part is usually deliberate, and a script's
/// top-level variables, which snippets and `evaluate`d scripts leave for the reader. The caller
/// drops the reports of a pipeline's `environment { }` entries.
/// `returned`: `d` is the last statement of a method or closure, so the value of its last
/// declarator is the return value (`Foo getFoo() { Foo foo = lookup() }`), and removing it
/// would change what is returned.
fn local(
    src: &str,
    is_read: impl Fn(&str, usize) -> bool,
    d: Node,
    returned: bool,
    options: &Options,
    v: &mut Vec<Violation>,
) {
    let all = variables(d);
    let count = all.len();
    for (i, (n, value)) in all.into_iter().enumerate() {
        let name = text(n, src);
        // `ignored` says it on purpose, as for EmptyCatchBlock
        if matches!(name, "_" | "ignore" | "ignored") {
            continue;
        }
        if returned && i + 1 == count && value.is_some() {
            continue;
        }
        // the variable isn't there yet in its own value: `def x = env.x` reads another `x`
        let after = value.unwrap_or(n).end_byte();
        if !is_read(name, after)
            && !spock_thrown(src, value)
            && !options.names("UnusedVariable", "ignoreVariableNames", name)
        {
            v.push(at(
                n,
                "UnusedVariable",
                format!(
                    "The variable {name} is never used; remove it, or use it",
                    name = quoted(name)
                ),
            ));
        }
    }
}

/// The declarations of a template's model, `modelTypes = { String title }`, by id: of a closure
/// that is assigned to that name or passed on, and holds only declarations without a value.
/// The template engine reads their names and types, and the template is written elsewhere.
fn model(src: &str, tree: &Lazy, closure: Node) -> Vec<usize> {
    let mut c = closure.walk();
    let mut all = Vec::new();
    for s in closure.named_children(&mut c).filter(|s| !s.is_extra()) {
        let mut c = s.walk();
        if s.kind() != "local_variable_declaration"
            || s.child_by_field_name("value").is_some()
            || s.named_children(&mut c)
                .any(|d| d.child_by_field_name("value").is_some())
        {
            return Vec::new();
        }
        all.push(s.id());
    }
    let is_model = !all.is_empty()
        && tree.parent(closure).is_some_and(|p| match p.kind() {
            "argument_list" | "method_invocation" | "command_chain" | "named_argument" => true,
            "assignment_expression" => p
                .child_by_field_name("left")
                .is_some_and(|l| text(l, src) == "modelTypes"),
            "variable_declarator" => p
                .child_by_field_name("name")
                .is_some_and(|l| text(l, src) == "modelTypes"),
            _ => false,
        });
    if is_model { all } else { Vec::new() }
}

/// The id of the last statement of a body, comments aside.
fn last_statement(body: Node) -> Option<usize> {
    let mut c = body.walk();
    body.named_children(&mut c)
        .filter(|s| !s.is_extra())
        .last()
        .map(|s| s.id())
}

/// Spock's `IOException e = thrown()`: the declared type is the exception expected, so the
/// variable is there for its type.
fn spock_thrown(src: &str, value: Option<Node>) -> bool {
    value.is_some_and(|v| {
        v.kind() == "method_invocation"
            && v.child_by_field_name("function")
                .is_some_and(|f| text(f, src) == "thrown")
            && v.child_by_field_name("arguments")
                .is_none_or(|a| first_named(a).is_none())
    })
}

#[cfg(test)]
mod tests {
    use crate::lint::lint;

    fn rules(src: &str, rule: &str) -> Vec<usize> {
        lint(src)
            .expect("parses")
            .into_iter()
            .filter(|v| v.rule == rule)
            .map(|v| v.line)
            .collect()
    }

    /// The name of a property, method or key isn't the variable.
    #[test]
    fn members_and_keys_are_no_uses() {
        for other in [
            "a.name",
            "a?.name",
            "a*.name",
            "a.@name",
            "a.&name",
            "A::name",
            "a.name()",
            "a.name = 1",
            "a.b\n    .name(1)",
            "[name: 1]",
            "[a: 1, name : 2]",
            "g(name: 1)",
            "g(1,\n    name: 2)",
            "this.name",
            "binding.name",
            "a.name.b",
        ] {
            let src = format!("def f() {{\n  def name = h()\n  {other}\n  g()\n}}\n");
            assert_eq!(rules(&src, "UnusedVariable"), vec![2], "{other}");
        }
        for own in [
            "g name",
            "name.a",
            "a.b(name)",
            "[(name): 1]",
            "[a: name]",
            "g(a: name)",
            "0..name",
            "0..<name",
            "a ? name : 1",
            "a ? 1 : name",
            "a ?: name",
            "[a ? name : 1]",
            "(name)",
            "name()",
            "name::a",
            "\"$name\"",
            "\"${name}\"",
            "'a.name'",
            "'name: '",
            "a.with { name = 1 }",
            "name: while (a) { }",
            "// A comment.\n  name == 1",
            "/* b. */\n  name.c()",
            "switch (a) {\n    case name: b()\n  }",
            "assert a : name",
            "a[name]",
            "a.\"$name\"",
            "for (x in name) { }",
            "g(*name)",
            "g(*: name)",
            "[*: name]",
            "a + name",
            "a = -name",
            "!name",
        ] {
            let src = format!("def f() {{\n  def name = h()\n  {own}\n  g()\n}}\n");
            assert_eq!(rules(&src, "UnusedVariable"), vec![] as Vec<usize>, "{own}");
        }
        // for a private member they are uses
        let src = "class A {\n  private int name\n  def f(a) { a.name }\n}\n";
        assert_eq!(rules(src, "UnusedPrivateField"), vec![] as Vec<usize>);
    }

    /// The extension of `@ExtendWith` can look through the class for fields of its types.
    #[test]
    fn fields_that_an_extension_finds() {
        let src = |on: &str, field: &str| format!("{on}\nclass ATest {{\n  {field}\n}}\n");
        let field = "private static final AppExtension EXT = new AppExtension(App)";
        for on in [
            "@ExtendWith(Support)",
            "@Tag('a') @ExtendWith([Support, Other])",
            "@org.junit.jupiter.api.extension.ExtendWith(Support)",
        ] {
            for field in [
                field,
                "private AppExtension<Config> ext = a()",
                "private final a.b.AppExtension ext",
            ] {
                let src = src(on, field);
                assert!(rules(&src, "UnusedPrivateField").is_empty(), "{src}");
            }
            for field in [
                "private static final App APP = new App()",
                "private def ext = new AppExtension()",
                "private List<AppExtension> all",
            ] {
                let src = src(on, field);
                assert_eq!(rules(&src, "UnusedPrivateField"), [3], "{src}");
            }
        }
        for on in ["", "@Tag('a')", "@RunWith(Support)"] {
            assert_eq!(rules(&src(on, field), "UnusedPrivateField"), [3], "{on}");
        }
        // another class's
        let src = format!("@ExtendWith(A)\nclass ATest {{\n}}\nclass B {{\n  {field}\n}}\n");
        assert_eq!(rules(&src, "UnusedPrivateField"), [5]);
    }

    /// A variable isn't there yet in its own value, so the name there is something else.
    #[test]
    fn a_name_in_the_own_value_is_no_use() {
        let src = "def f() {\n  def a = vars.get('a', env.a)\n  def b = b\n  def c = { c() }, d = c\n  def e = 1, g = e\n  String h =\n    env.h\n  g(d)\n}\n";
        assert_eq!(rules(src, "UnusedVariable"), vec![2, 3, 6]);
        // used after it
        let src = "def f() {\n  def a = env.a\n  a++\n  for (def i = i; i < 3; i++) { }\n  def b = b; g(b)\n}\n";
        assert_eq!(rules(src, "UnusedVariable"), vec![] as Vec<usize>);
    }

    /// The grammar's `$name` ends at the first letter that isn't ASCII.
    #[test]
    fn names_with_other_letters_in_a_string() {
        for text in [
            "\"$grün\"",
            "\"\"\"a $grün.b\"\"\"",
            "/$grün/",
            "\"a$grün-$b\"",
        ] {
            let src = format!("def f() {{\n  def grün = 1\n  g({text})\n  g()\n}}\n");
            assert_eq!(
                rules(&src, "UnusedVariable"),
                vec![] as Vec<usize>,
                "{text}"
            );
        }
        let src = "class A {\n  private int grün = 1\n  private getStraße() { 1 }\n  def f() { \"$this.grün $straße\" }\n}\n";
        assert_eq!(rules(src, "UnusedPrivateField"), vec![] as Vec<usize>);
        assert_eq!(rules(src, "UnusedPrivateMethod"), vec![] as Vec<usize>);
        let src = "String f(String prénom, int âge) {\n  \"$prénom $âge\"\n}\n";
        assert_eq!(rules(src, "UnusedMethodParameter"), vec![] as Vec<usize>);
        // another name, of which that is the start or the end
        for text in ["\"$grünes\"", "\"$gr-ün\"", "\"$gr ün\"", "\"$agrün\""] {
            let src = format!("def f() {{\n  def grün = 1\n  g({text})\n  g()\n}}\n");
            assert_eq!(rules(&src, "UnusedVariable"), vec![2], "{text}");
        }
    }

    /// A name in a string ends before `²` and the like, as Groovy 2.4 to 5 read it.
    #[test]
    fn names_before_a_superscript_in_a_string() {
        for (name, text) in [
            ("m", "\"$m²\""),
            ("m", "\"${w}$m³ $w\""),
            ("m", "/$m½/"),
            ("m", "\"\"\"$m① a\"\"\""),
            ("m", "\"$m₂\""),
            ("m_1", "\"$m_1²\""),
            ("grün", "\"$grün²\""),
            ("grün", "\"$grün.b²\""),
            ("grün1", "\"$grün1²\""),
            // digits of other scripts are part of it
            ("m٣", "\"$m٣\""),
            // from Groovy 3 on it reads `mµs` here, 2.4 `m`
            ("m", "\"$mµs\""),
            ("mµs", "\"$mµs\""),
        ] {
            let src = format!("def f() {{\n  def {name} = 1\n  g({text})\n  g()\n}}\n");
            assert_eq!(
                rules(&src, "UnusedVariable"),
                vec![] as Vec<usize>,
                "{name} {text}"
            );
        }
        let src = "class A {\n  private static final int TEN = 10\n  private int getSide() { 1 }\n  def f() { \"$TEN½ $side² $this.side²\" }\n}\n";
        assert_eq!(rules(src, "UnusedPrivateField"), vec![] as Vec<usize>);
        assert_eq!(rules(src, "UnusedPrivateMethod"), vec![] as Vec<usize>);
        let src = "def area(int side) { \"$side²\" }\n";
        assert_eq!(rules(src, "UnusedMethodParameter"), vec![] as Vec<usize>);
        for text in ["\"$mm²\"", "\"m²\"", "\"$a.b² m²\""] {
            let src = format!("def f() {{\n  def ab = 1\n  g({text})\n  g()\n}}\n");
            assert_eq!(rules(&src, "UnusedVariable"), vec![2], "{text}");
        }
    }

    /// Of a template's model the engine reads the names and types.
    #[test]
    fn a_model_of_a_template() {
        for (open, close) in [
            ("modelTypes = {", "}"),
            ("def modelTypes = {", "}"),
            ("template.make {", "}"),
            ("template {", "}"),
            ("make(1, {", "})"),
            ("make(types: {", "})"),
        ] {
            let src = format!("{open}\n  String title\n  // b\n  List<String> a, b\n{close}\n");
            assert_eq!(
                rules(&src, "UnusedVariable"),
                vec![] as Vec<usize>,
                "{open}"
            );
            // with anything else in it, it is a closure like any other
            for other in ["String b = 'c'", "f()", "b = 1"] {
                let src = format!("{open}\n  String title\n  {other}\n{close}\n");
                assert!(rules(&src, "UnusedVariable").contains(&2), "{open} {other}");
            }
        }
        for open in [
            "def c = {",
            "c = {",
            "modelTypes.a = {",
            "def f() {",
            "if (a) {",
        ] {
            let src = format!("{open}\n  String title\n}}\n");
            assert_eq!(rules(&src, "UnusedVariable"), vec![2], "{open}");
        }
    }

    /// Jenkins's parser reads `def KEY = 'a'` in `environment { }` as `KEY = 'a'`.
    #[test]
    fn an_entry_of_a_pipelines_environment() {
        let env = |inside: &str| format!("environment {{\n{inside}\n}}\n");
        let of = |src: String| rules(&src, "UnusedVariable");
        let pipeline = |env: &str| format!("pipeline {{\nagent any\n{env}stages {{ }}\n}}\n");
        let entries = env(
            "def A = 'a'\nString B = 'b', C = \"${env.X}\"\nfinal String D = f()\nint E = 1\ndef F\nG = 'g'",
        );
        let none: Vec<usize> = vec![];
        assert_eq!(of(pipeline(&entries)), none);
        for stage in [
            "stage('a') {",
            "stage('a') { stages { stage('b') {",
            "stage('a') { parallel { stage('b') {",
            "stage('a') { matrix {",
        ] {
            let close = "}".repeat(stage.matches('{').count());
            let src = format!("pipeline {{\nstages {{ {stage}\n{entries}{close} }}\n}}\n");
            assert_eq!(of(src), none, "{stage}");
        }
        // a variable of a closure or `script` in it, or beside it
        for inside in [
            "A = f {\ndef x = 1\ng()\n}",
            "script {\ndef x = 1\ng()\n}",
            "def A = f {\ndef x = 1\ng()\n}",
        ] {
            assert_eq!(of(pipeline(&env(inside))), vec![5], "{inside}");
        }
        let beside = "stages { stage('a') { steps { script {\ndef x = 1\ng()\n} } } }\n";
        assert_eq!(of(format!("pipeline {{\n{beside}}}\n")), vec![3]);
        // an `environment` of something else
        for around in ["task {", "node {", "def f() {", "pipeline { a {"] {
            let close = "}".repeat(around.matches('{').count());
            let src = format!("{around}\n{}{close}\n", env("def x = 1\ng()"));
            assert_eq!(of(src), vec![3], "{around}");
        }
        assert_eq!(of(env("def x = 1\ng()")), vec![2]);
    }

    /// `case 1, name:` reads the variable, where `f(1, name: 2)` has a key.
    #[test]
    fn a_case_of_several_values_is_a_use() {
        let of = |case: &str| {
            let src = format!(
                "def f(y) {{\n  def name = 2\n  def x = switch (y) {{\n    {case}\n    default: yield 3\n  }}\n  x\n}}\n"
            );
            rules(&src, "UnusedVariable")
        };
        for case in [
            "case 1, name: yield 2",
            "case 1, 2,\n name : yield 2",
            "case name, 1: yield 2",
        ] {
            assert_eq!(of(case), vec![] as Vec<usize>, "{case}");
        }
        assert_eq!(of("case 1, 2: yield g(1, name: 2)"), vec![2]);
    }

    #[test]
    fn private_fields() {
        let src = "class A {\n  private int unused = 1\n  private int used\n  private static final long serialVersionUID = 1L\n  @Delegate private Map m\n  private String named\n  private String inString\n  int pub\n  private a, b\n  def f() { used + this.a + \"${inString}\" + new A(named: 1) }\n}\n@ToString(includeFields = true)\nclass B {\n  private int shown\n}\n";
        assert_eq!(rules(src, "UnusedPrivateField"), vec![2, 9]);
    }

    #[test]
    fn closure_parameters_with_a_generic_type_are_not_locals() {
        // #182: `{ List<String> ctx, String m -> }` parsed as a local and a lambda
        let src = "def f() {\n  def c = { List<String> ctx, String m -> m }\n  def d = { Map<String, Integer> ctx, String m, int k -> m }\n  def e = { List<String> ctx, m -> m }\n  [c, d, e]\n}\n";
        assert_eq!(rules(src, "UnusedVariable"), vec![] as Vec<usize>);
        // a real first local in a closure is still checked
        let src = "def f() {\n  def c = {\n    List<String> unused = []\n    go()\n  }\n  c\n}\n";
        assert_eq!(rules(src, "UnusedVariable"), vec![3]);
    }

    #[test]
    fn private_methods() {
        let src = "class A {\n  private void unused() { }\n  private void called() { }\n  private getThing() { 1 }\n  private boolean isOn() { true }\n  private void byPointer() { }\n  private void byName() { }\n  private void methodMissing(String n, a) { }\n  private static helper() { }\n  @PostConstruct private void init() { }\n  void unusedButPublic() { }\n  def f() {\n    called()\n    thing\n    def p = this.&byPointer\n    invokeMethod('byName', null)\n    p()\n  }\n}\n";
        assert_eq!(rules(src, "UnusedPrivateMethod"), vec![2, 5, 9]);
    }

    #[test]
    fn operator_methods_are_used_through_their_operator() {
        // each class by itself, and a script's method anywhere in it
        for (src, lines) in [
            (
                "class A {\n  private A minus(A o) { this }\n  class B {\n    private B plus(B o) { this }\n  }\n  def f(A a) { a - a + a }\n}\n",
                vec![4],
            ),
            (
                "class A {\n  private A minus(A o) { this }\n  def b = new Object() {\n    def f(A a) { a -= a }\n    private plus(o) { }\n  }\n}\nx + y\n",
                vec![5],
            ),
            // nor its type parameters
            (
                "class A<T> {\n  private int compareTo(A o) { 1 }\n}\n",
                vec![2],
            ),
            (
                "private minus(o) { }\nclass A { def f() { a - b } }\n",
                vec![],
            ),
            (
                "private minus(o) { }\nclass A { def f() { a + b } }\n",
                vec![1],
            ),
        ] {
            assert_eq!(rules(src, "UnusedPrivateMethod"), lines, "{src}");
        }
        // #256: mircomp FactorOracle, `this << item`
        let src = "class A {\n  void add(x) { this << x }\n  private void leftShift(x) { }\n  private A plus(A o) { this }\n  private A minus(A o) { this }\n  def f(A a) { a + a }\n  private void call(x) { }\n}\n";
        assert_eq!(rules(src, "UnusedPrivateMethod"), vec![5]);
        // the operator in another class doesn't count
        let src =
            "class A {\n  private void leftShift(x) { }\n}\nclass B {\n  def f(a) { a << 1 }\n}\n";
        assert_eq!(rules(src, "UnusedPrivateMethod"), vec![2]);
    }

    #[test]
    fn dynamic_member_names() {
        // glu CustomDeltaColumnDefinition: `this."groupBy_${groupBy}"`
        let src = "class A {\n  private Closure groupBy_count = { 1 }\n  private int other\n  private void parse_a() { }\n  def f(k) { this.\"groupBy_${k}\"() + \"parse_$k\"() }\n}\n";
        assert_eq!(rules(src, "UnusedPrivateField"), vec![3]);
        assert_eq!(rules(src, "UnusedPrivateMethod"), vec![] as Vec<usize>);
        // any name at all
        for call in ["getProperty(k)", "invokeMethod(k, null)", "this[k]"] {
            let src = format!("class A {{\n  private int x\n  def f(k) {{ {call} }}\n}}\n");
            assert_eq!(
                rules(&src, "UnusedPrivateField"),
                vec![] as Vec<usize>,
                "{call}"
            );
        }
        // a plain string is a plain use
        let src =
            "class A {\n  private int x\n  private int y\n  def f() { getProperty('x') }\n}\n";
        assert_eq!(rules(src, "UnusedPrivateField"), vec![3]);
        // Spock and GPars call these by name
        let src = "class S extends Specification {\n  private setup() { }\n  private void afterStart() { }\n}\n";
        assert_eq!(rules(src, "UnusedPrivateMethod"), vec![] as Vec<usize>);
    }

    #[test]
    fn a_final_local_with_no_value() {
        // grails-core AstUtils: `final ClassNode placeHolderType`, assigned in each branch
        let src = "def f(t) {\n  final ClassNode placeHolderType\n  if (t) {\n    placeHolderType = g()\n  } else {\n    placeHolderType = h()\n  }\n  use(placeHolderType)\n}\n";
        assert_eq!(rules(src, "UnusedVariable"), vec![] as Vec<usize>);
        let src = "def f() {\n  final x\n  final ClassNode y\n  final a.b.C z\n}\n";
        assert_eq!(rules(src, "UnusedVariable"), vec![2, 3, 4]);
        // metaClass reaches members by name
        let src = "class A {\n  private int x\n  def f() { this.metaClass.y = { -> 1 } }\n}\n";
        assert_eq!(rules(src, "UnusedPrivateField"), vec![] as Vec<usize>);
    }

    #[test]
    fn local_variables() {
        let src = "def f() {\n  def a = 1\n  def b = 2\n  int c = b\n  def (d, e) = g()\n  def s = 1\n  println \"$s\"\n  def x = 1\n  def k = { x }\n  k()\n  def _ = 3\n  def t\n  // t is mentioned here only\n}\nswitch (y) {\n  case 1:\n    def q = 1\n    break\n  case 2:\n    use(q)\n}\n";
        assert_eq!(rules(src, "UnusedVariable"), vec![2, 4, 12]);
        // names with `$` (groovy ValidNameTest)
        assert_eq!(
            rules(
                "def f() {\n  def $foo$foo = 1\n  def a$b = 2\n  g($foo$foo + a$b)\n  def $c = 3\n  g()\n}\n",
                "UnusedVariable"
            ),
            vec![5]
        );
        // Spock's `E e = thrown()` is there for its type; `thrown(E)` and other calls are not,
        // and `ignored` is unused on purpose
        assert_eq!(
            rules(
                "def f() {\n  IOException e = thrown()\n  def x = thrown(IOException)\n  def y = other()\n  def ignored = g()\n}\n",
                "UnusedVariable"
            ),
            vec![3, 4]
        );
        // a use before the declaration is another variable
        assert_eq!(
            rules(
                "def f(x) {\n  g(x)\n  def y = 1\n  g()\n}\n",
                "UnusedVariable"
            ),
            vec![3]
        );
        // no value: a declaration, not a call as `foo a` is (#345)
        assert_eq!(
            rules(
                "def f() {\n  String x\n  int y\n  java.util.List z\n  foo a\n  Foo b\n  b.c()\n}\n",
                "UnusedVariable"
            ),
            vec![2, 3, 4]
        );
        // every name of a declaration, each with its own value (#426)
        assert_eq!(
            rules(
                "def f() {\n  double a = 1,\n    b = 2\n  final int c = 1,\n    d = 2\n  int[] e,\n    p\n  Object h = i(),\n    j,\n    k = 1\n  E l = 1,\n    m = thrown()\n  E n = thrown(),\n    o = 1\n  g()\n}\n",
                "UnusedVariable"
            ),
            vec![2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 14]
        );
        // the first of them without a value; `foo x, y` is a call
        assert_eq!(
            rules(
                "def f() {\n  double a,\n    b\n  Foo c,\n    d = 1\n  foo e, h\n  int i, j\n  use(j)\n}\n",
                "UnusedVariable"
            ),
            vec![2, 3, 4, 5, 7]
        );
        assert_eq!(
            rules(
                "def f() {\n  int a = 1, b = a\n  use(b)\n}\ndef g() {\n  h()\n  int c = 1, d = 2\n}\n",
                "UnusedVariable"
            ),
            vec![7]
        );
        // a script's top-level variables and annotated ones (`@Field`) are left alone, and
        // a suppression is a suppression
        assert_eq!(
            rules(
                "def x = 1\n@Field def y = 1\ndef f() {\n  @SuppressWarnings('UnusedVariable') def z = 1\n  g()\n}\n",
                "UnusedVariable"
            ),
            vec![] as Vec<usize>
        );
    }

    #[test]
    fn a_declaration_that_is_the_return_value_is_not_reported() {
        // the last statement of a method that returns a value, or of a closure, is returned
        let src = "class A {\n  private Foo getFoo() {\n    Foo foo = lookup()\n  }\n  def f() {\n    def x = 1\n  }\n  int g() {\n    int d = 3 // the result\n  }\n  void v() {\n    String a = 'x'\n  }\n  def h() {\n    def y = 1\n    g()\n  }\n  def k() {\n    def p = 1, q = 2\n  }\n  A() {\n    def z = 1\n  }\n}\ndef c = { ->\n  def b = 2\n}\ndef l = { x ->\n  def e = x\n  e + 1\n  def n = 1\n}\n";
        // `void` methods, a constructor, a statement after it, the other names of the
        // declaration
        assert_eq!(rules(src, "UnusedVariable"), vec![12, 15, 19, 22]);
        // Spock features and fixtures return nothing anyone reads
        let src = "class S extends Specification {\n  def setup() {\n    def a = 1\n  }\n  def \"adds\"() {\n    expect:\n    true\n    def b = 1\n  }\n}\n";
        assert_eq!(rules(src, "UnusedVariable"), vec![3, 8]);
    }

    #[test]
    fn unused_symbols_are_linear_in_file_size() {
        // n locals in one chain of nested blocks, then n private fields and methods. Climbing
        // parents per local (tree-sitter walks down from the root for each) took minutes on
        // 4,000; a scan of the file per declaration would be quadratic too.
        let run = |n: usize| {
            let mut src = String::from("class A {\n  def g() {\n");
            for i in 0..n {
                src.push_str(&format!("    def v{i} = {i}\n    if (v{i}) {{\n"));
            }
            src.push_str(&"    }\n".repeat(n));
            src.push_str("  }\n");
            for i in 0..n {
                src.push_str(&format!(
                    "  private int f{i}\n  private void m{i}() {{ }}\n"
                ));
            }
            src.push_str("}\n");
            let vs = lint(&src).expect("parses");
            let count = |r: &str| vs.iter().filter(|v| v.rule == r).count();
            assert_eq!(count("UnusedPrivateField"), n);
            assert_eq!(count("UnusedPrivateMethod"), n);
            assert_eq!(count("UnusedVariable"), 0);
        };
        // n blocks deep, within `lint::MAX_DEPTH`
        crate::scaling::assert_scales_up_to("unused symbols", run, 300, 1_200, 4, 8);
    }

    #[test]
    fn names_of_one_declaration_are_read_once() {
        // a declaration of n names, each a String that `<<` is used on
        let run = |n: usize| {
            let all = |f: &str| {
                let names = (0..n).map(|i| f.replace('#', &i.to_string()));
                names.collect::<Vec<_>>()
            };
            let mut src = format!("String {}\n", all("s# = 'a'").join(", "));
            src.push_str(&format!("static {}\n", all("t# = 'a'").join(", ")));
            src.push_str(&all("s# << 'b'\nt# << 'b'\n").concat());
            src.push_str(&format!(
                "g()\ndef f() {{\n  int {}\n",
                all("v# = #").join(", ")
            ));
            src.push_str("  g()\n}\n");
            let vs = lint(&src).expect("parses");
            let count = |r: &str| vs.iter().filter(|v| v.rule == r).count();
            assert_eq!(count("UnusedVariable"), n);
            assert_eq!(count("StringLeftShiftDiscarded"), 2 * n);
        };
        crate::scaling::assert_scales_up_to("names of a declaration", run, 300, 1_200, 4, 8);
    }

    #[test]
    fn annotations_of_a_class_are_read_once() {
        // not for each private field, in a class with as many annotations
        let run = |n: usize| {
            let marks = "@B\n".repeat(n);
            let fields: String = (0..n).map(|i| format!("private a{i}\n")).collect();
            let vs = lint(&format!("{marks}class A {{\n{fields}}}\n")).expect("parses");
            let unused = vs.iter().filter(|v| v.rule == "UnusedPrivateField");
            assert_eq!(unused.count(), n);
        };
        crate::scaling::assert_scales_up_to("annotated class", run, 125, 2_000, 4, 8);
    }
}
