//! The walk shared by the CodeNarc rules that are grouped by theme (`exceptions`,
//! `concurrency`, ...): one pass over the nodes any of them asks for, which keeps the
//! declarations, closures and loops around the current node on a stack. A rule reads that
//! stack instead of climbing parents, which costs tree-sitter a walk from the root each time.

#[cfg(test)]
use super::Rule;
use super::ast::{has_modifier, operator};
use super::{
    Violation, calls, concurrency, design, exceptions, import_has, import_name, logging, security,
    serialization,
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
    design::RULES,
    calls::RULES,
];

/// Whether `rule` is one of `PARTS`, for the tests that list all that other rules report.
#[cfg(test)]
pub(super) fn themed(rule: &str) -> bool {
    PARTS.iter().copied().flatten().any(|r| r.name == rule)
}

/// Rules CodeNarc doesn't run on `*Test.groovy`, `*Spec.groovy` and the like, and neither
/// does groovyfmt.
#[cfg(test)]
pub(super) const NOT_IN_TESTS: &[&str] = &["FileCreateTempFile", "InsecureRandom", "UnusedObject"];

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
    "annotation",
    "return_statement",
    "assignment_expression",
    "binary_expression",
    "unary_expression",
    "array_creation_expression",
    "local_variable_declaration",
    "map_entry",
    "named_argument",
    "number_literal",
    "string_literal",
];

/// What the rules know about the node they look at besides the node.
pub(super) struct Cx<'t, 'c> {
    pub src: &'t str,
    /// The nodes around it that open a scope (`opens_scope`), outermost first.
    pub around: &'c [Node<'t>],
    nodes: &'c [Node<'t>],
    path: &'c Path,
    file: &'c File<'t>,
}

/// What the rules look up more than once in a file, worked out the first time.
#[derive(Default)]
struct File<'t> {
    imported: OnceCell<HashMap<&'t str, String>>,
    /// The fields of each class asked about, by the class's node id.
    fields: RefCell<HashMap<usize, HashMap<&'t str, Node<'t>>>>,
    /// The parameters and variables of each method asked about, by its node id.
    locals: RefCell<HashMap<usize, HashSet<&'t str>>>,
    /// The closures seen so far that a filtering method such as `findAll` calls.
    filters: RefCell<HashSet<usize>>,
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
                | "annotation"
        )
}

/// The kinds whose code a `return` leaves.
fn returns(kind: &str) -> bool {
    is_function(kind) || matches!(kind, "closure" | "lambda_expression")
}

impl<'t> Cx<'t, '_> {
    /// The innermost type declaration around the node, unless an anonymous class is closer.
    pub fn class(&self) -> Option<Node<'t>> {
        self.around
            .iter()
            .rev()
            .find(|n| {
                is_type(n.kind())
                    || (n.kind() == "object_creation_expression"
                        && n.child_by_field_name("body").is_some())
            })
            .copied()
            .filter(|n| is_type(n.kind()))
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

    /// The scopes around the node that run with it: up to the closure, lambda, method or
    /// class it is in, that one included, innermost first.
    pub fn frame(&self) -> impl Iterator<Item = Node<'t>> + '_ {
        let mut done = false;
        self.around.iter().rev().copied().take_while(move |n| {
            let go = !done;
            done |= is_type(n.kind())
                || is_function(n.kind())
                || matches!(n.kind(), "closure" | "lambda_expression");
            go
        })
    }

    /// Whether `t`, a type as written, is the JDK class `package.name`: by its full name, or
    /// by its simple name when the file doesn't import another class of that name.
    pub fn is_jdk(&self, t: &str, package: &str, name: &str) -> bool {
        match t.rsplit_once('.') {
            Some((p, n)) => n == name && p == package,
            None => {
                t == name
                    && self
                        .imported()
                        .get(name)
                        .is_none_or(|full| full.rsplit_once('.').is_some_and(|(p, _)| p == package))
            }
        }
    }

    /// The declaration of the field or property `name` that the name means where the node
    /// is, if no local hides it: of the class it is in, or of one around that.
    pub fn field(&self, name: &str) -> Option<Node<'t>> {
        let mut all = self.file.fields.borrow_mut();
        self.around
            .iter()
            .rev()
            .filter(|n| is_type(n.kind()) || n.kind() == "object_creation_expression")
            .find_map(|class| {
                let fields = all.entry(class.id()).or_insert_with(|| {
                    members(*class)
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

    /// Whether `method` has a parameter or variable `name` anywhere in it.
    pub fn declares(&self, method: Node<'t>, name: &str) -> bool {
        let mut all = self.file.locals.borrow_mut();
        let names = all.entry(method.id()).or_insert_with(|| {
            let mut names = HashSet::new();
            crate::preorder(method, |x| {
                match x.kind() {
                    "local_variable_declaration" | "multi_assignment_declaration" => {
                        let all = super::unused::declarators(self.src, x);
                        names.extend(all.into_iter().map(|(name, _)| name));
                    }
                    "formal_parameter" | "closure_parameter" => {
                        names.insert(name_of(self.src, x));
                    }
                    _ => {}
                }
                true
            });
            names
        });
        names.contains(name)
    }

    /// Notes that a filtering method such as `findAll` calls `closure`.
    pub fn mark_filter(&self, closure: Node) {
        self.file.filters.borrow_mut().insert(closure.id());
    }

    /// Whether `name` is here the parameter of a closure `mark_filter` was told of.
    pub fn filter_parameter(&self, name: &str) -> bool {
        let filters = self.file.filters.borrow();
        if filters.is_empty() {
            return false;
        }
        let owner = self.around.iter().rev().find(|a| {
            a.kind() == "closure" && {
                let mut c = a.walk();
                let params = a
                    .named_children(&mut c)
                    .find(|k| k.kind() == "closure_parameters");
                match params {
                    None => name == "it",
                    Some(ps) => {
                        let mut c = ps.walk();
                        ps.named_children(&mut c)
                            .any(|p| name_of(self.src, p) == name)
                    }
                }
            }
        });
        owner.is_some_and(|c| filters.contains(&c.id()))
    }

    /// The full name of the class the file imports as `name`.
    pub fn imported_as(&self, name: &str) -> Option<&str> {
        self.imported().get(name).map(String::as_str)
    }

    /// Whether the file imports every class of some package.
    pub fn imports_a_package(&self) -> bool {
        self.nodes
            .iter()
            .any(|n| n.kind() == "import_declaration" && import_has(*n, ".*"))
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

/// `nodes`: the nodes of the kinds in `KINDS`, in preorder; `leaves`: those that can hold a
/// name (`unused::LEAVES`).
pub(super) fn check(
    path: &Path,
    src: &str,
    nodes: &[Node],
    leaves: &[Node],
    v: &mut Vec<Violation>,
) {
    let file = File::default();
    let mut around: Vec<Node> = Vec::new();
    // the methods and closures that return something, each with its `return`s, and which of
    // them (if it is there yet) each method or closure around the node is
    let mut functions: Vec<(Node, Vec<Node>)> = Vec::new();
    let mut open: Vec<(Node, Option<usize>)> = Vec::new();
    let mut parameters = Vec::new();
    for &n in nodes {
        while around
            .last()
            .is_some_and(|a| a.end_byte() <= n.start_byte())
        {
            if around.pop().is_some_and(|a| returns(a.kind())) {
                open.pop();
            }
        }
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
                    calls::call(&cx, n, object, name, v);
                }
            }
            "object_creation_expression" => {
                concurrency::new(&cx, n, v);
                security::new(&cx, n, v);
                calls::new(&cx, n, v);
            }
            "interface_declaration"
            | "trait_declaration"
            | "enum_declaration"
            | "record_declaration" => design::types(&cx, n, v),
            "class_declaration" => {
                design::types(&cx, n, v);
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
                calls::declaration(&cx, n, v);
            }
            "method_declaration" | "constructor_declaration" => {
                concurrency::method(&cx, n, v);
                security::method(&cx, n, v);
                serialization::method(&cx, n, v);
                design::method(&cx, n, v);
                design::parameters(&cx, n, &mut parameters);
            }
            "synchronized_statement" => concurrency::synchronized(&cx, n, v),
            "while_statement" | "for_statement" => concurrency::busy_wait(&cx, n, v),
            "if_statement" => concurrency::double_checked(&cx, n, v),
            "import_declaration" => calls::import(&cx, n, v),
            "local_variable_declaration" => calls::declaration(&cx, n, v),
            "assignment_expression" if operator(n) == "=" => {
                security::assignment(&cx, n, v);
                design::assignment(&cx, n, v);
                calls::assignment(&cx, n, v);
            }
            "binary_expression" => calls::binary(n, v),
            "unary_expression" => calls::unary(n, v),
            "array_creation_expression" => calls::array(&cx, n, v),
            "map_entry" | "named_argument" => calls::entry(n, v),
            "number_literal" => calls::number(&cx, n, v),
            "string_literal" => calls::string(&cx, n, v),
            "return_statement" => {
                if let Some((f, at)) = open.last_mut() {
                    let at = *at.get_or_insert_with(|| {
                        functions.push((*f, Vec::new()));
                        functions.len() - 1
                    });
                    functions[at].1.push(n);
                }
            }
            _ => {}
        }
        if opens_scope(kind) {
            around.push(n);
            if returns(kind) {
                open.push((n, None));
            }
        }
    }
    let cx = Cx {
        src,
        around: &[],
        nodes,
        path,
        file: &file,
    };
    for (f, returned) in &functions {
        design::returns(&cx, *f, returned, v);
    }
    calls::obsolete(&cx, leaves, v);
    design::unused_parameters(src, &parameters, leaves, v);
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
}
