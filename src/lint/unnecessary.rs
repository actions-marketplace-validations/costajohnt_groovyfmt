//! The rules of CodeNarc's `unnecessary` ruleset on declarations and statements: words and
//! statements that can go without changing what the code does.
//!
//! In Groovy many of these are needed after all in some place, so each fix is only offered
//! where the code means the same without the word. What was run on Groovy 2.4, 3, 4 and 5 to
//! know that is in the tests.

use super::ast::{annotations, first_named, is_path, named, on_its_own, operator, params, unparen};
use super::options::{Opt, Preset, RuleOptions};
use super::themes::{Cx, block_statements, members, name_of};
use super::{Edit, Rule, Violation, at, has_interpolation, own_lines, quoted};
use crate::text;
use tree_sitter::Node;

pub(super) const RULES: &[Rule] = &[
    // Unnecessary code (src/lint/unnecessary.rs)
    Rule {
        name: "UnnecessaryCatchBlock",
        default: false,
        description: "a `catch` that only throws what it caught, when every `catch` of the `try` does",
        why: "The exception goes up without it too.",
        bad: "try {\n    save(order)\n} catch (IOException e) {\n    throw e\n} finally {\n    close()\n}",
        good: "try {\n    save(order)\n} finally {\n    close()\n}",
        fixable: true,
    },
    Rule {
        name: "UnnecessaryConstructor",
        default: false,
        description: "the only constructor of a class when it takes nothing and does nothing, or only calls `super()`; not a private or protected one, nor in a class whose annotations write constructors (`@TupleConstructor`, `@Canonical` and the like)",
        why: "Groovy adds the same constructor to a class that has none.",
        bad: "class Cart {\n    List items = []\n\n    Cart() {\n    }\n}",
        good: "class Cart {\n    List items = []\n}",
        fixable: true,
    },
    Rule {
        name: "UnnecessaryDefInFieldDeclaration",
        default: false,
        description: "`def` on a field that has a type, or is `private`, `protected`, `public`, `static`, `final` or `strictfp`",
        why: "`def` only says that this is a declaration, which the other word says too.",
        bad: "class Cart {\n    private def items = []\n}",
        good: "class Cart {\n    private items = []\n}",
        fixable: true,
    },
    Rule {
        name: "UnnecessaryDefInMethodDeclaration",
        default: false,
        description: "`def` on a constructor, or on a method that has a return type or a modifier such as `private` or `static`; not on one with type parameters",
        why: "`def` only says that this is a declaration, which the other word says too.",
        bad: "class Cart {\n    private def total() { 0 }\n}",
        good: "class Cart {\n    private total() { 0 }\n}",
        fixable: true,
    },
    Rule {
        name: "UnnecessaryDefInVariableDeclaration",
        default: false,
        description: "`def` on a variable that has a type, or is `final` or the like",
        why: "`def` only says that this is a declaration, which the other word says too.",
        bad: "def String name = 'Ann'",
        good: "String name = 'Ann'",
        fixable: true,
    },
    Rule {
        name: "UnnecessaryElseStatement",
        default: false,
        description: "an `else` when each branch before it always returns",
        why: "The code of the `else` can follow the `if`, less deeply nested. Many prefer to see the two cases side by side, so the rule is off by default.",
        bad: "def fee(order) {\n    if (order.paid) {\n        return 0\n    } else {\n        return order.total * 0.1\n    }\n}",
        good: "def fee(order) {\n    if (order.paid) {\n        return 0\n    }\n    return order.total * 0.1\n}",
        fixable: false,
    },
    Rule {
        name: "UnnecessaryFinalOnPrivateMethod",
        default: false,
        description: "a method that is both `private` and `final`",
        why: "Nothing outside the class sees a private method, so no subclass can override it.",
        bad: "class Cart {\n    private final int total() { 0 }\n}",
        good: "class Cart {\n    private int total() { 0 }\n}",
        fixable: true,
    },
    Rule {
        name: "UnnecessaryIfStatement",
        default: false,
        description: "an `if` that only answers `true` or `false`, or a branch that is only a constant and isn't the last statement of its block",
        why: "The condition is the answer already. A constant alone does nothing: a `return` may be missing.",
        bad: "def isFree(order) {\n    if (order.total == 0) {\n        return true\n    } else {\n        return false\n    }\n}",
        good: "def isFree(order) {\n    return order.total == 0\n}",
        fixable: true,
    },
    Rule {
        name: "UnnecessaryNullCheck",
        default: false,
        description: "a condition `x != null && x.y`, which is `x?.y`; `x.y && x != null`, where `x.y` has already failed for null; and `this` or `super` compared with null",
        why: "The null-safe operator says the same in one step.",
        bad: "def order = next()\nif (order != null && order.paid) {\n    ship(order)\n}",
        good: "def order = next()\nif (order?.paid) {\n    ship(order)\n}",
        fixable: true,
    },
    Rule {
        name: "UnnecessaryNullCheckBeforeInstanceOf",
        default: false,
        description: "`x != null && x instanceof T`",
        why: "null is an instance of nothing, so the `instanceof` is false for it already.",
        bad: "def value = next()\nif (value != null && value instanceof Number) {\n    add(value)\n}",
        good: "def value = next()\nif (value instanceof Number) {\n    add(value)\n}",
        fixable: true,
    },
    Rule {
        name: "UnnecessaryOverridingMethod",
        default: false,
        description: "a method that only calls the same method of the superclass with the same arguments; not one with an annotation other than `@Override`, a `synchronized` or `final` one, or `clone`",
        why: "The class inherits the method without it. It can be there to make a protected method public, which needs the superclass to know, so the rule is off by default.",
        bad: "class Cart extends Basket {\n    @Override\n    void add(item) {\n        super.add(item)\n    }\n}",
        good: "class Cart extends Basket {\n}",
        fixable: false,
    },
    Rule {
        name: "UnnecessaryPublicModifier",
        default: false,
        description: "`public` on a class, a method or a constructor; not on a method with type parameters, nor under `@PackageScope`",
        why: "Everything but a field is public in Groovy unless it says otherwise.",
        bad: "public class Cart {\n    public int total() { 0 }\n}",
        good: "class Cart {\n    int total() { 0 }\n}",
        fixable: true,
    },
    Rule {
        name: "UnnecessaryReturnKeyword",
        default: false,
        description: "`return` before the value of the last statement of a method or closure, unless the value is a closure",
        why: "A method or closure returns the value of its last statement. Many teams prefer to write the `return`, so the rule is off by default.",
        bad: "def total(items) {\n    return items.sum { it.price }\n}",
        good: "def total(items) {\n    items.sum { it.price }\n}",
        fixable: true,
    },
    Rule {
        name: "UnnecessaryTernaryExpression",
        default: false,
        description: "`x == y ? true : false`, or `?:` with the same value on both sides",
        why: "The condition is the answer already, or doesn't matter.",
        bad: "def free = total == 0 ? true : false",
        good: "def free = total == 0",
        fixable: true,
    },
    Rule {
        name: "UnnecessaryTransientModifier",
        default: false,
        description: "a `transient` field in a class that extends and implements nothing, so it isn't Serializable; not in a class with an annotation",
        why: "`transient` leaves a field out of serialization, which such a class doesn't have. Some libraries that store objects read it too, so the rule is off by default.",
        bad: "class Cart {\n    transient int total\n}",
        good: "class Cart {\n    int total\n}",
        fixable: false,
    },
];

pub(super) const IMPLICIT_ELSE: Opt = Opt {
    name: "checkLastStatementImplicitElse",
    default: Preset::Bool(true),
    about: "also report an `if` without `else` whose other answer is the statement after it, the last of the block",
};

pub(super) const OPTIONS: &[RuleOptions] = &[
    RuleOptions {
        rule: "UnnecessaryConstructor",
        options: &[Opt {
            name: "ignoreAnnotations",
            default: Preset::Bool(true),
            about: "leave out a constructor with an annotation, such as `@Inject`",
        }],
    },
    RuleOptions {
        rule: "UnnecessaryIfStatement",
        options: &[IMPLICIT_ELSE],
    },
];

/// Every rule here, on one node.
pub(super) fn node<'t>(cx: &Cx<'t, '_>, kind: &str, n: Node<'t>, v: &mut Vec<Violation>) {
    match kind {
        "class_declaration" => {
            public(cx, n, kind, v);
            constructor(cx, n, v);
        }
        "method_declaration" | "constructor_declaration" => {
            public(cx, n, kind, v);
            def_in_method(cx, n, kind, v);
            final_private(cx, n, kind, v);
            if kind == "method_declaration" || !is_constructor(cx, n) {
                overriding(cx, n, v);
                if let Some(b) = n.child_by_field_name("body") {
                    last_return(cx, b, v);
                }
            }
        }
        "closure" => {
            last_return(cx, n, v);
            constant_branches(n, v);
        }
        "block" => constant_branches(n, v),
        "field_declaration" => {
            def_in_field(cx, n, v);
            transient(cx, n, v);
        }
        "local_variable_declaration" => def_in_variable(cx, n, v),
        "try_statement" => catches(cx, n, v),
        "if_statement" => {
            true_or_false(cx, n, v);
            needless_else(cx, n, v);
            null_check(cx, n.child_by_field_name("condition"), v);
        }
        "ternary_expression" => {
            ternary(cx, n, v);
            null_check(cx, n.child_by_field_name("condition"), v);
        }
        "while_statement" | "do_while_statement" => {
            null_check(cx, n.child_by_field_name("condition"), v);
        }
        "unary_expression" if operator(n) == "!" => {
            null_check(cx, n.child_by_field_name("operand"), v);
        }
        "assert_statement" => null_check(cx, first_named(n), v),
        "binary_expression" => null_check_before_instanceof(cx, n, v),
        _ => {}
    }
}

/// The most code a fix repeats. Without a limit, conditions nested in one another would each
/// have a copy of all that is in them.
const MOST_CODE: usize = 1000;

/// The word `w` among the modifiers of a declaration.
fn word<'t>(n: Node<'t>, w: &str) -> Option<Node<'t>> {
    let name = n
        .child_by_field_name("name")
        .map_or(n.end_byte(), |x| x.start_byte());
    let mut c = n.walk();
    n.children(&mut c)
        .take_while(|k| k.start_byte() < name)
        .find(|k| k.kind() == w)
}

fn has_word(n: Node, words: &[&str]) -> bool {
    words.iter().any(|w| word(n, w).is_some())
}

/// The edit that takes the word `w` away, with the blanks after it.
fn without(src: &str, w: Node) -> Edit {
    let rest = &src[w.end_byte()..];
    let blank = rest.len() - rest.trim_start_matches([' ', '\t']).len();
    Edit {
        range: w.start_byte()..w.end_byte() + blank,
        with: String::new(),
    }
}

/// Whether a declaration outside a class can start with the type `t`: before a name that
/// starts with a small letter, `foo bar`, Groovy may see a call.
fn reads_as_type(src: &str, t: Node) -> bool {
    let t = text(t, src);
    let base = t.split(['<', '[']).next().unwrap_or("").trim();
    let name = base.rsplit('.').next().unwrap_or("").trim();
    name.starts_with(char::is_uppercase)
        || matches!(
            name,
            "int" | "long" | "short" | "byte" | "char" | "float" | "double" | "boolean" | "void"
        )
}

/// Whether what the grammar calls a constructor is one: it also reads a method without a type
/// as one.
fn is_constructor(cx: &Cx, n: Node) -> bool {
    let class = cx.classes().next();
    n.kind() == "constructor_declaration"
        && class.is_some_and(|c| name_of(cx.src, c) == name_of(cx.src, n))
}

/// The modifiers with which a method needs no type.
const MODIFIERS: &[&str] = &[
    "private",
    "protected",
    "static",
    "final",
    "synchronized",
    "abstract",
    "strictfp",
];

/// UnnecessaryPublicModifier. Under `@PackageScope` a method that isn't marked public loses
/// that.
fn public(cx: &Cx, n: Node, kind: &str, v: &mut Vec<Violation>) {
    let Some(w) = word(n, "public") else { return };
    let scoped = |c| cx.head(c).annotations.contains("PackageScope");
    if annotations(cx.src, n).contains(&"PackageScope")
        || cx.classes().next().is_some_and(scoped)
        || has_type_parameters(n, kind)
    {
        return;
    }
    let returns = n.child_by_field_name("return_type");
    let edit = without(cx.src, w);
    let fix = if kind == "class_declaration"
        || has_word(n, MODIFIERS)
        || (is_constructor(cx, n) && n.child_by_field_name("parameters").is_some())
    {
        Some(edit)
    } else if let Some(d) = word(n, "def") {
        // one edit for both words, as the report on `def` goes with this one
        let (from, to) = (
            w.start_byte().min(d.start_byte()),
            w.end_byte().max(d.end_byte()),
        );
        let words: Vec<&str> = cx.src[from..to].split_whitespace().collect();
        Some(if returns.is_none() && words.len() == 2 {
            Edit {
                range: from..to,
                with: "def".into(),
            }
        } else {
            edit
        })
    } else if let Some(t) = returns {
        let sure = cx.classes().next().is_some() || reads_as_type(cx.src, t);
        (sure && !is_quoted(n)).then_some(edit)
    } else if is_constructor(cx, n) {
        None
    } else {
        // `f() { }` alone would be a call
        Some(Edit {
            range: w.byte_range(),
            with: "def".into(),
        })
    };
    v.push(Violation {
        fix,
        ..at(
            w,
            "UnnecessaryPublicModifier",
            "This is public without the word".into(),
        )
    });
}

/// Whether a method's name is in quotes. The grammar only reads that after a modifier or
/// `def`, not after a type.
fn is_quoted(n: Node) -> bool {
    n.child_by_field_name("name")
        .is_some_and(|x| x.kind() == "quoted_identifier")
}

/// Whether a method or constructor has type parameters. Those of a class don't matter.
fn has_type_parameters(n: Node, kind: &str) -> bool {
    let mut c = n.walk();
    kind != "class_declaration"
        && n.children(&mut c)
            .any(|k| k.kind().ends_with("type_parameters"))
}

fn def_in_method(cx: &Cx, n: Node, kind: &str, v: &mut Vec<Violation>) {
    let Some(w) = word(n, "def") else { return };
    let returns = n.child_by_field_name("return_type");
    let in_class = cx.classes().next();
    let constructor = in_class.is_some_and(|c| {
        c.kind() != "object_creation_expression" && name_of(cx.src, c) == name_of(cx.src, n)
    }) && returns.is_none();
    let modified = has_word(n, MODIFIERS);
    let public = word(n, "public").is_some();
    if has_type_parameters(n, kind) || !(constructor || modified || public || returns.is_some()) {
        return;
    }
    // beside `public` alone it stays: UnnecessaryPublicModifier takes that one away
    let sure = constructor
        || modified
        || returns
            .is_some_and(|t| (in_class.is_some() || reads_as_type(cx.src, t)) && !is_quoted(n));
    v.push(Violation {
        fix: sure.then(|| without(cx.src, w)),
        ..at(w, "UnnecessaryDefInMethodDeclaration", DEF.into())
    });
}

const DEF: &str = "def is not needed beside a type or another modifier";

fn def_in_field(cx: &Cx, n: Node, v: &mut Vec<Violation>) {
    let Some(w) = word_of_field(n, "def") else {
        return;
    };
    let modifiers = [
        "private",
        "protected",
        "public",
        "static",
        "final",
        "strictfp",
    ];
    if n.child_by_field_name("type").is_some()
        || modifiers.iter().any(|m| word_of_field(n, m).is_some())
    {
        v.push(Violation {
            fix: Some(without(cx.src, w)),
            ..at(w, "UnnecessaryDefInFieldDeclaration", DEF.into())
        });
    }
}

/// `word` for a declaration of variables, whose names are in its declarators.
fn word_of_field<'t>(n: Node<'t>, w: &str) -> Option<Node<'t>> {
    let mut c = n.walk();
    n.children(&mut c)
        .take_while(|k| k.kind() != "variable_declarator" && k.kind() != "identifier")
        .find(|k| k.kind() == w)
}

fn def_in_variable(cx: &Cx, n: Node, v: &mut Vec<Violation>) {
    let Some(w) = word_of_field(n, "def") else {
        return;
    };
    let of_type = n.child_by_field_name("type");
    let modified = MODIFIERS
        .iter()
        .chain(&["public", "transient", "volatile"])
        .any(|m| word_of_field(n, m).is_some());
    if of_type.is_none() && !modified {
        return;
    }
    let sure = modified || of_type.is_some_and(|t| reads_as_type(cx.src, t));
    v.push(Violation {
        fix: sure.then(|| without(cx.src, w)),
        ..at(w, "UnnecessaryDefInVariableDeclaration", DEF.into())
    });
}

/// UnnecessaryTransientModifier. CodeNarc also reports a class that extends or implements
/// something of another file, which may be Serializable.
fn transient(cx: &Cx, n: Node, v: &mut Vec<Violation>) {
    let Some(w) = word_of_field(n, "transient") else {
        return;
    };
    let Some(class) = cx.class().filter(|c| c.kind() == "class_declaration") else {
        return;
    };
    let mut c = class.walk();
    let parent = class
        .children(&mut c)
        .any(|k| matches!(k.kind(), "superclass" | "super_interfaces" | "annotation"));
    if !parent {
        v.push(at(
            w,
            "UnnecessaryTransientModifier",
            "The class isn't Serializable, so transient does nothing".into(),
        ));
    }
}

/// UnnecessaryFinalOnPrivateMethod.
fn final_private(cx: &Cx, n: Node, kind: &str, v: &mut Vec<Violation>) {
    let (Some(w), Some(_)) = (word(n, "final"), word(n, "private")) else {
        return;
    };
    // `@SafeVarargs` asks for one of the two, by the Java version
    if (kind == "constructor_declaration" && is_constructor(cx, n))
        || annotations(cx.src, n).contains(&"SafeVarargs")
    {
        return;
    }
    let in_trait = cx.class().is_some_and(|c| c.kind() == "trait_declaration");
    v.push(Violation {
        fix: (!in_trait).then(|| without(cx.src, w)),
        ..at(
            w,
            "UnnecessaryFinalOnPrivateMethod",
            "Nothing can override a private method, so final does nothing".into(),
        )
    });
}

/// The annotations that write a class's constructors, or read the ones it has.
const WRITE_CONSTRUCTORS: &[&str] = &[
    "Canonical",
    "Immutable",
    "ImmutableBase",
    "InheritConstructors",
    "MapConstructor",
    "RecordType",
    "TupleConstructor",
];

/// UnnecessaryConstructor.
fn constructor(cx: &Cx, n: Node, v: &mut Vec<Violation>) {
    let src = cx.src;
    let class = name_of(src, n);
    let all = members(n);
    let mut own = all.iter().enumerate().filter(|(_, m)| {
        matches!(m.kind(), "constructor_declaration" | "method_declaration")
            && name_of(src, **m) == class
            && m.child_by_field_name("return_type").is_none()
    });
    let (Some((i, &m)), None) = (own.next(), own.next()) else {
        return;
    };
    let (Some(ps), Some(body)) = (
        m.child_by_field_name("parameters"),
        m.child_by_field_name("body"),
    ) else {
        return;
    };
    let does_nothing = match &block_statements(body)[..] {
        [] => true,
        [s] => text(*s, src).split_whitespace().collect::<String>() == "super()",
        _ => false,
    };
    let on_class = annotations(src, n);
    let on_it = annotations(src, m);
    if ps.named_child_count() > 0
        || !does_nothing
        || cx.has_comment(m.byte_range())
        || has_word(m, &["private", "protected"])
        || on_it.contains(&"PackageScope")
        || on_class.iter().any(|a| WRITE_CONSTRUCTORS.contains(a))
        || (!on_it.is_empty()
            && cx
                .options
                .bool("UnnecessaryConstructor", "ignoreAnnotations"))
    {
        return;
    }
    // an inner class's takes the object around it, and a comment before is about it
    let inner = cx.nested() && word(n, "static").is_none();
    let commented = i > 0 && super::ast::is_comment(all[i - 1]);
    let sure = !inner && !commented && on_it.is_empty() && on_class.is_empty();
    v.push(Violation {
        fix: own_lines(src, m)
            .filter(|_| sure)
            .map(|e| with_blank(src, e)),
        ..at(
            m.child_by_field_name("name").unwrap_or(m),
            "UnnecessaryConstructor",
            "Groovy adds this constructor itself".into(),
        )
    });
}

/// The deletion of whole lines `e`, and of a blank line before them when what follows is
/// blank too or the end of the block.
fn with_blank(src: &str, e: Edit) -> Edit {
    let before = &src[..e.range.start];
    let last = before.strip_suffix('\n').unwrap_or("");
    let line = last.rfind('\n').map_or(0, |i| i + 1);
    let next = src[e.range.end..].lines().next().unwrap_or("").trim();
    if last[line..].trim().is_empty() && line > 0 && (next.is_empty() || next == "}") {
        return Edit {
            range: line..e.range.end,
            ..e
        };
    }
    e
}

/// UnnecessaryOverridingMethod.
fn overriding(cx: &Cx, n: Node, v: &mut Vec<Violation>) {
    let src = cx.src;
    let Some(body) = n.child_by_field_name("body") else {
        return;
    };
    let [s] = block_statements(body)[..] else {
        return;
    };
    // `return super.f()` too, so that taking the `return` away isn't a new report
    let call = matches!(s.kind(), "expression_statement" | "return_statement")
        .then(|| first_named(s))
        .flatten()
        .filter(|c| c.kind() == "method_invocation" && c.child_by_field_name("closure").is_none());
    let Some(call) = call else { return };
    let name = name_of(src, n);
    let of_super = call.child_by_field_name("function").is_some_and(|f| {
        let is = |field, t| {
            f.child_by_field_name(field)
                .is_some_and(|x| text(x, src) == t)
        };
        f.kind() == "field_access" && is("object", "super") && is("field", name)
    });
    if !of_super
        || name == "clone"
        || has_word(n, &["synchronized", "final"])
        || annotations(src, n).iter().any(|a| *a != "Override")
        || cx.class().is_none_or(|c| c.kind() != "class_declaration")
    {
        return;
    }
    let ps = params(n);
    let all = n.child_by_field_name("parameters");
    let args = super::themes::arguments(call);
    let plain =
        |p: &Node| p.child_by_field_name("default").is_none() && annotations(src, *p).is_empty();
    if args.len() == ps.len()
        && all.is_some_and(|a| named(a).len() == ps.len())
        && ps.iter().all(plain)
        && ps
            .iter()
            .zip(&args)
            .all(|(p, a)| a.kind() == "identifier" && name_of(src, *p) == text(*a, src))
    {
        v.push(at(
            n.child_by_field_name("name").unwrap_or(n),
            "UnnecessaryOverridingMethod",
            format!("The class inherits {} without this", quoted(name)),
        ));
    }
}

/// UnnecessaryCatchBlock.
fn catches(cx: &Cx, n: Node, v: &mut Vec<Violation>) {
    let mut c = n.walk();
    let parts: Vec<Node> = n.children(&mut c).collect();
    let clauses: Vec<usize> = (0..parts.len())
        .filter(|&i| parts[i].kind() == "catch_clause")
        .collect();
    let rethrows = |clause: Node| {
        let name = clause
            .child_by_field_name("parameter")
            .map(|p| name_of(cx.src, p));
        let body = clause.child_by_field_name("body").map(block_statements);
        body.is_some_and(|b| {
            matches!(b[..], [s] if s.kind() == "throw_statement"
                && first_named(s).map(|e| text(e, cx.src)) == name)
        })
    };
    if clauses.is_empty() || !clauses.iter().all(|&i| rethrows(parts[i])) {
        return;
    }
    // a `try` with neither would not parse
    let sure = parts.iter().any(|p| p.kind() == "finally_clause");
    for i in clauses {
        let from = i
            .checked_sub(1)
            .map_or(n.start_byte(), |b| parts[b].end_byte());
        let range = from..parts[i].end_byte();
        v.push(Violation {
            fix: (sure && !cx.has_comment(range.clone())).then(|| Edit {
                range,
                with: String::new(),
            }),
            ..at(
                parts[i],
                "UnnecessaryCatchBlock",
                "This throws what it caught; remove it".into(),
            )
        });
    }
}

/// UnnecessaryReturnKeyword, on the block of a method or on a closure. CodeNarc also reports a
/// `return` without a value, but the value of the statement before it would then be returned.
fn last_return(cx: &Cx, body: Node, v: &mut Vec<Violation>) {
    let last = last_statement(body).filter(|s| s.kind() == "return_statement");
    let Some((s, x)) = last.and_then(|s| Some((s, first_named(s)?))) else {
        return;
    };
    if matches!(x.kind(), "closure" | "lambda_expression") {
        return;
    }
    let between = &cx.src[s.start_byte() + "return".len()..x.start_byte()];
    // at the start of a statement `{` opens a block, `switch` is a statement and `/` may be
    // read as a division
    let starts =
        cx.src[x.start_byte()..].starts_with(['{', '/', '$']) || x.kind() == "switch_expression";
    // the grammar has another tree for `f { }` as a statement, which `fix` refuses
    let command = x.child_by_field_name("closure").is_some()
        && x.child_by_field_name("arguments").is_none()
        && x.child_by_field_name("function")
            .is_some_and(|f| f.kind() == "identifier");
    // Groovy doesn't compile the value a void method returns, and a Jenkins pipeline does return it
    let no_value = cx
        .parent(body)
        .and_then(|m| m.child_by_field_name("return_type"))
        .is_some_and(|t| text(t, cx.src) == "void");
    let sure = !starts && !command && !no_value && between.trim_matches([' ', '\t']).is_empty();
    v.push(Violation {
        fix: sure.then(|| Edit {
            range: s.start_byte()..x.start_byte(),
            with: String::new(),
        }),
        ..at(
            s,
            "UnnecessaryReturnKeyword",
            "The last value is returned without the word".into(),
        )
    });
}

/// The last statement of a block or closure.
fn last_statement(body: Node) -> Option<Node> {
    let mut c = body.walk();
    let last = body.named_children(&mut c);
    let last = last.filter(|s| !super::ast::is_comment(*s)).last();
    last.filter(|s| s.kind() != "closure_parameters")
}

/// What a statement, or a block of one, answers with `return true` or a plain `true`, and
/// whether there is a `return`.
fn answer(src: &str, s: Node) -> Option<(bool, bool)> {
    let s = match s.kind() {
        "block" => match block_statements(s)[..] {
            [s] => s,
            _ => return None,
        },
        _ => s,
    };
    let returns = s.kind() == "return_statement";
    let x = first_named(s).filter(|x| {
        x.kind() == "boolean_literal" && (returns || s.kind() == "expression_statement")
    })?;
    Some((text(x, src) == "true", returns))
}

/// Whether a condition has the value true or false itself, not one that Groovy takes for it.
fn is_boolean(n: Node) -> bool {
    match n.kind() {
        "binary_expression" => matches!(
            operator(n),
            "==" | "!=" | "<" | ">" | "<=" | ">=" | "&&" | "||"
        ),
        "unary_expression" => operator(n) == "!",
        "regex_match_expression" => true,
        _ => false,
    }
}

/// The code for `condition ? yes : !yes`.
fn answered(src: &str, condition: Node, yes: bool) -> Option<String> {
    let c = unparen(condition);
    if !is_boolean(c) || c.byte_range().len() > MOST_CODE {
        return None;
    }
    let t = text(c, src);
    match yes {
        true => Some(on_its_own(src, c)),
        // `!!x` reads no better
        false => (c.kind() != "unary_expression").then(|| format!("!({t})")),
    }
}

/// UnnecessaryIfStatement on an `if` that answers true or false. CodeNarc's message for the
/// `if` that a last statement completes is another one.
fn true_or_false(cx: &Cx, n: Node, v: &mut Vec<Violation>) {
    let part = |f| n.child_by_field_name(f);
    let (Some(condition), Some(yes)) = (
        part("condition"),
        part("consequence").and_then(|s| answer(cx.src, s)),
    ) else {
        return;
    };
    let last_in_block = |s: Node| {
        cx.parent(s)
            .is_some_and(|p| matches!(p.kind(), "block" | "closure" | "source_file"))
            && next_statement(cx, s).is_none()
    };
    let end = match part("alternative") {
        Some(other) => {
            let opposite = answer(cx.src, other) == Some((!yes.0, yes.1));
            if !opposite || !(yes.1 || last_in_block(n)) {
                return;
            }
            n
        }
        None => {
            let next = next_statement(cx, n).filter(|s| {
                yes.1
                    && answer(cx.src, *s).is_some_and(|(says, returns)| {
                        says != yes.0 && (returns || is_answer(cx, *s))
                    })
                    && last_in_block(*s)
                    && cx
                        .options
                        .bool("UnnecessaryIfStatement", "checkLastStatementImplicitElse")
            });
            let Some(next) = next else { return };
            next
        }
    };
    let range = n.start_byte()..end.end_byte();
    let with = answered(cx.src, condition, yes.0).filter(|_| !cx.has_comment(range.clone()));
    v.push(Violation {
        fix: with.map(|w| Edit {
            range,
            with: if yes.1 { format!("return {w}") } else { w },
        }),
        ..at(
            n,
            "UnnecessaryIfStatement",
            "This only answers true or false, as the condition does".into(),
        )
    });
}

/// Whether the value of `s`, the last statement of its block, is what a method or closure
/// returns.
pub(super) fn is_answer(cx: &Cx, s: Node) -> bool {
    cx.parent(s).is_some_and(|b| {
        b.kind() == "closure"
            || cx.parent(b).is_some_and(|m| {
                m.kind() == "method_declaration" || m.kind() == "constructor_declaration"
            })
    })
}

/// The statement after `s` in its block.
pub(super) fn next_statement<'t>(cx: &Cx<'t, '_>, s: Node) -> Option<Node<'t>> {
    let mut next = cx.after(s)?;
    while super::ast::is_comment(next) {
        next = cx.after(next)?;
    }
    Some(next)
}

/// UnnecessaryIfStatement on a branch that is only a constant, in a block that goes on after
/// the `if`.
fn constant_branches(block: Node, v: &mut Vec<Violation>) {
    let all = block_statements(block);
    let Some((_, before)) = all.split_last() else {
        return;
    };
    for s in before.iter().filter(|s| s.kind() == "if_statement") {
        for (field, what) in [("consequence", "if"), ("alternative", "else")] {
            let Some(b) = s.child_by_field_name(field).filter(|b| is_constant(*b)) else {
                continue;
            };
            v.push(at(
                if field == "consequence" { *s } else { b },
                "UnnecessaryIfStatement",
                format!(
                    "The {what} branch is only a constant, which does nothing; is a return missing?"
                ),
            ));
        }
    }
}

/// Whether a branch is only a literal, or a list or map.
fn is_constant(b: Node) -> bool {
    let one = match b.kind() {
        "block" => match block_statements(b)[..] {
            [s] => s,
            _ => return false,
        },
        _ => b,
    };
    one.kind() == "expression_statement"
        && one.named_child(0).is_some_and(|x| {
            matches!(x.kind(), "list_literal" | "map_literal")
                || (x.kind().ends_with("_literal") && !has_interpolation(x))
        })
}

/// UnnecessaryElseStatement.
fn needless_else(cx: &Cx, n: Node, v: &mut Vec<Violation>) {
    // the `if`s of an `else if` are looked at with the first one
    if cx.is_marked(n) {
        return;
    }
    let mut all_return = true;
    let mut one = n;
    loop {
        all_return &= one
            .child_by_field_name("consequence")
            .is_some_and(|b| cx.always_returns(b));
        let Some(other) = one.child_by_field_name("alternative") else {
            return;
        };
        if other.kind() == "if_statement" {
            cx.mark(other);
            one = other;
            continue;
        }
        let empty = other.kind() == "block" && block_statements(other).is_empty();
        if all_return && !empty {
            v.push(at(
                other,
                "UnnecessaryElseStatement",
                "What comes before always returns, so this needs no else".into(),
            ));
        }
        return;
    }
}

/// UnnecessaryTernaryExpression.
fn ternary(cx: &Cx, n: Node, v: &mut Vec<Violation>) {
    let part = |f| n.child_by_field_name(f);
    let (Some(c), Some(a), Some(b)) = (part("condition"), part("consequence"), part("alternative"))
    else {
        return;
    };
    let (x, y) = (unparen(a), unparen(b));
    let same = x.kind() == y.kind()
        && text(x, cx.src) == text(y, cx.src)
        && (x.kind() == "identifier" || super::is_literal(x));
    if same {
        v.push(at(
            n,
            "UnnecessaryTernaryExpression",
            "Both values are the same".into(),
        ));
        return;
    }
    let opposite = x.kind() == "boolean_literal" && y.kind() == "boolean_literal";
    if !opposite || !is_boolean(unparen(c)) {
        return;
    }
    let with = answered(cx.src, c, text(x, cx.src) == "true");
    v.push(Violation {
        fix: with
            .filter(|_| !cx.has_comment(n.byte_range()))
            .map(|with| Edit {
                range: n.byte_range(),
                with,
            }),
        ..at(
            n,
            "UnnecessaryTernaryExpression",
            "The condition is true or false already".into(),
        )
    });
}

/// What `n` compares with null by `op`.
fn compared_with_null<'t>(n: Node<'t>, op: &str) -> Option<Node<'t>> {
    let n = unparen(n);
    if n.kind() != "binary_expression" || operator(n) != op {
        return None;
    }
    let (l, r) = (
        n.child_by_field_name("left")?,
        n.child_by_field_name("right")?,
    );
    match (l.kind(), r.kind()) {
        (_, "null_literal") => Some(l),
        ("null_literal", _) => Some(r),
        _ => None,
    }
}

/// UnnecessaryNullCheck, on a condition.
fn null_check(cx: &Cx, condition: Option<Node>, v: &mut Vec<Violation>) {
    let src = cx.src;
    let Some(n) = condition
        .map(unparen)
        .filter(|n| n.kind() == "binary_expression")
    else {
        return;
    };
    let mut push = |message: String, with: Option<String>| {
        v.push(Violation {
            fix: with
                .filter(|_| n.byte_range().len() <= MOST_CODE && !cx.has_comment(n.byte_range()))
                .map(|with| Edit {
                    range: n.byte_range(),
                    with,
                }),
            ..at(n, "UnnecessaryNullCheck", message)
        });
    };
    for (op, says) in [("!=", "true"), ("==", "false")] {
        if let Some(x) = compared_with_null(n, op).map(|x| text(x, src))
            && matches!(x, "this" | "super")
        {
            push(format!("{x} is never null, so this is always {says}"), None);
        }
    }
    let (Some(l), Some(r)) = (
        n.child_by_field_name("left").map(unparen),
        n.child_by_field_name("right").map(unparen),
    ) else {
        return;
    };
    if operator(n) != "&&" {
        return;
    }
    // `x` in `x.y` and `x.y()`, and whether what follows is a plain property. The `y` can be a
    // string that runs code, `x."${f()}"`, which `x?.` does for a null `x` too.
    let used = |e: Node| {
        let property = e.kind() == "field_access";
        let f = if property {
            e
        } else {
            e.child_by_field_name("function")
                .filter(|f| e.kind() == "method_invocation" && f.kind() == "field_access")?
        };
        let x = f.child_by_field_name("object")?;
        let named = f
            .child_by_field_name("field")
            .is_some_and(|y| y.kind() == "identifier");
        (x.kind() == "identifier").then(|| (text(x, src), property, named))
    };
    if let Some(x) = compared_with_null(l, "!=").filter(|x| x.kind() == "identifier") {
        let name = text(x, src);
        if let Some((_, property, named)) = used(r).filter(|u| u.0 == name) {
            // before Groovy 5 `x?.f(g())` calls `g` for a null `x` too
            let sure = named
                && cx.is_local(n, name)
                && (property || super::themes::arguments(r).iter().all(|a| is_idle(*a)));
            let rest = &text(r, src)[name.len()..];
            push(
                format!("The check for null is not needed with {}?.", quoted(name)),
                (sure && rest.starts_with('.')).then(|| format!("{name}?{rest}")),
            );
        }
    } else if let Some(x) = compared_with_null(r, "!=").filter(|x| x.kind() == "identifier") {
        let name = text(x, src);
        if let Some((_, property, _)) = used(l).filter(|u| u.0 == name) {
            push(
                format!(
                    "{} isn't null here: what comes before would have failed",
                    quoted(name)
                ),
                (property && cx.is_local(n, name)).then(|| text(l, src).to_string()),
            );
        }
    }
}

/// Whether reading an argument can neither fail nor do something.
fn is_idle(a: Node) -> bool {
    matches!(a.kind(), "identifier" | "closure") || super::is_literal(a)
}

/// UnnecessaryNullCheckBeforeInstanceOf.
fn null_check_before_instanceof(cx: &Cx, n: Node, v: &mut Vec<Violation>) {
    if operator(n) != "&&" {
        return;
    }
    let (Some(l), Some(r)) = (
        n.child_by_field_name("left"),
        n.child_by_field_name("right"),
    ) else {
        return;
    };
    for (check, test) in [(l, r), (r, l)] {
        let is = unparen(test);
        let subject = is
            .child_by_field_name("value")
            .filter(|_| is.kind() == "instanceof_expression" && operator(is) == "instanceof");
        if let (Some(x), Some(y)) = (compared_with_null(check, "!="), subject)
            && is_path(x)
            && text(x, cx.src) == text(y, cx.src)
        {
            v.push(Violation {
                fix: (x.kind() == "identifier"
                    && cx.is_local(n, text(x, cx.src))
                    && n.byte_range().len() <= MOST_CODE
                    && !cx.has_comment(n.byte_range()))
                .then(|| Edit {
                    range: n.byte_range(),
                    with: text(test, cx.src).to_string(),
                }),
                ..at(
                    n,
                    "UnnecessaryNullCheckBeforeInstanceOf",
                    "null is an instance of nothing; the instanceof is enough".into(),
                )
            });
            return;
        }
    }
}

#[cfg(test)]
pub(super) mod tests {
    use crate::config::Config;
    use crate::fix::{Fix, fix};
    use crate::lint::themes::tests::{lines, lines_in, walk};
    use crate::lint::{Context, Violation};
    use std::path::Path;

    /// `src` as `--fix` leaves it with only `rule` on, and the lines `rule` still reports.
    pub fn fixed(src: &str, rule: &str) -> (String, Vec<usize>) {
        let cfg = Config::parse(&format!("[lint]\nextends = []\n{rule} = true\n")).unwrap();
        let cx = Context::new(|_| None).for_config(&cfg);
        let wanted = |v: &Violation, _: &str| v.rule == rule;
        let out = match fix(Path::new("A.groovy"), src, None, &cx, wanted) {
            Fix::Fixed(t, _) => t,
            Fix::Nothing => src.to_string(),
            Fix::Refused(why) => panic!("{rule}: {why}: {src}"),
        };
        let left = lines(&out, rule);
        (out, left)
    }

    /// Each is fixed to what follows it, and nothing is left to report.
    pub fn fixes(rule: &str, all: &[(&str, &str)]) {
        for (src, want) in all {
            assert_eq!(fixed(src, rule), (want.to_string(), vec![]), "{rule}");
        }
    }

    /// Each is reported once and left as it is.
    pub fn reports_only(rule: &str, all: &[&str]) {
        for src in all {
            assert_eq!(lines(src, rule).len(), 1, "{rule}: {src}");
            assert_eq!(fixed(src, rule).0, *src, "{rule}");
        }
    }

    pub fn silent(rule: &str, all: &[&str]) {
        for src in all {
            assert_eq!(lines(src, rule), [], "{rule}: {src}");
        }
    }

    #[test]
    fn public() {
        let rule = "UnnecessaryPublicModifier";
        fixes(
            rule,
            &[
                ("public class A { }\n", "class A { }\n"),
                (
                    "public abstract class A { public A() { } }\n",
                    "abstract class A { A() { } }\n",
                ),
                (
                    "class A {\n  public void f() { }\n  public static g() { }\n  public def h() { }\n  @Override public List<String> i() { }\n  public foo j() { }\n}\n",
                    "class A {\n  void f() { }\n  static g() { }\n  def h() { }\n  @Override List<String> i() { }\n  foo j() { }\n}\n",
                ),
                // without a type the word declares the method
                (
                    "class A {\n  public f() { 1 }\n  public 'a b'() { 2 }\n}\n",
                    "class A {\n  def f() { 1 }\n  def 'a b'() { 2 }\n}\n",
                ),
                ("public int f() { 1 }\n", "int f() { 1 }\n"),
                (
                    "interface A { public void f() }\n",
                    "interface A { void f() }\n",
                ),
            ],
        );
        // `foo f() { }` in a script may be a call
        // and the grammar reads no name in quotes after a type
        reports_only(
            rule,
            &[
                "public foo f() { }\n",
                "class A { public int 'a b'() { 1 } }\n",
            ],
        );
        silent(
            rule,
            &[
                "class A { public int x; public y = 1 }\n",
                "class A { public <T> T f(T x) { x } }\n",
                "@PackageScope(METHODS) class A { public void f() { } }\n",
                "class A { private f() { } }\n",
                "class A { def f() { def s = 'public class'; s } }\n",
            ],
        );
    }

    #[test]
    fn def_beside_another_word() {
        fixes(
            "UnnecessaryDefInMethodDeclaration",
            &[
                (
                    "class A {\n  private def f() { }\n  static def g() { }\n  def final h() { }\n  def String i() { }\n  def A() { x = 1 }\n  def static 'a b'() { }\n}\n",
                    "class A {\n  private f() { }\n  static g() { }\n  final h() { }\n  String i() { }\n  A() { x = 1 }\n  static 'a b'() { }\n}\n",
                ),
                (
                    "def Object f() { }\nprivate def g() { }\n",
                    "Object f() { }\nprivate g() { }\n",
                ),
            ],
        );
        silent(
            "UnnecessaryDefInMethodDeclaration",
            &[
                "class A { def f(def x) { def int y = 1 } }\n",
                "class A { private def <T> T f() { }\n static def <T> void g() { } }\n",
                "class A { @Override def f() { } }\n",
            ],
        );
        fixes(
            "UnnecessaryDefInFieldDeclaration",
            &[(
                "class A {\n  private def a = 1\n  static final def b = { def c -> c }\n  def String d, e\n  protected def f\n}\n",
                "class A {\n  private a = 1\n  static final b = { def c -> c }\n  String d, e\n  protected f\n}\n",
            )],
        );
        silent(
            "UnnecessaryDefInFieldDeclaration",
            &["class A { def a = 'private'; private b; def c = { final def d = 1 } }\n"],
        );
        fixes(
            "UnnecessaryDefInVariableDeclaration",
            &[(
                "def final a = 1\nfinal def b = 2\ndef String c = 'x'\ndef List<String> d = []\ndef int[] e = f()\ndef java.util.Date g = { def h = 1 }()\ndef Map<A, B> i\ndef int j = 1, k\ndef String l\ndef a.b.C m\ndef String n, o\n",
                "final a = 1\nfinal b = 2\nString c = 'x'\nList<String> d = []\nint[] e = f()\njava.util.Date g = { def h = 1 }()\nMap<A, B> i\nint j = 1, k\nString l\na.b.C m\nString n, o\n",
            )],
        );
        // #472
        fixes(
            "UnnecessaryDefInVariableDeclaration",
            &[(
                "def private a = 1\ndef final A.B b = a.c\nstatic def d = 2\ndef private static final String e = 'x'\n",
                "private a = 1\nfinal A.B b = a.c\nstatic d = 2\nprivate static final String e = 'x'\n",
            )],
        );
        // `foo x = 1` may be a call
        reports_only(
            "UnnecessaryDefInVariableDeclaration",
            &["def foo x = 1\n", "def foo x\n"],
        );
        silent(
            "UnnecessaryDefInVariableDeclaration",
            &[
                "def a = 1\n",
                "def (a, b) = [1, 2]\n",
                "def a = { final def b -> b }\n",
                "class A { private def a }\n",
            ],
        );
    }

    #[test]
    fn modifiers_that_do_nothing() {
        fixes(
            "UnnecessaryFinalOnPrivateMethod",
            &[(
                "class A {\n  private final void f() { }\n  final private g() { }\n  private static final int h() { 1 }\n}\n",
                "class A {\n  private void f() { }\n  private g() { }\n  private static int h() { 1 }\n}\n",
            )],
        );
        reports_only(
            "UnnecessaryFinalOnPrivateMethod",
            &["trait A { private final void f() { } }\n"],
        );
        silent(
            "UnnecessaryFinalOnPrivateMethod",
            &[
                "class A { private final int x = 1; final void f() { }; private void g() { final int y = 1 } }\n",
                "class A { @SafeVarargs private final void f(List<String>... a) { } }\n",
            ],
        );
        reports_only(
            "UnnecessaryTransientModifier",
            &["class A { transient int a }\n"],
        );
        silent(
            "UnnecessaryTransientModifier",
            &[
                "class A implements Serializable { transient int a }\n",
                "class A extends B { transient int a }\n",
                "class A implements B { transient int a }\n",
                "@Entity class A { transient int a }\n",
                "trait A { transient int a }\n",
                "enum A { B; transient int a }\n",
                "class A { def b = new C() { transient int a } }\n",
            ],
        );
    }

    #[test]
    fn constructors() {
        let rule = "UnnecessaryConstructor";
        fixes(
            rule,
            &[
                (
                    "class A {\n  int a\n\n  A() {\n  }\n\n  int f() { 1 }\n}\n",
                    "class A {\n  int a\n\n  int f() { 1 }\n}\n",
                ),
                (
                    "class A extends B {\n  int a\n\n  public A() {\n    super()\n  }\n}\n",
                    "class A extends B {\n  int a\n}\n",
                ),
            ],
        );
        reports_only(
            rule,
            &[
                // the outer object is its first parameter
                "class A {\n  int a\n  class B {\n    int b\n    B() { }\n  }\n}\n",
                "class A {\n  int a\n  /** Makes one. */\n  A() { }\n}\n",
                "@Foo class A {\n  int a\n  A() { }\n}\n",
                "class A { int a; A() { } }\n",
            ],
        );
        silent(
            rule,
            &[
                "class A { private A() { } }\n",
                "class A { protected A() { } }\n",
                "class A { A() { }\n A(int x) { } }\n",
                "class A { A(int x) { } }\n",
                "class A { A() { super(1) } }\n",
                "class A { A() { x = 1 } }\n",
                "class A { A() { /* for Hibernate */ } }\n",
                "class A { @Inject A() { } }\n",
                "@TupleConstructor class A { int a; A() { } }\n",
                "@groovy.transform.Canonical class A { int a; A() { } }\n",
                "class A { void A() { } }\n",
                "class A { private f() { } }\n",
                "enum A { B; A() { } }\n",
            ],
        );
    }

    #[test]
    fn overriding() {
        let rule = "UnnecessaryOverridingMethod";
        reports_only(
            rule,
            &[
                "class A extends B {\n  @Override void f(int a, b) { super.f(a, b) }\n}\n",
                "class A extends B {\n  def f() { return super.f() }\n}\n",
            ],
        );
        silent(
            rule,
            &[
                "class A extends B { void f(a, b) { super.f(b, a) } }\n",
                "class A extends B { void f(a) { super.g(a) } }\n",
                "class A extends B { void f(a) { super.f(a, 1) } }\n",
                "class A extends B { void f(a = 1) { super.f(a) } }\n",
                "class A extends B { void f() { super.f(); g() } }\n",
                "class A extends B { synchronized void f() { super.f() } }\n",
                "class A extends B { final void f() { super.f() } }\n",
                "class A extends B { @Transactional void f() { super.f() } }\n",
                "class A extends B { void f(@DelegatesTo(C) c) { super.f(c) } }\n",
                "class A implements Cloneable { Object clone() { super.clone() } }\n",
                "trait A extends B { void f() { super.f() } }\n",
                "class A extends B { void f(c) { super.f { c } } }\n",
                "class A extends B { void f() { x.f() } }\n",
            ],
        );
    }

    #[test]
    fn catches() {
        let rule = "UnnecessaryCatchBlock";
        fixes(
            rule,
            &[
                (
                    "try {\n  a()\n} catch (E e) {\n  throw e\n} finally {\n  b()\n}\n",
                    "try {\n  a()\n} finally {\n  b()\n}\n",
                ),
                (
                    "try {\n  a()\n}\ncatch (E e) { throw e }\ncatch (F e) { throw e }\nfinally {\n  b()\n}\n",
                    "try {\n  a()\n}\nfinally {\n  b()\n}\n",
                ),
            ],
        );
        reports_only(
            rule,
            &[
                "try { a() } catch (E e) { throw e }\n",
                "try { a() } catch (E e) { /* why */ throw e } finally { b() }\n",
            ],
        );
        silent(
            rule,
            &[
                // the first is there to keep the second from it
                "try { a() } catch (E e) { throw e } catch (F e) { b(e) }\n",
                "try { a() } catch (E e) { throw new F(e) }\n",
                "try { a() } catch (E e) { b(); throw e }\n",
                "try { a() } catch (E e) { throw cause }\n",
                "try { a() } finally { b() }\n",
            ],
        );
    }

    #[test]
    fn last_return() {
        let rule = "UnnecessaryReturnKeyword";
        fixes(
            rule,
            &[
                (
                    "def f() {\n  g()\n  return [1, 2]\n}\n",
                    "def f() {\n  g()\n  [1, 2]\n}\n",
                ),
                (
                    "class A {\n  private f() { return 1; }\n  int g() { return a ? b : c }\n}\n",
                    "class A {\n  private f() { 1; }\n  int g() { a ? b : c }\n}\n",
                ),
                // all of them in one round, however deep
                (
                    "xs.collect { a -> return a.findAll { return it.b } }\n",
                    "xs.collect { a -> a.findAll { it.b } }\n",
                ),
                (
                    "def f() { return a = (1 + 2) * 3 }\n",
                    "def f() { a = (1 + 2) * 3 }\n",
                ),
            ],
        );
        reports_only(
            rule,
            &[
                "def f() { return /a/ }\n",
                "def f() { return /* why */ 1 }\n",
                "def f() { return g { 1 } }\n",
                // Jenkins returns it from a pipeline, and elsewhere it doesn't compile
                "void f() { return 1 }\n",
            ],
        );
        silent(
            rule,
            &[
                // its value would be 1
                "def f() { 1\n  return }\n",
                "def f() { return { 1 } }\n",
                "def f() { if (a) { return 1 }\n  b() }\n",
                "def f() { return 1\n  b() }\n",
                "class A { A() { return } }\n",
                "return 1\n",
            ],
        );
    }

    #[test]
    fn true_or_false() {
        let rule = "UnnecessaryIfStatement";
        fixes(
            rule,
            &[
                (
                    "def f() {\n  if (a == b) {\n    return true\n  } else {\n    return false\n  }\n}\n",
                    "def f() {\n  return a == b\n}\n",
                ),
                (
                    "def f() {\n  if (a == b) return true\n  false\n}\n",
                    "def f() {\n  return a == b\n}\n",
                ),
                (
                    "def f() {\n  if (a && b) return false\n  return true\n}\n",
                    "def f() {\n  return !(a && b)\n}\n",
                ),
                // a line that starts with an operator needs the parentheses around it: with `-`
                // it would be a statement of its own, and Groovy 2.4 doesn't compile one with `&&`
                (
                    "def f() {\n  if (a\n      && b) return true\n  return false\n}\n",
                    "def f() {\n  return (a\n      && b)\n}\n",
                ),
                (
                    "def f() {\n  if (a\n      - b == 3) return true\n  return false\n}\n",
                    "def f() {\n  return (a\n      - b == 3)\n}\n",
                ),
                (
                    "def f() {\n  if (a\n      && b) return false\n  return true\n}\n",
                    "def f() {\n  return !(a\n      && b)\n}\n",
                ),
                (
                    "def f() {\n  if (a &&\n      b(c\n        - d)) return true\n  return false\n}\n",
                    "def f() {\n  return a &&\n      b(c\n        - d)\n}\n",
                ),
                (
                    "def f = {\n  if (!a) { true } else { false }\n}\n",
                    "def f = {\n  !a\n}\n",
                ),
                (
                    "def f() {\n  if (a) { b() } else if (a > b) { return true } else { return false }\n}\n",
                    "def f() {\n  if (a) { b() } else return a > b\n}\n",
                ),
            ],
        );
        reports_only(
            rule,
            &[
                // `a` may be anything
                "def f() { if (a) { return true } else { return false } }\n",
                "def f() { if (a == b) { return true } else { /* why */ return false } }\n",
                "def f() { if (a // why\n    && b) { return true } else { return false } }\n",
                "def f() { if (!a) { return false } else { return true } }\n",
                "def f() { if (a) { 'x' }\n  b() }\n",
                "def f() { if (a) { b() } else { [1] }\n  b() }\n",
            ],
        );
        silent(
            rule,
            &[
                "def f() { if (a) { return true } else { return true } }\n",
                "def f() { if (a) { return true } else { return 1 } }\n",
                // here the `false` does nothing
                "def f() { if (b) { if (a == c) { return true }\n  false }\n  d() }\n",
                "def f() { if (a) { return true }\n  b()\n  return false }\n",
                "def f() { if (a) { b(); return true } else { return false } }\n",
                "def f() { if (a) { 'x' } else { 'y' } }\n",
                "def f() { if (a) { \"${b()}\" }\n  b() }\n",
                "def f() { for (x in xs) { if (x) { return true } }\n  return false }\n",
            ],
        );
        let cfg = |to: &str| {
            let toml = format!("[lint]\n{rule} = {{ checkLastStatementImplicitElse = {to} }}\n");
            let cfg = Config::parse(&toml).unwrap();
            let cx = Context::new(|_| None).for_config(&cfg);
            let src = "def f() {\n  if (a) { return true }\n  return false\n}\n";
            let vs = crate::lint::lint_with(Path::new("A.groovy"), src, &cx).unwrap();
            vs.iter().filter(|v| v.rule == rule).count()
        };
        assert_eq!((cfg("true"), cfg("false")), (1, 0));
    }

    #[test]
    fn needless_else() {
        let rule = "UnnecessaryElseStatement";
        reports_only(
            rule,
            &[
                "def f() { if (a) { return 1 } else { b() } }\n",
                "def f() { if (a) { return 1 } else if (b) { return 2 } else { b() } }\n",
            ],
        );
        let nested =
            "def f() {\n if (a) {\n c()\n if (b) { return 1 }\n else return 2\n }\n else b()\n}\n";
        assert_eq!(lines(nested, rule), [5, 7]);
        silent(
            rule,
            &[
                "def f() { if (a) { return 1 } else if (b) { c() } else { b() } }\n",
                "def f() { if (a) { return 1 } else if (b) { return 2 } }\n",
                "def f() { if (a) { if (b) { return 1 } } else { b() } }\n",
                "def f() { if (a) { xs.each { return 1 } } else { b() } }\n",
                "def f() { if (a) { return 1 }\n  b() }\n",
                "def f() { if (a) { throw b } else { b() } }\n",
            ],
        );
    }

    #[test]
    fn ternaries() {
        let rule = "UnnecessaryTernaryExpression";
        fixes(
            rule,
            &[
                ("x = a == b ? true : false\n", "x = a == b\n"),
                ("x = (a && b) ? false : true\n", "x = !(a && b)\n"),
                ("f(a ==~ /b/ ? true : false, 1)\n", "f(a ==~ /b/, 1)\n"),
                ("x = !a ? true : false\n", "x = !a\n"),
                (
                    "x = (a\n  + b == 3) ? true : false\n",
                    "x = (a\n  + b == 3)\n",
                ),
            ],
        );
        reports_only(
            rule,
            &[
                "x = a ? b : b\n",
                "x = a() ? 1 : 1\n",
                "x = !a ? false : true\n",
            ],
        );
        silent(
            rule,
            &[
                "x = a ? true : false\n",
                "x = a == b ? true : null\n",
                "x = a ? f() : f()\n",
                "x = a ? \"${f()}\" : \"${f()}\"\n",
                "x = a == b ?: false\n",
            ],
        );
    }

    #[test]
    fn null_checks() {
        let rule = "UnnecessaryNullCheck";
        fixes(
            rule,
            &[
                (
                    "def a\nif (a != null && a.b) { c() }\n",
                    "def a\nif (a?.b) { c() }\n",
                ),
                (
                    "def a\nwhile (null != a && a.b(c, 'd')) { c() }\n",
                    "def a\nwhile (a?.b(c, 'd')) { c() }\n",
                ),
                (
                    "def a\nx = (a != null && a.b.c) ? 1 : 2\ny = !(a != null && a.b)\n",
                    "def a\nx = (a != null && a.b.c) ? 1 : 2\ny = !(a?.b)\n",
                ),
                (
                    "def a\nif (a.b && a != null) { c() }\n",
                    "def a\nif (a.b) { c() }\n",
                ),
                ("def a\nassert a != null && a.b\n", "def a\nassert a?.b\n"),
            ],
        );
        reports_only(
            rule,
            &[
                // Groovy 2.4 to 4 call `c` for a null `a` too
                "def a\nif (a != null && a.b(c())) { d() }\n",
                "def a\nif (a != null && a.b(c.d)) { d() }\n",
                // `b()` may set `a`
                "def a\nif (a.b() && a != null) { c() }\n",
                "if (this != null) { c() }\n",
                "if (null == this) { c() }\n",
            ],
        );
        silent(
            rule,
            &[
                // the value matters: null or false
                "def a\nx = a != null && a.b\n",
                "def a\nif (a != null && b.a) { c() }\n",
                "def a\nif (a != null && a) { c() }\n",
                "def a\nif (a != null || a.b) { c() }\n",
                "def a\nif (a != null && a.b == 1) { c() }\n",
                "def a\nif (a == null && a.b) { c() }\n",
                "def a\nif (a != null && c && a.b) { c() }\n",
                "def a\nif (a != null) { c() }\n",
            ],
        );
        let rule = "UnnecessaryNullCheckBeforeInstanceOf";
        fixes(
            rule,
            &[
                (
                    "def a\nx = a != null && a instanceof C\n",
                    "def a\nx = a instanceof C\n",
                ),
                (
                    "def a\nif (a instanceof C && null != a) { b() }\n",
                    "def a\nif (a instanceof C) { b() }\n",
                ),
            ],
        );
        silent(
            rule,
            &[
                "def a\nx = a != null && b instanceof C\n",
                "def a\nx = a != null || a instanceof C\n",
                "def a\nx = a == null && a instanceof C\n",
                "x = a() != null && a() instanceof C\n",
                "def a\nx = a != null && !(a instanceof C)\n",
                "def a\nx = a != null && a !instanceof C\n",
            ],
        );
    }

    #[test]
    fn the_fixes_go_together() {
        // `public` and `def` are both unnecessary, but one of them has to stay
        let src = "public class A {\n  public def f() { return 1 }\n  public static def g() { }\n  def A() { h() }\n  private def i() { if (a) { return true }\n    return false }\n}\n";
        let cfg = Config::parse(
            "[lint]\nextends = []\nUnnecessaryPublicModifier = true\nUnnecessaryDefInMethodDeclaration = true\nUnnecessaryReturnKeyword = true\nUnnecessaryIfStatement = true\n",
        )
        .unwrap();
        let cx = Context::new(|_| None).for_config(&cfg);
        let wanted = |v: &Violation, _: &str| cfg.rule_enabled(v.rule);
        let Fix::Fixed(out, _) = fix(Path::new("A.groovy"), src, None, &cx, wanted) else {
            panic!("fixed");
        };
        assert_eq!(
            out,
            "class A {\n  def f() { 1 }\n  static g() { }\n  A() { h() }\n  private i() { if (a) { return true }\n    false }\n}\n"
        );
    }

    #[test]
    fn they_go_with_the_fixes_of_braces() {
        // each kind around the other: the `return` in the body of the `if`, which gets braces,
        // and that in what the outer `return` gives back
        let src = "class A {\n  public f() {\n    if (a)\n      xs.each { return it.b() }\n    return xs.collect {\n      if (it)\n        it.c()\n      return it.d()\n    }\n  }\n}\n";
        let cfg = Config::parse(
            "[lint]\nextends = []\nIfStatementBraces = true\nUnnecessaryPublicModifier = true\nUnnecessaryReturnKeyword = true\n",
        )
        .unwrap();
        let cx = Context::new(|_| None).for_config(&cfg);
        let wanted = |v: &Violation, _: &str| cfg.rule_enabled(v.rule);
        let Fix::Fixed(out, done) = fix(Path::new("A.groovy"), src, None, &cx, wanted) else {
            panic!("fixed");
        };
        assert_eq!(
            out,
            "class A {\n  def f() {\n    if (a) {\n      xs.each { it.b() }\n    }\n    xs.collect {\n      if (it) {\n        it.c()\n      }\n      it.d()\n    }\n  }\n}\n"
        );
        assert_eq!(done.len(), 6);
    }

    #[test]
    fn a_rule_that_is_off_does_not_stand_in_the_way() {
        // the `if` no longer reads as one that a last `return` completes
        let src = "def f() {\n  if (a) { return 1 }\n  return 2\n}\n";
        assert_eq!(
            fixed(src, "UnnecessaryReturnKeyword").0,
            "def f() {\n  if (a) { return 1 }\n  2\n}\n"
        );
        assert_eq!(
            lines_in("ATest.groovy", src, "UnnecessaryReturnKeyword"),
            [3]
        );
    }

    #[test]
    fn reports_stay_small() {
        let name = "x".repeat(100_000);
        let src = format!(
            "class A extends B {{\n  def {name}() {{ super.{name}() }}\n  def f({name}) {{\n    if ({name} != null && {name}.b) {{ g() }}\n    x = {name} == 1 ? true : false\n  }}\n}}\n"
        );
        let vs = crate::lint::lint(&src).unwrap();
        for rule in [
            "UnnecessaryOverridingMethod",
            "UnnecessaryNullCheck",
            "UnnecessaryTernaryExpression",
        ] {
            let v = vs.iter().find(|v| v.rule == rule).expect(rule);
            assert!(v.message.len() < 200, "{rule}");
            assert!(v.fix.is_none(), "{rule}");
        }
    }

    #[test]
    fn these_rules_are_linear() {
        let lint = |src: String| {
            std::hint::black_box(walk(&src));
        };
        let nested = |open: &'static str, close: &'static str| {
            move |n: usize| {
                lint(format!(
                    "def f() {{\n{}{}}}\n",
                    open.repeat(n),
                    close.repeat(n)
                ))
            }
        };
        for (what, open, close) in [
            ("else in else", "if (a) { return 1 } else {\n", "}\n"),
            (
                "if in if",
                "if (a == b) {\n",
                "return true } else { return false }\n",
            ),
            (
                "try in try",
                "try {\n",
                "} catch (E e) { throw e } finally { }\n",
            ),
            ("closures", "a { ->\nreturn b(", ") }\n"),
        ] {
            crate::scaling::assert_scales_up_to(what, nested(open, close), 25, 400, 4, 8);
        }
        for (what, one) in [
            ("else if", "if (a != null && a.b) { return 1 } else "),
            ("ternaries", "a != null && a.b ? true : "),
        ] {
            let run = |n: usize| {
                let end = if what == "else if" { "{ }" } else { "1" };
                lint(format!("def f() {{\nx = 1\n{}{end}\n}}\n", one.repeat(n)));
            };
            crate::scaling::assert_scales_up_to(what, run, 50, 800, 4, 8);
        }
        let many = |n: usize| {
            let m =
                "  public final private def f() { if (a == b) { return true }\n return false }\n";
            lint(format!(
                "public class A {{\n  A() {{ }}\n{}}}\n",
                m.repeat(n)
            ));
        };
        crate::scaling::assert_scales_up_to("methods", many, 250, 8_000, 4, 8);
        let line = |n: usize| {
            let one = "if (x != null && x.y) { 1 }; ";
            lint(format!("def f() {{ {} }}\n", one.repeat(n)));
        };
        crate::scaling::assert_scales_up_to("a line of ifs", line, 250, 8_000, 4, 8);
    }

    // each of these ran something once instead of twice, or for a null `x`

    #[test]
    fn null_checks_that_run_code() {
        reports_only(
            "UnnecessaryNullCheck",
            &[
                "def f(x) { if (x != null && x.\"${g()}\"()) { 1 } }\n",
                "def f(x) { if (x != null && x.\"${g()}\") { 1 } }\n",
                "class A {\n  def getX() { ++n }\n  def f() { if (x != null && x.y) { 1 } }\n}\n",
                "class A {\n  def getX() { ++n }\n  def f() { if (x.y && x != null) { 1 } }\n}\n",
            ],
        );
        reports_only(
            "UnnecessaryNullCheckBeforeInstanceOf",
            &[
                "class A {\n  def getX() { ++n }\n  def f() { x != null && x instanceof B }\n}\n",
                "def f(a) { a.x != null && a.x instanceof B }\n",
            ],
        );
    }
}
