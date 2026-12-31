//! Questions about the Groovy syntax tree that rules of several modules ask: what a call, a
//! statement, a declaration or an operand is. No rule lives here.

use super::has_interpolation;
use crate::{kind, text};
use std::cell::{Cell, OnceCell, RefCell};
use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use tree_sitter::Node;

/// The names that the declaration `d` of variables or fields declares, each with its value. A
/// declarator holds them, or `d` itself does, for each name of `int a = 1, b = 2`. `def (a, b) = c`
/// gives no single name a value.
pub(crate) fn variables<'a>(d: Node<'a>) -> Vec<(Node<'a>, Option<Node<'a>>)> {
    let mut all: Vec<(Node, Option<Node>)> = Vec::new();
    // whether the last name is a child of `d`
    let mut own = false;
    let mut c = d.walk();
    let mut more = c.goto_first_child();
    while more {
        let n = c.node();
        if n.kind() == "variable_declarator" {
            own = false;
            let name = n.child_by_field_name("name");
            all.extend(name.map(|name| (name, n.child_by_field_name("value"))));
        } else {
            match c.field_name() {
                Some("name") => {
                    own = true;
                    all.push((n, None));
                }
                Some("value") if own => {
                    if let Some((_, value)) = all.last_mut() {
                        *value = Some(n);
                    }
                }
                _ => {}
            }
        }
        more = c.goto_next_sibling();
    }
    all
}

/// A statement read as a method call: `name args`, `name(args)`, `name(args) { body }`,
/// `name { body }` or a bare `name`.
pub(super) struct Call<'a> {
    pub node: Node<'a>,
    pub name: &'a str,
    /// Arguments, not counting a trailing closure.
    pub args: Vec<Node<'a>>,
    /// The trailing closure.
    pub body: Option<Node<'a>>,
}

pub(super) fn call<'a>(n: Node<'a>, src: &'a Source<'a>) -> Option<Call<'a>> {
    let mut args = Vec::new();
    let name = match n.kind() {
        "command_chain" => {
            let mut c = n.walk();
            args.extend(n.children_by_field_name("argument", &mut c));
            let r = n.child_by_field_name("receiver")?;
            this_qualified(r, src).unwrap_or(r)
        }
        "expression_statement" => {
            let e = n.named_child(0)?;
            match e.kind() {
                "identifier" => {
                    args.extend(src.argument(n).and_then(|g| {
                        if g.kind() == "expression_statement" {
                            g.named_child(0)
                        } else {
                            Some(g)
                        }
                    }));
                    e
                }
                "method_invocation" => {
                    let f = e.child_by_field_name("function")?;
                    let f = if f.kind() == "identifier" {
                        f
                    } else {
                        this_qualified(f, src)?
                    };
                    if let Some(a) = e.child_by_field_name("arguments") {
                        let mut c = a.walk();
                        args.extend(a.named_children(&mut c).filter(|x| !is_comment(*x)));
                    }
                    args.extend(e.child_by_field_name("closure"));
                    f
                }
                _ => return None,
            }
        }
        _ => return None,
    };
    let body = if args.last().is_some_and(|a| a.kind() == "closure") {
        args.pop()
    } else {
        None
    };
    Some(Call {
        node: n,
        name: text(name, src),
        args,
        body,
    })
}

/// `name` in `this.name`, which is the same call as `name` (`this.agent any`, `this.steps { }`).
pub(super) fn this_qualified<'a>(n: Node<'a>, src: &str) -> Option<Node<'a>> {
    (n.kind() == "field_access"
        && n.child_by_field_name("object")
            .is_some_and(|o| text(o, src) == "this"))
    .then(|| n.child_by_field_name("field"))
    .flatten()
    .filter(|f| f.kind() == "identifier")
}

/// A script's text, and what the checks ask of every node of its tree: the node around it
/// and the ones beside it, which tree-sitter finds from the root down each time.
///
/// Also the statements that are one command. The grammar reads a chain of commands, `a b c d`
/// for `a(b).c(d)`, as a statement for each name, and `label foo/* */(x)` and `label /* */ x`
/// as two: the second is the statement right after a bare identifier, on the same line, comments
/// aside. They pair up from the left: in `a b c d`, `b` is the second half of a command and takes
/// no argument.
pub(crate) struct Source<'a> {
    text: &'a str,
    root: Node<'a>,
    /// By id, what is around each named node
    places: HashMap<usize, Place<'a>>,
    /// The lists made by `names`
    names: RefCell<HashMap<(usize, &'static str), Names>>,
}

/// Names, each with the ids of the nodes that gave it, in order.
type Names = Rc<HashMap<String, Vec<usize>>>;

/// A `Source` made for the first check that needs it: most files have nothing to ask it.
pub(crate) struct Lazy<'a> {
    text: &'a str,
    root: Node<'a>,
    source: OnceCell<Source<'a>>,
    /// How many nodes `up` has looked for from the root
    climbed: Cell<u32>,
}

/// `Source::new`, when it's needed.
pub(super) fn lazy<'a>(text: &'a str, root: Node<'a>) -> Lazy<'a> {
    Lazy {
        text,
        root,
        source: OnceCell::new(),
        climbed: Cell::new(0),
    }
}

impl<'a> Lazy<'a> {
    /// The node around `n`, for a check that asks for nothing else. tree-sitter's `parent()`
    /// walks down from the root, which is as slow as the code is deep, while a `Source` takes
    /// a look at every node of the file. So the first few nodes are looked for from the root,
    /// and a file with more of them gets its `Source`.
    pub fn up(&self, n: Node<'a>) -> Option<Node<'a>> {
        const FEW: u32 = 32;
        if self.source.get().is_none() && self.climbed.get() < FEW {
            self.climbed.set(self.climbed.get() + 1);
            return n.parent();
        }
        self.parent(n)
    }
}

impl<'a> std::ops::Deref for Lazy<'a> {
    type Target = Source<'a>;

    fn deref(&self) -> &Source<'a> {
        self.source
            .get_or_init(|| Source::new(self.text, self.root))
    }
}

struct Place<'a> {
    node: Node<'a>,
    parent: Option<Node<'a>>,
    /// The named nodes before and after it in its parent
    before: Option<Node<'a>>,
    after: Option<Node<'a>>,
    /// Whether it is the second half of a command
    second: bool,
}

impl<'a> Source<'a> {
    /// `root` is of the tree of `text`; only named nodes of that tree can be asked about.
    pub fn new(text: &'a str, root: Node<'a>) -> Source<'a> {
        let mut places: HashMap<usize, Place> = HashMap::new();
        // the nodes around the one at hand, each with the last named node seen in it
        let mut around: Vec<(Node, Option<Node>)> = Vec::new();
        crate::preorder_depth(root, |n, depth| {
            around.truncate(depth);
            if n.is_named() {
                let parent = around.last().map(|p| p.0);
                let before = around.last_mut().and_then(|p| p.1.replace(n));
                let mut second = false;
                if let Some(b) = before
                    && let Some(place) = places.get_mut(&b.id())
                {
                    place.after = Some(n);
                    second = kind::is(b, kind::EXPRESSION_STATEMENT | kind::COMMENT)
                        && ends_command(&places, b, n);
                }
                let place = Place {
                    node: n,
                    parent,
                    before,
                    after: None,
                    second,
                };
                places.insert(n.id(), place);
            }
            around.push((n, None));
            true
        });
        Source {
            text,
            root,
            places,
            names: RefCell::default(),
        }
    }

    pub fn root(&self) -> Node<'a> {
        self.root
    }

    /// The node `names` gave the id of.
    pub fn node(&self, id: usize) -> Option<Node<'a>> {
        self.places.get(&id).map(|p| p.node)
    }

    pub fn parent(&self, n: Node) -> Option<Node<'a>> {
        self.places.get(&n.id())?.parent
    }

    /// The named node before `n` in its parent.
    pub fn before(&self, n: Node) -> Option<Node<'a>> {
        self.places.get(&n.id())?.before
    }

    /// The named node after `n` in its parent.
    pub fn after(&self, n: Node) -> Option<Node<'a>> {
        self.places.get(&n.id())?.after
    }

    /// The statement that is the argument of the bare identifier `n`.
    pub fn argument(&self, n: Node) -> Option<Node<'a>> {
        next_statement(self, n).filter(|a| self.is_argument(*a))
    }

    fn is_argument(&self, n: Node) -> bool {
        self.places.get(&n.id()).is_some_and(|p| p.second)
    }

    /// The named nodes around `n`, the innermost first.
    pub fn above(&self, n: Node) -> impl Iterator<Item = Node<'a>> + '_ {
        std::iter::successors(self.parent(n), |p| self.parent(*p))
    }

    /// The names `list` finds in `block`, which it is called for once. `what` says which.
    pub fn names<'n>(
        &self,
        block: Node,
        what: &'static str,
        list: impl FnOnce() -> Vec<(String, Node<'n>)>,
    ) -> Names {
        let key = (block.id(), what);
        if let Some(names) = self.names.borrow().get(&key) {
            return names.clone();
        }
        let mut names: HashMap<String, Vec<usize>> = HashMap::new();
        for (name, n) in list() {
            names.entry(name).or_default().push(n.id());
        }
        let names = Rc::new(names);
        self.names.borrow_mut().insert(key, names.clone());
        names
    }
}

/// Whether `next` starts on the line that `n` ends on.
fn on_one_line(n: Node, next: Node) -> bool {
    next.start_position().row == n.end_position().row
}

/// Whether `n` is the second half of a command: comments aside, the node before it is a bare
/// identifier on its line, and no second half itself. `before` is the one right before it.
fn ends_command(places: &HashMap<usize, Place>, before: Node, n: Node) -> bool {
    if is_comment(n) {
        return false;
    }
    let (mut first, mut next) = (before, n);
    while on_one_line(first, next) {
        let Some(place) = places.get(&first.id()) else {
            return false;
        };
        if !is_comment(first) {
            return !place.second
                && first.kind() == "expression_statement"
                && (first.named_child(0)).is_some_and(|e| e.kind() == "identifier");
        }
        let Some(before) = place.before else {
            return false;
        };
        (first, next) = (before, first);
    }
    false
}

impl std::ops::Deref for Source<'_> {
    type Target = str;

    fn deref(&self) -> &str {
        self.text
    }
}

/// The statements of a closure, without comments, and without the second half of a
/// command the grammar split in two (`Source`).
pub(super) fn statements<'a>(body: Node<'a>, src: &Source) -> Vec<Node<'a>> {
    let mut c = body.walk();
    body.named_children(&mut c)
        .filter(|s| !is_comment(*s) && s.kind() != "closure_parameters" && !src.is_argument(*s))
        .collect()
}

/// Without wrapping parentheses.
pub(super) fn unparen(mut n: Node) -> Node {
    while n.kind() == "parenthesized_expression"
        && let Some(c) = first_named(n)
    {
        n = c;
    }
    n
}

/// The first named child of `n` that is no comment: what parentheses are around, what a
/// `return` or `throw` is of, the first argument of a list. The grammar puts a comment anywhere
/// after a node's first token, so that `named_child(0)` can be one, but not in a node that starts
/// with that child: an `expression_statement` never starts with a comment.
pub(super) fn first_named(n: Node) -> Option<Node> {
    let first = n.named_child(0)?;
    if !is_comment(first) {
        return Some(first);
    }
    let mut c = n.walk();
    n.named_children(&mut c).find(|x| !is_comment(*x))
}

/// The named children of `n`, without comments.
pub(super) fn named(n: Node) -> Vec<Node> {
    let mut c = n.walk();
    n.named_children(&mut c)
        .filter(|x| !is_comment(*x))
        .collect()
}

/// The one named child of `n`, comments aside: `None` when there are more.
pub(super) fn only_named(n: Node) -> Option<Node> {
    let mut c = n.walk();
    let mut all = n.named_children(&mut c).filter(|x| !is_comment(*x));
    all.next().filter(|_| all.next().is_none())
}

/// The lines in the code of `root` that start with what only parentheses or brackets around them
/// make a part of the line before. First those with an operator of two operands: Groovy 2.4 doesn't
/// compile them, while Groovy 3 and later read on. Then, only in the ranges `within` (sorted, none
/// overlapping another), those with `+`, `-`, `(`, `[` and the like after an operand: every Groovy
/// takes them for a statement of their own, and says nothing. A line may start with `.`, `?.`, `?`,
/// `:` and `?:` anywhere. All of it was run on Groovy 2.4.21, 3.0.25, 4.0.24 and 5.1.5.
pub(crate) fn loose_lines(
    src: &str,
    root: Node,
    within: &[std::ops::Range<usize>],
) -> (usize, usize) {
    let (mut operators, mut statements) = (0, 0);
    // for each bracket that is open, whether a line can go on in it: not in `{ }`
    let mut open: Vec<bool> = Vec::new();
    let mut last = root.start_byte();
    let mut ranges = within.iter().peekable();
    crate::preorder(root, |n| {
        if is_comment(n) {
            return false;
        }
        let starts_line = || src[last..n.start_byte()].contains('\n');
        let loose = !open.last().is_some_and(|goes_on| *goes_on);
        let mut in_range = |at: usize| {
            while ranges.next_if(|r| r.end <= at).is_some() {}
            ranges.peek().is_some_and(|r| r.start <= at)
        };
        if n.kind() == "closure" && loose && starts_line() && in_range(n.start_byte()) {
            statements += 1;
        }
        if n.child_count() > 0 {
            return true;
        }
        let t = text(n, src);
        if t.trim().is_empty() {
            return false;
        }
        if loose && starts_line() {
            let operand =
                src[..last].ends_with(|c: char| c.is_alphanumeric() || "_$)]}'\"/".contains(c));
            match t {
                "+" | "-" | "++" | "--" | "(" | "[" => {
                    statements += usize::from(operand && in_range(n.start_byte()));
                }
                "*" | "/" | "%" | "**" | "&&" | "||" | "<" | ">" | "<=>" | "=~" | "==~" | "&"
                | "|" | "^" | "<<" | ">>" | ">>>" | ".." | "..<" | "<.." | "<..<" | "in"
                | "!in" | "instanceof" | "!instanceof" | "as" => operators += 1,
                _ => operators += usize::from(t.ends_with('=') && t.len() <= 4),
            }
        }
        match t {
            "(" | "[" | "?[" => open.push(true),
            "{" | "${" => open.push(false),
            ")" | "]" | "}" => {
                open.pop();
            }
            _ => {}
        }
        last = n.end_byte();
        false
    });
    (operators, statements)
}

/// The code of `n`, in parentheses where it has to be in some to go on over its lines.
pub(super) fn on_its_own(src: &str, n: Node) -> String {
    let t = text(n, src);
    if t.contains('\n') && loose_lines(src, n, &[n.byte_range()]) != (0, 0) {
        format!("({t})")
    } else {
        t.to_string()
    }
}

pub(crate) fn is_comment(n: Node) -> bool {
    kind::is(n, kind::COMMENT)
}

pub(super) fn is_jump(n: Node) -> bool {
    matches!(
        n.kind(),
        "return_statement" | "throw_statement" | "break_statement" | "continue_statement"
    )
}

/// The statement after `n` in its block, skipping comments.
pub(super) fn next_statement<'a>(tree: &Source<'a>, n: Node) -> Option<Node<'a>> {
    std::iter::successors(tree.after(n), |s| tree.after(*s)).find(|s| !is_comment(*s))
}

/// The statement before `n` in its block, skipping comments.
pub(super) fn prev_statement<'a>(tree: &Source<'a>, n: Node) -> Option<Node<'a>> {
    std::iter::successors(tree.before(n), |s| tree.before(*s)).find(|s| !is_comment(*s))
}

/// Whether `n` sits in the code of `top` itself, not in a closure, lambda, method or class
/// declared inside it, whose code runs some other time.
pub(super) fn same_frame(tree: &Lazy, n: Node, top: Node) -> bool {
    for a in tree.above(n) {
        if a == top {
            return true;
        }
        if matches!(
            a.kind(),
            "closure" | "lambda_expression" | "class_body" | "method_declaration"
        ) {
            return false;
        }
    }
    false
}

/// The kinds of the nodes that members are declared in the body of.
pub(super) const TYPES: [&str; 8] = [
    "class_declaration",
    "interface_declaration",
    "trait_declaration",
    "enum_declaration",
    "record_declaration",
    "annotation_type_declaration",
    "object_creation_expression",
    "enum_constant",
];

/// By the id of each member among `nodes`, which are in preorder and have all the `TYPES`, the
/// node whose body it is declared in. tree-sitter's `parent()` walks down from the root.
pub(super) fn types_around<'a>(nodes: &[Node<'a>]) -> HashMap<usize, Node<'a>> {
    let mut out = HashMap::new();
    let mut around: Vec<Node> = Vec::new();
    for n in nodes {
        let kind = n.kind();
        let member = matches!(
            kind,
            "field_declaration" | "method_declaration" | "constructor_declaration"
        );
        if !member && !(TYPES.contains(&kind) && n.child_by_field_name("body").is_some()) {
            continue;
        }
        while around.pop_if(|t| t.end_byte() <= n.start_byte()).is_some() {}
        if !member {
            around.push(*n);
        } else if let Some(t) = around.last() {
            out.insert(n.id(), *t);
        }
    }
    out
}

/// Whether a `constructor_declaration` is really a method: the grammar reads a method with
/// modifiers and no return type (`private static helper() { }`) as a constructor unless its
/// name is the class's. `around`: `types_around` of the file.
pub(super) fn is_method(src: &str, n: Node, around: &HashMap<usize, Node>) -> bool {
    let class = around
        .get(&n.id())
        .and_then(|c| c.child_by_field_name("name"));
    n.child_by_field_name("name")
        .is_some_and(|m| class.is_none_or(|c| text(c, src) != text(m, src)))
}

/// A variable or a chain of plain property reads, `a` or `this.a.b`: the same text means the
/// same value.
pub(super) fn is_path(mut n: Node) -> bool {
    while n.kind() == "field_access" {
        let field = n.child_by_field_name("field");
        let object = n.child_by_field_name("object");
        match object.filter(|_| field.is_some_and(|f| f.kind() == "identifier")) {
            Some(o) => n = o,
            None => return false,
        }
    }
    n.kind() == "identifier"
}

/// Whether `n` (a declaration) has the modifier token `m`.
pub(super) fn has_modifier(n: Node, m: &str) -> bool {
    let mut c = n.walk();
    n.children(&mut c).any(|k| k.kind() == m)
}

/// The simple names of the annotations on a declaration.
pub(crate) fn annotations<'a>(src: &'a str, n: Node) -> Vec<&'a str> {
    let mut c = n.walk();
    n.children(&mut c)
        .filter(|a| a.kind() == "annotation")
        .filter_map(|a| a.child_by_field_name("name"))
        .map(|a| text(a, src).rsplit('.').next().unwrap_or(""))
        .collect()
}

/// What the rules ask of a class for each of its members, and of a method for what is in it. The
/// annotations and modifiers of a declaration are its children, so that looking through them each
/// time would take the time of the one times the other.
pub(super) struct Head<'a> {
    /// The kinds of its children: the modifiers, and the clauses that name its parents
    kinds: HashSet<&'a str>,
    pub annotations: HashSet<&'a str>,
}

impl<'a> Head<'a> {
    pub fn new(src: &'a str, n: Node<'a>) -> Head<'a> {
        let mut c = n.walk();
        Head {
            kinds: n.children(&mut c).map(|k| k.kind()).collect(),
            annotations: annotations(src, n).into_iter().collect(),
        }
    }

    /// Whether it has a child of this kind, as `has_modifier`.
    pub fn has(&self, kind: &str) -> bool {
        self.kinds.contains(kind)
    }
}

/// A method's parameters.
pub(crate) fn params(m: Node) -> Vec<Node> {
    m.child_by_field_name("parameters")
        .map_or_else(Vec::new, |p| {
            let mut c = p.walk();
            p.named_children(&mut c)
                .filter(|x| x.kind() == "formal_parameter")
                .collect()
        })
}

/// A parameter declared `Object`, `java.lang.Object`, `def` or untyped.
pub(super) fn object_param(src: &str, p: Node) -> bool {
    p.child_by_field_name("type")
        .is_none_or(|t| matches!(text(t, src), "Object" | "java.lang.Object" | "def"))
}

pub(super) fn method_name<'a>(src: &'a str, m: Node) -> &'a str {
    m.child_by_field_name("name").map_or("", |n| text(n, src))
}

/// The text of a quoted string literal (`'...'`, `"..."` or a triple-quoted one) with
/// nothing interpolated and no escapes. `None` for a slashy string, whose author chose a
/// regular expression, and for anything else.
pub(super) fn plain_quoted(src: &str, n: Node) -> Option<String> {
    let n = unparen(n);
    if n.kind() != "string_literal" || has_interpolation(n) {
        return None;
    }
    let t = text(n, src);
    let q = ["'''", "\"\"\"", "'", "\""]
        .into_iter()
        .find(|q| t.len() >= 2 * q.len() && t.starts_with(q) && t.ends_with(q))?;
    let body = &t[q.len()..t.len() - q.len()];
    (!body.contains('\\')).then(|| body.to_string())
}

/// The method a call names: `name` in `x.name(...)`.
pub(super) fn called_method<'a>(src: &'a str, n: Node) -> Option<&'a str> {
    n.child_by_field_name("function")
        .filter(|f| f.kind() == "field_access")
        .and_then(|f| f.child_by_field_name("field"))
        .map(|f| text(f, src))
}

/// The arguments of a call in parentheses; `None` for a closure or command argument.
pub(super) fn call_args(n: Node) -> Option<Node> {
    n.child_by_field_name("arguments")
        .filter(|a| a.kind() == "argument_list")
}

/// The node above `n`, past any parentheses.
pub(super) fn parent_past_parens<'a>(tree: &Lazy<'a>, n: Node<'a>) -> Option<Node<'a>> {
    let mut up = tree.up(n);
    while let Some(p) = up.filter(|p| p.kind() == "parenthesized_expression") {
        up = tree.up(p);
    }
    up
}

pub(super) fn operator<'a>(n: Node<'a>) -> &'a str {
    n.child_by_field_name("operator").map_or("", |o| o.kind())
}

#[cfg(test)]
mod tests {
    fn loose(src: &str) -> (usize, usize) {
        let tree = crate::parse(src);
        super::loose_lines(src, tree.root_node(), &[tree.root_node().byte_range()])
    }

    #[test]
    fn lines_that_need_brackets_to_go_on() {
        // Groovy 2.4 doesn't compile these
        for op in [
            "*",
            "/",
            "%",
            "&&",
            "||",
            "==",
            "!=",
            "<",
            ">=",
            "<=>",
            "=~",
            "==~",
            "&",
            "|",
            "^",
            "<<",
            ">>",
            "..",
            "in",
            "instanceof",
            "as",
            "=",
            "+=",
        ] {
            assert_eq!(
                loose(&format!("x()\ndef f() {{ a\n {op} B }}\n")),
                (1, 0),
                "{op}"
            );
        }
        // every Groovy ends the statement before these
        for next in ["- b", "+ b", "(b)", "[b]", "++b"] {
            assert_eq!(loose(&format!("def x = a\n {next}\n")), (0, 1), "{next}");
        }
        for fine in [
            "def x = (a\n && b\n - c)\n",
            "f(a\n && b, [c\n - d])\n",
            "x = [a\n + b, c: d\n * e]\n",
            "x = a[b\n - c]\n",
            "x = a &&\n (b) +\n [c]\n",
            "x = a\n .b()\n ?.c\n ?: d\n",
            "x = a\n ? b\n : c\n",
            "/*\n * a\n * b\n */\nx = '''a\n- b\n+ c'''\n",
            "x = \"\"\"${a}\n- b\n&& c\"\"\"\n",
        ] {
            assert_eq!(loose(fine), (0, 0), "{fine}");
        }
        // a block in brackets is on its own again
        assert_eq!(loose("f(a, { b\n && c })\n"), (1, 0));
        assert_eq!(loose("x = \"${a\n && b}\"\n"), (1, 0));
        assert_eq!(loose("x = (a // b\n && c)\n"), (0, 0));
        assert_eq!(loose("x = a // b\n && c\n"), (1, 0));
    }

    #[test]
    fn many_lines_scale_linearly() {
        for one in ["x = (a\n && b)\n", "f(", "x = a\n [0]\n"] {
            let run = |n: usize| {
                let src = one.repeat(n);
                let tree = crate::parse(&src);
                let root = tree.root_node();
                super::loose_lines(&src, root, &[root.byte_range()]);
            };
            crate::scaling::assert_scales_up_to(one, run, 1_000, 64_000, 4, 8);
        }
    }
}
