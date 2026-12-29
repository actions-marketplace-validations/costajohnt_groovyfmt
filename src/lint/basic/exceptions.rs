//! Rules on `throw`, `catch` and `finally`, and code a jump leaves unreachable.

use super::super::ast::{
    Lazy, annotations, is_comment, is_jump, is_method, next_statement, prev_statement, same_frame,
    unparen,
};
use super::super::{Violation, at, quoted};
use crate::text;
use std::collections::HashMap;
use tree_sitter::Node;

/// DeadCode: a statement after `return`, `throw`, `break` or `continue` in the same block.
/// Declarations are not dead (a script's methods and classes come after its `return`), and
/// neither is a labeled statement, which another path can reach. A `break` right after a
/// `return` or `throw` (the switch-case habit) is redundant but left alone: it is kept on
/// purpose, so that removing the jump can't let the case fall through. A `break` after a
/// `break` or `continue` serves no such purpose and is reported (on real code, a doubled
/// line). Code on the jump's own line is left alone too: the grammar splits some one-line
/// returns in two (`return pipeline { ... }`, `return o instanceof T t && ...`).
///
/// Driven by the jumps, which are few, instead of by every block's statements. Most are the
/// last of their block, or the body of an `if` on its line: the text around them says so,
/// without a look at the tree.
pub(super) fn dead_code(src: &str, tree: &Lazy, jump: Node, v: &mut Vec<Violation>) {
    let after = src[jump.end_byte()..].trim_start_matches(|c: char| c.is_whitespace() || c == ';');
    let before = src[..jump.start_byte()].trim_end_matches([' ', '\t']);
    if after.is_empty() || after.starts_with('}') || before.ends_with(')') {
        return;
    }
    let in_block = tree.parent(jump).is_some_and(|p| {
        matches!(
            p.kind(),
            "block" | "closure" | "switch_case" | "switch_default" | "source_file"
        )
    });
    let Some(s) = next_statement(tree, jump).filter(|_| in_block) else {
        return;
    };
    // after two jumps in a row, the first one reports
    if prev_statement(tree, jump).is_some_and(is_jump) {
        return;
    }
    let k = s.kind();
    let declaration = k.ends_with("_declaration")
        && !matches!(
            k,
            "local_variable_declaration" | "multi_assignment_declaration"
        );
    let habit =
        k == "break_statement" && matches!(jump.kind(), "return_statement" | "throw_statement");
    if !declaration
        && !habit
        && k != "labeled_statement"
        && s.start_position().row > jump.end_position().row
    {
        v.push(at(
            s,
            "DeadCode",
            "This code can never run: it follows a return, throw, break or continue; remove it or move it before".into(),
        ));
    }
}

/// Whether `n` is code that Groovy compiles to a method without a value, as far as its kind and
/// type say (`void_return` looks closer).
pub(super) fn returns_nothing(src: &str, n: Node, kind: &str) -> bool {
    match kind {
        "method_declaration" => n
            .child_by_field_name("return_type")
            .is_some_and(|t| text(t, src) == "void"),
        "constructor_declaration" | "static_initializer" => true,
        _ => false,
    }
}

/// VoidMethodReturnsValue: the value of the `return` at `n`, in a method, constructor or static
/// initializer that has none. A `return` belongs to the closure, lambda or method right around it.
pub(super) fn void_return(
    path: &std::path::Path,
    src: &str,
    tree: &Lazy,
    n: Node,
    around: &HashMap<usize, Node>,
    v: &mut Vec<Violation>,
) {
    let mut c = n.walk();
    let Some(value) = n.named_children(&mut c).find(|x| !is_comment(*x)) else {
        return;
    };
    if text(unparen(value), src) == "null" {
        return;
    }
    // code nested deeper is left alone, so that each `return` in it doesn't go through all of it
    let Some(m) = tree.above(n).take(200).find(|a| {
        matches!(
            a.kind(),
            "closure" | "lambda_expression" | "class_body" | "static_initializer"
        ) || a.kind().ends_with("_declaration")
    }) else {
        return;
    };
    let kind = m.kind();
    let name = m.child_by_field_name("name").map_or("", |x| text(x, src));
    if !returns_nothing(src, m, kind)
        || kind == "constructor_declaration" && is_method(src, m, around)
    {
        return;
    }
    // a script's `main` is no method before Groovy 5
    if name == "main" && tree.parent(m).is_some_and(|p| p.kind() == "source_file") {
        return;
    }
    let file = path.file_name().map(|f| f.to_string_lossy());
    if (file.is_some_and(|f| crate::is_jenkinsfile(&f)) || super::super::library_step(path))
        && !annotations(src, m).contains(&"NonCPS")
    {
        return;
    }
    let what = match kind {
        "method_declaration" => format!("The void method {}", quoted(name)),
        "constructor_declaration" => "A constructor".into(),
        _ => "A static initializer".into(),
    };
    v.push(at(
        n,
        "VoidMethodReturnsValue",
        format!("{what} returns a value, which Groovy doesn't compile"),
    ));
}

/// ReturnFromFinallyBlock, ThrowExceptionFromFinallyBlock, AssertWithinFinallyBlock. A
/// `throw` inside a `try` with a `catch`, within the `finally`, may be caught there, so it
/// is left alone. A `finally` in this one reports what is in it.
pub(super) fn finally(tree: &Lazy, n: Node, v: &mut Vec<Violation>) {
    let Some(body) = n.child_by_field_name("body") else {
        return;
    };
    crate::preorder(body, |x| {
        if x != body
            && matches!(
                x.kind(),
                "closure" | "lambda_expression" | "class_body" | "finally_clause"
            )
        {
            return false;
        }
        match x.kind() {
            "return_statement" if same_frame(tree, x, body) => v.push(at(
                x,
                "ReturnFromFinallyBlock",
                "Returning from a finally block discards the exception or return value of the try; move the return out of the finally".into(),
            )),
            "throw_statement" if same_frame(tree, x, body) && !maybe_caught(tree, x, body) => v.push(at(
                x,
                "ThrowExceptionFromFinallyBlock",
                "Throwing from a finally block hides the exception the try may have thrown; handle the error without throwing".into(),
            )),
            "assert_statement" if same_frame(tree, x, body) => v.push(at(
                x,
                "AssertWithinFinallyBlock",
                "A failing assert in a finally block hides the exception the try may have thrown; check before the finally".into(),
            )),
            _ => {}
        }
        true
    });
}

/// `x` is in the body of a `try` with a `catch`, below `top`.
pub(super) fn maybe_caught(tree: &Lazy, x: Node, top: Node) -> bool {
    let mut child = x;
    for a in tree.above(x) {
        if a == top {
            return false;
        }
        if a.kind() == "try_statement"
            && a.child_by_field_name("body") == Some(child)
            && a.children(&mut a.walk())
                .any(|c| c.kind() == "catch_clause")
        {
            return true;
        }
        child = a;
    }
    false
}

/// A simple class name that reads as an exception: capitalized, ending in `Exception`,
/// `Failure` or `Fault`.
pub(super) fn exception_like(name: &str) -> bool {
    name.starts_with(|c: char| c.is_ascii_uppercase())
        && ["Exception", "Failure", "Fault"]
            .iter()
            .any(|s| name.ends_with(s))
}

/// MissingNewInThrowStatement: `throw RuntimeException('x')`, which calls a method that
/// doesn't exist instead of creating the exception.
pub(super) fn missing_new(src: &str, n: Node, v: &mut Vec<Violation>) {
    let Some(e) = n.named_child(0).map(unparen) else {
        return;
    };
    // `throw RuntimeException('x')`, or `throw RuntimeException`, which throws a Class
    let f = if e.kind() == "method_invocation" {
        e.child_by_field_name("function")
    } else {
        Some(e)
    };
    if let Some(f) = f
        && f.kind() == "identifier"
        && exception_like(text(f, src))
    {
        v.push(at(
            e,
            "MissingNewInThrowStatement",
            format!(
                "This throw is missing `new`: it calls a method named {} (or throws the class itself) instead of creating the exception; write `throw new {0}(...)`",
                quoted(text(f, src))),
        ));
    }
}

/// ExceptionNotThrown: a catch block ending in `new SomeException(...)` that isn't thrown.
/// Not when that value is what the method or closure returns (Groovy returns the last
/// expression), unless the method is `void`.
pub(super) fn exception_not_thrown(src: &str, tree: &Lazy, n: Node, v: &mut Vec<Violation>) {
    let Some(body) = n.child_by_field_name("body") else {
        return;
    };
    let mut c = body.walk();
    let Some(last) = body
        .named_children(&mut c)
        .filter(|s| !is_comment(*s))
        .last()
    else {
        return;
    };
    let Some(e) = last.named_child(0).filter(|e| {
        last.kind() == "expression_statement" && e.kind() == "object_creation_expression"
    }) else {
        return;
    };
    let ty = e.child_by_field_name("type").map_or("", |t| text(t, src));
    let simple = ty
        .split('<')
        .next()
        .unwrap_or("")
        .rsplit('.')
        .next()
        .unwrap_or("");
    if !simple.ends_with("Exception")
        || e.child_by_field_name("body").is_some()
        || returned(src, tree, n)
    {
        return;
    }
    v.push(at(
        e,
        "ExceptionNotThrown",
        format!(
            "This creates a {simple} and drops it; did you mean `throw new {simple}(...)`?",
            simple = quoted(simple)
        ),
    ));
}

/// Whether the value of the catch clause `n` can be the value its method or closure returns:
/// the `try` is the last statement there, possibly through more blocks and branches.
pub(super) fn returned(src: &str, tree: &Lazy, n: Node) -> bool {
    let mut x = tree.parent(n); // the try
    while let Some(s) = x {
        let Some(p) = tree.parent(s) else {
            return false;
        };
        match p.kind() {
            "block" | "closure" => {
                let mut c = p.walk();
                let last = p.named_children(&mut c).filter(|k| !is_comment(*k)).last();
                if last != Some(s) {
                    return false;
                }
                let Some(owner) = tree.parent(p).filter(|_| p.kind() == "block") else {
                    // a closure returns its last value
                    return true;
                };
                match owner.kind() {
                    "method_declaration" => {
                        return owner
                            .child_by_field_name("return_type")
                            .is_none_or(|t| text(t, src) != "void");
                    }
                    "constructor_declaration" | "static_initializer" | "instance_initializer" => {
                        return false;
                    }
                    "lambda_expression" => return true,
                    _ => x = Some(owner),
                }
            }
            "if_statement" | "labeled_statement" | "try_statement" | "catch_clause"
            | "finally_clause" | "switch_case" | "switch_default" | "switch_block" => x = Some(p),
            "source_file" => return true,
            _ => return false,
        }
    }
    false
}
