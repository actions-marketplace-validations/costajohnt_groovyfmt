//! CodeNarc rules on how a class and its methods are declared, from its `design`, `naming`,
//! `basic` and `groovyism` rulesets.
//!
//! Types are judged by name, as CodeNarc does before it resolves them. Where a rule differs
//! otherwise the function's comment says so.

use super::ast::{annotations, has_modifier, params, unparen};
use super::options::{Opt, Preset, RuleOptions};
use super::themes::{CLASS_SHAPE, CONFUSING_NAMES, Cx, members, name_of, named_types, type_name};
use super::unused::{index, uses};
use super::{Rule, Violation, at, quoted};
use crate::text;
use std::collections::{HashMap, HashSet};
use tree_sitter::Node;

pub(super) const RULES: &[Rule] = &[
    // Declarations (src/lint/design.rs)
    Rule {
        name: "AssignmentToStaticFieldFromInstanceMethod",
        default: false,
        description: "an instance method that assigns a static field of its class",
        why: "Every object and every thread shares the field, so one object changes what all the others see. Common in tests and caches, so the rule is off by default.",
        bad: "class Job {\n    static int count\n    void run() {\n        count = 1\n    }\n}",
        good: "class Job {\n    int count\n    void run() {\n        count = 1\n    }\n}",
        fixable: false,
    },
    Rule {
        name: "BooleanMethodReturnsNull",
        default: false,
        description: "`return null` in a method declared `boolean` or `Boolean`, or in a method or closure that otherwise returns only `true` and `false`",
        why: "A caller has three answers to handle where it expects two, and in a condition `null` quietly means false. Sometimes `null` means \"unknown\" on purpose, so the rule is off by default.",
        bad: "Boolean isReady() {\n    if (!started) {\n        return null\n    }\n    return true\n}",
        good: "boolean isReady() {\n    return started\n}",
        fixable: false,
    },
    Rule {
        name: "BuilderMethodWithSideEffects",
        default: false,
        description: "a `void` method named `create...`, `make...` or `build...`",
        why: "The name promises to return what it makes. Often it names what happens elsewhere (`createTables()`), so the rule is off by default.",
        bad: "void createUser(String name) {\n    users << new User(name)\n}",
        good: "User createUser(String name) {\n    new User(name)\n}",
        fixable: false,
    },
    Rule {
        name: "ClassNameSameAsSuperclass",
        default: false,
        description: "a class with the simple name of the class it extends",
        why: "Which of the two a file means depends on its imports, which a reader easily misses.",
        bad: "class Task extends org.gradle.api.Task { }",
        good: "class ReportTask extends org.gradle.api.Task { }",
        fixable: false,
    },
    Rule {
        name: "CloneableWithoutClone",
        default: false,
        description: "a class that implements `Cloneable` and has neither a `clone()` method nor `@AutoClone`",
        why: "`Cloneable` has no method of its own, and the one from `Object` is protected and shares every list and map with the copy. Harmless on a class that never changes, so the rule is off by default.",
        bad: "class Settings implements Cloneable {\n    List names\n}",
        good: "@AutoClone\nclass Settings {\n    List names\n}",
        fixable: false,
    },
    Rule {
        name: "CompareToWithoutComparable",
        default: false,
        description: "a class with an `int compareTo(x)` that extends and implements nothing",
        why: "Sorting, `<=>`, `<` and sorted collections use `compareTo` only on a `Comparable`. Code that calls `compareTo` itself works without, so the rule is off by default.",
        bad: "class Version {\n    int number\n    int compareTo(Version other) { number <=> other.number }\n}",
        good: "class Version implements Comparable<Version> {\n    int number\n    int compareTo(Version other) { number <=> other.number }\n}",
        fixable: false,
    },
    Rule {
        name: "ConfusingMethodName",
        default: false,
        description: "a method whose name differs from another's with the same parameter types only in case, or from a field's at most in case",
        why: "A reader, or a typo, takes one for the other. A method named like a field is common in builders, so the rule is off by default.",
        bad: "class Order {\n    int getTotal() { 1 }\n    int gettotal() { 2 }\n}",
        good: "class Order {\n    int getTotal() { 1 }\n    int getNetTotal() { 2 }\n}",
        fixable: false,
    },
    Rule {
        name: "EmptyClass",
        default: false,
        description: "a class with nothing in it, not even a comment, that extends and implements nothing and has no annotation",
        why: "It is left over, or was never finished. Test code uses such classes as stand-ins, so the rule is off by default.",
        bad: "class Helper {\n}",
        good: "class Helper {\n    static String trim(String s) { s.trim() }\n}",
        fixable: false,
    },
    Rule {
        name: "EmptyMethod",
        default: false,
        description: "a method with an empty body, not even a comment, without `@Override` or `@Pointcut` and not in an abstract class",
        why: "A caller expects it to do something. A comment that says why it is empty is enough. Often there to be overridden, so the rule is off by default.",
        bad: "class Cache {\n    void clear() { }\n}",
        good: "class Cache {\n    void clear() {\n        // nothing is kept\n    }\n}",
        fixable: false,
    },
    Rule {
        name: "GroovyLangImmutable",
        default: true,
        description: "`@groovy.lang.Immutable`, by its full name or an import",
        why: "Groovy 2.0 removed the annotation: `groovy.transform.Immutable` took its place in 1.8, and needs an import.",
        bad: "import groovy.lang.Immutable\n\n@Immutable\nclass Point {\n    int x, y\n}",
        good: "import groovy.transform.Immutable\n\n@Immutable\nclass Point {\n    int x, y\n}",
        fixable: false,
    },
    Rule {
        name: "InterfaceNameSameAsSuperInterface",
        default: false,
        description: "an interface with the simple name of one it extends",
        why: "Which of the two a file means depends on its imports, which a reader easily misses.",
        bad: "interface Project extends org.gradle.api.Project { }",
        good: "interface LocalProject extends org.gradle.api.Project { }",
        fixable: false,
    },
    Rule {
        name: "ReturnsNullInsteadOfEmptyArray",
        default: false,
        description: "`return null` in a method declared to return an array, or that elsewhere returns a value cast to one",
        why: "Every caller has to check for null before it can loop. Sometimes `null` means \"unknown\" and an empty array \"none\", so the rule is off by default.",
        bad: "String[] names() {\n    if (!loaded) {\n        return null\n    }\n    return all\n}",
        good: "String[] names() {\n    if (!loaded) {\n        return new String[0]\n    }\n    return all\n}",
        fixable: false,
    },
    Rule {
        name: "ReturnsNullInsteadOfEmptyCollection",
        default: false,
        description: "`return null` in a method declared to return a collection or map, or in a method or closure that elsewhere returns a new one",
        why: "Every caller has to check for null before it can use the result. Sometimes `null` means \"unknown\" and an empty list \"none\", so the rule is off by default.",
        bad: "List names() {\n    if (!loaded) {\n        return null\n    }\n    return all\n}",
        good: "List names() {\n    if (!loaded) {\n        return []\n    }\n    return all\n}",
        fixable: false,
    },
    Rule {
        name: "UnusedMethodParameter",
        default: false,
        description: "a parameter of a method or constructor that isn't private whose name appears nowhere in it (not one named `ignored` or `_`, `main`'s, or with `@Override`)",
        why: "A caller passes a value that has no effect. The signature may be fixed by an interface, a framework or a subclass, which one file can't show, so the rule is off by default.",
        bad: "class Mailer {\n    void send(String to, String subject) {\n        post(to)\n    }\n}",
        good: "class Mailer {\n    void send(String to) {\n        post(to)\n    }\n}",
        fixable: false,
    },
    Rule {
        name: "UnusedPrivateMethodParameter",
        default: false,
        description: "a parameter of a private method or constructor whose name appears nowhere in it (not one named `ignored` or `_`)",
        why: "Every caller is in this file, so the parameter can go; or the method was meant to use it and uses something else. A private method passed on as `this.&method` or `this::method` has the parameters its caller gives it, so the rule is off by default.",
        bad: "class Mailer {\n    def run() { send('a', 'b') }\n    private void send(String to, String subject) {\n        post(to)\n    }\n}",
        good: "class Mailer {\n    def run() { send('a') }\n    private void send(String to) {\n        post(to)\n    }\n}",
        fixable: false,
    },
];

/// For both rules on parameters.
const IGNORED_PARAMETERS: Opt = Opt {
    name: "ignoreRegex",
    default: Preset::Regex("ignore|ignored"),
    about: "parameters to leave alone, when some part of the name matches",
};

pub(super) const OPTIONS: &[RuleOptions] = &[
    RuleOptions {
        rule: "BuilderMethodWithSideEffects",
        options: &[Opt {
            name: "methodNameRegex",
            default: Preset::Regex("create.*|make.*|build.*"),
            about: "the names, as a whole, of methods that read as if they returned something",
        }],
    },
    RuleOptions {
        rule: "UnusedMethodParameter",
        options: &[
            IGNORED_PARAMETERS,
            Opt {
                name: "ignoreClassRegex",
                default: Preset::Regex(".*Category"),
                about: "classes to leave alone, when the whole name matches",
            },
        ],
    },
    RuleOptions {
        rule: "UnusedPrivateMethodParameter",
        options: &[IGNORED_PARAMETERS],
    },
];

/// The type rules, on every kind of type declaration.
pub(super) fn types(cx: &Cx, n: Node, v: &mut Vec<Violation>) {
    let src = cx.src;
    let Some(id) = n.child_by_field_name("name") else {
        return;
    };
    immutable(cx, n, v);
    if cx.on.any(CONFUSING_NAMES) {
        confusing_names(src, n, v);
    }
    if cx.on.any(CLASS_SHAPE) {
        shape(cx, n, id, v);
    }
}

/// CompareToWithoutComparable, on a method: the first `int compareTo(x)` of a class.
pub(super) fn compare_to(cx: &Cx, m: Node, v: &mut Vec<Violation>) {
    let src = cx.src;
    let Some(class) = cx.class().filter(|c| c.kind() == "class_declaration") else {
        return;
    };
    if params(m).len() != 1
        || m.child_by_field_name("return_type")
            .is_none_or(|t| text(t, src) != "int")
    {
        return;
    }
    // a parent the file names may be a Comparable itself, which CodeNarc doesn't allow for
    let alone = ["superclass", "super_interfaces"]
        .iter()
        .all(|c| named_types(src, class, c).is_empty());
    if alone
        && !annotations(src, class).contains(&"Sortable")
        && cx.first(class, "CompareToWithoutComparable")
    {
        v.push(at(
            m.child_by_field_name("name").unwrap_or(m),
            "CompareToWithoutComparable",
            format!(
                "sort() and <=> don't use this unless {} implements Comparable",
                quoted(name_of(src, class))
            ),
        ));
    }
}

/// The rules on a type's name, parents and body: InterfaceNameSameAsSuperInterface,
/// ClassNameSameAsSuperclass, CloneableWithoutClone and EmptyClass.
fn shape(cx: &Cx, n: Node, id: Node, v: &mut Vec<Violation>) {
    let src = cx.src;
    let name = text(id, src);
    let interface = n.kind() == "interface_declaration";
    let clause = if interface {
        "extends_interfaces"
    } else {
        "superclass"
    };
    let parents = named_types(src, n, clause);
    if parents
        .iter()
        .any(|p| p.rsplit('.').next().unwrap_or("") == name)
    {
        v.push(at(
            id,
            if interface {
                "InterfaceNameSameAsSuperInterface"
            } else {
                "ClassNameSameAsSuperclass"
            },
            format!(
                "{name} extends another {name}, so what the name means depends on the imports",
                name = quoted(name)
            ),
        ));
    }
    if n.kind() != "class_declaration" {
        return;
    }
    let interfaces = named_types(src, n, "super_interfaces");
    let alone = parents.is_empty() && interfaces.is_empty();
    let marks = annotations(src, n);
    if interfaces
        .iter()
        .any(|t| cx.is_jdk(t, "java.lang", "Cloneable"))
        && !marks.contains(&"AutoClone")
        && !members(n)
            .into_iter()
            .any(|m| name_of(src, m) == "clone" && params(m).is_empty())
    {
        v.push(at(
            id,
            "CloneableWithoutClone",
            format!(
                "{name} is Cloneable but has no clone() of its own; add one, or use @AutoClone",
                name = quoted(name)
            ),
        ));
    }
    if alone
        && marks.is_empty()
        && !has_modifier(n, "abstract")
        && n.child_by_field_name("body")
            .is_some_and(|b| b.named_child_count() == 0)
    {
        v.push(at(
            id,
            "EmptyClass",
            format!(
                "{name} has nothing in it; remove it, or finish it",
                name = quoted(name)
            ),
        ));
    }
}

/// GroovyLangImmutable, by its full name or an import. An `@Immutable` without one is the
/// project's own if the code compiles, as no Groovy since 2.0 has it.
fn immutable(cx: &Cx, n: Node, v: &mut Vec<Violation>) {
    let mut c = n.walk();
    for a in n.children(&mut c).filter(|a| a.kind() == "annotation") {
        let Some(name) = a.child_by_field_name("name").map(|x| text(x, cx.src)) else {
            continue;
        };
        const OLD: &str = "groovy.lang.Immutable";
        // under its own name, or one an import gives it
        if name == OLD || (cx.imports_immutable() && cx.imported_as(name) == Some(OLD)) {
            v.push(at(
                a,
                "GroovyLangImmutable",
                "Groovy 2.0 removed groovy.lang.Immutable; import groovy.transform.Immutable"
                    .into(),
            ));
        }
    }
}

/// ConfusingMethodName: the fields first, then the methods, as CodeNarc goes over them.
fn confusing_names(src: &str, n: Node, v: &mut Vec<Violation>) {
    let all = members(n);
    let (mut fields, mut closures) = (HashMap::new(), HashSet::new());
    for f in all.iter().filter(|m| m.kind() == "field_declaration") {
        let typed = f
            .child_by_field_name("type")
            .is_some_and(|t| type_name(src, t) == "Closure");
        let mut c = f.walk();
        for d in f
            .named_children(&mut c)
            .filter(|d| d.kind() == "variable_declarator")
        {
            let Some(id) = d.child_by_field_name("name") else {
                continue;
            };
            let name = text(id, src);
            let closure = typed
                || d.child_by_field_name("value")
                    .is_some_and(|x| x.kind() == "closure");
            if !closure {
                fields.insert(name.to_lowercase(), name);
            } else if !closures.insert(name.to_lowercase()) {
                v.push(at(
                    id,
                    "ConfusingMethodName",
                    format!(
                        "Another closure differs from {name} only in case",
                        name = quoted(name)
                    ),
                ));
            }
        }
    }
    let mut methods = HashSet::new();
    for m in all
        .iter()
        .filter(|m| matches!(m.kind(), "method_declaration" | "constructor_declaration"))
    {
        let name = name_of(src, *m);
        if name == name_of(src, n) {
            continue; // a constructor
        }
        let lower = name.to_lowercase();
        let types: Vec<String> = params(*m)
            .iter()
            .map(|p| {
                p.child_by_field_name("type")
                    .map_or_else(String::new, |t| type_name(src, t))
            })
            .collect();
        let field = fields.get(&lower);
        let what = if closures.contains(&lower) {
            Some("a closure".to_string())
        } else if methods.contains(&(lower.clone(), types.clone())) {
            Some("another method".to_string())
        } else {
            field.map(|f| format!("the field {f}", f = quoted(f)))
        };
        if let Some(what) = what {
            v.push(at(
                m.child_by_field_name("name").unwrap_or(*m),
                "ConfusingMethodName",
                format!(
                    "{name} is easily taken for {what} of nearly the same name",
                    name = quoted(name)
                ),
            ));
        }
        methods.insert((lower, types));
    }
}

/// EmptyMethod and BuilderMethodWithSideEffects.
pub(super) fn method(cx: &Cx, n: Node, v: &mut Vec<Violation>) {
    let name = name_of(cx.src, n);
    let class = cx.class();
    if class.is_some_and(|c| name_of(cx.src, c) == name) {
        return; // a constructor
    }
    let id = n.child_by_field_name("name").unwrap_or(n);
    let void = n
        .child_by_field_name("return_type")
        .is_some_and(|t| text(t, cx.src) == "void");
    if void
        && cx
            .options
            .regex("BuilderMethodWithSideEffects", "methodNameRegex")
            .is_some_and(|re| re.matches(name))
    {
        v.push(at(
            id,
            "BuilderMethodWithSideEffects",
            format!(
                "{name} reads as if it returned what it makes, but it is void",
                name = quoted(name)
            ),
        ));
    }
    if super::is_empty_block(n.child_by_field_name("body"))
        && !class.is_some_and(|c| has_modifier(c, "abstract"))
        && !annotations(cx.src, n)
            .iter()
            .any(|a| matches!(*a, "Override" | "Pointcut"))
    {
        v.push(at(
            id,
            "EmptyMethod",
            format!(
                "{name} does nothing; say why in a comment, or remove it",
                name = quoted(name)
            ),
        ));
    }
}

/// A parameter that UnusedMethodParameter or UnusedPrivateMethodParameter looks at.
pub(super) struct Parameter<'t> {
    method: Node<'t>,
    name: Node<'t>,
}

/// The rule for the parameters of a method or constructor.
fn parameter_rule(method: Node) -> &'static str {
    if has_modifier(method, "private") {
        "UnusedPrivateMethodParameter"
    } else {
        "UnusedMethodParameter"
    }
}

/// Adds the parameters of a method or constructor that the parameter rules look at to `all`:
/// not where the signature comes from elsewhere, as in an anonymous class. As in CodeNarc, not
/// for `static main` and in a class named `...Category`, whose first parameter says what type
/// its methods are added to.
pub(super) fn parameters<'t>(cx: &Cx<'t, '_>, n: Node<'t>, all: &mut Vec<Parameter<'t>>) {
    if n.child_by_field_name("body").is_none()
        || annotations(cx.src, n)
            .iter()
            .any(|a| matches!(*a, "Override" | "Pointcut"))
        || (name_of(cx.src, n) == "main" && has_modifier(n, "static"))
    {
        return;
    }
    let fixed = match cx.class() {
        Some(c) => cx
            .options
            .regex("UnusedMethodParameter", "ignoreClassRegex")
            .is_some_and(|re| re.matches(name_of(cx.src, c))),
        None => cx.nested(),
    };
    if fixed && !has_modifier(n, "private") {
        return;
    }
    let rule = parameter_rule(n);
    let ignored = cx.options.regex(rule, "ignoreRegex");
    all.extend(
        params(n)
            .into_iter()
            .filter_map(|p| p.child_by_field_name("name"))
            .filter(|p| {
                let name = text(*p, cx.src);
                name != "_" && !ignored.is_some_and(|re| re.finds(name))
            })
            .map(|name| Parameter { method: n, name }),
    );
}

/// UnusedMethodParameter and UnusedPrivateMethodParameter: a parameter whose name appears
/// nowhere else in its method, the text of strings and annotations included.
pub(super) fn unused_parameters(
    src: &str,
    all: &[Parameter],
    leaves: &[Node],
    v: &mut Vec<Violation>,
) {
    if all.is_empty() {
        return;
    }
    let names = all.iter().map(|p| text(p.name, src).to_string()).collect();
    let idx = index(src, leaves, names);
    for p in all {
        let name = text(p.name, src);
        if uses(&idx, name, p.method.byte_range(), p.name.start_byte()) == 0 {
            v.push(Violation {
                method_line: Some(p.method.start_position().row + 1),
                ..at(
                    p.name,
                    parameter_rule(p.method),
                    format!(
                        "{} never uses its parameter {name}; remove it, or use it",
                        quoted(name_of(src, p.method)),
                        name = quoted(name)
                    ),
                )
            });
        }
    }
}

/// AssignmentToStaticFieldFromInstanceMethod.
pub(super) fn assignment(cx: &Cx, n: Node, v: &mut Vec<Violation>) {
    let Some(name) = n
        .child_by_field_name("left")
        .filter(|l| l.kind() == "identifier")
        .map(|l| text(l, cx.src))
    else {
        return;
    };
    let in_method = cx
        .declaration()
        .is_some_and(|m| m.kind() == "method_declaration" && !has_modifier(m, "static"));
    if in_method && cx.field(name).is_some_and(|f| f.is_static) {
        v.push(at(
            n,
            "AssignmentToStaticFieldFromInstanceMethod",
            format!(
                "{name} is static, so this changes it for every object and thread",
                name = quoted(name)
            ),
        ));
    }
}

/// What a returned expression can be, through parentheses and `a ? b : c`.
fn results<'t>(ret: &Node<'t>) -> Vec<Node<'t>> {
    let mut out = Vec::new();
    let mut stack: Vec<Node> = ret.named_child(0).into_iter().collect();
    while let Some(e) = stack.pop().map(unparen) {
        if e.kind() == "ternary_expression" {
            stack.extend(e.child_by_field_name("consequence"));
            stack.extend(e.child_by_field_name("alternative"));
        } else {
            out.push(e);
        }
    }
    out
}

/// The type a cast (`x as T` or `(T) x`) casts to.
fn cast_type(x: Node) -> Option<Node> {
    if matches!(x.kind(), "cast_expression" | "parenthesized_type_cast") {
        x.child_by_field_name("type")
    } else {
        None
    }
}

fn is_collection(cx: &Cx, t: &str) -> bool {
    ["List", "Collection", "ArrayList", "Set", "HashSet", "Map"]
        .iter()
        .any(|c| cx.is_jdk(t, "java.util", c))
        || cx.is_jdk(t, "java.lang", "Iterable")
}

/// The rules on `return null` in a method or closure `f`, whose own `return`s are `returns`.
/// CodeNarc counts a bare `return` as null, and the `return`s of the closures in a method
/// as the method's when it looks for arrays; groovyfmt does neither.
pub(super) fn returns(cx: &Cx, f: Node, returns: &[Node], v: &mut Vec<Violation>) {
    let all: Vec<(Node, Vec<Node>)> = returns.iter().map(|r| (*r, results(r))).collect();
    let nulls: Vec<Node> = all
        .iter()
        .filter(|(_, xs)| xs.iter().any(|x| x.kind() == "null_literal"))
        .map(|(r, _)| *r)
        .collect();
    if nulls.is_empty() {
        return;
    }
    let declared = f.child_by_field_name("return_type");
    let t = declared.map(|t| type_name(cx.src, t));
    let open = matches!(t.as_deref(), None | Some("def" | "Object"));
    let others: Vec<Node> = all
        .iter()
        .flat_map(|(_, xs)| xs)
        .filter(|x| x.kind() != "null_literal")
        .copied()
        .collect();
    let boolean = |x: &Node| match x.kind() {
        "boolean_literal" => true,
        "unary_expression" => x
            .child_by_field_name("operator")
            .is_some_and(|o| o.kind() == "!"),
        "field_access" => matches!(text(*x, cx.src), "Boolean.TRUE" | "Boolean.FALSE"),
        _ => cast_type(*x).is_some_and(|t| matches!(text(t, cx.src), "boolean" | "Boolean")),
    };
    let collection = |x: &Node| match x.kind() {
        "list_literal" | "map_literal" => true,
        "object_creation_expression" => x
            .child_by_field_name("type")
            .is_some_and(|t| is_collection(cx, &type_name(cx.src, t))),
        _ => cast_type(*x).is_some_and(|t| is_collection(cx, &type_name(cx.src, t))),
    };
    let array = |x: &Node| {
        cast_type(*x).map_or(x.kind() == "array_creation_expression", |t| {
            t.kind() == "array_type"
        })
    };
    for (rule, hit, message) in [
        (
            "BooleanMethodReturnsNull",
            matches!(
                t.as_deref(),
                Some("boolean" | "Boolean" | "java.lang.Boolean")
            ) || (open && !others.is_empty() && others.iter().all(boolean)),
            "Every other result is true or false; return one of them",
        ),
        (
            "ReturnsNullInsteadOfEmptyArray",
            declared.is_some_and(|t| t.kind() == "array_type")
                || (open && others.iter().any(array)),
            "A caller that loops over the result fails on null; return an empty array",
        ),
        (
            "ReturnsNullInsteadOfEmptyCollection",
            t.is_some_and(|t| is_collection(cx, &t)) || (open && others.iter().any(collection)),
            "A caller that loops over the result fails on null; return an empty collection",
        ),
    ] {
        if hit {
            v.extend(nulls.iter().map(|r| at(*r, rule, message.into())));
        }
    }
}

#[cfg(test)]
mod tests {
    use crate::lint::themes::tests::lines;

    #[test]
    fn static_fields_assigned() {
        let src = "class A {\n  static a, b\n  static final c = 1\n  def d\n  def f(b) {\n    a = 1\n    b = 1\n    d = 1\n    x.each { a = 2 }\n    this.a = 3\n    a += 1\n  }\n  def g() {\n    def a\n    a = 1\n  }\n  static h() { a = 1 }\n}\n";
        assert_eq!(
            lines(src, "AssignmentToStaticFieldFromInstanceMethod"),
            vec![6, 9]
        );
    }

    #[test]
    fn null_among_booleans() {
        let src = "Boolean a() {\n  return null\n}\ndef b() {\n  if (x) return true\n  return y ? null : false\n}\ndef c() {\n  if (x) return 1\n  return null\n}\ndef d() {\n  return null\n}\ndef e = {\n  if (x) { return !y }\n  return null\n}\nboolean f() {\n  xs.each { return null }\n  return true\n}\nString g() {\n  if (x) return true\n  return null\n}\nboolean h() {\n  return\n}\n";
        assert_eq!(lines(src, "BooleanMethodReturnsNull"), vec![2, 6, 17]);
    }

    #[test]
    fn null_among_arrays_and_collections() {
        let src = "String[] a() { return null }\nList<String> b() { return null }\nMap c() {\n  return x ? null : y\n}\ndef d() {\n  if (x) return [] as String[]\n  return null\n}\ndef e() {\n  if (x) return []\n  return null\n}\ndef f = {\n  if (x) return new HashSet()\n  return null\n}\nString g() { return null }\nmy.List h() { return null }\ndef i() {\n  def z = { return [] }\n  return null\n}\n";
        assert_eq!(lines(src, "ReturnsNullInsteadOfEmptyArray"), vec![1, 8]);
        assert_eq!(
            lines(src, "ReturnsNullInsteadOfEmptyCollection"),
            vec![2, 4, 12, 16]
        );
    }

    #[test]
    fn names() {
        let src = "class A extends p.A<T> { }\nclass B extends A { }\ninterface C extends D, p.C { }\ninterface E extends D { }\n";
        assert_eq!(lines(src, "ClassNameSameAsSuperclass"), vec![1]);
        assert_eq!(lines(src, "InterfaceNameSameAsSuperInterface"), vec![3]);
        let src = "class A {\n  int total\n  Closure c\n  def d = { }\n  def D = { }\n  def total() { }\n  def C() { }\n  def x(int a) { }\n  def X(int a) { }\n  def X(String a) { }\n  A() { }\n  A(x) { }\n}\n";
        assert_eq!(lines(src, "ConfusingMethodName"), vec![5, 6, 7, 9]);
    }

    #[test]
    fn empty_and_builder_methods() {
        let src = "class A {\n  void a() { }\n  @Override void b() { }\n  void c() {\n    // nothing\n  }\n  A() { }\n  abstract void d()\n  void createX() { f() }\n  def makeX() { f() }\n  void rebuild() { f() }\n}\nabstract class B {\n  void e() { }\n}\n";
        assert_eq!(lines(src, "EmptyMethod"), vec![2]);
        assert_eq!(lines(src, "BuilderMethodWithSideEffects"), vec![9]);
    }

    #[test]
    fn classes() {
        let src = "class A { }\nclass B {\n  // later\n}\n@X class C { }\nclass D extends A { }\nclass E implements F { }\nabstract class G { }\nenum H { }\n";
        assert_eq!(lines(src, "EmptyClass"), vec![1]);
        let src = "class A implements Cloneable { }\nclass B implements java.lang.Cloneable {\n  def clone() { 1 }\n}\n@AutoClone class C implements Cloneable { }\n";
        assert_eq!(lines(src, "CloneableWithoutClone"), vec![1]);
        let src = "class A {\n  int compareTo(o) { 1 }\n}\nclass B implements Comparable {\n  int compareTo(o) { 1 }\n}\nclass C extends D {\n  int compareTo(o) { 1 }\n}\nclass E {\n  def compareTo(o) { 1 }\n  int compareTo(a, b) { 1 }\n}\n";
        assert_eq!(lines(src, "CompareToWithoutComparable"), vec![2]);
    }

    #[test]
    fn immutable() {
        let f = |src: &str| lines(src, "GroovyLangImmutable").len();
        // the project's own, or it wouldn't compile
        assert_eq!(f("@Immutable class A { }\n"), 0);
        assert_eq!(
            f("package x\n@interface Immutable { }\n@Immutable class A { }\n"),
            0
        );
        assert_eq!(f("@groovy.lang.Immutable class A { }\n"), 1);
        assert_eq!(f("import groovy.lang.Immutable as I\n@I class A { }\n"), 1);
        assert_eq!(
            f("import groovy.lang.Immutable\n@Immutable class A { }\n"),
            1
        );
        assert_eq!(
            f("import groovy.transform.Immutable\n@Immutable class A { }\n"),
            0
        );
        assert_eq!(f("import groovy.transform.*\n@Immutable class A { }\n"), 0);
        assert_eq!(f("import x.y.Immutable\n@Immutable class A { }\n"), 0);
        assert_eq!(f("@groovy.transform.Immutable class A { }\n"), 0);
    }

    #[test]
    fn unused_parameters() {
        let src = "class A {\n  private f(a, b) { a }\n  def g(a, b) { \"$b\" }\n  @Override def h(a) { 1 }\n  private i(ignored, _) { 1 }\n  A(a) { 1 }\n  static main(args) { 1 }\n  abstract j(a)\n  private k(a, b = a) { b }\n  private l(a) { new B() { def m() { a } } }\n  def n = new C() { def o(a) { 1 } }\n}\nclass BCategory {\n  static f(String self) { 1 }\n}\n";
        assert_eq!(lines(src, "UnusedPrivateMethodParameter"), vec![2]);
        assert_eq!(lines(src, "UnusedMethodParameter"), vec![3, 6]);
        // a call with a closure, which read as a method with a parameter `true` (#345)
        let src = "class A { def f() { render foo(true) { 1 } } }\n";
        assert_eq!(lines(src, "UnusedMethodParameter"), Vec::<usize>::new());
    }
}
