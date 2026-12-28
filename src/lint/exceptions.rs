//! CodeNarc's `exceptions` rules on what a `catch` names, what a `throw` creates and what an
//! exception class extends. The other three of that ruleset (ExceptionNotThrown,
//! MissingNewInThrowStatement and the `finally` rules) are in `basic`.
//!
//! Types are judged by name, as CodeNarc does before it resolves them. Where groovyfmt
//! differs from CodeNarc the function's comment says so.

use super::themes::{Cx, block_statements, name_of, named_types, type_name};
use super::{Rule, Violation, at, quoted};
use crate::text;
use tree_sitter::Node;

/// A rule on catching `$type`.
macro_rules! caught {
    ($type:literal, $why:literal, $good:expr) => {
        Rule {
            name: concat!("Catch", $type),
            default: false,
            description: concat!("a `catch` of `", $type, "`"),
            why: $why,
            bad: concat!(
                "try {\n    load()\n} catch (",
                $type,
                " e) {\n    log.error('load failed', e)\n}"
            ),
            good: $good,
            fixable: false,
        }
    };
}

/// A rule on `throw new $type(...)`.
macro_rules! thrown {
    ($type:literal, $why:literal) => {
        Rule {
            name: concat!("Throw", $type),
            default: false,
            description: concat!("`throw new ", $type, "(...)`"),
            why: $why,
            bad: concat!(
                "if (!file.exists()) {\n    throw new ",
                $type,
                "(\"no $file\")\n}"
            ),
            good: "if (!file.exists()) {\n    throw new FileNotFoundException(\"no $file\")\n}",
            fixable: false,
        }
    };
}

const NARROW: &str =
    "try {\n    load()\n} catch (IOException e) {\n    log.error('load failed', e)\n}";
const CHECK_INDEX: &str = "if (i < items.length) {\n    use(items[i])\n}";

pub(super) const RULES: &[Rule] = &[
    // Exceptions (src/lint/exceptions.rs)
    caught!(
        "ArrayIndexOutOfBoundsException",
        "The exception means the index was computed wrong. Check it against the length: a `catch` also hides the same mistake anywhere in the code it covers.",
        CHECK_INDEX
    ),
    caught!(
        "Error",
        "An `Error` (`OutOfMemoryError`, `StackOverflowError`, a failed `assert`) says the JVM or the program is broken. Code that carries on after one runs in a state nobody planned for.",
        NARROW
    ),
    caught!(
        "Exception",
        "It also catches the exceptions nobody thought of, such as a `NullPointerException` from a bug in the block. Often right at the top of a thread or a build step, so the rule is off by default.",
        NARROW
    ),
    caught!(
        "IllegalMonitorStateException",
        "It is thrown when a thread calls `wait` or `notify` without holding the lock, which is a bug to fix, not a condition to handle.",
        "synchronized (lock) {\n    lock.notifyAll()\n}"
    ),
    caught!(
        "IndexOutOfBoundsException",
        "The exception means the index was computed wrong. Check it against the size: a `catch` also hides the same mistake anywhere in the code it covers.",
        CHECK_INDEX
    ),
    caught!(
        "NullPointerException",
        "It hides which value was null, and any other null the block meets later. Test the value, or use `?.`.",
        "if (config?.path) {\n    load(config.path)\n}"
    ),
    caught!(
        "RuntimeException",
        "It also catches the exceptions that mean a bug, such as `NullPointerException` and `ClassCastException`. Catch the type the code expects.",
        NARROW
    ),
    caught!(
        "Throwable",
        "It catches every `Error` too, such as `OutOfMemoryError` and a failed `assert`, after which carrying on is rarely safe.",
        NARROW
    ),
    thrown!(
        "Error",
        "`Error` is for failures of the JVM itself, and code that catches `Exception` doesn't see it."
    ),
    thrown!(
        "Exception",
        "A caller can only handle it by catching every exception. Throw a type that says what went wrong."
    ),
    thrown!(
        "NullPointerException",
        "A reader takes it for a bug in this code. An `IllegalArgumentException` that names the argument says who has to fix what."
    ),
    thrown!(
        "RuntimeException",
        "A caller can only handle it by catching every unchecked exception, bugs included. Throw a type that says what went wrong."
    ),
    thrown!(
        "Throwable",
        "Code that catches `Exception` doesn't see it, and a caller can only handle it by catching everything, the JVM's own errors included."
    ),
    Rule {
        name: "ConfusingClassNamedException",
        default: false,
        description: "a class named `...Exception` that extends nothing, or a class not named so",
        why: "A reader expects to throw and catch a class with that name, and `throw` on one that isn't a Throwable fails at run time with a ClassCastException. Test classes are often named after the exception they test, so the rule is off by default.",
        bad: "class ParseException {\n    String message\n}",
        good: "class ParseException extends RuntimeException {\n    ParseException(String message) { super(message) }\n}",
        fixable: false,
    },
    Rule {
        name: "ExceptionExtendsError",
        default: false,
        description: "a class that extends `Error`",
        why: "`Error` is for failures of the JVM that a program shouldn't try to handle, so code that catches `Exception` lets the class through. Now and then that is the point, so the rule is off by default.",
        bad: "class ConfigError extends Error { }",
        good: "class ConfigError extends RuntimeException { }",
        fixable: false,
    },
    Rule {
        name: "ExceptionExtendsThrowable",
        default: false,
        description: "a class that extends `Throwable` directly",
        why: "Code that catches `Exception` lets the class through, and so do frameworks that report a failed request or build step. Now and then that is the point, so the rule is off by default.",
        bad: "class ConfigProblem extends Throwable { }",
        good: "class ConfigProblem extends RuntimeException { }",
        fixable: false,
    },
    Rule {
        name: "ReturnNullFromCatchBlock",
        default: false,
        description: "a `catch` that ends in `return null`",
        why: "The caller can't tell a failure from an empty answer, and the `null` often fails somewhere else, far from the cause. Often a deliberate choice, so the rule is off by default.",
        bad: "def load(file) {\n    try {\n        return parse(file)\n    } catch (IOException e) {\n        return null\n    }\n}",
        good: "def load(file) {\n    try {\n        return parse(file)\n    } catch (IOException e) {\n        throw new ConfigException(\"can't read $file\", e)\n    }\n}",
        fixable: false,
    },
];

/// The Catch rules, once per type a multi-catch names, on the type; ReturnNullFromCatchBlock.
pub(super) fn catch(cx: &Cx, n: Node, v: &mut Vec<Violation>) {
    if let Some(t) = n
        .child_by_field_name("parameter")
        .and_then(|p| p.child_by_field_name("type"))
    {
        let mut c = t.walk();
        let types: Vec<Node> = if t.kind() == "multi_type" {
            t.named_children(&mut c).collect()
        } else {
            vec![t]
        };
        for t in types {
            let name = type_name(cx.src, t);
            let rule = match name.rsplit('.').next().unwrap_or("") {
                "ArrayIndexOutOfBoundsException" => "CatchArrayIndexOutOfBoundsException",
                "Error" => "CatchError",
                "Exception" => "CatchException",
                "IllegalMonitorStateException" => "CatchIllegalMonitorStateException",
                "IndexOutOfBoundsException" => "CatchIndexOutOfBoundsException",
                "NullPointerException" => "CatchNullPointerException",
                "RuntimeException" => "CatchRuntimeException",
                "Throwable" => "CatchThrowable",
                _ => continue,
            };
            v.push(at(
                t,
                rule,
                format!(
                    "Catching {name} hides failures the code didn't expect; catch the type it does",
                    name = quoted(&name)
                ),
            ));
        }
    }
    return_null(cx, n, v);
}

/// ReturnNullFromCatchBlock. CodeNarc also reports a bare `return`, which says nothing about
/// a value; groovyfmt doesn't.
fn return_null(cx: &Cx, n: Node, v: &mut Vec<Violation>) {
    let Some(last) = n
        .child_by_field_name("body")
        .and_then(|b| block_statements(b).pop())
        .filter(|s| s.kind() == "return_statement")
    else {
        return;
    };
    let null = last
        .named_child(0)
        .is_some_and(|e| e.kind() == "null_literal");
    // a closure's `return` in a void method is the closure's
    let void = cx
        .frame()
        .and_then(|m| m.child_by_field_name("return_type"))
        .is_some_and(|t| text(t, cx.src) == "void");
    if null && !void {
        v.push(at(
            last,
            "ReturnNullFromCatchBlock",
            "The caller can't tell this failure from an empty result; rethrow, or return a value that says so".into(),
        ));
    }
}

/// The Throw rules: `throw new X(...)` for a type too broad to handle.
pub(super) fn throw(cx: &Cx, n: Node, v: &mut Vec<Violation>) {
    let Some(name) = n
        .named_child(0)
        .filter(|e| e.kind() == "object_creation_expression")
        .and_then(|e| e.child_by_field_name("type"))
        .map(|t| type_name(cx.src, t))
    else {
        return;
    };
    let rule = match name.strip_prefix("java.lang.").unwrap_or(&name) {
        "Error" => "ThrowError",
        "Exception" => "ThrowException",
        "NullPointerException" => "ThrowNullPointerException",
        "RuntimeException" => "ThrowRuntimeException",
        "Throwable" => "ThrowThrowable",
        _ => return,
    };
    v.push(at(
        n,
        rule,
        format!(
            "{name} doesn't say what went wrong; throw a more specific type",
            name = quoted(&name)
        ),
    ));
}

/// ConfusingClassNamedException, ExceptionExtendsError and ExceptionExtendsThrowable.
/// `...Error` and `...Throwable` as a superclass count as an exception, which CodeNarc
/// doesn't allow for: such a class can be thrown.
pub(super) fn class(cx: &Cx, n: Node, v: &mut Vec<Violation>) {
    let name = name_of(cx.src, n);
    let parent = named_types(cx.src, n, "superclass").pop();
    let Some(id) = n.child_by_field_name("name") else {
        return;
    };
    match parent.as_deref() {
        Some("Error" | "java.lang.Error") => v.push(at(
            id,
            "ExceptionExtendsError",
            format!("{name} extends Error, which is for failures of the JVM; extend Exception or RuntimeException", name = quoted(name)),
        )),
        Some("Throwable" | "java.lang.Throwable") => v.push(at(
            id,
            "ExceptionExtendsThrowable",
            format!("{name} extends Throwable, so code that catches Exception misses it; extend Exception or RuntimeException", name = quoted(name)),
        )),
        _ => {}
    }
    if name.ends_with("Exception")
        && !parent.is_some_and(|p| {
            ["Exception", "Error", "Throwable"]
                .iter()
                .any(|s| p.ends_with(s))
        })
    {
        v.push(at(
            id,
            "ConfusingClassNamedException",
            format!(
                "{name} is named like an exception but doesn't extend one",
                name = quoted(name)
            ),
        ));
    }
}

#[cfg(test)]
mod tests {
    use crate::lint::themes::tests::lines;

    #[test]
    fn caught_types() {
        let src = "try { f() } catch (Exception e) { g(e) }\ntry { f() } catch (java.lang.Throwable e) { g(e) }\ntry { f() } catch (IOException | RuntimeException | Error e) { g(e) }\ntry { f() } catch (e) { g(e) }\ntry { f() } catch (MyException e) { g(e) }\ntry { f() } catch (IndexOutOfBoundsException e) { g(e) }\ntry { f() } catch (ArrayIndexOutOfBoundsException e) { g(e) }\ntry { f() } catch (NullPointerException e) { g(e) }\ntry { f() } catch (IllegalMonitorStateException e) { g(e) }\n";
        for (rule, at) in [
            ("CatchException", 1),
            ("CatchThrowable", 2),
            ("CatchRuntimeException", 3),
            ("CatchError", 3),
            ("CatchIndexOutOfBoundsException", 6),
            ("CatchArrayIndexOutOfBoundsException", 7),
            ("CatchNullPointerException", 8),
            ("CatchIllegalMonitorStateException", 9),
        ] {
            assert_eq!(lines(src, rule), vec![at], "{rule}");
        }
    }

    #[test]
    fn thrown_types() {
        let src = "def f(e) {\n  if (a) throw new Exception('x')\n  if (b) throw new java.lang.RuntimeException()\n  if (c) throw new Error()\n  if (d) throw new Throwable()\n  if (g) throw new NullPointerException()\n  if (h) throw new my.Exception()\n  if (i) throw e\n  def x = new Exception()\n}\n";
        for (rule, at) in [
            ("ThrowException", 2),
            ("ThrowRuntimeException", 3),
            ("ThrowError", 4),
            ("ThrowThrowable", 5),
            ("ThrowNullPointerException", 6),
        ] {
            assert_eq!(lines(src, rule), vec![at], "{rule}");
        }
    }

    #[test]
    fn exception_classes() {
        let src = "class AException { }\nclass BException extends Thing { }\nclass CException extends BException { }\nclass DException extends Error { }\nclass EException extends java.lang.Throwable { }\nclass F extends AssertionError { }\ninterface GException { }\nclass HException extends p.Q.RException<T> { }\nclass IException implements Serializable { }\n";
        assert_eq!(lines(src, "ConfusingClassNamedException"), vec![1, 2, 9]);
        assert_eq!(lines(src, "ExceptionExtendsError"), vec![4]);
        assert_eq!(lines(src, "ExceptionExtendsThrowable"), vec![5]);
    }

    #[test]
    fn null_returned_from_a_catch() {
        let src = "def f() {\n  try { g() } catch (e) {\n    log(e)\n    return null // why\n  }\n  try { g() } catch (e) { return }\n  try { g() } catch (e) { return 1 }\n  try { g() } catch (e) { if (x) { return null }; h() }\n}\nvoid k() {\n  try { g() } catch (e) { return null }\n  xs.collect {\n    try { g() } catch (e) { return null }\n  }\n}\n";
        assert_eq!(lines(src, "ReturnNullFromCatchBlock"), vec![4, 13]);
    }
}
