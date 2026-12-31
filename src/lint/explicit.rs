//! The rules on what Groovy has its own syntax for: a method behind an operator, called by
//! its name, and a collection made with `new`.
//!
//! An operator calls the method, so a fix is only a matter of parentheses. What was run on
//! Groovy 2.4, 3, 4 and 5 is in the tests.

use super::ast::{on_its_own, operator, unparen};
use super::options::{Opt, Preset, RuleOptions};
use super::shorter::{MOST_CODE, is_whole};
use super::simplify::moved;
use super::themes::{Cx, arguments, called, type_name};
use super::{Rule, Violation, at, has_interpolation};
use crate::text;
use tree_sitter::Node;

pub(super) const RULES: &[Rule] = &[
    // Groovy's own syntax (src/lint/explicit.rs)
    Rule {
        name: "ExplicitArrayListInstantiation",
        default: false,
        description: "`new ArrayList()` without arguments",
        why: "`[]` is an ArrayList already.",
        bad: "def names = new ArrayList()",
        good: "def names = []",
        fixable: true,
    },
    Rule {
        name: "ExplicitCallToAndMethod",
        default: false,
        description: "a call `x.and(y)`; not on `this`",
        why: "`x & y` calls the same method.",
        bad: "def both = a.and(b)",
        good: "def both = a & b",
        fixable: true,
    },
    Rule {
        name: "ExplicitCallToCompareToMethod",
        default: false,
        description: "a call `x.compareTo(y)`",
        why: "`x <=> y` says it shorter, and works for null.",
        bad: "def order = a.compareTo(b)",
        good: "def order = a <=> b",
        fixable: false,
    },
    Rule {
        name: "ExplicitCallToDivMethod",
        default: false,
        description: "a call `x.div(y)`, not of a string, a closure or named arguments",
        why: "`x / y` calls the same method.",
        bad: "def share = total.div(count)",
        good: "def share = total / count",
        fixable: true,
    },
    Rule {
        name: "ExplicitCallToEqualsMethod",
        default: false,
        description: "a call `x.equals(y)`",
        why: "`x == y` says it shorter, and works for null. It compares with `compareTo` where there is one, so `1.0 == 1.00` is true and `equals` is false.",
        bad: "def same = a.equals(b)",
        good: "def same = a == b",
        fixable: false,
    },
    Rule {
        name: "ExplicitCallToGetAtMethod",
        default: false,
        description: "a call `x.getAt(y)`",
        why: "`x[y]` calls the same method.",
        bad: "def first = names.getAt(0)",
        good: "def first = names[0]",
        fixable: true,
    },
    Rule {
        name: "ExplicitCallToLeftShiftMethod",
        default: false,
        description: "a call `x.leftShift(y)`",
        why: "`x << y` calls the same method.",
        bad: "def add(names, name) {\n    names.leftShift(name)\n}",
        good: "def add(names, name) {\n    names << name\n}",
        fixable: true,
    },
    Rule {
        name: "ExplicitCallToMinusMethod",
        default: false,
        description: "a call `x.minus(y)`",
        why: "`x - y` calls the same method.",
        bad: "def rest = total.minus(paid)",
        good: "def rest = total - paid",
        fixable: true,
    },
    Rule {
        name: "ExplicitCallToModMethod",
        default: false,
        description: "a call `x.mod(y)`",
        why: "`x % y` says it shorter. For a BigInteger and a negative number the two can differ, by the Groovy version.",
        bad: "def rest = total.mod(count)",
        good: "def rest = total % count",
        fixable: false,
    },
    Rule {
        name: "ExplicitCallToMultiplyMethod",
        default: false,
        description: "a call `x.multiply(y)`",
        why: "`x * y` calls the same method.",
        bad: "def price = cost.multiply(count)",
        good: "def price = cost * count",
        fixable: true,
    },
    Rule {
        name: "ExplicitCallToOrMethod",
        default: false,
        description: "a call `x.or(y)`; not on `this`",
        why: "`x | y` calls the same method.",
        bad: "def either = a.or(b)",
        good: "def either = a | b",
        fixable: true,
    },
    Rule {
        name: "ExplicitCallToPlusMethod",
        default: false,
        description: "a call `x.plus(y)`",
        why: "`x + y` calls the same method.",
        bad: "def total = a.plus(b)",
        good: "def total = a + b",
        fixable: true,
    },
    Rule {
        name: "ExplicitCallToPowerMethod",
        default: false,
        description: "a call `x.power(y)`",
        why: "`x ** y` calls the same method.",
        bad: "def area = side.power(2)",
        good: "def area = side ** 2",
        fixable: true,
    },
    Rule {
        name: "ExplicitCallToPutAtMethod",
        default: false,
        description: "a call `x.putAt(y, z)`",
        why: "`x[y] = z` calls the same method.",
        bad: "ages.putAt('Ann', 30)\nprintln ages",
        good: "ages['Ann'] = 30\nprintln ages",
        fixable: true,
    },
    Rule {
        name: "ExplicitCallToRightShiftMethod",
        default: false,
        description: "a call `x.rightShift(y)`",
        why: "`x >> y` calls the same method.",
        bad: "def half = total.rightShift(1)",
        good: "def half = total >> 1",
        fixable: true,
    },
    Rule {
        name: "ExplicitCallToXorMethod",
        default: false,
        description: "a call `x.xor(y)`",
        why: "`x ^ y` calls the same method.",
        bad: "def either = a.xor(b)",
        good: "def either = a ^ b",
        fixable: true,
    },
    Rule {
        name: "ExplicitHashMapInstantiation",
        default: false,
        description: "`new HashMap()` without arguments",
        why: "`[:]` is a map too, a LinkedHashMap, which also keeps the order of its keys.",
        bad: "def ages = new HashMap()",
        good: "def ages = [:]",
        fixable: false,
    },
    Rule {
        name: "ExplicitHashSetInstantiation",
        default: false,
        description: "`new HashSet()` without arguments",
        why: "`[] as Set` is one too, a LinkedHashSet, which also keeps the order of its elements.",
        bad: "def names = new HashSet()",
        good: "def names = [] as Set",
        fixable: false,
    },
    Rule {
        name: "ExplicitLinkedHashMapInstantiation",
        default: false,
        description: "`new LinkedHashMap()` without arguments",
        why: "`[:]` is a LinkedHashMap already.",
        bad: "def ages = new LinkedHashMap()",
        good: "def ages = [:]",
        fixable: true,
    },
    Rule {
        name: "ExplicitLinkedListInstantiation",
        default: false,
        description: "`new LinkedList()` without arguments",
        why: "`[] as Queue` is a LinkedList, and says what it is for.",
        bad: "def jobs = new LinkedList()",
        good: "def jobs = [] as Queue",
        fixable: false,
    },
    Rule {
        name: "ExplicitStackInstantiation",
        default: false,
        description: "`new Stack()` without arguments",
        why: "`[] as Stack` is one too.",
        bad: "def jobs = new Stack()",
        good: "def jobs = [] as Stack",
        fixable: false,
    },
    Rule {
        name: "ExplicitTreeSetInstantiation",
        default: false,
        description: "`new TreeSet()` without arguments",
        why: "`[] as SortedSet` is a TreeSet, and says what it is for.",
        bad: "def names = new TreeSet()",
        good: "def names = [] as SortedSet",
        fixable: false,
    },
];

const ON_THIS: Opt = Opt {
    name: "ignoreThisReference",
    default: Preset::Bool(false),
    about: "leave out a call on `this`",
};

const NOT_ON_THIS: Opt = Opt {
    default: Preset::Bool(true),
    ..ON_THIS
};

pub(super) const OPTIONS: &[RuleOptions] = &[
    RuleOptions {
        rule: "ExplicitCallToAndMethod",
        options: &[NOT_ON_THIS],
    },
    RuleOptions {
        rule: "ExplicitCallToCompareToMethod",
        options: &[ON_THIS],
    },
    RuleOptions {
        rule: "ExplicitCallToDivMethod",
        options: &[ON_THIS],
    },
    RuleOptions {
        rule: "ExplicitCallToEqualsMethod",
        options: &[ON_THIS],
    },
    RuleOptions {
        rule: "ExplicitCallToGetAtMethod",
        options: &[ON_THIS],
    },
    RuleOptions {
        rule: "ExplicitCallToLeftShiftMethod",
        options: &[ON_THIS],
    },
    RuleOptions {
        rule: "ExplicitCallToMinusMethod",
        options: &[ON_THIS],
    },
    RuleOptions {
        rule: "ExplicitCallToModMethod",
        options: &[ON_THIS],
    },
    RuleOptions {
        rule: "ExplicitCallToMultiplyMethod",
        options: &[ON_THIS],
    },
    RuleOptions {
        rule: "ExplicitCallToOrMethod",
        options: &[NOT_ON_THIS],
    },
    RuleOptions {
        rule: "ExplicitCallToPlusMethod",
        options: &[ON_THIS],
    },
    RuleOptions {
        rule: "ExplicitCallToPowerMethod",
        options: &[ON_THIS],
    },
    RuleOptions {
        rule: "ExplicitCallToPutAtMethod",
        options: &[ON_THIS],
    },
    RuleOptions {
        rule: "ExplicitCallToRightShiftMethod",
        options: &[ON_THIS],
    },
    RuleOptions {
        rule: "ExplicitCallToXorMethod",
        options: &[ON_THIS],
    },
];

/// Each method, the rule on it, and the operator that calls it.
const CALLS: &[(&str, &str, &str)] = &[
    ("and", "ExplicitCallToAndMethod", "&"),
    ("compareTo", "ExplicitCallToCompareToMethod", "<=>"),
    ("div", "ExplicitCallToDivMethod", "/"),
    ("equals", "ExplicitCallToEqualsMethod", "=="),
    ("getAt", "ExplicitCallToGetAtMethod", "x[y]"),
    ("leftShift", "ExplicitCallToLeftShiftMethod", "<<"),
    ("minus", "ExplicitCallToMinusMethod", "-"),
    ("mod", "ExplicitCallToModMethod", "%"),
    ("multiply", "ExplicitCallToMultiplyMethod", "*"),
    ("or", "ExplicitCallToOrMethod", "|"),
    ("plus", "ExplicitCallToPlusMethod", "+"),
    ("power", "ExplicitCallToPowerMethod", "**"),
    ("putAt", "ExplicitCallToPutAtMethod", "x[y] = z"),
    ("rightShift", "ExplicitCallToRightShiftMethod", ">>"),
    ("xor", "ExplicitCallToXorMethod", "^"),
];

/// Each class, the rule on it, the literal that is the same, and what to write.
const CLASSES: &[(&str, &str, Option<&str>, &str)] = &[
    (
        "ArrayList",
        "ExplicitArrayListInstantiation",
        Some("[]"),
        "[]",
    ),
    ("HashMap", "ExplicitHashMapInstantiation", None, "[:]"),
    ("HashSet", "ExplicitHashSetInstantiation", None, "[] as Set"),
    (
        "LinkedHashMap",
        "ExplicitLinkedHashMapInstantiation",
        Some("[:]"),
        "[:]",
    ),
    (
        "LinkedList",
        "ExplicitLinkedListInstantiation",
        None,
        "[] as Queue",
    ),
    ("Stack", "ExplicitStackInstantiation", None, "[] as Stack"),
    (
        "TreeSet",
        "ExplicitTreeSetInstantiation",
        None,
        "[] as SortedSet",
    ),
];

/// Every rule here, on one node.
pub(super) fn node<'t>(cx: &Cx<'t, '_>, kind: &str, n: Node<'t>, v: &mut Vec<Violation>) {
    match kind {
        "object_creation_expression" => instantiation(cx, n, v),
        "method_invocation" => call(cx, n, v),
        _ => {}
    }
}

fn instantiation(cx: &Cx, n: Node, v: &mut Vec<Violation>) {
    let Some(t) = n
        .child_by_field_name("type")
        .filter(|t| t.byte_range().len() <= 200)
    else {
        return;
    };
    let class = type_name(cx.src, t);
    let Some((_, rule, same, write)) = CLASSES.iter().find(|c| c.0 == class) else {
        return;
    };
    if n.child_by_field_name("body").is_some()
        || !arguments(n).is_empty()
        || !cx.is_jdk(&class, "java.util", &class)
    {
        return;
    }
    // `f []` reads an index, and compiled statically `[]` is a List, not an ArrayList
    let sure = (is_whole(cx, n) || is_last_choice(cx, n)) && !cx.shorter().is_static(cx);
    v.push(Violation {
        fix: same
            .filter(|_| sure)
            .and_then(|same| moved(cx, n.byte_range(), || same.to_string())),
        ..at(n, rule, format!("Write this as {write}"))
    });
}

/// Whether `n` is the last value of a `?:`. The one after the `?` may not be: `c ?[] : x` reads
/// an index.
fn is_last_choice(cx: &Cx, n: Node) -> bool {
    cx.parent(n).is_some_and(|p| {
        let last = match p.kind() {
            "ternary_expression" => "alternative",
            "elvis_expression" => "default",
            _ => return false,
        };
        p.child_by_field_name(last) == Some(n)
    })
}

/// Whether an argument needs no parentheses beside an operator.
fn is_operand(n: Node) -> bool {
    matches!(
        n.kind(),
        "identifier"
            | "field_access"
            | "number_literal"
            | "string_literal"
            | "boolean_literal"
            | "null_literal"
            | "list_literal"
            | "map_literal"
            | "method_invocation"
            | "subscript_expression"
            | "parenthesized_expression"
            | "object_creation_expression"
    )
}

/// Whether `n` is all that is between two parentheses, or in the `${ }` of a string.
fn in_parentheses(src: &str, n: Node) -> bool {
    let before = src[..n.start_byte()].trim_end();
    let after = src[n.end_byte()..].trim_start();
    (before.ends_with('(') && after.starts_with(')'))
        || (before.ends_with("${") && after.starts_with('}'))
}

/// Whether `n` follows a name or a value on its line, as in `println a.plus(b).c`, where
/// parentheses would be the call's: `println (a + b).c`.
fn after_word(src: &str, n: Node) -> bool {
    let before = src[..n.start_byte()].trim_end_matches([' ', '\t']);
    let word = before
        .rfind(|c: char| !(c.is_alphanumeric() || c == '_' || c == '$'))
        .map_or(0, |i| i + 1);
    match &before[word..] {
        "" => before.ends_with([')', ']', '}', '\'', '"']),
        w => !matches!(
            w,
            "return" | "assert" | "in" | "case" | "else" | "throw" | "instanceof" | "as"
        ),
    }
}

/// Whether a name or a value follows `n` on its line, as in `a.plus(b) is c`, which is a call
/// of `is` on the sum, while `a + b is c` does not parse. The grammar still reads such a chain
/// as several statements (#345), so the tree does not show it.
fn before_word(src: &str, n: Node) -> bool {
    let after = src[n.end_byte()..].trim_start_matches([' ', '\t']);
    let end = after
        .find(|c: char| !(c.is_alphanumeric() || c == '_' || c == '$'))
        .unwrap_or(after.len());
    match &after[..end] {
        "" => after.starts_with(['\'', '"']),
        w => !matches!(w, "in" | "as" | "instanceof" | "else"),
    }
}

/// A call of one of the methods in `CALLS` that an operator can stand for.
struct Operation<'t> {
    on: Node<'t>,
    name: &'t str,
    rule: &'static str,
    op: &'static str,
    args: Vec<Node<'t>>,
}

fn operation<'t>(cx: &Cx<'t, '_>, n: Node<'t>) -> Option<Operation<'t>> {
    let src = cx.src;
    // most calls are none of these
    let (on, name) = called(src, n)?;
    let on = on?;
    let (_, rule, op) = *CALLS.iter().find(|c| c.0 == name)?;
    let by_dot = n
        .child_by_field_name("function")
        .is_some_and(|f| f.kind() == "field_access");
    let args = arguments(n);
    let wanted = if name == "putAt" { 2 } else { 1 };
    if !by_dot || n.child_by_field_name("closure").is_some() || args.len() != wanted {
        return None;
    }
    let odd = |a: &Node| {
        matches!(a.kind(), "named_argument" | "map_entry") || text(*a, src).starts_with('*')
    };
    let receiver = text(on, src);
    let other = args.iter().any(odd)
        || receiver == "super"
        // a static method, which is no operator
        || (on.kind() == "identifier" && receiver.starts_with(char::is_uppercase))
        || (receiver == "this" && cx.options.bool(rule, "ignoreThisReference"))
        || (name == "div" && matches!(args[0].kind(), "string_literal" | "closure"));
    (!other).then_some(Operation {
        on,
        name,
        rule,
        op,
        args,
    })
}

/// Whether `a op b op c` is `(a op b) op c`.
fn from_the_left(op: &str) -> bool {
    op != "**"
}

/// Whether the fix of the call around `n`, of the same method, takes in `n`: `n.plus(c)`.
/// Each call of a long chain would otherwise go through all of those before it.
fn is_in_chain<'t>(cx: &Cx<'t, '_>, n: Node<'t>, op: &str) -> bool {
    let around = cx
        .parent(n)
        .filter(|p| p.child_by_field_name("object") == Some(n))
        .and_then(|p| cx.parent(p))
        .filter(|c| c.byte_range().len() <= MOST_CODE);
    around.is_some_and(|c| operation(cx, c).is_some_and(|o| o.op == op && o.on == n))
}

/// `on op a`, where `on` can be calls of the same method: `a.plus(b).plus(c)` is `a + b + c`.
fn operands<'t>(cx: &Cx<'t, '_>, n: Node<'t>, call: &Operation<'t>) -> String {
    let src = cx.src;
    let op = call.op;
    let mut on = call.on;
    let mut args = vec![call.args[0]];
    let outer = from_the_left(op) && !is_in_chain(cx, n, op);
    while outer
        && let Some(o) = operation(cx, on)
        && o.op == op
        && o.on.kind() != "closure"
    {
        args.push(o.args[0]);
        on = o.on;
    }
    // `(a + b).plus(c)`, on one line: a line break would end the statement
    let first = text(on, src);
    let inner = unparen(on);
    let bare = inner.kind() == "binary_expression"
        && operator(inner) == op
        && from_the_left(op)
        && !first.contains('\n');
    let mut all = if bare { text(inner, src) } else { first }.to_string();
    for a in args.iter().rev() {
        all += &if is_operand(*a) {
            format!(" {op} {}", on_its_own(src, *a))
        } else {
            format!(" {op} ({})", text(*a, src))
        };
    }
    all
}

/// Whether `n` is on the left of the same operator: `n + c`.
fn is_left_of(cx: &Cx, n: Node, op: &str) -> bool {
    from_the_left(op)
        && cx.parent(n).is_some_and(|p| {
            p.kind() == "binary_expression"
                && operator(p) == op
                && p.child_by_field_name("left") == Some(n)
        })
}

/// Whether `n` is a string without `${ }`, or a variable that is a String wherever the file
/// declares one of its name, so that it holds a String or null.
fn is_text(cx: &Cx, n: Node) -> bool {
    match n.kind() {
        "string_literal" => {
            let t = text(n, cx.src);
            !has_interpolation(n) && (t.starts_with('\'') || !t.contains('$'))
        }
        "identifier" => {
            let name = text(n, cx.src);
            let of_type = cx.shorter().type_of(cx, name);
            of_type.is_some_and(|t| t == "String" && cx.is_jdk(t, "java.lang", "String"))
                && cx.is_variable(n, name)
        }
        _ => false,
    }
}

/// Whether `==` binds tighter than what is around `n`: `n && c`, `n ? c : d`.
fn is_condition(cx: &Cx, n: Node) -> bool {
    cx.parent(n).is_some_and(|p| match p.kind() {
        "binary_expression" => matches!(operator(p), "&&" | "||"),
        "ternary_expression" => p.child_by_field_name("condition") == Some(n),
        _ => false,
    })
}

/// Whether the call `n` may be what a Spock interaction expects: `1 * x.plus(2) >> 7`. Any
/// statement that only multiplies or shifts is taken for one, as the file may not show that its
/// class is a specification.
fn in_interaction(cx: &Cx, n: Node) -> bool {
    let mut at = n;
    // a longer chain is taken for one, so that each of its calls doesn't go through all of it
    for _ in 0..20 {
        let Some(p) = cx.parent(at) else { return false };
        let part_of_one = match p.kind() {
            "binary_expression" => matches!(operator(p), "*" | ">>" | ">>>"),
            "parenthesized_expression" => true,
            _ => return p.kind() == "expression_statement" && at != n,
        };
        if !part_of_one {
            return false;
        }
        at = p;
    }
    true
}

fn call<'t>(cx: &Cx<'t, '_>, n: Node<'t>, v: &mut Vec<Violation>) {
    let src = cx.src;
    let Some(call) = operation(cx, n) else { return };
    let Operation {
        on,
        name,
        rule,
        op,
        ref args,
    } = call;
    let receiver = text(on, src);
    // elsewhere the operation goes in parentheses
    let bare = cx.statement(n).is_some()
        || is_whole(cx, n)
        || in_parentheses(src, n)
        || is_left_of(cx, n, op)
        || (op == "==" && is_condition(cx, n));
    let sure = !cx.shorter().is_static(cx)
        && !before_word(src, n)
        && !in_interaction(cx, n)
        && match name {
            // two strings are equal for `==` when they are for `equals`, which fails on null
            "equals" => {
                on.kind() == "string_literal"
                    && args[0].kind() == "identifier"
                    && is_text(cx, on)
                    && is_text(cx, args[0])
            }
            "compareTo" | "mod" => false,
            "getAt" | "putAt" => {
                // `new A()[0]` makes an array, and a list as an index reads each of its own
                let index = matches!(
                    args[0].kind(),
                    "identifier" | "number_literal" | "string_literal" | "field_access"
                );
                let on = matches!(
                    on.kind(),
                    "identifier" | "field_access" | "method_invocation" | "subscript_expression"
                );
                // the value of an assignment is the value set, that of `putAt` is null
                let alone = name == "getAt"
                    || cx
                        .statement(n)
                        .is_some_and(|s| cx.is_dropped(s) && !cx.in_conditions(s));
                let value = args
                    .get(1)
                    .is_none_or(|a| is_operand(*a) || a.kind() == "binary_expression");
                index && on && alone && value
            }
            _ => on.kind() != "closure" && (bare || !after_word(src, n)),
        };
    let fix = sure
        .then(|| {
            moved(cx, n.byte_range(), || match name {
                "getAt" => format!("{receiver}[{}]", text(args[0], src)),
                "putAt" => format!(
                    "{receiver}[{}] = {}",
                    text(args[0], src),
                    on_its_own(src, args[1])
                ),
                _ => {
                    let whole = if name == "equals" {
                        // as InvertedCondition wants it
                        format!("{} == {receiver}", text(args[0], src))
                    } else {
                        operands(cx, n, &call)
                    };
                    if bare { whole } else { format!("({whole})") }
                }
            })
        })
        .flatten();
    let message = match name {
        "getAt" => "Write this as x[y]".to_string(),
        "putAt" => "Write this as x[y] = z".to_string(),
        _ => format!("Write this as x {op} y"),
    };
    v.push(Violation {
        fix,
        ..at(n, rule, message)
    });
}

#[cfg(test)]
mod tests {
    use crate::config::Config;
    use crate::lint::themes::tests::walk;
    use crate::lint::unnecessary::tests::{fixed, fixes, reports_only, silent};
    use std::path::Path;

    #[test]
    fn instantiation() {
        fixes(
            "ExplicitArrayListInstantiation",
            &[
                ("x = new ArrayList()\n", "x = []\n"),
                ("List<A> x = new ArrayList<A>()\n", "List<A> x = []\n"),
                (
                    "def f(x = new ArrayList<>()) { g(new ArrayList()) }\n",
                    "def f(x = []) { g([]) }\n",
                ),
            ],
        );
        fixes(
            "ExplicitLinkedHashMapInstantiation",
            &[
                ("x = new LinkedHashMap()\n", "x = [:]\n"),
                // a LinkedHashMap in Groovy 2.4.21, 3.0.25, 4.0.33 and 5.0.8
                (
                    "Map m = (s?.z instanceof Map) ? (Map) s.z : new LinkedHashMap()\n",
                    "Map m = (s?.z instanceof Map) ? (Map) s.z : [:]\n",
                ),
                ("foo a ?: new LinkedHashMap()\n", "foo a ?: [:]\n"),
                (
                    "// no @CompileStatic here\nx = new LinkedHashMap<A, B>() /* nor @TypeChecked */\n",
                    "// no @CompileStatic here\nx = [:] /* nor @TypeChecked */\n",
                ),
            ],
        );
        reports_only(
            "ExplicitArrayListInstantiation",
            &[
                // `f []` reads an index
                "f new ArrayList()\n",
                "x = new ArrayList().size()\n",
                "@CompileStatic class A { def x = new ArrayList<B>() }\n",
                "// @CompileStatic\n@CompileStatic class A { def x = new ArrayList<B>() }\n",
                "x = c ? new ArrayList() : y\n",
                "x = new ArrayList(/* why */)\n",
            ],
        );
        for class in ["HashMap", "HashSet", "LinkedList", "Stack", "TreeSet"] {
            let rule = format!("Explicit{class}Instantiation");
            reports_only(&rule, &[&format!("x = new {class}<B>()\n")]);
        }
        for class in ["ArrayList", "HashMap", "LinkedList"] {
            let rule = format!("Explicit{class}Instantiation");
            silent(
                &rule,
                &[
                    &format!("x = new {class}(5)\n"),
                    &format!("x = new {class}(y)\n"),
                    &format!("x = new {class}() {{ }}\n"),
                    &format!("import a.{class}\nx = new {class}()\n"),
                    &format!("x = new a.{class}()\n"),
                    &format!("x = {class}.b()\n"),
                ],
            );
        }
    }

    #[test]
    fn operators() {
        for (name, method, op) in [
            ("And", "and", "&"),
            ("Div", "div", "/"),
            ("LeftShift", "leftShift", "<<"),
            ("Minus", "minus", "-"),
            ("Multiply", "multiply", "*"),
            ("Or", "or", "|"),
            ("Plus", "plus", "+"),
            ("Power", "power", "**"),
            ("RightShift", "rightShift", ">>"),
            ("Xor", "xor", "^"),
        ] {
            let rule = format!("ExplicitCallTo{name}Method");
            let run = |before: &str, after: &str| {
                let (a, b) = (before.replace("OP", method), after.replace("OP", op));
                fixes(&rule, &[(&format!("{a}\n"), &format!("{b}\n"))]);
            };
            run("x = a.OP(b)", "x = a OP b");
            run("a.b().OP(c[1])", "a.b() OP c[1]");
            run("x = a.OP(b).c + 1", "x = (a OP b).c + 1");
            run("x = 2 * a.OP(b - 1)", "x = 2 * (a OP (b - 1))");
            run("f(a.OP(!b), -a.OP(c))", "f(a OP (!b), -(a OP c))");
            run("return a.OP(b).c", "return (a OP b).c");
            run("if (a.OP(b)) { }", "if (a OP b) { }");
            let method_call = |src: &str| format!("{}\n", src.replace("OP", method));
            for src in [
                // `println (a + b).c` is `println(a + b).c`
                "println a.OP(b).c",
                "println a.OP(b)",
                "x = a.OP(/* why */ b)",
                "@CompileStatic class A { def f() { a.OP(b) } }",
            ] {
                reports_only(&rule, &[&method_call(src)]);
            }
            for src in [
                "x = OP(b)",
                "x = a.OP()",
                "x = a.OP(b, c)",
                "x = a?.OP(b)",
                "x = a*.OP(b)",
                "x = a.OP(b: 1)",
                "x = a.OP(*b)",
                "x = a.OP { b }",
                "x = A.OP(b)",
                "class A { def f() { super.OP(b) } }",
                "x = a.OP",
            ] {
                silent(&rule, &[&method_call(src)]);
            }
        }
        silent(
            "ExplicitCallToDivMethod",
            &["x = a.div('b')\n", "x = a.div({ b })\n"],
        );
    }

    #[test]
    fn reported_only() {
        // `==` calls compareTo, `%` is another method of BigInteger on Groovy 5
        for name in ["Equals", "CompareTo", "Mod"] {
            let method = format!("{}{}", name[..1].to_lowercase(), &name[1..]);
            let rule = format!("ExplicitCallTo{name}Method");
            reports_only(&rule, &[&format!("x = a.{method}(b)\n")]);
            silent(&rule, &[&format!("x = a?.{method}(b)\n")]);
        }
    }

    #[test]
    fn a_word_after_the_call() {
        // `a - b(c) is d` does not parse
        reports_only(
            "ExplicitCallToMinusMethod",
            &["a.minus(b(c)) is d\n", "a.minus(b) is c\n"],
        );
        fixes(
            "ExplicitCallToMinusMethod",
            &[("x = a.minus(b) in c\n", "x = (a - b) in c\n")],
        );
    }

    #[test]
    fn indexes() {
        fixes(
            "ExplicitCallToGetAtMethod",
            &[
                ("x = a.getAt(0)\n", "x = a[0]\n"),
                ("println a.b().getAt('c').d\n", "println a.b()['c'].d\n"),
            ],
        );
        reports_only(
            "ExplicitCallToGetAtMethod",
            &[
                "x = a.getAt([1])\n",
                "x = a.getAt(1..2)\n",
                "x = new A().getAt(1)\n",
                "x = [1, 2].getAt(1)\n",
            ],
        );
        fixes(
            "ExplicitCallToPutAtMethod",
            &[
                ("a.putAt(b, 1 + c)\nd()\n", "a[b] = 1 + c\nd()\n"),
                ("a.b.putAt('c', [])\nd()\n", "a.b['c'] = []\nd()\n"),
                // without parentheses the second line would be a statement of its own
                ("a.putAt(b, c\n  - 1)\nd()\n", "a[b] = (c\n  - 1)\nd()\n"),
                ("a.putAt(b, c -\n  1)\nd()\n", "a[b] = c -\n  1\nd()\n"),
            ],
        );
        reports_only(
            "ExplicitCallToPutAtMethod",
            &[
                // the value of the last statement may be what the method returns
                "def f() { a.putAt(b, 1) }\n",
                "x = a.putAt(b, 1)\n",
                "a.putAt(b, c ? 1 : 2)\nd()\n",
            ],
        );
        silent(
            "ExplicitCallToPutAtMethod",
            &["a.putAt(b)\n", "a.putAt(b, c, d)\n"],
        );
    }

    #[test]
    fn on_this() {
        let call = |m: &str| format!("class A {{ def f() {{ this.{m}(b) }} }}\n");
        silent("ExplicitCallToAndMethod", &[&call("and")]);
        silent("ExplicitCallToOrMethod", &[&call("or")]);
        fixes(
            "ExplicitCallToPlusMethod",
            &[(&call("plus"), "class A { def f() { this + b } }\n")],
        );
        let found = |rule: &str, ignore: bool, src: &str| {
            let cfg = Config::parse(&format!(
                "[lint]\n{rule} = {{ ignoreThisReference = {ignore} }}\n"
            ))
            .unwrap();
            let cx = crate::lint::Context::new(|_| None).for_config(&cfg);
            let vs = crate::lint::lint_with(Path::new("A.groovy"), src, &cx).unwrap();
            vs.iter().filter(|v| v.rule == rule).count()
        };
        assert_eq!(found("ExplicitCallToPlusMethod", true, &call("plus")), 0);
        assert_eq!(found("ExplicitCallToAndMethod", false, &call("and")), 1);
    }

    #[test]
    fn equals_on_strings() {
        let f = |t: &str, e: &str| format!("def f({t}) {{\n    {e}\n    return b\n}}\n");
        let rule = "ExplicitCallToEqualsMethod";
        for (e, to) in [
            ("a = 'x'.equals(s)", "a = s == 'x'"),
            ("if ('x'.equals(s)) { }", "if (s == 'x') { }"),
            ("a = !'x'.equals(s)", "a = !(s == 'x')"),
            (
                "return 'z'.equals(s) || 'y'.equals(s) ? 1 : 2",
                "return s == 'z' || s == 'y' ? 1 : 2",
            ),
            ("a = c == 'x'.equals(s)", "a = c == (s == 'x')"),
        ] {
            fixes(rule, &[(&f("String s", e), &f("String s", to))]);
        }
        for (t, e) in [
            // equal to a GString for `==` only, to a Character too
            ("s", "a = 'x'.equals(s)"),
            ("Object s", "a = 'x'.equals(s)"),
            ("String s", "a = \"${b}\".equals(s)"),
            ("String s", "a = 'x'.equals(\"$s\")"),
            // fails on null
            ("String s", "a = s.equals('x')"),
            ("String s", "a = 'x'.equals(s.t)"),
            ("String s", "a = 'x'.equals(s.trim())"),
            ("String s", "g { s -> 'x'.equals(s) }"),
            ("String t", "a = 'x'.equals(s)"),
        ] {
            reports_only(rule, &[&f(t, e)]);
        }
        reports_only(
            rule,
            &[
                "class A { String s\n def f() { 'x'.equals(s) } }\n",
                "import a.String\ndef f(String s) { 'x'.equals(s) }\n",
            ],
        );
    }

    #[test]
    fn calls_in_calls() {
        // one round for a chain, and one for each call in an argument
        let rule = "ExplicitCallToPlusMethod";
        for (before, after) in [
            ("a.plus(b).plus(c.plus(d))", "a + b + (c + d)"),
            ("a.plus(b).plus(c)", "a + b + c"),
            ("a.plus(b).plus(c).d", "(a + b + c).d"),
            ("a.plus(b) + c", "a + b + c"),
            ("c + a.plus(b)", "c + (a + b)"),
            ("a.plus(b) - c", "(a + b) - c"),
            ("(a + b).plus(c)", "a + b + c"),
            ("(a - b).plus(c)", "(a - b) + c"),
            ("(a\n + b).plus(c)", "(a\n + b) + c"),
            ("a\n  .plus(b)\n  .plus(c)", "a + b + c"),
            ("a.plus(b).minus(c).plus(d)", "(a + b).minus(c) + d"),
            (
                "\"${a.plus(b)} ${ a.plus(b).c }\"",
                "\"${a + b} ${ (a + b).c }\"",
            ),
        ] {
            assert_eq!(
                fixed(&format!("x = {before}\n"), rule),
                (format!("x = {after}\n"), vec![])
            );
        }
        // a statement that starts with the parentheses still starts there (#459)
        for before in [
            "g()\n",
            "x = y\n",
            "if (c)\n  ",
            "f { h() }\n\t",
            "g() // d\n",
        ] {
            let of = |s: &str| format!("{before}{s}.each {{ println it }}\n");
            fixes(rule, &[(&of("a.plus(b)"), &of("(a + b)"))]);
        }
        let shift = "ExplicitCallToLeftShiftMethod";
        fixes(shift, &[("a.leftShift(b).leftShift(c)\n", "a << b << c\n")]);
        // `**` groups from the right in some versions of Groovy
        let power = "ExplicitCallToPowerMethod";
        fixes(power, &[("x = a.power(b) ** c\n", "x = (a ** b) ** c\n")]);
        let long = format!("x = a{}\n", ".plus(b)".repeat(100));
        assert_eq!(
            fixed(&long, rule).0,
            format!("x = a{}\n", " + b".repeat(100))
        );
    }

    #[test]
    fn these_rules_are_linear() {
        for (what, open, close) in [
            ("calls in calls", "a.plus(", ")"),
            ("lists", "[new ArrayList(), a.getAt(0), ", "]"),
        ] {
            let run = |n: usize| {
                let src = format!("x = {}1{}\n", open.repeat(n), close.repeat(n));
                std::hint::black_box(walk(&src));
            };
            crate::scaling::assert_scales_up_to(what, run, 25, 400, 4, 8);
        }
        let chain = |n: usize| {
            std::hint::black_box(walk(&format!("x = a{}\n", ".plus(b).c".repeat(n))));
        };
        crate::scaling::assert_scales_up_to("a chain of calls", chain, 50, 800, 4, 8);
        let same = |n: usize| {
            std::hint::black_box(walk(&format!("x = a{}\n", ".plus(b)".repeat(n))));
        };
        crate::scaling::assert_scales_up_to("a chain of one operator", same, 50, 400, 4, 8);
        let line = |n: usize| {
            let one = "a.putAt(b, c.getAt(0)); d.leftShift(new ArrayList()); ";
            std::hint::black_box(walk(&format!("{}\n", one.repeat(n))));
        };
        crate::scaling::assert_scales_up_to("a line of calls", line, 250, 8_000, 4, 8);
    }

    // each of these gave another value, or did not compile, on one of Groovy 2.4, 3, 4 and 5

    #[test]
    fn put_at_as_the_value_of_a_branch() {
        for body in [
            "if (c) m.putAt('a', 1)\n  else g()",
            "switch (c) {\n    case 1: m.putAt('a', 1); break\n  }",
            "switch (c) {\n    case 1:\n      m.putAt('a', 1)\n    case 2: g()\n  }",
        ] {
            let src = format!("def f(c, m) {{\n  {body}\n}}\n");
            reports_only("ExplicitCallToPutAtMethod", &[&src]);
        }
        // what follows doesn't run after it
        reports_only(
            "ExplicitCallToPutAtMethod",
            &["m.putAt('a', 1)\n// c\ndef f() { }\nclass B { }\n"],
        );
        fixes(
            "ExplicitCallToPutAtMethod",
            &[
                (
                    "m.putAt('a', 1)\ndef f() { }\ng()\n",
                    "m['a'] = 1\ndef f() { }\ng()\n",
                ),
                (
                    "switch (c) {\n  case 1:\n    m.putAt('a', 1)\n    g()\n    break\n}\n",
                    "switch (c) {\n  case 1:\n    m['a'] = 1\n    g()\n    break\n}\n",
                ),
            ],
        );
    }

    #[test]
    fn spock_interactions() {
        for (rule, call) in [
            ("ExplicitCallToPlusMethod", "calc.plus(2)"),
            ("ExplicitCallToGetAtMethod", "calc.getAt(0)"),
        ] {
            for s in [
                format!("1 * {call} >> 7"),
                format!("(1..3) * {call}"),
                format!("{call} >> 7"),
                format!("{call} >>> [7, 8]"),
                format!("(1 * {call}) >> 7"),
            ] {
                reports_only(
                    rule,
                    &[&format!(
                        "class A extends Specification {{\n  def f() {{\n    then:\n    {s}\n  }}\n}}\n"
                    )],
                );
            }
        }
        fixes(
            "ExplicitCallToGetAtMethod",
            &[
                ("def x = 2 * a.getAt(0)\n", "def x = 2 * a[0]\n"),
                ("1 * f(a.getAt(0))\n", "1 * f(a[0])\n"),
            ],
        );
    }

    #[test]
    fn a_list_literal_in_static_code() {
        for s in [
            "Serializable s = new ArrayList()",
            "AbstractList s = new ArrayList()",
            "def s = new ArrayList()",
            "f(new ArrayList())",
            "return new ArrayList()",
        ] {
            reports_only(
                "ExplicitArrayListInstantiation",
                &[&format!(
                    "@groovy.transform.CompileStatic\nclass A {{\n  def g() {{ {s} }}\n}}\n"
                )],
            );
        }
        reports_only(
            "ExplicitLinkedHashMapInstantiation",
            &[
                "@groovy.transform.CompileStatic\nclass A {\n  Serializable s = new LinkedHashMap()\n}\n",
            ],
        );
    }

    #[test]
    fn put_at_before_what_does_not_run_and_in_conditions() {
        reports_only(
            "ExplicitCallToPutAtMethod",
            &[
                "m.putAt('a', 1)\n@interface X { }\n",
                "def f(c, m) {\n  switch (c) {\n    case 1:\n      m.putAt('a', 1)\n      done: break\n  }\n}\n",
                "class A extends Specification {\n  def f() {\n    then:\n    p.a == 1\n    p.putAt('b', 2)\n    p.a == 1\n  }\n}\n",
            ],
        );
    }
}
