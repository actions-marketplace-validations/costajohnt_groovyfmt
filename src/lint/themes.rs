//! The walk shared by the CodeNarc rules that are grouped by theme (`exceptions`,
//! `concurrency`, ...): one pass over the nodes any of them asks for, which keeps the
//! declarations, closures and loops around the current node on a stack. A rule reads that
//! stack instead of climbing parents, which costs tree-sitter a walk from the root each time.

#[cfg(test)]
use super::Rule;
use super::ast::{has_modifier, operator};
use super::{
    Violation, concurrency, exceptions, import_has, import_name, logging, security, serialization,
};
use crate::text;
use std::cell::{OnceCell, RefCell};
use std::collections::{HashMap, HashSet};
use std::path::Path;
use tree_sitter::Node;

/// Every theme's rules, for the tests that go over them.
#[cfg(test)]
pub(super) const PARTS: &[&[Rule]] = &[
    exceptions::RULES,
    concurrency::RULES,
    security::RULES,
    serialization::RULES,
    logging::RULES,
];

/// Whether `rule` is one of `PARTS`, for the tests that list all that other rules report.
#[cfg(test)]
pub(super) fn themed(rule: &str) -> bool {
    PARTS.iter().copied().flatten().any(|r| r.name == rule)
}

/// Rules CodeNarc doesn't run on `*Test.groovy`, `*Spec.groovy` and the like, and neither
/// does groovyfmt.
#[cfg(test)]
pub(super) const NOT_IN_TESTS: &[&str] = &["FileCreateTempFile", "InsecureRandom"];

/// The node kinds `check` looks at.
pub(super) const KINDS: &[&str] = &[
    "class_declaration",
    "interface_declaration",
    "trait_declaration",
    "enum_declaration",
    "record_declaration",
    "method_declaration",
    "constructor_declaration",
    "field_declaration",
    "closure",
    "lambda_expression",
    "while_statement",
    "do_while_statement",
    "for_statement",
    "synchronized_statement",
    "catch_clause",
    "throw_statement",
    "if_statement",
    "method_invocation",
    "command_chain",
    "object_creation_expression",
    "import_declaration",
    "assignment_expression",
];

/// What the rules know about the node they look at besides the node.
pub(super) struct Cx<'t, 'c> {
    pub src: &'t str,
    /// The scopes around it, outermost first.
    around: &'c [Scope<'t>],
    nodes: &'c [Node<'t>],
    path: &'c Path,
    file: &'c File<'t>,
}

/// A node that opens a scope (`opens_scope`), with what the rules ask of the scopes around
/// it. Each is worked out from the scope around it, so that no rule goes over the stack for
/// every node.
#[derive(Clone, Copy)]
struct Scope<'t> {
    node: Node<'t>,
    /// The innermost class, an anonymous one included: its place on the stack.
    class: Option<usize>,
    /// The closure, lambda, method or class whose code this runs with.
    frame: Option<Node<'t>>,
    /// Whether that code is here in a `synchronized` block, and in a loop.
    locked: bool,
    looped: bool,
    /// Whether this is in a constructor of the innermost class.
    constructor: bool,
}

impl<'t> Scope<'t> {
    fn new(src: &str, node: Node<'t>, stack: &[Scope<'t>]) -> Scope<'t> {
        let kind = node.kind();
        let mut s = stack.last().copied().unwrap_or(Scope {
            node,
            class: None,
            frame: None,
            locked: false,
            looped: false,
            constructor: false,
        });
        s.node = node;
        let anonymous =
            kind == "object_creation_expression" && node.child_by_field_name("body").is_some();
        if is_function(kind) && !s.constructor {
            s.constructor = s.class.is_some_and(|c| {
                is_type(stack[c].node.kind()) && name_of(src, stack[c].node) == name_of(src, node)
            });
        }
        if is_type(kind) || anonymous {
            s.class = Some(stack.len());
            s.constructor = false;
        }
        if is_type(kind) || returns(kind) {
            s.frame = Some(node);
            s.locked = false;
            s.looped = false;
        }
        s.locked |= kind == "synchronized_statement";
        s.looped |= matches!(
            kind,
            "while_statement" | "do_while_statement" | "for_statement"
        );
        s
    }
}

/// What the rules look up more than once in a file, worked out the first time.
#[derive(Default)]
struct File<'t> {
    imported: OnceCell<HashMap<&'t str, String>>,
    /// Where each `throw` starts, in order.
    throws: OnceCell<Vec<usize>>,
    /// The fields of each class asked about, by the class's node id.
    fields: RefCell<HashMap<usize, HashMap<&'t str, Node<'t>>>>,
    /// The classes with a logger so far.
    loggers: RefCell<HashSet<usize>>,
}

fn is_type(kind: &str) -> bool {
    matches!(
        kind,
        "class_declaration"
            | "interface_declaration"
            | "trait_declaration"
            | "enum_declaration"
            | "record_declaration"
    )
}

fn is_function(kind: &str) -> bool {
    matches!(kind, "method_declaration" | "constructor_declaration")
}

/// The kinds that `Cx::around` holds.
fn opens_scope(kind: &str) -> bool {
    is_type(kind)
        || is_function(kind)
        || matches!(
            kind,
            "closure"
                | "lambda_expression"
                | "while_statement"
                | "do_while_statement"
                | "for_statement"
                | "synchronized_statement"
                | "object_creation_expression"
        )
}

/// The kinds whose code runs on its own.
fn returns(kind: &str) -> bool {
    is_function(kind) || matches!(kind, "closure" | "lambda_expression")
}

impl<'t> Cx<'t, '_> {
    /// The innermost type declaration around the node, unless an anonymous class is closer.
    pub fn class(&self) -> Option<Node<'t>> {
        self.classes().next().filter(|n| is_type(n.kind()))
    }

    /// The classes around the node, anonymous ones included, innermost first.
    pub fn classes(&self) -> impl Iterator<Item = Node<'t>> + '_ {
        let of = |i: usize| self.around[..i].last().and_then(|s| s.class);
        std::iter::successors(of(self.around.len()), move |&c| of(c)).map(|c| self.around[c].node)
    }

    /// The closure, lambda, method or class that the node runs with.
    pub fn frame(&self) -> Option<Node<'t>> {
        self.around.last()?.frame
    }

    /// Whether the node is in a `synchronized` block of its frame.
    pub fn locked(&self) -> bool {
        self.around.last().is_some_and(|s| s.locked)
    }

    /// Whether the node is in a loop of its frame.
    pub fn looped(&self) -> bool {
        self.around.last().is_some_and(|s| s.looped)
    }

    /// Whether the node is in a constructor of the class it is in.
    pub fn in_constructor(&self) -> bool {
        self.around.last().is_some_and(|s| s.constructor)
    }

    /// Whether `n` has a `throw` in it.
    pub fn throws(&self, n: Node) -> bool {
        let all = self.file.throws.get_or_init(|| {
            let throws = self.nodes.iter().filter(|n| n.kind() == "throw_statement");
            throws.map(|n| n.start_byte()).collect()
        });
        let next = all.partition_point(|&t| t < n.start_byte());
        all.get(next).is_some_and(|&t| t < n.end_byte())
    }

    /// Notes that the class around the node has a logger; whether it had one before.
    pub fn another_logger(&self) -> bool {
        let class = self.classes().next().map_or(0, |c| c.id());
        !self.file.loggers.borrow_mut().insert(class)
    }

    /// Whether the file is one CodeNarc takes for a test by its name.
    pub fn in_test_file(&self) -> bool {
        self.path
            .file_name()
            .and_then(|f| f.to_str())
            .and_then(|f| f.strip_suffix(".groovy"))
            .is_some_and(|f| {
                ["Spec", "Test", "Tests", "TestCase"]
                    .iter()
                    .any(|e| f.ends_with(e))
            })
    }

    /// Whether `t`, a type as written, is the JDK class `package.name`: by its full name, or
    /// by its simple name when the file doesn't import another class of that name.
    pub fn is_jdk(&self, t: &str, package: &str, name: &str) -> bool {
        if t == name {
            let other = self.imported().get(name);
            return other
                .is_none_or(|full| full.rsplit_once('.').is_some_and(|(p, _)| p == package));
        }
        // `t` can be a long expression, so no search in it
        t.strip_suffix(name).and_then(|p| p.strip_suffix('.')) == Some(package)
    }

    /// The declaration of the field or property `name` that the name means where the node
    /// is, if no local hides it: of the class it is in, or of one around that.
    pub fn field(&self, name: &str) -> Option<Node<'t>> {
        let mut all = self.file.fields.borrow_mut();
        self.classes().find_map(|class| {
            let fields = all.entry(class.id()).or_insert_with(|| {
                members(class)
                    .into_iter()
                    .filter(|m| m.kind() == "field_declaration")
                    .flat_map(|m| {
                        super::unused::declarators(self.src, m)
                            .into_iter()
                            .map(move |(name, _)| (name, m))
                    })
                    .collect()
            });
            fields.get(name).copied()
        })
    }

    /// The class each simple name means by a single-class import.
    fn imported(&self) -> &HashMap<&'t str, String> {
        self.file.imported.get_or_init(|| {
            self.nodes
                .iter()
                .filter(|n| n.kind() == "import_declaration")
                .filter(|n| !import_has(**n, "static") && !import_has(**n, ".*"))
                .map(|n| {
                    let (full, simple) = import_name(*n, self.src);
                    (simple, full)
                })
                .collect()
        })
    }
}

/// A type as written, less its type arguments and any spaces: `List` for `List<String>`.
pub(super) fn type_name(src: &str, t: Node) -> String {
    let t = t.child_by_field_name("base").unwrap_or(t);
    text(t, src).split_whitespace().collect()
}

/// The types a declaration names in its `extends` or `implements` clause (`clause` is the
/// grammar's kind for it), as `type_name` gives them.
pub(super) fn named_types(src: &str, decl: Node, clause: &str) -> Vec<String> {
    let mut c = decl.walk();
    let mut out = Vec::new();
    for k in decl.children(&mut c).filter(|k| k.kind() == clause) {
        let mut c = k.walk();
        out.extend(
            k.named_children(&mut c)
                .filter(|t| t.kind().ends_with("type") || t.kind() == "type_identifier")
                .map(|t| type_name(src, t)),
        );
    }
    out
}

pub(super) fn name_of<'t>(src: &'t str, n: Node) -> &'t str {
    n.child_by_field_name("name").map_or("", |x| text(x, src))
}

/// The members of a type declaration's body.
pub(super) fn members<'t>(decl: Node<'t>) -> Vec<Node<'t>> {
    decl.child_by_field_name("body").map_or_else(Vec::new, |b| {
        let mut c = b.walk();
        b.named_children(&mut c).collect()
    })
}

/// A method call: what it is called on, and its name. `None` for a call without a plain name.
pub(super) fn called<'s, 't>(src: &'s str, n: Node<'t>) -> Option<(Option<Node<'t>>, &'s str)> {
    let f = match n.kind() {
        "method_invocation" => n.child_by_field_name("function")?,
        "command_chain" => n.child_by_field_name("receiver")?,
        _ => return None,
    };
    let member = |field| {
        let m = f
            .child_by_field_name(field)
            .filter(|m| m.kind() == "identifier")?;
        Some((f.child_by_field_name("object"), text(m, src)))
    };
    match f.kind() {
        "identifier" => Some((None, text(f, src))),
        "field_access" => member("field"),
        "safe_navigation_expression" => member("property"),
        _ => None,
    }
}

/// The arguments of a call or a `new`, a closure after the parentheses included. Named ones
/// are listed one by one.
pub(super) fn arguments<'t>(n: Node<'t>) -> Vec<Node<'t>> {
    let mut c = n.walk();
    if n.kind() == "command_chain" {
        return n.children_by_field_name("argument", &mut c).collect();
    }
    let mut out = Vec::new();
    if let Some(a) = n.child_by_field_name("arguments") {
        let mut c = a.walk();
        out.extend(
            a.named_children(&mut c)
                .filter(|x| !x.kind().contains("comment")),
        );
    }
    out.extend(n.child_by_field_name("closure"));
    out
}

/// The statements of a block, without comments.
pub(super) fn block_statements<'t>(b: Node<'t>) -> Vec<Node<'t>> {
    let mut c = b.walk();
    b.named_children(&mut c)
        .filter(|s| !s.kind().contains("comment"))
        .collect()
}

/// Whether a field is a constant or a variable of the class, not of its instances.
pub(super) fn is_static(field: Node) -> bool {
    has_modifier(field, "static")
}

/// `nodes`: the nodes of the kinds in `KINDS`, in preorder.
pub(super) fn check(path: &Path, src: &str, nodes: &[Node], v: &mut Vec<Violation>) {
    let file = File::default();
    let mut around: Vec<Scope> = Vec::new();
    for &n in nodes {
        while around
            .pop_if(|s| s.node.end_byte() <= n.start_byte())
            .is_some()
        {}
        let cx = Cx {
            src,
            around: &around,
            nodes,
            path,
            file: &file,
        };
        let kind = n.kind();
        match kind {
            "method_invocation" | "command_chain" => {
                if let Some((object, name)) = called(src, n) {
                    concurrency::call(&cx, n, object, name, v);
                    security::call(&cx, n, object, name, v);
                    logging::call(n, name, v);
                }
            }
            "object_creation_expression" => {
                concurrency::new(&cx, n, v);
                security::new(&cx, n, v);
            }
            "class_declaration" => {
                exceptions::class(&cx, n, v);
                concurrency::class(&cx, n, v);
                serialization::class(&cx, n, v);
            }
            "catch_clause" => {
                exceptions::catch(&cx, n, v);
                logging::catch(&cx, n, v);
            }
            "throw_statement" => exceptions::throw(&cx, n, v),
            "field_declaration" => {
                concurrency::field(&cx, n, v);
                security::field(&cx, n, v);
                serialization::field(&cx, n, v);
                logging::field(&cx, n, v);
            }
            "method_declaration" | "constructor_declaration" => {
                concurrency::method(&cx, n, v);
                security::method(&cx, n, v);
                serialization::method(&cx, n, v);
            }
            "assignment_expression" if operator(n) == "=" => security::assignment(&cx, n, v),
            "synchronized_statement" => concurrency::synchronized(&cx, n, v),
            "while_statement" | "for_statement" => concurrency::busy_wait(&cx, n, v),
            "if_statement" => concurrency::double_checked(&cx, n, v),
            _ => {}
        }
        if opens_scope(kind) {
            around.push(Scope::new(src, n, &around));
        }
    }
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;

    /// The lines `rule` reports in `src`.
    pub fn lines(src: &str, rule: &str) -> Vec<usize> {
        lines_in("", src, rule)
    }

    /// The lines `rule` reports in `src` as the file `name`.
    pub fn lines_in(name: &str, src: &str, rule: &str) -> Vec<usize> {
        crate::lint::lint_file(Path::new(name), src)
            .expect("parses")
            .into_iter()
            .filter(|v| v.rule == rule)
            .map(|v| v.line)
            .collect()
    }

    #[test]
    fn themed_rules_are_linear_in_file_size() {
        // each scope reads the stack around it, and each class its members
        let run = |n: usize| {
            let m = "  static DateFormat f = null\n  synchronized void m() { if (x == null) { synchronized (a) { while (b) { sleep 1 } } } }\n  int getA() { try { g(this) } catch (Exception e) { return null } }\n";
            let src = format!("class A {{\n{}}}\n", m.repeat(n));
            std::hint::black_box(crate::lint::lint(&src).expect("parses"));
        };
        crate::scaling::assert_scales_up_to("members of a class", run, 250, 16_000, 4, 8);
    }

    #[test]
    fn themed_rules_are_linear_in_one_expression_or_block() {
        // these rules alone: others climb from each node
        let lint = |src: &str| {
            let tree = crate::parse(src);
            let mut nodes = Vec::new();
            crate::preorder(tree.root_node(), |n| {
                if KINDS.contains(&n.kind()) {
                    nodes.push(n);
                }
                true
            });
            let mut v = Vec::new();
            check(Path::new("A.groovy"), src, &nodes, &mut v);
            std::hint::black_box(v);
        };
        let closures = |n: usize| {
            let (open, close) = (
                "a { synchronized (b) { c = d(this)\n".repeat(n),
                "} }".repeat(n),
            );
            lint(&format!("class A {{\nA() {{\n{open}{close}\n}}\n}}\n"));
        };
        crate::scaling::assert_scales_up_to("closures in closures", closures, 50, 800, 4, 8);
        let loggers = |n: usize| {
            let f = "  private static final Logger a = LoggerFactory.getLogger(A)\n";
            lint(&format!("class A {{\n{}}}\n", f.repeat(n)));
        };
        crate::scaling::assert_scales_up_to("loggers in a class", loggers, 250, 16_000, 4, 8);
    }
}
