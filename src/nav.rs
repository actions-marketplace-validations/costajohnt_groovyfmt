//! Navigation between the uses of a Jenkins shared library step and the file that defines it.
//!
//! `vars/deployApp.groovy` defines the step `deployApp`, so a use needs no type inference,
//! only the answer to "is this name the step here, or something else of that name?". Where the
//! file alone can't tell, the answer is no: a missing answer costs a search, a wrong one costs
//! trust. Offsets are bytes of the text; nothing here knows of the Language Server Protocol,
//! nor reads a file (`lint::Projects::step_files` finds them).

use crate::lint::ast::{annotations, is_comment, params};
use crate::lint::{MAX_DEPTH, library_step};
use crate::{parse, preorder_depth, text};
use std::collections::HashSet;
use std::ops::Range;
use std::path::Path;
use tree_sitter::Node;

/// What a name in a script stands for.
#[derive(Debug, PartialEq, Eq)]
pub struct Target {
    /// The step: `vars/<step>.groovy` defines it.
    pub step: String,
    /// The method named, for `rollback` in `deployApp.rollback()`; `None` for the step itself,
    /// which is its `call` methods.
    pub method: Option<String>,
}

/// What the name at the byte offset `at` of `src`, the text of the file at `path`, stands for
/// if it is a use of a step, or a method of the step that the file defines. Whether there is
/// such a step is for the caller to find out. `None` for anything else, and in a file that
/// doesn't parse, where a declaration may hide.
///
/// `is_step` tells whether a name is a step's: a call of the file's own method of that name
/// may then be of either, by the types of its arguments.
pub fn target(path: &Path, src: &str, at: usize, is_step: impl Fn(&str) -> bool) -> Option<Target> {
    if !may_call(path) {
        return None;
    }
    let tree = parse(src);
    let root = tree.root_node();
    if root.has_error() {
        return None;
    }
    // a cursor right after a name is on it too
    let name = [Some(at), at.checked_sub(1)]
        .into_iter()
        .flatten()
        .filter_map(|i| root.descendant_for_byte_range(i, i + 1))
        .find(|n| n.kind() == "identifier")?;
    let target = |step: &str, method: Option<&str>| Target {
        step: step.to_string(),
        method: method.filter(|m| *m != "call").map(str::to_string),
    };
    let (step, method) = match object(name) {
        Some(o) => (o, Some(text(name, src))),
        None => (name, None),
    };
    let word = word(step, step.parent(), src);
    if method.is_none()
        && library_step(path)
        && let Some(own) = path.file_stem().and_then(|s| s.to_str())
        && (declarations(root, src, word).contains(&name)
            || own_calls(root, src, word).iter().any(|u| u.name == name) && !is_step(word))
    {
        return Some(target(own, Some(word)));
    }
    uses(root, src, word, false)
        .iter()
        .any(|u| u.name == step)
        .then(|| target(word, method))
}

/// Whether the file at `path` can call a step. A build script can't: it runs in Gradle.
pub fn may_call(path: &Path) -> bool {
    path.extension().is_none_or(|e| e != "gradle")
}

/// Whether the word `name` is anywhere in `src`: without it there are no `references`.
pub fn mentions(src: &str, name: &str) -> bool {
    let in_word = |c: char| c.is_alphanumeric() || c == '_';
    src.match_indices(name)
        .any(|(i, _)| !src[..i].ends_with(in_word) && !src[i + name.len()..].starts_with(in_word))
}

/// The uses of `target` in a file whose text is `src`, in order: for a step, of the step
/// itself, also as `deployApp` in `deployApp.rollback()`. `own`: the file is the one defining
/// it, whose methods call each other by name (and no step has the method's name). `None` if
/// the file doesn't parse.
pub fn references(src: &str, target: &Target, own: bool) -> Option<Vec<Range<usize>>> {
    let tree = parse(src);
    let root = tree.root_node();
    if root.has_error() {
        return None;
    }
    let mut found = uses(root, src, &target.step, false);
    if let Some(method) = &target.method {
        found = found.into_iter().filter_map(member).collect();
        found.retain(|m| text(m.name, src) == method);
    }
    if own {
        found.extend(own_calls(
            root,
            src,
            target.method.as_deref().unwrap_or("call"),
        ));
    }
    let mut out: Vec<_> = found
        .into_iter()
        // without the `$` of `"$name"` (`word`)
        .map(|u| u.name.end_byte() - word(u.name, u.parent, src).len()..u.name.end_byte())
        .collect();
    out.sort_by_key(|r| r.start);
    Some(out)
}

/// Where the top-level methods called `name` of a step's file, whose text is `src`, have their
/// names. None in a file that doesn't parse.
pub fn methods(src: &str, name: &str) -> Vec<Range<usize>> {
    let tree = parse(src);
    let root = tree.root_node();
    if root.has_error() {
        return Vec::new();
    }
    declarations(root, src, name)
        .iter()
        .map(Node::byte_range)
        .collect()
}

/// The signatures of the top-level methods called `name` of a step's file, as `src` has them,
/// without annotations: `def call(Map args = [:], Closure body)`.
pub fn signatures(src: &str, name: &str) -> Vec<String> {
    let tree = parse(src);
    let root = tree.root_node();
    if root.has_error() {
        return Vec::new();
    }
    let signature = |name: &Node| {
        let m = name.parent()?;
        let mut c = m.walk();
        let start = m
            .children(&mut c)
            .find(|n| n.kind() != "annotation" && !is_comment(*n))?
            .start_byte();
        let end = m.child_by_field_name("parameters")?.end_byte();
        src.get(start..end).map(str::to_string)
    };
    declarations(root, src, name)
        .iter()
        .filter_map(signature)
        .collect()
}

/// The names of the top-level methods called `name`.
fn declarations<'a>(root: Node<'a>, src: &str, name: &str) -> Vec<Node<'a>> {
    let mut c = root.walk();
    root.named_children(&mut c)
        .filter(|m| m.kind() == "method_declaration")
        .filter_map(|m| m.child_by_field_name("name"))
        .filter(|n| text(*n, src) == name)
        .collect()
}

/// The calls of the file's own top-level methods called `name` by that name alone, with as
/// many arguments as one of them takes. With another number the call is of a step: Groovy
/// looks for one when no method fits, so `def checkout() { checkout scm }` calls Jenkins's.
fn own_calls<'a>(root: Node<'a>, src: &str, name: &str) -> Vec<Use<'a>> {
    let takes: Vec<_> = declarations(root, src, name)
        .into_iter()
        .filter_map(|n| n.parent())
        .map(parameter_counts)
        .collect();
    if takes.is_empty() {
        return Vec::new();
    }
    let takes = joined(takes);
    let mut calls = uses(root, src, name, true);
    calls.retain(|u| {
        argument_count(u).is_some_and(|given| match given {
            Some(given) => within(&takes, given),
            None => true,
        })
    });
    calls
}

/// `ranges` in order, with those that touch made one, for `within`.
fn joined(mut ranges: Vec<Range<usize>>) -> Vec<Range<usize>> {
    ranges.sort_by_key(|r| r.start);
    ranges.dedup_by(|b, a| {
        let joined = b.start <= a.end;
        if joined {
            a.end = a.end.max(b.end);
        }
        joined
    });
    ranges
}

/// Whether `at` is in one of the `joined` ranges, by binary search.
fn within(ranges: &[Range<usize>], at: usize) -> bool {
    let i = ranges.partition_point(|r| r.start <= at);
    i > 0 && at < ranges[i - 1].end
}

/// How many arguments the method `m` can be called with.
fn parameter_counts(m: Node) -> Range<usize> {
    let params = params(m);
    let optional = params
        .iter()
        .filter(|p| p.child_by_field_name("default").is_some())
        .count();
    let least = params.len() - optional;
    let varargs = params
        .last()
        .and_then(|p| p.child_by_field_name("type"))
        .is_some_and(|t| matches!(t.kind(), "varargs_type" | "array_type"));
    match (varargs, least) {
        (true, _) => least.saturating_sub(1)..usize::MAX,
        // `f()` calls `f(x)` with a null
        (false, 1) => 0..params.len() + 1,
        _ => least..params.len() + 1,
    }
}

/// How many arguments the call of the name `u` has, `Some(None)` if only running it can tell;
/// `None` if it isn't called.
fn argument_count(u: &Use) -> Option<Option<usize>> {
    let (n, p) = (u.name, u.parent?);
    let mut c = p.walk();
    let (args, closure): (Vec<Node>, usize) = match p.kind() {
        "method_invocation" if p.child_by_field_name("function") == Some(n) => {
            let list = p.child_by_field_name("arguments");
            let args = list.map_or(Vec::new(), |l| l.named_children(&mut c).collect());
            let closure = p.child_by_field_name("closure").is_some();
            (args, usize::from(closure))
        }
        "command_chain" if p.child_by_field_name("receiver") == Some(n) => {
            (p.children_by_field_name("argument", &mut c).collect(), 0)
        }
        // the grammar reads `rollback x y z` as four statements
        "expression_statement" | "return_statement" => {
            return u.followed.then_some(Some(1));
        }
        _ => return None,
    };
    if args.iter().any(|a| a.kind().starts_with("spread")) {
        return Some(None);
    }
    // named arguments are one map
    let named = args.iter().any(|a| a.kind() == "named_argument");
    let others = args
        .iter()
        .filter(|a| a.kind() != "named_argument" && !is_comment(**a));
    Some(Some(others.count() + usize::from(named) + closure))
}

/// The name `n`, whose parent is `p`, without the `$` that the grammar counts in for `"$name"`.
fn word<'a>(n: Node, p: Option<Node>, src: &'a str) -> &'a str {
    let t = text(n, src);
    match p {
        Some(p) if p.kind() == "gstring_dollar_interpolation" => t.strip_prefix('$').unwrap_or(t),
        _ => t,
    }
}

/// `deployApp` for the `rollback` of `deployApp.rollback`, `?.`, `.&` or `::`.
fn object(member: Node) -> Option<Node> {
    object_in(member.parent()?, member)
}

/// `object`, `p` being the parent of `member`.
fn object_in<'a>(p: Node<'a>, member: Node) -> Option<Node<'a>> {
    let (object, name) = match p.kind() {
        "field_access" => ("object", "field"),
        "safe_navigation_expression" | "safe_chain_dot_expression" => ("object", "property"),
        "method_pointer_expression" => ("object", "method"),
        "method_reference_expression" => ("target", "name"),
        _ => return None,
    };
    (p.child_by_field_name(name) == Some(member))
        .then(|| p.child_by_field_name(object))
        .flatten()
        .filter(|o| o.kind() == "identifier")
}

/// `rollback` for the `deployApp` of `deployApp.rollback`.
fn member(of: Use) -> Option<Use> {
    let p = of.parent?;
    let name = ["field", "property", "method", "name"]
        .iter()
        .find_map(|f| p.child_by_field_name(f))?;
    (object_in(p, name) == Some(of.name)).then_some(Use { name, ..of })
}

/// A use of a name. `Node::parent` and `Node::next_sibling` start from the root every time, so
/// the walk that finds a name takes along what is asked of them.
struct Use<'a> {
    name: Node<'a>,
    parent: Option<Node<'a>>,
    /// The parent is a statement and another begins on its last line, as in `rollback x y z`.
    followed: bool,
}

/// A node above the one at hand, and what there is from the root down to it, itself included.
#[derive(Clone, Copy)]
struct Above<'a> {
    node: Node<'a>,
    /// A class or enum body
    in_class: bool,
    /// The index of the outermost `pipeline { }`
    pipeline: Option<usize>,
    /// One of `STEP_BLOCKS` in that
    in_steps: bool,
    /// `node` is a statement after one on the same line that is all this name: `a` for the `b`
    /// of `a b`
    bare_before: Option<Node<'a>>,
    /// The statement of that name has one too: `c` in `a b c`
    chained: bool,
}

impl<'a> Above<'a> {
    /// For `node` below `up`, `before` being the node before it with the same parent.
    fn new(node: Node<'a>, up: &[Above<'a>], before: Option<Above<'a>>, src: &str) -> Above<'a> {
        let i = up.len();
        let outer = up.last();
        let pipeline = outer.and_then(|a| a.pipeline);
        let kind = node.kind();
        let bare_before = before
            .filter(|_| kind == "expression_statement")
            .and_then(|b| bare(b.node, node));
        Above {
            node,
            in_class: outer.is_some_and(|a| a.in_class)
                || matches!(kind, "class_body" | "enum_body"),
            pipeline: pipeline.or((kind == "pipeline_statement").then_some(i)),
            in_steps: outer.is_some_and(|a| a.in_steps)
                || kind == "closure"
                    && pipeline.is_some_and(|top| i > top + 1)
                    && step_block(up, src),
            bare_before,
            chained: bare_before.is_some() && before.is_some_and(|b| b.bare_before.is_some()),
        }
    }
}

/// How a name appears.
enum Role {
    /// It declares something else of that name, which hides the step in this range.
    Declares(Range<usize>),
    /// It is assigned: a variable of the script, unless a local one is in scope.
    Assigned,
    /// Its value is read or it is called: the step, if nothing hides it.
    Read,
    /// It isn't a variable or a call: a member of something, a map key, a label, ...
    Other,
}

/// The whole file.
const EVERYWHERE: Range<usize> = 0..usize::MAX;

/// The uses of the step `name` in the file: every read or call of that name, but none that
/// may be something else. `own`: of the file's own methods called `name` instead, which then
/// hide nothing.
fn uses<'a>(root: Node<'a>, src: &str, name: &str, own: bool) -> Vec<Use<'a>> {
    let mut up: Vec<Above> = Vec::new();
    // the statements with another beginning on their last line
    let mut followed = HashSet::new();
    let (mut reads, mut assigned, mut hidden) = (Vec::new(), Vec::new(), Vec::new());
    preorder_depth(root, |n, depth| {
        // the last node at this depth: with another parent, `up` was cut above it
        let before = up.get(depth).copied();
        up.truncate(depth);
        // no real file is; the places of names are looked up through the nodes above them
        if depth > MAX_DEPTH {
            hidden.push(EVERYWHERE);
            return false;
        }
        if own
            && let Some(b) = before.map(|b| b.node)
            && matches!(b.kind(), "expression_statement" | "return_statement")
            && n.is_named()
            && !is_comment(n)
            && n.start_position().row == b.end_position().row
        {
            followed.insert(b.id());
        }
        let above = Above::new(n, &up, before, src);
        let parent = up.last().map(|a| a.node);
        match n.kind() {
            "import_declaration" => {
                if imports(n, src, name) {
                    hidden.push(EVERYWHERE);
                }
                up.push(above);
                return false;
            }
            "identifier" | "quoted_identifier"
                if own && parent.is_some_and(|p| p.kind() == "method_declaration") => {}
            "identifier" if word(n, parent, src) == name => match role(n, &up, src) {
                Role::Declares(r) => hidden.push(r),
                Role::Assigned => assigned.push(n),
                Role::Read => reads.push(Use {
                    name: n,
                    parent,
                    followed: false,
                }),
                Role::Other => {}
            },
            // `deployApp -> ...`, whose parameter has no name node of its own
            "formal_parameter" if n.child_count() == 0 && text(n, src) == name => {
                hidden.push(parent.map_or(EVERYWHERE, |p| p.byte_range()));
            }
            // `def "deployApp"() { }`
            "quoted_identifier" if text(n, src).trim_matches(['"', '\'']) == name => {
                if let Role::Declares(r) = role(n, &up, src) {
                    hidden.push(r);
                }
            }
            _ => {}
        }
        up.push(above);
        true
    });
    let hidden = joined(hidden);
    let visible = |n: &Node| !within(&hidden, n.start_byte());
    // `deployApp = ...` sets a variable every method of the script reads by that name
    if assigned.iter().any(visible) {
        return Vec::new();
    }
    reads.retain(|u| visible(&u.name));
    for u in &mut reads {
        u.followed = u.parent.is_some_and(|p| followed.contains(&p.id()));
    }
    reads
}

/// Whether an import may bring in something called `name`.
fn imports(n: Node, src: &str, name: &str) -> bool {
    let t = text(n, src).trim_end_matches([';', ' ', '\t']);
    if t.ends_with('*') {
        // any method for a static one, any class for the others
        return t["import".len()..].trim_start().starts_with("static") || capitalized(name);
    }
    let bound = n.child_by_field_name("alias").or_else(|| {
        let q = n.child_by_field_name("name")?;
        q.named_child(u32::try_from(q.named_child_count()).ok()?.checked_sub(1)?)
    });
    bound.is_some_and(|b| text(b, src) == name)
}

/// The role of the name `n`, whose ancestors are `up`, the nearest last.
fn role(n: Node, up: &[Above], src: &str) -> Role {
    let Some(&Above {
        node: p,
        in_class,
        bare_before,
        chained,
        ..
    }) = up.last()
    else {
        return Role::Other;
    };
    let above = |kinds: &[&str]| {
        up.iter()
            .rev()
            .find(|a| kinds.contains(&a.node.kind()))
            .map_or(EVERYWHERE, |a| a.node.byte_range())
    };
    // from `start` to the end of the block, for a script's own variable that of the file, though
    // its methods don't see it
    let local = |start: usize| {
        let scope = above(&[
            "block",
            "closure",
            "switch_block",
            "for_statement",
            "class_body",
        ]);
        Role::Declares(start..scope.end)
    };
    match (p.kind(), field_of(p, n).unwrap_or("")) {
        ("qualified_name" | "qualified_type", _) => Role::Other,
        (kind @ ("variable_declarator" | "local_variable_declaration"), "name") => {
            let decl = match up {
                [.., d, _] if kind == "variable_declarator" => d.node,
                _ => p,
            };
            if annotations(src, decl).contains(&"Field") {
                return Role::Declares(EVERYWHERE);
            }
            // the value is worked out first: `def version = version()` calls the step
            local(if decl.kind() == "multi_assignment_declaration" {
                decl.end_byte()
            } else {
                value(p, n).unwrap_or(n).end_byte()
            })
        }
        ("formal_parameter" | "closure_parameter" | "catch_formal_parameter", "name") => {
            Role::Declares(above(&[
                "method_declaration",
                "constructor_declaration",
                "closure",
                "lambda_expression",
                "catch_clause",
            ]))
        }
        ("for_in_statement", "variable" | "index") => Role::Declares(p.byte_range()),
        ("resource", "name") => Role::Declares(above(&["try_statement"])),
        // a class's own members are seen only in the class, where no step is
        ("method_declaration", "name") if in_class => Role::Other,
        ("method_reference_expression" | "enum_constant" | "record_component", "name") => {
            Role::Other
        }
        // a method of the script, a type, or a pattern's variable
        (_, "name") => Role::Declares(EVERYWHERE),
        ("assignment_expression" | "multi_assignment_expression", "left")
        | ("update_expression" | "unary_update_expression", "operand") => Role::Assigned,
        (_, "field" | "property" | "method" | "key" | "label") => Role::Other,
        _ if n.kind() != "identifier" => Role::Other,
        // the grammar reads `String deployApp` and `String a, deployApp` as calls
        ("command_chain", "argument")
            if p.child_by_field_name("receiver")
                .is_some_and(|r| names_type(r, src)) =>
        {
            local(n.end_byte())
        }
        // and a command of names alone, `a b c d`, as one statement for each
        ("expression_statement", _) => match bare_before {
            Some(first) if names_type(first, src) => local(n.end_byte()),
            // `a(b).c(d)`: a method of the call's result
            Some(_) if chained => Role::Other,
            _ => read(n, up, src),
        },
        _ => read(n, up, src),
    }
}

/// `Read`, unless the place is one where no step is.
fn read(n: Node, up: &[Above], src: &str) -> Role {
    // a class doesn't see the script's steps
    if up.last().is_some_and(|a| a.in_class) || package(n, up, src) || directive(n, up) {
        Role::Other
    } else {
        Role::Read
    }
}

/// The name of the field of `p` that its child `n` is in.
fn field_of<'a>(p: Node<'a>, n: Node) -> Option<&'a str> {
    let mut c = p.walk();
    c.goto_first_child_for_byte(n.start_byte())?;
    while c.node() != n {
        if !c.goto_next_sibling() {
            return None;
        }
    }
    c.field_name()
}

/// What the declaration `p` sets its name `n` to.
fn value<'a>(p: Node<'a>, n: Node) -> Option<Node<'a>> {
    let mut c = p.walk();
    let mut after = p.children(&mut c).skip_while(|x| *x != n).skip(1);
    after.next().filter(|e| e.kind() == "=")?;
    after.find(Node::is_named)
}

/// The name that is all of the statement `before`, if the statement `s` after it is on the same
/// line.
fn bare<'a>(before: Node<'a>, s: Node) -> Option<Node<'a>> {
    let name = before.named_child(0)?;
    (before.kind() == "expression_statement"
        && name.kind() == "identifier"
        && before.end_position().row == s.start_position().row)
        .then_some(name)
}

fn capitalized(name: &str) -> bool {
    name.starts_with(char::is_uppercase)
}

/// Whether `n` reads as the name of a type: `String`, `java.util.List` or `int`.
fn names_type(n: Node, src: &str) -> bool {
    let last = n.child_by_field_name("field").unwrap_or(n);
    let t = text(last, src);
    matches!(n.kind(), "identifier" | "field_access")
        && (capitalized(t)
            || matches!(
                t,
                "boolean" | "byte" | "char" | "double" | "float" | "int" | "long" | "short"
            ))
}

/// Whether `n` starts a class's full name, as `jenkins` does in `jenkins.model.Jenkins`.
fn package(n: Node, up: &[Above], src: &str) -> bool {
    let mut inner = n;
    for a in up.iter().rev().map(|a| a.node) {
        if a.kind() != "field_access" || a.child_by_field_name("object") != Some(inner) {
            return false;
        }
        let field = a.child_by_field_name("field").map_or("", |f| text(f, src));
        // not a constant, `deployApp.TIMEOUT`
        if capitalized(field) && field.contains(char::is_lowercase) {
            return true;
        }
        inner = a;
    }
    false
}

/// The blocks of a declarative pipeline that hold steps or Groovy code.
const STEP_BLOCKS: [&str; 13] = [
    "steps",
    "script",
    "expression",
    "always",
    "changed",
    "fixed",
    "regression",
    "aborted",
    "failure",
    "success",
    "unstable",
    "unsuccessful",
    "cleanup",
];

/// Whether `n` names a declarative pipeline's directive or one of its settings, as `docker`
/// does in `agent { docker { image 'x' } }`: a statement of `pipeline { }` in none of the
/// blocks that hold steps. An argument there is an expression and can call a step.
fn directive(n: Node, up: &[Above]) -> bool {
    let Some(top) = up.last().and_then(|a| a.pipeline) else {
        return false;
    };
    let mut inner = n;
    let mut head = up.len();
    // up to the block `n` starts a statement of
    while head > top + 1 {
        let Above {
            node: a,
            bare_before,
            ..
        } = up[head - 1];
        let starts = match a.kind() {
            // the grammar reads `label dep c d` as four statements
            "expression_statement" if bare_before.is_some() => return false,
            "expression_statement" => true,
            "command_chain" => a.child_by_field_name("receiver") == Some(inner),
            "method_invocation" => a.child_by_field_name("function") == Some(inner),
            "field_access" => a.child_by_field_name("object") == Some(inner),
            _ => false,
        };
        if !starts {
            break;
        }
        inner = a;
        head -= 1;
    }
    let block = &up[head - 1];
    head > top + 1 && block.node.kind() == "closure" && !block.in_steps
}

/// Whether the closure right below `up` is that of one of `STEP_BLOCKS`.
fn step_block(up: &[Above], src: &str) -> bool {
    let call = match up {
        [.., call, list] if list.node.kind() == "argument_list" => call.node,
        [.., call] => call.node,
        [] => return false,
    };
    call.child_by_field_name("function")
        .or_else(|| call.child_by_field_name("receiver"))
        .is_some_and(|f| STEP_BLOCKS.contains(&text(f, src)))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The target at `^` in `src`, as `step` or `step.method`.
    fn at(src: &str) -> Option<String> {
        at_in("Jenkinsfile", src)
    }

    fn at_in(file: &str, src: &str) -> Option<String> {
        let i = src.find('^').expect("a cursor");
        let src = src.replacen('^', "", 1);
        assert!(!parse(&src).root_node().has_error(), "{src}");
        target(Path::new(file), &src, i, |n| n == "taken").map(|t| match t.method {
            Some(m) => format!("{}.{m}", t.step),
            None => t.step,
        })
    }

    #[test]
    fn every_way_to_call_a_step() {
        for src in [
            "^dep()",
            "de^p(1)",
            "dep^(1)",
            "^dep env: 'prod'",
            "^dep 'prod'",
            "^dep x",
            "^dep x, y",
            "^dep x(y) { z }",
            "foo ^dep(y) { z }",
            "^dep { sh 'x' }",
            "^dep('x') { sh 'x' }",
            "^dep('x') { y -> sh y }",
            "^dep [a: 1]",
            "^dep",
            "x = ^dep()",
            "def x = ^dep a: 1",
            "return ^dep('a')",
            "return ^dep('a') + 1",
            "if (^dep()) { }",
            "foo(^dep())",
            "foo ^dep()",
            "echo ^dep",
            "\"${^dep()}\"",
            "\"$^dep\"",
            "foo(a: ^dep())",
            "[(^dep): 1]",
            "list.each { ^dep(it) }",
            "def call(x) { try { ^dep(x) } finally { } }",
            "^dep.rollback()",
            "^dep.TIMEOUT",
            "node { ^dep() }",
        ] {
            assert_eq!(at(src).as_deref(), Some("dep"), "{src}");
        }
        // of a step called `foo`, if there is one, and never the step `dep`
        assert_eq!(at("foo.^dep()").as_deref(), Some("foo.dep"));
        for src in [
            "dep.^rollback()",
            "dep.rollback^()",
            "dep.^rollback 'x'",
            "dep.^rollback x",
            "dep?.^rollback()",
            "dep.&^rollback",
            "dep.^rollback(1).foo()",
            "x = dep.^rollback { }",
        ] {
            assert_eq!(at(src).as_deref(), Some("dep.rollback"), "{src}");
        }
    }

    #[test]
    fn names_that_are_not_steps() {
        for src in [
            "this.x.^dep()",
            "foo*.^dep()",
            "foo().^dep()",
            "foo.bar.^dep()",
            "foo.@^dep",
            "foo(^dep: 1)",
            "foo ^dep: 1",
            "[^dep: 1]",
            "'^dep'",
            "\"^dep\"",
            "// ^dep()",
            "foo(/^dep/)",
            "^dep: while (true) { }",
            "while (true) { break ^dep }",
            "new ^dep()",
            "@^dep def x = 1",
            "import ^dep.Foo",
            // the package of a class
            "^dep.model.Jenkins.instance",
            "^dep.Foo.bar()",
            // `foo(a).dep(x)`
            "foo a ^dep x",
            // a class has no steps
            "class A { def f() { ^dep() } }",
            "class A { def x = ^dep() }",
            "def call() { new Foo() { def f() { ^dep() } } }",
        ] {
            assert_eq!(at(src), None, "{src}");
        }
        assert_eq!(at_in("build.gradle", "^dep()"), None);
        assert_eq!(at_in("a.groovy", "^dep()").as_deref(), Some("dep"));
    }

    #[test]
    fn a_declaration_of_the_same_name_hides_the_step() {
        for src in [
            "def dep = 1\n^dep()",
            "String dep\n^dep()",
            "int dep\n^dep()",
            "int a, dep\n^dep()",
            "java.util.List dep\n^dep()",
            "String dep = ''\n\"$^dep\"",
            "final dep = 1\n^dep()",
            "def a = 1, dep = 2\n^dep()",
            "def (a, dep) = [1, 2]\n^dep()",
            "def (a, dep) = [1, 2]\ndep.^rollback()",
            "def dep = 1\nlist.each { ^dep(it) }",
            "def call(dep) { ^dep() }",
            "def call(Map dep = [:]) { ^dep.x }",
            "list.each { dep -> ^dep() }",
            "list.each { String dep, b -> ^dep() }",
            "def f = (dep) -> ^dep()",
            "def f = dep -> ^dep()",
            "for (dep in x) { ^dep() }",
            "for (def dep : x) { ^dep() }",
            "for (int dep = 0; ^dep < 1; dep++) { }",
            "try { } catch (Exception dep) { ^dep() }",
            "try (def dep = x()) { ^dep() }",
            "switch (x) { case 1: def dep = 2; ^dep() }",
            "if (x instanceof Foo dep) { ^dep() }",
            // anywhere in the script
            "^dep()\ndef dep() { }",
            "^dep()\ndef \"dep\"() { }",
            "^dep()\nprivate static dep(x) { }",
            "def call() { ^dep() }\n@Field def dep = 1",
            "def call() { ^dep() }\n@groovy.transform.Field String dep = 'x'",
            "def call() { ^dep() }\ndep = 1",
            "def f() { dep = 1 }\ndef call() { ^dep() }",
            "def f() { (a, dep) = [1, 2] }\ndef call() { ^dep() }",
            "^dep()\nclass dep { }",
            "import static a.B.dep\n^dep()",
            "import static a.B.*\n^dep()",
            "import static a.B.foo as dep\n^dep()",
            "import a.b.Foo as dep\n^dep()",
        ] {
            assert_eq!(at(src), None, "{src}");
        }
        assert_eq!(at("import a.b.Dep\n^Dep.x()"), None);
        assert_eq!(at("import a.b.*\n^Dep.x()"), None);
    }

    #[test]
    fn a_declaration_elsewhere_does_not_hide_it() {
        for src in [
            // the value is worked out before the variable exists
            "def dep = ^dep()",
            "def dep = ^dep.rollback()",
            "String dep = ^dep(1)",
            "^dep()\ndef dep = 1",
            "def f() { def dep = 1 }\ndef call() { ^dep() }",
            "def f() { def dep; dep = 1 }\ndef call() { ^dep() }",
            "def f(dep) { }\ndef call() { ^dep() }",
            "list.each { dep -> }\n^dep()",
            "for (dep in x) { }\n^dep()",
            "try { } catch (dep) { }\n^dep()",
            "class A { def dep() { }\ndef dep = 1 }\n^dep()",
            "import static a.B.foo\n^dep()",
            "import static a.B.dep as foo\n^dep()",
            "import a.b.*\n^dep()",
            "foo(dep: 1)\nx.dep = 2\n^dep()",
        ] {
            assert!(at(src).is_some_and(|t| t.starts_with("dep")), "{src}");
        }
    }

    #[test]
    fn a_pipelines_directives_are_not_steps() {
        let pipeline = |body: &str| at(&format!("pipeline {{\n{body}\n}}"));
        for body in [
            "^dep { }",
            "agent { ^dep { image 'x' } }",
            "agent { ^dep 'x' }",
            "options { ^dep(1) }",
            "options { ^dep.foo(1) }",
            "stages { stage('x') { ^dep { } } }",
            "stages { stage('x') { when { ^dep 'x' } } }",
        ] {
            assert_eq!(pipeline(body), None, "{body}");
        }
        for body in [
            "stages { stage('x') { steps { ^dep() } } }",
            "stages { stage('x') { steps { ^dep a: 1 } } }",
            "stages { stage('x') { steps { dir('x') { ^dep() } } } }",
            "stages { stage('x') { steps { script { ^dep() } } } }",
            "stages { stage('x') { when { expression { ^dep() } } } }",
            "post { always { ^dep() } }",
            "environment { A = ^dep() }",
            "agent { label ^dep('x') }",
            "options { timeout(time: ^dep(), unit: 'HOURS') }",
        ] {
            assert_eq!(pipeline(body).as_deref(), Some("dep"), "{body}");
        }
    }

    #[test]
    fn nothing_in_a_file_that_does_not_parse_or_is_nested_too_deep() {
        assert_eq!(
            target(Path::new("a.groovy"), "dep()\nfoo(", 1, |_| false),
            None
        );
        let deep = format!("dep(){}{}", "{->".repeat(6_000), "}".repeat(6_000));
        assert!(!parse(&deep).root_node().has_error());
        assert_eq!(
            target(Path::new("a.groovy"), &deep, 1, |_| false),
            None,
            "too deep"
        );
        assert_eq!(target(Path::new("a.groovy"), "", 0, |_| false), None);
        assert_eq!(target(Path::new("a.groovy"), "dep", 99, |_| false), None);
        assert!(methods("def call() { }\nfoo(", "call").is_empty());
    }

    #[test]
    fn a_steps_methods() {
        let src = "def call() { }\nclass A { def call() { } }\ndef call(String x) { }\n\
                   private static rollback() { }\nvoid other() { def call = 1 }\n";
        let found = |name| {
            let all = methods(src, name);
            assert!(all.iter().all(|r| &src[r.clone()] == name));
            all.iter().map(|r| r.start).collect::<Vec<_>>()
        };
        assert_eq!(found("call"), [4, src.find("call(String").unwrap()]);
        assert_eq!(found("rollback"), [src.find("rollback").unwrap()]);
        assert_eq!(found("A"), []);
    }

    /// The `references` in `src`, with each marked by a `^` in it.
    fn check_references(step: &str, method: Option<&str>, own: bool, src: &str) {
        let plain = src.replace('^', "");
        let want: Vec<usize> = src
            .match_indices('^')
            .enumerate()
            .map(|(k, (i, _))| i - k)
            .collect();
        let target = Target {
            step: step.into(),
            method: method.map(str::to_string),
        };
        let found = references(&plain, &target, own).expect("it parses");
        let name = method.unwrap_or(step);
        for r in &found {
            let t = &plain[r.clone()];
            assert!(t == name || own && t == "call", "{t}");
        }
        let starts: Vec<usize> = found.iter().map(|r| r.start).collect();
        assert_eq!(starts, want, "{src}");
    }

    #[test]
    fn a_steps_references() {
        check_references(
            "dep",
            None,
            false,
            "^dep()\nfoo { ^dep a: 1 }\necho \"é $^dep ${^dep()} dep\"\n^dep.rollback()\n\
             x.dep()\nfoo(dep: ^dep)\ndef f(dep) { dep() }\ndef g() { def dep = ^dep(); dep.x }\n",
        );
        check_references("dep", None, false, "dep = 1\ndep()\n");
        check_references(
            "dep",
            None,
            false,
            "^dep x\nfoo ^dep(y) { z }\n^dep x(y) { foo ^dep }\n",
        );
        check_references("dep", None, false, "call()\ndef call() { }\n");
        check_references(
            "dep",
            Some("roll"),
            false,
            "dep.^roll()\ndep?.^roll 'x'\ndep.&^roll\ndep()\ndep.rolled()\nx.roll()\nroll()\n\
             def f(dep) { dep.roll() }\ndep.x.roll()\n",
        );
        // in the step's own file
        let own = "def call(a) { ^call(a, 1); ^dep(a); roll(); x.call() }\ndef call(a, b) { roll x }\n\
                   def roll() { def call = 1; call() }\nclass A { def f() { call() } }\n";
        check_references("dep", None, true, own);
        check_references(
            "dep",
            Some("roll"),
            true,
            "def call() { ^roll(); ^roll x; ^roll 'x'; return ^roll('x') }\ndef roll(x) { dep.^roll() }\n\
             def roll() { roll }\ndef f(roll) { roll() }\ndef g() { x.roll(); [roll: ^roll()] }\n",
        );
        let step = Target {
            step: "dep".into(),
            method: None,
        };
        assert_eq!(references("dep()\nfoo(", &step, false), None);
        assert!(mentions("a dep\n", "dep") && mentions("$dep", "dep") && mentions("dep", "dep"));
        assert!(!mentions("deploy redep dep_ dep1 édep", "dep"));
    }

    #[test]
    fn a_step_files_own_methods() {
        let in_step = |src: &str| at_in("lib/vars/dep.groovy", src);
        for (src, want) in [
            ("def ^call() { }", Some("dep")),
            (
                "def call(a) { ^call(a, 1) }\ndef call(a, b) { }",
                Some("dep"),
            ),
            ("def call() { }\ndef ^roll() { }", Some("dep.roll")),
            ("def call() { ^roll() }\ndef roll() { }", Some("dep.roll")),
            ("def call() { ^roll x }\ndef roll(x) { }", Some("dep.roll")),
            // its own method, not the step of that name
            (
                "def call() { ^other() }\ndef other() { }",
                Some("dep.other"),
            ),
            ("def call() { ^other() }", Some("other")),
            ("def call(roll) { ^roll() }\ndef roll() { }", None),
            ("def call() { ^roll }\ndef roll() { }", None),
            // which may be the step of that name
            ("def call() { ^taken() }\ndef taken() { }", None),
            ("def ^taken() { }", Some("dep.taken")),
            // by the number of arguments
            ("def ^roll(a) { roll(1, 2) }", Some("dep.roll")),
            ("def roll() { ^roll x }", None),
            ("def roll() { ^roll a: 1 }", None),
            ("def roll(a) { ^roll(a: 1, b: 2) }", Some("dep.roll")),
            ("def roll(a, b) { ^roll(a: 1, b: 2) }", None),
            ("def roll(a, b = 1) { ^roll(1) }", Some("dep.roll")),
            ("def roll(a, b) { ^roll(1) }", None),
            ("def roll(a, b) { ^roll(1) { x } }", Some("dep.roll")),
            ("def roll(a) { ^roll() }", Some("dep.roll")),
            ("def roll(a, b) { ^roll() }", None),
            ("def roll(a, b) { ^roll(*x) }", Some("dep.roll")),
            ("def roll(String... a) { ^roll(1, 2, 3) }", Some("dep.roll")),
            (
                "def roll(a, b) { }\ndef roll() { ^roll() }",
                Some("dep.roll"),
            ),
            ("class A { def ^call() { } }", None),
            ("def call() { x.^call() }", Some("x")),
        ] {
            assert_eq!(in_step(src).as_deref(), want, "{src}");
        }
        assert_eq!(at("def ^call() { }"), None);
        assert_eq!(at("dep.^call()").as_deref(), Some("dep"));
    }

    #[test]
    fn a_steps_signatures() {
        let src = "@NonCPS\nprivate static List<String> call(Map a = [:], // why\n  Closure b) { }\n\
                   /** doc */ def call() { }\nvoid other(x) { }\n";
        assert_eq!(
            signatures(src, "call"),
            [
                "private static List<String> call(Map a = [:], // why\n  Closure b)",
                "def call()"
            ]
        );
        assert_eq!(signatures(src, "other"), ["void other(x)"]);
        assert!(signatures(src, "none").is_empty());
        assert!(signatures("def call() { }\nfoo(", "call").is_empty());
    }

    #[test]
    fn many_uses_take_linear_time() {
        let run = |n: usize| {
            let mut src = "def dep = 1\nfoo { dep -> dep() }\n".repeat(n);
            src.push_str("dep()\n");
            let at = src.len() - 5;
            assert_eq!(target(Path::new("a.groovy"), &src, at, |_| false), None);
        };
        crate::scaling::assert_scales_up_to("uses", run, 2_000, 32_000, 4, 8);
    }

    /// Definition, references and hover on `src(n)`, whose last `roll` is the name asked about.
    fn scales(what: &str, path: &str, src: impl Fn(usize) -> String, n: usize, max: usize) {
        let own = library_step(Path::new(path));
        let step = Target {
            step: if own { "dep" } else { "roll" }.into(),
            method: own.then(|| "roll".into()),
        };
        let run = |n: usize| {
            let src = src(n);
            let at = src.rfind("roll").unwrap();
            target(Path::new(path), &src, at, |_| false);
            assert!(references(&src, &step, own).is_some());
            signatures(&src, "roll");
        };
        crate::scaling::assert_scales_up_to(what, run, n, max, 4, 8);
    }

    #[test]
    fn overloads_and_calls_of_them_take_linear_time() {
        let src = |n: usize| {
            let decls = "def roll(a) { }\n".repeat(n);
            // which none of them takes
            format!("{decls}{}", "roll(1, 2)\n".repeat(n))
        };
        // from a size where comparing each call with each overload would cost more than the parse
        scales("overloads", "vars/dep.groovy", src, 16_000, 64_000);
    }

    #[test]
    fn names_in_deep_nesting_take_linear_time() {
        // within `MAX_DEPTH`, at about 3 nodes a level
        let nest = |n: usize, names: &str| {
            let (open, close) = ("f {\n".repeat(n), "}\n".repeat(n));
            format!("{open}{}{close}", names.repeat(20 * n))
        };
        let names = "roll()\nroll x\nroll.go()\n";
        scales("nested", "Jenkinsfile", |n| nest(n, names), 100, 1_600);
        let own = |n: usize| format!("def roll(a) {{ }}\n{}", nest(n, "roll(1)\nroll x\n"));
        scales("nested, own", "vars/dep.groovy", own, 100, 1_600);
    }
}
