//! Rules on declaring `equals`, `hashCode` and `toString`.

use super::super::ast::{
    Lazy, annotations, has_modifier, is_comment, method_name, object_param, params, unparen,
};
use super::super::{Violation, at, quoted};
use crate::text;
use std::collections::HashSet;
use tree_sitter::Node;

/// EqualsAndHashCode: a class that defines `equals(Object)` without `hashCode()`. Not when an
/// annotation generates it (`@EqualsAndHashCode`, `@Canonical`, `@Immutable`, `@Value`-style
/// transforms). CodeNarc also flags `hashCode()` without `equals`, but that keeps the
/// contract (identity equality, any hash), and on real code it only found deliberate test
/// fixtures, so groovyfmt doesn't.
pub(super) fn equals_and_hash_code(src: &str, n: Node, v: &mut Vec<Violation>) {
    let Some(body) = n.child_by_field_name("body") else {
        return;
    };
    let (mut equals, mut hash) = (None, false);
    let mut c = body.walk();
    for m in body.named_children(&mut c).filter(|m| {
        matches!(m.kind(), "method_declaration" | "constructor_declaration")
            && matches!(method_name(src, *m), "equals" | "hashCode")
            && !has_modifier(*m, "static")
    }) {
        let p = params(m);
        match method_name(src, m) {
            "equals" if p.len() == 1 && object_param(src, p[0]) => equals = Some(m),
            "hashCode" if p.is_empty() => hash = true,
            _ => {}
        }
    }
    let Some(equals) = equals.filter(|_| !hash) else {
        return;
    };
    if identity_only(src, equals)
        || (has_modifier(n, "abstract") && calls_abstract(src, body, equals))
    {
        return;
    }
    let generated = annotations(src, n).iter().any(|a| {
        matches!(
            *a,
            "EqualsAndHashCode" | "Canonical" | "Immutable" | "Value" | "AutoValue" | "Data"
        )
    });
    // a superclass can supply the hashCode()
    let mut c = n.walk();
    if !generated && !n.children(&mut c).any(|k| k.kind() == "superclass") {
        let name = n.child_by_field_name("name").map_or("", |x| text(x, src));
        v.push(at(
            n.child_by_field_name("name").unwrap_or(n),
            "EqualsAndHashCode",
            format!(
                "Class {name} defines equals(Object) but not hashCode(); equal objects must have equal hash codes, so define hashCode() too", name = quoted(name)),
        ));
    }
}

/// Whether `equals(Object)` is never broader than identity, so the inherited identity
/// `hashCode()` keeps the contract: its body is one statement, optionally `return`, of
/// `false`, `this.is(o)`, `o.is(this)`, `DefaultGroovyMethods.is(this, o)` and `o == null`,
/// joined by `||` (grails-core's `VersionComparator` and `NullSafeNavigator`).
pub(super) fn identity_only(src: &str, equals: Node) -> bool {
    let (Some(p), Some(body)) = (
        params(equals)
            .first()
            .and_then(|p| p.child_by_field_name("name")),
        equals.child_by_field_name("body"),
    ) else {
        return false;
    };
    let p = text(p, src);
    let mut c = body.walk();
    let stmts: Vec<Node> = body
        .named_children(&mut c)
        .filter(|s| !is_comment(*s))
        .collect();
    let [s] = stmts[..] else { return false };
    if !matches!(s.kind(), "return_statement" | "expression_statement") {
        return false;
    }
    // `todo` takes the sides of a `||`, on a stack of its own: a chain of them can be deep
    fn identity<'a>(src: &str, p: &str, e: Node<'a>, todo: &mut Vec<Node<'a>>) -> bool {
        let e = unparen(e);
        let side = |f| e.child_by_field_name(f);
        match e.kind() {
            "boolean_literal" => text(e, src) == "false",
            "binary_expression" => match e.child_by_field_name("operator").map_or("", |o| o.kind())
            {
                "||" => {
                    todo.extend(side("left"));
                    todo.extend(side("right"));
                    true
                }
                "==" => {
                    let t = [side("left"), side("right")].map(|x| x.map_or("", |x| text(x, src)));
                    t == ["null", p] || t == [p, "null"]
                }
                _ => false,
            },
            "method_invocation" => {
                let Some(f) = side("function") else {
                    return false;
                };
                let mut ops: Vec<&str> = side("arguments")
                    .map(|a| {
                        a.named_children(&mut a.walk())
                            .map(|x| text(x, src))
                            .collect()
                    })
                    .unwrap_or_default();
                let name = if f.kind() == "field_access" {
                    let object = f.child_by_field_name("object").map_or("", |o| text(o, src));
                    if object != "DefaultGroovyMethods" {
                        ops.push(object);
                    }
                    f.child_by_field_name("field").map_or("", |x| text(x, src))
                } else {
                    text(f, src)
                };
                name == "is" && (ops == [p, "this"] || ops == ["this", p])
            }
            _ => false,
        }
    }
    let mut todo: Vec<Node> = s.named_child(0).into_iter().collect();
    let some = !todo.is_empty();
    while let Some(e) = todo.pop() {
        if !identity(src, p, e, &mut todo) {
            return false;
        }
    }
    some
}

/// Whether `equals` calls one of the methods its class declares abstract: equality is left
/// to the subclasses (hoist-core's `Filter`), so `hashCode()` belongs with them too.
pub(super) fn calls_abstract(src: &str, class_body: Node, equals: Node) -> bool {
    let mut c = class_body.walk();
    let abstract_methods: HashSet<&str> = class_body
        .named_children(&mut c)
        .filter(|m| m.kind() == "method_declaration" && has_modifier(*m, "abstract"))
        .map(|m| method_name(src, m))
        .collect();
    let mut calls = false;
    if let Some(body) = equals.child_by_field_name("body") {
        crate::preorder(body, |x| {
            if x.kind() == "method_invocation"
                && let Some(f) = x.child_by_field_name("function")
            {
                let name = match f.kind() {
                    "identifier" => text(f, src),
                    "field_access"
                        if f.child_by_field_name("object")
                            .is_some_and(|o| text(o, src) == "this") =>
                    {
                        f.child_by_field_name("field").map_or("", |x| text(x, src))
                    }
                    _ => "",
                };
                calls |= abstract_methods.contains(name);
            }
            !calls
        });
    }
    calls
}

/// Whether class `c`, or a superclass declared in the same file, declares `equals(Object)`,
/// which can delegate to a typed overload.
pub(super) fn declares_object_equals<'a>(src: &str, tree: &Lazy<'a>, mut c: Node<'a>) -> bool {
    // ponytail: a bounded walk up `extends`, which also stops a cycle
    for _ in 0..8 {
        let known = tree.names(c, "equals", || {
            let mut all = Vec::new();
            if own_object_equals(src, c) {
                all.push(("equals".to_string(), c));
            } else if let Some(sup) = superclass(src, tree, c) {
                all.push(("superclass".to_string(), sup));
            }
            all
        });
        if known.contains_key("equals") {
            return true;
        }
        let next = known.get("superclass").and_then(|s| tree.node(*s.first()?));
        let Some(next) = next else { return false };
        c = next;
    }
    false
}

/// Whether class `c` itself declares `equals(Object)`.
fn own_object_equals(src: &str, c: Node) -> bool {
    let Some(body) = c.child_by_field_name("body") else {
        return false;
    };
    let mut w = body.walk();
    body.named_children(&mut w).any(|m| {
        matches!(m.kind(), "method_declaration" | "constructor_declaration")
            && method_name(src, m) == "equals"
            && !has_modifier(m, "static")
            && matches!(params(m)[..], [p] if object_param(src, p))
    })
}

/// The superclass of `c`, if the file declares it.
fn superclass<'a>(src: &str, tree: &Lazy<'a>, c: Node<'a>) -> Option<Node<'a>> {
    let sup = c
        .children(&mut c.walk())
        .find(|k| k.kind() == "superclass")
        .and_then(|s| {
            s.children(&mut s.walk())
                .filter(|t| t.is_named() && t.kind() != "annotation")
                .last()
        })?;
    let sup = text(sup, src).split('<').next().unwrap_or("");
    let sup = sup.rsplit('.').next().unwrap_or("").trim();
    let classes = tree.names(tree.root(), "classes", || {
        let mut all = Vec::new();
        crate::preorder(tree.root(), |x| {
            if x.kind() == "class_declaration"
                && let Some(n) = x.child_by_field_name("name")
            {
                all.push((text(n, src).to_string(), x));
            }
            true
        });
        all
    });
    tree.node(*classes.get(sup)?.first()?)
}

/// EqualsOverloaded, ObjectOverrideMisspelledMethodName, ToStringReturnsNull.
pub(super) fn method<'a>(src: &str, tree: &Lazy<'a>, m: Node<'a>, v: &mut Vec<Violation>) {
    let name = method_name(src, m);
    // only equal(s), hashCode and toString in any case
    if !matches!(name.len(), 5 | 6 | 8) || has_modifier(m, "static") {
        return;
    }
    let p = params(m);
    let at_name = |rule, msg: String| at(m.child_by_field_name("name").unwrap_or(m), rule, msg);
    // only the one-parameter form looks like an override; `equals(a, b)` implementing an
    // interface (Hibernate's UserType) or a Spock feature named `equals` is something else
    // nor an abstract declaration, nor an overload that a class's equals(Object) can call
    if name == "equals"
        && p.len() == 1
        && !object_param(src, p[0])
        && m.child_by_field_name("body").is_some()
        // implements a base class's own typed hook (jjwt's `equals(Jwk)`, #212)
        && !annotations(src, m).contains(&"Override")
        && !tree
            .parent(m)
            .and_then(|b| tree.parent(b))
            .is_some_and(|c| declares_object_equals(src, tree, c))
    {
        v.push(at_name(
            "EqualsOverloaded",
            "This equals() takes a typed parameter, so it overloads equals instead of overriding it, and contains and map or set lookups ignore it; declare equals(Object)".into(),
        ));
    }
    let lower = name.to_ascii_lowercase();
    let misspelled = match lower.as_str() {
        "equals" | "equal" => name != "equals" && p.len() == 1 && object_param(src, p[0]),
        "hashcode" => name != "hashCode" && p.is_empty(),
        "tostring" => name != "toString" && p.is_empty(),
        _ => false,
    };
    if misspelled {
        let right = match lower.as_str() {
            "hashcode" => "hashCode",
            "tostring" => "toString",
            _ => "equals",
        };
        v.push(at_name(
            "ObjectOverrideMisspelledMethodName",
            format!("`{name}` looks like a misspelling of {right}, so it doesn't override Object.{right}; rename it to {right}", name = quoted(name)),
        ));
    }
    if name == "toString"
        && p.is_empty()
        && let Some(body) = m.child_by_field_name("body")
    {
        to_string_returns_null(body, v);
    }
}

/// ToStringReturnsNull: `return null` in toString(), a last statement `null`, or an empty
/// body (which returns null).
pub(super) fn to_string_returns_null(body: Node, v: &mut Vec<Violation>) {
    let msg = || {
        "toString() returns null here, which breaks string concatenation and logging; return a string".to_string()
    };
    let mut c = body.walk();
    let stmts: Vec<Node> = body
        .named_children(&mut c)
        .filter(|s| !is_comment(*s))
        .collect();
    match stmts.last() {
        None => v.push(at(body, "ToStringReturnsNull", msg())),
        Some(s)
            if s.kind() == "expression_statement"
                && s.named_child(0)
                    .is_some_and(|e| unparen(e).kind() == "null_literal") =>
        {
            v.push(at(*s, "ToStringReturnsNull", msg()))
        }
        _ => {}
    }
    crate::preorder(body, |x| {
        if matches!(x.kind(), "closure" | "lambda_expression" | "class_body") {
            return false;
        }
        if x.kind() == "return_statement"
            && x.named_child(0)
                .is_some_and(|e| unparen(e).kind() == "null_literal")
        {
            v.push(at(x, "ToStringReturnsNull", msg()));
        }
        true
    });
}
