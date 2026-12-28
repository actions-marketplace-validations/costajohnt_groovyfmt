//! CodeNarc's `logging` rules, less Println, SystemErrPrint and SystemOutPrint, which report
//! any use of standard output. A logger is a field set from `LoggerFactory.getLogger(x)`,
//! `Logger.getLogger(x)` or `LogFactory.getLog(x)`, as in CodeNarc.

use super::ast::has_modifier;
use super::themes::{Cx, arguments, block_statements, called, is_static, name_of};
use super::unused::declarators;
use super::{Rule, Violation, at};
use crate::text;
use tree_sitter::Node;

pub(super) const RULES: &[Rule] = &[
    // Logging (src/lint/logging.rs)
    Rule {
        name: "LoggerForDifferentClass",
        default: false,
        description: "a logger made for another class than the one it is in, or one around it (`LoggerFactory.getLogger(Other)`)",
        why: "The messages carry the other class's name, so they point to the wrong code, and the level set for this class doesn't apply. It is what copying the line from another file leaves behind. A helper may log for its class on purpose, so the rule is off by default.",
        bad: "class Orders {\n    private static final Logger LOG = LoggerFactory.getLogger(Invoices)\n}",
        good: "class Orders {\n    private static final Logger LOG = LoggerFactory.getLogger(Orders)\n}",
        fixable: false,
    },
    Rule {
        name: "LoggerWithWrongModifiers",
        default: false,
        description: "a logger that isn't `private static final`",
        why: "One logger for each class is enough, and no other class should log under its name. A matter of style, so the rule is off by default.",
        bad: "class Orders {\n    Logger log = LoggerFactory.getLogger(Orders)\n}",
        good: "class Orders {\n    private static final Logger LOG = LoggerFactory.getLogger(Orders)\n}",
        fixable: false,
    },
    Rule {
        name: "LoggingSwallowsStacktrace",
        default: false,
        description: "`log.error(x)` with one argument in a `catch` that doesn't throw, where `log` is a logger the class declares",
        why: "The log says that something failed but not where: the stack trace is lost. Pass the exception as the second argument. For a failure the code expects, the message may be enough, so the rule is off by default.",
        bad: "class Orders {\n    private static final Logger LOG = LoggerFactory.getLogger(Orders)\n    void save() {\n        try {\n            write()\n        } catch (IOException e) {\n            LOG.error(\"save failed: $e.message\")\n        }\n    }\n}",
        good: "class Orders {\n    private static final Logger LOG = LoggerFactory.getLogger(Orders)\n    void save() {\n        try {\n            write()\n        } catch (IOException e) {\n            LOG.error('save failed', e)\n        }\n    }\n}",
        fixable: false,
    },
    Rule {
        name: "MultipleLoggers",
        default: false,
        description: "a class with more than one logger",
        why: "The second is usually left over. Some classes keep one for a separate audit log, so the rule is off by default.",
        bad: "class Orders {\n    private static final Logger LOG = LoggerFactory.getLogger(Orders)\n    private static final Logger LOGGER = LoggerFactory.getLogger(Orders)\n}",
        good: "class Orders {\n    private static final Logger LOG = LoggerFactory.getLogger(Orders)\n}",
        fixable: false,
    },
    Rule {
        name: "PrintStackTrace",
        default: false,
        description: "`e.printStackTrace()` or `StackTraceUtils.printSanitizedStackTrace(e)`",
        why: "It writes to standard error, past the log's levels, format and files, so the failure is easily missed.",
        bad: "try {\n    load()\n} catch (IOException e) {\n    e.printStackTrace()\n}",
        good: "try {\n    load()\n} catch (IOException e) {\n    log.error('load failed', e)\n}",
        fixable: false,
    },
];

/// What a logger is made for, when `x` makes one: the argument of `LoggerFactory.getLogger`.
fn logger_for<'t>(cx: &Cx, x: Node<'t>) -> Option<Node<'t>> {
    let (object, name) = called(cx.src, x)?;
    let factory = text(object?, cx.src).rsplit('.').next().unwrap_or("");
    if !matches!(
        (factory, name),
        ("LoggerFactory" | "Logger", "getLogger") | ("LogFactory", "getLog")
    ) {
        return None;
    }
    match arguments(x)[..] {
        [a] => Some(a),
        _ => None,
    }
}

/// The logger a field declaration declares: its name's node, and what it is made for.
fn logger<'t>(cx: &Cx, n: Node<'t>) -> Option<(Node<'t>, Node<'t>)> {
    let mut c = n.walk();
    n.named_children(&mut c)
        .filter(|d| d.kind() == "variable_declarator")
        .find_map(|d| {
            Some((
                d.child_by_field_name("name")?,
                logger_for(cx, d.child_by_field_name("value")?)?,
            ))
        })
}

/// The class `n` names: `A` in `A`, `A.class`, `p.A`, `A.name` or `A.class.getName()`.
fn class_named<'t>(src: &'t str, n: Node) -> Option<&'t str> {
    let mut t = text(n, src);
    for end in [
        ".getName()",
        ".name",
        ".simpleName",
        ".canonicalName",
        ".class",
    ] {
        t = t.strip_suffix(end).unwrap_or(t);
    }
    let plain = |c: char| c.is_alphanumeric() || matches!(c, '_' | '$' | '.');
    let last = t.rsplit('.').next().unwrap_or(t);
    // not a constant (`LOG_NAME`), a variable or an expression
    (t.chars().all(plain)
        && last.starts_with(char::is_uppercase)
        && (last.len() == 1 || last.contains(char::is_lowercase)))
    .then_some(last)
}

/// LoggerForDifferentClass, LoggerWithWrongModifiers and MultipleLoggers. For the first,
/// groovyfmt accepts the class around a nested one, whose log it usually is, and doesn't
/// report a name in quotes; CodeNarc reports both.
pub(super) fn field(cx: &Cx, n: Node, v: &mut Vec<Violation>) {
    let Some((id, made_for)) = logger(cx, n) else {
        return;
    };
    let mut classes = cx
        .around
        .iter()
        .filter(|a| a.kind().ends_with("_declaration"));
    if let Some(other) = class_named(cx.src, made_for)
        && !classes.any(|c| name_of(cx.src, *c) == other)
    {
        v.push(at(
            made_for,
            "LoggerForDifferentClass",
            format!("This class logs as {other}; name this class instead"),
        ));
    }
    // a property has a private field: CodeNarc accepts one too
    let exposed = has_modifier(n, "public") || has_modifier(n, "protected");
    if exposed || !is_static(n) || !has_modifier(n, "final") {
        v.push(at(
            id,
            "LoggerWithWrongModifiers",
            "Make the logger private static final".into(),
        ));
    }
    let earlier = n.parent().is_some_and(|body| {
        let mut c = body.walk();
        body.named_children(&mut c)
            .take_while(|m| m.start_byte() < n.start_byte())
            .any(|m| m.kind() == "field_declaration" && logger(cx, m).is_some())
    });
    if earlier {
        v.push(at(
            id,
            "MultipleLoggers",
            "The class already has a logger; use that one".into(),
        ));
    }
}

/// LoggingSwallowsStacktrace. A `catch` that throws passes the stack trace on, so unlike
/// CodeNarc groovyfmt doesn't report it.
pub(super) fn catch(cx: &Cx, n: Node, v: &mut Vec<Violation>) {
    let Some(body) = n.child_by_field_name("body") else {
        return;
    };
    let is_logger = |name: &str| {
        cx.field(name).is_some_and(|f| {
            logger(cx, f).is_some() && declarators(cx.src, f).iter().any(|(x, _)| *x == name)
        })
    };
    let calls: Vec<Node> = block_statements(body)
        .into_iter()
        .map(|s| {
            if s.kind() == "expression_statement" {
                s.named_child(0).unwrap_or(s)
            } else {
                s
            }
        })
        .filter(|s| {
            called(cx.src, *s).is_some_and(|(o, name)| {
                name == "error" && o.is_some_and(|o| is_logger(text(o, cx.src)))
            })
        })
        .collect();
    if calls.is_empty() {
        return;
    }
    let mut traced = false;
    crate::preorder(body, |x| {
        traced |= x.kind() == "throw_statement";
        !traced
    });
    for c in calls {
        if !traced && arguments(c).len() == 1 {
            v.push(at(
                c,
                "LoggingSwallowsStacktrace",
                "The stack trace is lost; pass the exception as the second argument".into(),
            ));
        }
    }
}

/// PrintStackTrace.
pub(super) fn call(n: Node, name: &str, v: &mut Vec<Violation>) {
    let args = match name {
        "printStackTrace" => 0,
        "printSanitizedStackTrace" => 1,
        _ => return,
    };
    if arguments(n).len() == args {
        v.push(at(
            n,
            "PrintStackTrace",
            format!("{name}() writes to standard error, past the log; log the exception"),
        ));
    }
}

#[cfg(test)]
mod tests {
    use crate::lint::themes::tests::lines;

    #[test]
    fn logger_fields() {
        let src = "class A {\n  private static final Logger a = LoggerFactory.getLogger(A)\n  private static final b = LoggerFactory.getLogger(B.class)\n  Log c = LogFactory.getLog(A.class.getName())\n  private static final d = org.slf4j.LoggerFactory.getLogger(p.q.C)\n  private static final e = Logger.getLogger('B')\n  private static final f = Logger.getLogger(NAME)\n  private static final g = Logger.getLogger(getClass())\n  private static final h = Foo.getLogger(B)\n  static final j = Logger.getLogger(A)\n  public static final k = Logger.getLogger(A)\n  static class N {\n    private static final i = LoggerFactory.getLogger(A)\n  }\n}\n";
        assert_eq!(lines(src, "LoggerForDifferentClass"), vec![3, 5]);
        assert_eq!(lines(src, "LoggerWithWrongModifiers"), vec![4, 11]);
        assert_eq!(
            lines(src, "MultipleLoggers"),
            vec![3, 4, 5, 6, 7, 8, 10, 11]
        );
    }

    #[test]
    fn lost_stack_traces() {
        let src = "class A {\n  static Logger log = LoggerFactory.getLogger(A)\n  def out\n  def f() {\n    try { g() } catch (e) {\n      log.error(e.message)\n      log.error \"x $e\"\n      log.error('x', e)\n      log.warn('x')\n      out.error('x')\n    }\n    try { g() } catch (e) { log.error('x'); throw e }\n    log.error('x')\n  }\n}\nclass B {\n  def f() { try { g() } catch (e) { log.error('x') } }\n}\n";
        assert_eq!(lines(src, "LoggingSwallowsStacktrace"), vec![6, 7]);
    }

    #[test]
    fn printed_stack_traces() {
        let src = "e.printStackTrace()\ne?.printStackTrace()\ne.printStackTrace(w)\nStackTraceUtils.printSanitizedStackTrace(e)\nprintSanitizedStackTrace(e, w)\n";
        assert_eq!(lines(src, "PrintStackTrace"), vec![1, 2, 4]);
    }
}
