//! CodeNarc's `concurrency` rules, but for VolatileLongOrDoubleField (`classes`).
//!
//! Types are judged by name, as CodeNarc does before it resolves them, except that a class
//! the file imports from another package under a JDK name (`x.Calendar`) isn't the JDK's.
//! Where a rule differs otherwise the function's comment says so.

use super::ast::{annotations, has_modifier, operator, params, unparen};
use super::style::{lambda_parameters, parameter_name};
use super::themes::{
    Cx, Field, OBJECT_FIELDS, arguments, block_statements, called, is_function, is_static, is_type,
    members, name_of, type_name,
};
use super::{Rule, Violation, at, quoted};
use crate::text;
use std::collections::{HashMap, HashSet};
use tree_sitter::Node;

const BINDINGS: &str = "NoScriptBindings";

pub(super) const RULES: &[Rule] = &[
    // Concurrency (src/lint/concurrency.rs)
    Rule {
        name: "BusyWait",
        default: false,
        description: "a `while` or `for (;;)` loop that only sleeps",
        why: "The loop wakes up again and again to look, and still notices the change late. A `CountDownLatch`, a `BlockingQueue` or `future.get()` returns the moment there is something to do. Polling is all there is for a state outside the program (a file, a server), so the rule is off by default.",
        bad: "while (!done) {\n    sleep(100)\n}",
        good: "latch.await()",
        fixable: false,
    },
    Rule {
        name: "DoubleCheckedLocking",
        default: true,
        description: "`if (x == null) { synchronized (lock) { if (x == null) { x = ... } } }` on a field that isn't `volatile`",
        why: "Without `volatile`, another thread can see the field set before the object it points to is fully built, and use it half made. `volatile` makes it safe, and `@Lazy volatile` writes the whole pattern for you.",
        bad: "class Config {\n    private static Map values\n    static Map get() {\n        if (values == null) {\n            synchronized (Config) {\n                if (values == null) {\n                    values = load()\n                }\n            }\n        }\n        values\n    }\n}",
        good: "class Config {\n    @Lazy\n    private static volatile Map values = load()\n}",
        fixable: false,
    },
    Rule {
        name: "InconsistentPropertyLocking",
        default: true,
        description: "a getter with `@WithReadLock` or `@WithWriteLock` whose setter has neither and only sets the field, or the other way round; not on a `volatile` field",
        why: "A lock only works when every access takes it: the unlocked method can read a stale value, or write in the middle of a locked read.",
        bad: "class Counter {\n    private int total\n    @WithReadLock int getTotal() { total }\n    void setTotal(int t) { total = t }\n}",
        good: "class Counter {\n    private int total\n    @WithReadLock int getTotal() { total }\n    @WithWriteLock void setTotal(int t) { total = t }\n}",
        fixable: false,
    },
    Rule {
        name: "InconsistentPropertySynchronization",
        default: true,
        description: "a `synchronized` (or `@Synchronized`) getter whose setter isn't and only sets the field, or the other way round, the ones Groovy generates for a property included; not on a `volatile` field",
        why: "Synchronizing only works when every access does it: the unsynchronized method can read a stale value, or write in the middle of a synchronized read.",
        bad: "class Counter {\n    private int total\n    synchronized int getTotal() { total }\n    void setTotal(int t) { total = t }\n}",
        good: "class Counter {\n    private int total\n    synchronized int getTotal() { total }\n    synchronized void setTotal(int t) { total = t }\n}",
        fixable: false,
    },
    Rule {
        name: "NestedSynchronization",
        default: false,
        description: "a `synchronized` block inside another",
        why: "Two threads that take the same two locks in opposite orders wait for each other for ever.",
        bad: "synchronized (a) {\n    synchronized (b) {\n        move()\n    }\n}",
        good: "synchronized (lock) {\n    move()\n}",
        fixable: false,
    },
    Rule {
        name: BINDINGS,
        default: false,
        description: "an assignment to a name that a script declares nowhere, which makes it a variable of the script's binding; not in a class, a Gradle script or the `environment` of a pipeline",
        why: "A variable without `def` or a type is shared by the whole script, its methods and closures included. Two closures that run at the same time, such as the branches of `parallel`, overwrite each other's value.",
        bad: "names.each { name ->\n    label = name.trim()\n    deploy(label)\n}",
        good: "names.each { name ->\n    def label = name.trim()\n    deploy(label)\n}",
        fixable: false,
    },
    Rule {
        name: "StaticCalendarField",
        default: false,
        description: "a static `Calendar` field, or one set from `Calendar.getInstance()`",
        why: "Every thread shares a static field, and a `Calendar` used by two threads at once gives wrong dates without an error. One that nothing changes, or only a single thread uses, is fine, which the file can't show, so the rule is off by default.",
        bad: "class Report {\n    static final Calendar CALENDAR = Calendar.getInstance()\n}",
        good: "class Report {\n    static final ZoneId ZONE = ZoneId.of('UTC')\n}",
        fixable: false,
    },
    Rule {
        name: "StaticConnection",
        default: false,
        description: "a static `java.sql.Connection` field",
        why: "Every thread shares a static field, so one thread's commit, rollback or close lands in the middle of another's transaction. Take a connection from a pool for each piece of work. One that only a single thread uses is fine, which the file can't show, so the rule is off by default.",
        bad: "class Dao {\n    static Connection connection\n}",
        good: "class Dao {\n    private final DataSource dataSource\n}",
        fixable: false,
    },
    Rule {
        name: "StaticDateFormatField",
        default: true,
        description: "a static field set from `DateFormat.getDateInstance()` and the like, or a `DateFormat` one set from `new SimpleDateFormat(...)`, outside test files, and not where the file takes a lock around it or has a `main` method",
        why: "Every thread shares a static field, and a `DateFormat` used by two threads at once gives wrong dates or fails at random. `DateTimeFormatter` is safe to share.",
        bad: "class Report {\n    static final DateFormat FORMAT = DateFormat.getDateInstance()\n}",
        good: "class Report {\n    static final DateTimeFormatter FORMAT = DateTimeFormatter.ISO_DATE\n}",
        fixable: false,
    },
    Rule {
        name: "StaticMatcherField",
        default: false,
        description: "a static `Matcher` field",
        why: "A `Matcher` keeps the position of its last match, so threads that share one read each other's results. Share the `Pattern` and make a matcher for each use. One that only a single thread uses is fine, which the file can't show, so the rule is off by default.",
        bad: "class Parser {\n    static Matcher matcher = (~/\\d+/).matcher('')\n}",
        good: "class Parser {\n    static final Pattern NUMBER = ~/\\d+/\n}",
        fixable: false,
    },
    Rule {
        name: "StaticSimpleDateFormatField",
        default: true,
        description: "a static `SimpleDateFormat` field, or one set from `new SimpleDateFormat(...)` (StaticDateFormatField reports one declared as `DateFormat`), outside test files, and not where the file takes a lock around it or has a `main` method",
        why: "Every thread shares a static field, and a `SimpleDateFormat` used by two threads at once gives wrong dates or fails at random. `DateTimeFormatter` is safe to share.",
        bad: "class Report {\n    static final FORMAT = new SimpleDateFormat('yyyy-MM-dd')\n}",
        good: "class Report {\n    static final DateTimeFormatter FORMAT = DateTimeFormatter.ofPattern('yyyy-MM-dd')\n}",
        fixable: false,
    },
    Rule {
        name: "SynchronizedMethod",
        default: false,
        description: "a `synchronized` method",
        why: "It locks the object itself, which any other code can lock too. A private lock (`@Synchronized`) keeps others out. A matter of style, so the rule is off by default.",
        bad: "class Counter {\n    synchronized void add() { n++ }\n}",
        good: "class Counter {\n    @Synchronized\n    void add() { n++ }\n}",
        fixable: false,
    },
    Rule {
        name: "SynchronizedOnBoxedPrimitive",
        default: true,
        description: "`synchronized` on a field of a boxed type (`Integer`, `Boolean`, ...)",
        why: "The JVM keeps one object for each small number, `true` and `false`, so code that has nothing to do with this can hold the same lock. Assigning the field also changes the lock.",
        bad: "class Stats {\n    private final Integer lock = 0\n    void add() {\n        synchronized (lock) { n++ }\n    }\n}",
        good: "class Stats {\n    private final Object lock = new Object()\n    void add() {\n        synchronized (lock) { n++ }\n    }\n}",
        fixable: false,
    },
    Rule {
        name: "SynchronizedOnGetClass",
        default: false,
        description: "`synchronized (getClass())`",
        why: "In a subclass `getClass()` is another class, so the subclass and its parent take different locks around the same static state. Name the class instead. A lock for each subclass can also be what is meant, so the rule is off by default.",
        bad: "class Registry {\n    void add(x) {\n        synchronized (getClass()) { all << x }\n    }\n}",
        good: "class Registry {\n    void add(x) {\n        synchronized (Registry) { all << x }\n    }\n}",
        fixable: false,
    },
    Rule {
        name: "SynchronizedOnReentrantLock",
        default: true,
        description: "`synchronized` on a `ReentrantLock` field that the file also calls `lock()` or the like on",
        why: "It takes the object's own monitor, not the lock: a thread that called `lock()` doesn't keep this one out.",
        bad: "class Stats {\n    private final ReentrantLock lock = new ReentrantLock()\n    void add() {\n        synchronized (lock) { n++ }\n    }\n    void reset() {\n        lock.lock()\n        try { n = 0 } finally { lock.unlock() }\n    }\n}",
        good: "class Stats {\n    private final ReentrantLock lock = new ReentrantLock()\n    void add() {\n        lock.lock()\n        try { n++ } finally { lock.unlock() }\n    }\n}",
        fixable: false,
    },
    Rule {
        name: "SynchronizedOnString",
        default: true,
        description: "`synchronized` on a field set to a string literal",
        why: "The JVM keeps one object for each string constant, so code that has nothing to do with this can hold the same lock.",
        bad: "class Stats {\n    private final String lock = 'lock'\n    void add() {\n        synchronized (lock) { n++ }\n    }\n}",
        good: "class Stats {\n    private final Object lock = new Object()\n    void add() {\n        synchronized (lock) { n++ }\n    }\n}",
        fixable: false,
    },
    Rule {
        name: "SynchronizedOnThis",
        default: false,
        description: "`synchronized (this)`",
        why: "Any other code can lock the object too. A private lock keeps others out. A matter of style, so the rule is off by default.",
        bad: "class Counter {\n    void add() {\n        synchronized (this) { n++ }\n    }\n}",
        good: "class Counter {\n    private final Object lock = new Object()\n    void add() {\n        synchronized (lock) { n++ }\n    }\n}",
        fixable: false,
    },
    Rule {
        name: "SynchronizedReadObjectMethod",
        default: false,
        description: "a private `readObject(ObjectInputStream)` of a Serializable class that is `synchronized`, or whose whole body is",
        why: "While an object is being read only the reading thread can reach it, so the lock does nothing. It does no harm either, so the rule is off by default.",
        bad: "class Point implements Serializable {\n    private synchronized void readObject(ObjectInputStream s) { s.defaultReadObject() }\n}",
        good: "class Point implements Serializable {\n    private void readObject(ObjectInputStream s) { s.defaultReadObject() }\n}",
        fixable: false,
    },
    Rule {
        name: "ThisReferenceEscapesConstructor",
        default: false,
        description: "a constructor that passes `this` to a call",
        why: "The code that receives the object can use it, or hand it to another thread, before the constructor has set every field. Often harmless when the callee only stores it, so the rule is off by default.",
        bad: "class View {\n    View(Bus bus) {\n        bus.register(this)\n        title = 'x'\n    }\n}",
        good: "class View {\n    View() {\n        title = 'x'\n    }\n    void attach(Bus bus) {\n        bus.register(this)\n    }\n}",
        fixable: false,
    },
    Rule {
        name: "ThreadGroup",
        default: false,
        description: "`new ThreadGroup(...)`, or a call to `getThreadGroup()`",
        why: "Most of what the class offers is unsafe or no longer does anything. An `ExecutorService` manages a set of threads and shuts them down. A thread factory may have to name a group, so the rule is off by default.",
        bad: "def group = new ThreadGroup('workers')",
        good: "def pool = Executors.newFixedThreadPool(4)",
        fixable: false,
    },
    Rule {
        name: "ThreadLocalNotStaticFinal",
        default: false,
        description: "a `ThreadLocal` field that isn't both `static` and `final`",
        why: "One per object leaves a value behind in every thread for each object made, and replacing the field loses the values the threads hold. An object that lives as long as the program can have its own, so the rule is off by default.",
        bad: "class Context {\n    private ThreadLocal<String> user = new ThreadLocal<>()\n}",
        good: "class Context {\n    private static final ThreadLocal<String> USER = new ThreadLocal<>()\n}",
        fixable: false,
    },
    Rule {
        name: "ThreadYield",
        default: false,
        description: "`Thread.yield()`",
        why: "It is a hint the JVM may ignore, so code that needs it to work has a race that shows on another machine. Tests use it only to make a race likelier, so the rule is off by default.",
        bad: "while (!ready) {\n    Thread.yield()\n}",
        good: "latch.await()",
        fixable: false,
    },
    Rule {
        name: "UseOfNotifyMethod",
        default: false,
        description: "`notify()`",
        why: "It wakes one waiting thread, which may be one that waits for something else, and then the right one never wakes. With a single waiting thread it is fine, so the rule is off by default.",
        bad: "synchronized (lock) {\n    ready = true\n    lock.notify()\n}",
        good: "synchronized (lock) {\n    ready = true\n    lock.notifyAll()\n}",
        fixable: false,
    },
    Rule {
        name: "VolatileArrayField",
        default: false,
        description: "a `volatile` array field",
        why: "`volatile` covers the field, not the elements: another thread may never see `a[0] = 1`. Use an `AtomicIntegerArray` or the like. Right for an array that is only ever replaced whole, so the rule is off by default.",
        bad: "class Buffer {\n    private volatile int[] counts = new int[8]\n}",
        good: "class Buffer {\n    private final AtomicIntegerArray counts = new AtomicIntegerArray(8)\n}",
        fixable: false,
    },
    Rule {
        name: "WaitOutsideOfWhileLoop",
        default: true,
        description: "`if (...) wait()` in a `synchronized` block or method: not in a loop, nor in a closure or a method the file calls, which may be called from one",
        why: "A thread can wake without a `notify`, or after another thread has already taken what it waited for, so the condition has to be checked again.",
        bad: "synchronized (lock) {\n    if (!ready) {\n        lock.wait()\n    }\n}",
        good: "synchronized (lock) {\n    while (!ready) {\n        lock.wait()\n    }\n}",
        fixable: false,
    },
];

/// A loop's body when it is one statement, in a block or not.
fn only_statement(b: Node) -> Option<Node> {
    if b.kind() != "block" {
        return Some(b);
    }
    match block_statements(b)[..] {
        [s] => Some(s),
        _ => None,
    }
}

/// The expression of a statement that is only one.
fn expression(s: Node) -> Node {
    if s.kind() == "expression_statement" {
        s.named_child(0).unwrap_or(s)
    } else {
        s
    }
}

/// BusyWait: a loop whose body is one `sleep` of one or two arguments. CodeNarc wants the
/// body in braces; groovyfmt doesn't.
pub(super) fn busy_wait(cx: &Cx, n: Node, v: &mut Vec<Violation>) {
    let Some(s) = n
        .child_by_field_name("body")
        .and_then(only_statement)
        .map(expression)
    else {
        return;
    };
    if called(cx.src, s).is_some_and(|(_, name)| name == "sleep")
        && (1..=2).contains(&arguments(s).len())
    {
        v.push(at(
            s,
            "BusyWait",
            "This loop only sleeps and looks again; wait on a latch, a queue or a future instead"
                .into(),
        ));
    }
}

/// The variable an `if` tests for null: `x == null`, `null == x` or `!x`.
fn null_checked<'t>(src: &'t str, n: Node<'t>) -> Option<&'t str> {
    let c = unparen(n.child_by_field_name("condition")?);
    let side = |f| c.child_by_field_name(f).map(unparen);
    let var = match c.kind() {
        "binary_expression" if side("operator")?.kind() == "==" => {
            match (side("left")?, side("right")?) {
                (x, null) | (null, x) if null.kind() == "null_literal" => x,
                _ => return None,
            }
        }
        "unary_expression" if side("operator")?.kind() == "!" => side("operand")?,
        _ => return None,
    };
    (var.kind() == "identifier").then(|| text(var, src))
}

/// The boxed types.
const BOXED: &[&str] = &[
    "Byte",
    "Short",
    "Integer",
    "Long",
    "Float",
    "Double",
    "Character",
    "Boolean",
];

/// Whether no thread can see a value of type `t` half made: a primitive, a boxed one, or a
/// String, whose own fields are final (JLS 17.5).
fn is_safe_to_publish(cx: &Cx, t: &str) -> bool {
    matches!(
        t,
        "byte" | "short" | "int" | "long" | "float" | "double" | "char" | "boolean"
    ) || cx.is_jdk(t, "java.lang", "String")
        || BOXED.iter().any(|b| cx.is_jdk(t, "java.lang", b))
}

/// DoubleCheckedLocking, on a field the file declares. CodeNarc reports it on a `volatile`
/// field and on a local variable too, where the pattern is correct; groovyfmt doesn't.
pub(super) fn double_checked(cx: &Cx, n: Node, v: &mut Vec<Violation>) {
    let Some(inner) = n
        .child_by_field_name("consequence")
        .filter(|b| b.kind() == "block")
        .and_then(only_statement)
        .filter(|s| s.kind() == "synchronized_statement")
        .and_then(|s| s.child_by_field_name("body"))
        .and_then(only_statement)
        .filter(|s| s.kind() == "if_statement")
    else {
        return;
    };
    let (Some(x), Some(y)) = (null_checked(cx.src, n), null_checked(cx.src, inner)) else {
        return;
    };
    let assigned = inner
        .child_by_field_name("consequence")
        .and_then(only_statement)
        .map(expression)
        .filter(|a| {
            a.kind() == "assignment_expression"
                && a.child_by_field_name("left")
                    .is_some_and(|l| text(l, cx.src) == x)
        });
    let shared = || {
        cx.field(x).is_some_and(|f| {
            let t = f.of_type.map(|t| type_name(cx.src, t));
            !f.is_volatile && !t.is_some_and(|t| is_safe_to_publish(cx, &t))
        })
    };
    if let Some(a) = assigned.filter(|_| x == y && shared()) {
        v.push(at(
            a,
            "DoubleCheckedLocking",
            format!("Another thread can see {x} set before its object is fully built; make {x} volatile, or use @Lazy volatile", x = quoted(x)),
        ));
    }
}

/// The rules on what a method call calls.
pub(super) fn call(cx: &Cx, n: Node, object: Option<Node>, name: &str, v: &mut Vec<Violation>) {
    match name {
        "yield"
            if object.is_some_and(|o| matches!(text(o, cx.src), "Thread" | "java.lang.Thread"))
                && arguments(n).is_empty() =>
        {
            v.push(at(
                n,
                "ThreadYield",
                "Thread.yield() is a hint the JVM may ignore; wait on a latch, a queue or a future instead".into(),
            ));
        }
        "notify" if arguments(n).is_empty() => v.push(at(
            n,
            "UseOfNotifyMethod",
            "notify() may wake a thread that waits for something else; use notifyAll()".into(),
        )),
        "getThreadGroup" if arguments(n).is_empty() => thread_group(n, v),
        "wait" if cx.is_marked(n) && !cx.looped() && !checked_again(cx) => {
            v.push(at(
                n,
                "WaitOutsideOfWhileLoop",
                "wait() can return before the condition holds; call it in a while loop that checks the condition".into(),
            ));
        }
        _ => {}
    }
    escapes(cx, n, v);
}

/// Marks the `wait()` calls that are statements of an `if`, for when the walk comes to them.
pub(super) fn waits(cx: &Cx, n: Node) {
    let Some(body) = n.child_by_field_name("consequence") else {
        return;
    };
    let mark = |s: Node| {
        if text(s, cx.src).trim_end_matches(';').ends_with("wait()") {
            cx.mark(expression(s));
        }
    };
    if body.kind() == "block" {
        block_statements(body).into_iter().for_each(mark);
    } else {
        mark(body);
    }
}

/// Whether what calls the code around a `wait()` may check the condition again: a closure's
/// caller isn't known, nor that of a method the file calls. Also where nothing shows that the
/// thread holds the lock, as `Object.wait()` needs.
fn checked_again(cx: &Cx) -> bool {
    let Some(f) = cx.frame() else {
        return !cx.locked();
    };
    if matches!(f.kind(), "closure" | "lambda_expression") {
        return true;
    }
    let head = cx.head(f);
    let locked =
        cx.locked() || head.has("synchronized") || head.annotations.contains("Synchronized");
    !locked || cx.is_called(name_of(cx.src, f))
}

fn thread_group(n: Node, v: &mut Vec<Violation>) {
    v.push(at(
        n,
        "ThreadGroup",
        "ThreadGroup is mostly unsafe or without effect; use an ExecutorService".into(),
    ));
}

/// The rules on what a `new` creates.
pub(super) fn new(cx: &Cx, n: Node, v: &mut Vec<Violation>) {
    if n.child_by_field_name("type").is_some_and(|t| {
        t.kind() != "generic_type" && cx.is_jdk(text(t, cx.src), "java.lang", "ThreadGroup")
    }) {
        thread_group(n, v);
    }
    escapes(cx, n, v);
}

/// ThisReferenceEscapesConstructor: `f(this)` or `f(a: this)` in a constructor, closures in
/// it included, as in CodeNarc.
fn escapes(cx: &Cx, n: Node, v: &mut Vec<Violation>) {
    if !cx.in_constructor() {
        return;
    }
    let this = |x: &Node| {
        let x = if x.kind() == "named_argument" {
            x.child_by_field_name("value")
        } else {
            Some(*x)
        };
        x.is_some_and(|x| x.kind() == "identifier" && text(x, cx.src) == "this")
    };
    if arguments(n).iter().any(this) {
        v.push(at(
            n,
            "ThisReferenceEscapesConstructor",
            "This hands out the object before its constructor has finished".into(),
        ));
    }
}

/// Whether the file shows that threads may not share a static field, or take turns: in a test
/// or a program, or where the file takes a lock or makes a copy for it.
fn for_one_thread(cx: &Cx, field: Node) -> bool {
    cx.in_test_file()
        || cx.has_method("main")
        || ["lock", "withLock"].iter().any(|m| cx.is_called(m))
        || super::unused::declarators(cx.src, field)
            .iter()
            .any(|(name, _)| cx.is_guarded(name))
}

/// The rules on a field's type.
pub(super) fn field(cx: &Cx, n: Node, v: &mut Vec<Violation>) {
    if !is_static(n) && !cx.on.any(OBJECT_FIELDS) {
        return;
    }
    let t = n.child_by_field_name("type");
    if t.is_some_and(|t| t.kind() == "array_type") && has_modifier(n, "volatile") {
        v.push(at(
            n,
            "VolatileArrayField",
            "volatile covers the array field, not its elements; use an atomic array".into(),
        ));
    }
    let t = t.map(|t| type_name(cx.src, t));
    let is = |package, name| t.as_deref().is_some_and(|t| cx.is_jdk(t, package, name));
    let statik = is_static(n);
    if is("java.lang", "ThreadLocal") && !(statik && has_modifier(n, "final")) {
        v.push(at(
            n,
            "ThreadLocalNotStaticFinal",
            "A ThreadLocal field should be static and final; one per object leaks a value in every thread".into(),
        ));
    }
    if !statik {
        return;
    }
    if is("java.sql", "Connection") {
        v.push(at(
            n,
            "StaticConnection",
            "Threads that share a static Connection run in each other's transactions; take one from a pool for each use".into(),
        ));
    }
    if is("java.util.regex", "Matcher") {
        v.push(at(
            n,
            "StaticMatcherField",
            "Threads that share a static Matcher read each other's results; share the Pattern instead".into(),
        ));
    }
    let mut c = n.walk();
    let values: Vec<Node> = n
        .named_children(&mut c)
        .filter_map(|d| d.child_by_field_name("value"))
        .collect();
    let from = |package: &str, class: &str, methods: &[&str]| {
        values.iter().any(|x| {
            called(cx.src, *x).is_some_and(|(o, m)| {
                methods.contains(&m)
                    && o.is_some_and(|o| cx.is_jdk(text(o, cx.src), package, class))
            })
        })
    };
    let made = |package: &str, class: &str| {
        values.iter().any(|x| {
            x.kind() == "object_creation_expression"
                && x.child_by_field_name("body").is_none()
                && x.child_by_field_name("type")
                    .is_some_and(|t| cx.is_jdk(&type_name(cx.src, t), package, class))
        })
    };
    for (rule, name, hit) in [
        (
            "StaticCalendarField",
            "Calendar",
            is("java.util", "Calendar") || from("java.util", "Calendar", &["getInstance"]),
        ),
        (
            "StaticDateFormatField",
            "DateFormat",
            // another subclass may be safe to share
            (is("java.text", "DateFormat") && made("java.text", "SimpleDateFormat"))
                || from(
                    "java.text",
                    "DateFormat",
                    &["getDateInstance", "getDateTimeInstance", "getTimeInstance"],
                ),
        ),
        (
            "StaticSimpleDateFormatField",
            "SimpleDateFormat",
            is("java.text", "SimpleDateFormat")
                || (made("java.text", "SimpleDateFormat") && !is("java.text", "DateFormat")),
        ),
    ] {
        if hit && (name == "Calendar" || !for_one_thread(cx, n)) {
            v.push(at(
                n,
                rule,
                format!("{name} isn't safe for threads to share, and a static field is shared; use java.time, or make one for each use", name = quoted(name)),
            ));
        }
    }
}

/// SynchronizedMethod and SynchronizedReadObjectMethod.
pub(super) fn method(cx: &Cx, n: Node, v: &mut Vec<Violation>) {
    let name = name_of(cx.src, n);
    let locked = has_modifier(n, "synchronized");
    if locked {
        v.push(at(
            n.child_by_field_name("name").unwrap_or(n),
            "SynchronizedMethod",
            format!(
                "{name} locks the object itself, which other code can lock too; use a private lock",
                name = quoted(name)
            ),
        ));
    }
    if name != "readObject" || !has_modifier(n, "private") {
        return;
    }
    let reads = matches!(params(n)[..], [p] if p
        .child_by_field_name("type")
        .is_some_and(|t| cx.is_jdk(&type_name(cx.src, t), "java.io", "ObjectInputStream")));
    let serializable = cx.class().is_some_and(|c| cx.is_serializable(c));
    let block = n
        .child_by_field_name("body")
        .and_then(only_statement)
        .is_some_and(|s| s.kind() == "synchronized_statement");
    if reads && serializable && (locked || block) {
        v.push(at(
            n.child_by_field_name("name").unwrap_or(n),
            "SynchronizedReadObjectMethod",
            "Only the reading thread can reach the object while readObject runs, so the lock does nothing".into(),
        ));
    }
}

/// The type of the object that a lock field holds: as declared, or else that of the literal a
/// final field is set from. `None` for one set from a `new` (`new String('lock')`), which is
/// an object of its own, and for a `String` not set from a literal, which may be one.
fn lock_type(cx: &Cx, f: Field) -> Option<String> {
    let literal = f.value.and_then(|x| match x.kind() {
        "string_literal" if !super::has_interpolation(x) => Some("String"),
        "boolean_literal" => Some("Boolean"),
        "number_literal" => Some("Integer"),
        _ => None,
    });
    let declared = f
        .of_type
        .map(|t| type_name(cx.src, t))
        .filter(|t| t != "def");
    let Some(t) = declared else {
        return literal.filter(|_| f.is_final).map(String::from);
    };
    let own = if cx.is_jdk(&t, "java.lang", "String") {
        literal.is_none()
    } else {
        f.value
            .is_some_and(|x| x.kind() == "object_creation_expression")
            && !cx.is_jdk(&t, LOCKS, "ReentrantLock")
    };
    (!own).then_some(t)
}

const LOCKS: &str = "java.util.concurrent.locks";

/// The rules on what a `synchronized` block locks, and on where it is.
pub(super) fn synchronized(cx: &Cx, n: Node, v: &mut Vec<Violation>) {
    if cx.locked() {
        v.push(at(
            n,
            "NestedSynchronization",
            "Two locks taken in different orders by two threads block both for ever; use one lock"
                .into(),
        ));
    }
    let Some(lock) = n.child_by_field_name("lock").map(unparen) else {
        return;
    };
    if called(cx.src, lock).is_some_and(|(_, name)| name == "getClass")
        && arguments(lock).is_empty()
    {
        v.push(at(
            n,
            "SynchronizedOnGetClass",
            "getClass() is another class, and so another lock, in a subclass; name the class"
                .into(),
        ));
    }
    if lock.kind() != "identifier" {
        return;
    }
    let name = text(lock, cx.src);
    if name == "this" {
        v.push(at(
            n,
            "SynchronizedOnThis",
            "Other code can lock this object too; use a private lock".into(),
        ));
        return;
    }
    let Some(t) = cx.field(name).and_then(|f| lock_type(cx, f)) else {
        return;
    };
    if cx.is_jdk(&t, LOCKS, "ReentrantLock") {
        // only a monitor, if nothing takes it as a lock
        if !cx.taken_as_lock(name) {
            return;
        }
        v.push(at(
            n,
            "SynchronizedOnReentrantLock",
            format!(
                "synchronized doesn't take the lock {name}; call {name}.lock() and unlock()",
                name = quoted(name)
            ),
        ));
    } else if cx.is_jdk(&t, "java.lang", "String") {
        v.push(at(
            n,
            "SynchronizedOnString",
            format!("Equal string constants are one object, so other code can hold the lock {name}; lock an Object", name = quoted(name)),
        ));
    } else if BOXED.iter().any(|b| cx.is_jdk(&t, "java.lang", b)) {
        v.push(at(
            n,
            "SynchronizedOnBoxedPrimitive",
            format!("Equal {t} values can be one object, so other code can hold the lock {name}; lock an Object", name = quoted(name)),
        ));
    }
}

/// Whether a method is a getter or setter with a lock of its own; only a class with one has
/// something for `properties` to report.
pub(super) fn guarded_property(cx: &Cx, name: &str, m: Node) -> bool {
    ["get", "is", "set"].iter().any(|p| {
        name.strip_prefix(p)
            .is_some_and(|p| p.starts_with(char::is_uppercase))
    }) && (has_modifier(m, "synchronized")
        || annotations(cx.src, m)
            .iter()
            .any(|a| matches!(*a, "Synchronized" | "WithReadLock" | "WithWriteLock")))
}

/// The field that a method does nothing but read, or set.
fn accessed<'t>(src: &'t str, m: Node<'t>) -> Option<&'t str> {
    let s = m.child_by_field_name("body").and_then(only_statement)?;
    let e = if s.kind() == "return_statement" {
        s.named_child(0)?
    } else {
        expression(s)
    };
    let e = if e.kind() == "assignment_expression" {
        e.child_by_field_name("left")?
    } else {
        e
    };
    let name = text(e, src);
    match e.kind() {
        "identifier" => Some(name),
        "field_access" => name.strip_prefix("this.").filter(|n| !n.contains('.')),
        _ => None,
    }
}

/// Whether `word` is in `text` on its own.
fn mentions(text: &str, word: &str) -> bool {
    text.split(|c: char| !c.is_alphanumeric() && c != '_' && c != '$')
        .any(|w| w == word)
}

/// InconsistentPropertyLocking and InconsistentPropertySynchronization, where one method
/// reads or sets a field without the lock that the other takes for it. Unlike CodeNarc, not
/// where the first does something else, which may take a lock too, nor on a `volatile` field.
pub(super) fn properties(cx: &Cx, n: Node, v: &mut Vec<Violation>) {
    /// How a getter or setter guards its access.
    struct Access<'t> {
        method: Node<'t>,
        name: &'t str,
        synchronized: bool,
        locked: bool,
    }
    let all = members(n);
    let mut getters: HashMap<&str, Vec<Access>> = HashMap::new();
    let mut setters: HashMap<&str, Vec<Access>> = HashMap::new();
    let mut guarded = false;
    for m in all
        .iter()
        .copied()
        .filter(|m| matches!(m.kind(), "method_declaration" | "constructor_declaration"))
    {
        let name = name_of(cx.src, m);
        let count = params(m).len();
        let (property, side) = match (
            name.strip_prefix("get").or(name.strip_prefix("is")),
            name.strip_prefix("set"),
        ) {
            (Some(p), _) if count == 0 => (p, &mut getters),
            (_, Some(p)) if count == 1 => (p, &mut setters),
            _ => continue,
        };
        if !property.starts_with(char::is_uppercase) {
            continue;
        }
        let marks = annotations(cx.src, m);
        let access = Access {
            method: m,
            name,
            synchronized: has_modifier(m, "synchronized") || marks.contains(&"Synchronized"),
            locked: marks.contains(&"WithReadLock") || marks.contains(&"WithWriteLock"),
        };
        guarded |= access.synchronized || access.locked;
        side.entry(property).or_default().push(access);
    }
    if !guarded {
        return;
    }
    // the fields that threads can see change late, and which of them are properties
    let mut fields: HashMap<&str, bool> = HashMap::new();
    let marks = annotations(cx.src, n);
    let no_setters = marks.contains(&"Immutable") || marks.contains(&"PackageScope");
    for m in all.iter().filter(|m| {
        m.kind() == "field_declaration"
            && !has_modifier(**m, "volatile")
            && !has_modifier(**m, "final")
    }) {
        let property = !no_setters
            && !["private", "protected", "public"]
                .iter()
                .any(|x| has_modifier(*m, x))
            && !annotations(cx.src, *m).contains(&"PackageScope");
        let names = super::unused::declarators(cx.src, *m);
        fields.extend(names.into_iter().map(|(name, _)| (name, property)));
    }
    fn id<'t>(method: Node<'t>) -> Node<'t> {
        method.child_by_field_name("name").unwrap_or(method)
    }
    for (property, gs) in &getters {
        let Some(ss) = setters.get(property) else {
            continue;
        };
        for (rule, how, is) in [
            (
                "InconsistentPropertyLocking",
                "locked",
                (|a| a.locked) as fn(&Access) -> bool,
            ),
            ("InconsistentPropertySynchronization", "synchronized", |a| {
                a.synchronized
            }),
        ] {
            // an overload may only pass its argument on to the one with the lock
            let (with, others) = match (gs.iter().find(|a| is(a)), ss.iter().find(|a| is(a))) {
                (Some(g), None) => (g, ss),
                (None, Some(s)) => (s, gs),
                _ => continue,
            };
            let open = others.iter().find(|a| {
                accessed(cx.src, a.method).is_some_and(|f| {
                    fields.contains_key(f) && mentions(text(with.method, cx.src), f)
                })
            });
            if let Some(without) = open {
                v.push(at(
                    id(without.method),
                    rule,
                    format!(
                        "{} isn't {how} but {} is, so the lock protects neither",
                        quoted(without.name),
                        quoted(with.name)
                    ),
                ));
            }
        }
    }
    // the half Groovy generates for a property is never synchronized
    for (name, _) in fields.iter().filter(|(_, property)| **property) {
        let mut c = name.chars();
        let Some(first) = c.next() else { continue };
        let property: String = first.to_uppercase().chain(c).collect();
        let (own, other) = match (getters.get(&*property), setters.get(&*property)) {
            (Some(own), None) => (own, "set"),
            (None, Some(own)) => (own, "get"),
            _ => continue,
        };
        let Some(alone) = own.iter().find(|a| a.synchronized) else {
            continue;
        };
        if mentions(text(alone.method, cx.src), name) {
            v.push(at(
                id(alone.method),
                "InconsistentPropertySynchronization",
                format!("{} is synchronized but the {other}{property} Groovy generates isn't, so the lock protects neither", quoted(alone.name), property = quoted(&property)),
            ));
        }
    }
}

/// The variables that the code around a place declares.
#[derive(Default)]
struct Names<'t> {
    /// For each open scope where it ends, what it declares, and the outermost scope its code
    /// sees: a method doesn't see the variables of the script around it.
    open: Vec<(usize, Vec<&'t str>, usize)>,
    /// The open scopes that declare each name, innermost last.
    of: HashMap<&'t str, Vec<usize>>,
}

impl<'t> Names<'t> {
    fn close(&mut self) {
        let (_, names, _) = self.open.pop().unwrap_or_default();
        for name in names {
            self.of.get_mut(name).and_then(Vec::pop);
        }
    }

    fn declare(&mut self, name: &'t str) {
        let scope = self.open.len().saturating_sub(1);
        if let Some((_, names, _)) = self.open.last_mut() {
            names.push(name);
            self.of.entry(name).or_default().push(scope);
        }
    }

    fn has(&self, name: &str) -> bool {
        let seen = self.open.last().map_or(0, |s| s.2);
        self.of
            .get(name)
            .and_then(|scopes| scopes.last())
            .is_some_and(|scope| *scope >= seen)
    }
}

/// Whether Groovy takes a word before a name for a type, not for a method.
fn is_type_name(t: &str) -> bool {
    let last = t.rsplit('.').next().unwrap_or(t);
    last.starts_with(char::is_uppercase)
        || matches!(
            t,
            "boolean" | "byte" | "char" | "double" | "float" | "int" | "long" | "short"
        )
}

/// NoScriptBindings, over the whole file: a name is known from its declaration to the end of
/// the block around that.
pub(super) fn bindings<'t>(cx: &Cx<'t, '_>, v: &mut Vec<Violation>) {
    // a Gradle script sets properties of the project
    if cx.is_gradle() {
        return;
    }
    let src = cx.src;
    let root = cx.root();
    // the script's fields, which its methods see too
    let mut c = root.walk();
    let fields: HashSet<&str> = root
        .named_children(&mut c)
        .filter(|d| d.kind() == "local_variable_declaration")
        .filter(|d| annotations(src, *d).contains(&"Field"))
        .flat_map(|d| {
            let mut c = d.walk();
            let mut names: Vec<_> = d.children_by_field_name("name", &mut c).collect();
            names.extend(
                super::unused::declarators(src, d)
                    .into_iter()
                    .map(|(_, n)| n),
            );
            names
        })
        .map(|name| text(name, src))
        .collect();
    let mut names = Names::default();
    names.open.push((usize::MAX, Vec::new(), 0));
    // where the pipeline around the node ends
    let mut pipeline = 0;
    crate::preorder(root, |n| {
        while names
            .open
            .last()
            .is_some_and(|(end, ..)| *end <= n.start_byte())
        {
            names.close();
        }
        let kind = n.kind();
        if is_type(kind) || matches!(kind, "class_body" | "annotation") {
            return false;
        }
        match kind {
            "pipeline_statement" => pipeline = n.end_byte(),
            // `environment { A = 'b' }` sets environment variables
            "command_chain" | "method_invocation"
                if n.start_byte() < pipeline
                    && called(src, n).is_some_and(|c| c.0.is_none() && c.1 == "environment") =>
            {
                return false;
            }
            "assignment_expression" if operator(n) == "=" => {
                let left = n.child_by_field_name("left");
                if let Some(left) = left.filter(|l| l.kind() == "identifier") {
                    let name = text(left, src);
                    if !names.has(name) && !fields.contains(name) {
                        v.push(at(
                            left,
                            BINDINGS,
                            format!(
                                "{} isn't declared, so it is a variable of the whole script; declare it with `def` or a type",
                                quoted(name)
                            ),
                        ));
                    }
                }
            }
            _ => {}
        }
        let method = is_function(kind);
        if method
            || matches!(
                kind,
                "block"
                    | "closure"
                    | "lambda_expression"
                    | "gstring_brace_interpolation"
                    | "for_statement"
                    | "for_in_statement"
                    | "try_statement"
                    | "catch_clause"
                    | "switch_case"
                    | "switch_default"
            )
        {
            let seen = match names.open.last() {
                Some((_, _, seen)) if !method => *seen,
                _ => names.open.len(),
            };
            names.open.push((n.end_byte(), Vec::new(), seen));
        }
        match kind {
            "closure" => {
                let parameters = n
                    .named_child(0)
                    .filter(|p| p.kind() == "closure_parameters" && p.named_child_count() > 0);
                if parameters.is_none() {
                    names.declare("it");
                }
            }
            "lambda_expression" => {
                for p in lambda_parameters(n) {
                    names.declare(parameter_name(src, p));
                }
            }
            "for_in_statement" => {
                for field in ["index", "variable"] {
                    if let Some(name) = n.child_by_field_name(field) {
                        names.declare(text(name, src));
                    }
                }
            }
            // the grammar reads `int a, b = 1` in a block as a call of `int`
            "command_chain" => {
                let of = n
                    .child_by_field_name("receiver")
                    .map_or("", |r| text(r, src));
                if is_type_name(of) {
                    for a in arguments(n) {
                        let name = a.child_by_field_name("left").unwrap_or(a);
                        if name.kind() == "identifier" {
                            names.declare(text(name, src));
                        }
                    }
                }
            }
            "variable_declarator"
            | "local_variable_declaration"
            | "resource"
            | "catch_formal_parameter"
            | "formal_parameter"
            | "closure_parameter" => {
                // `int a = 1, b = 2` has both names itself
                for name in n.children_by_field_name("name", &mut n.walk()) {
                    names.declare(text(name, src));
                }
            }
            _ => {}
        }
        true
    });
}

#[cfg(test)]
mod tests {
    use crate::lint::themes::tests::{lines, lines_in};

    #[test]
    fn variables_a_script_does_not_declare() {
        let at = |src: &str| lines(src, "NoScriptBindings");
        assert_eq!(at("a = 1\n"), [1]);
        assert_eq!(at("def f() {\n  a = 1\n}\n"), [2]);
        assert_eq!(at("f {\n  a = b = 1\n}\n"), [2, 2]);
        // up to the end of the block, and not before
        assert_eq!(
            at("a = 1\ndef a = 2\na = 3\nif (a) {\n  int b, c = 1\n  c = b = 2\n}\nb = 3\n"),
            [1, 8]
        );
        assert_eq!(
            at(
                "while (d) {\n  int a = 1, b = 2\n  def c = 3, e = 4\n  a = b = c = e = 5\n}\n@Field int f = 1, g = 2\ndef h() { g = 3 }\n"
            ),
            [0; 0]
        );
        // a method doesn't see the script's variables, but its fields
        assert_eq!(
            at(
                "def a = 1\n@Field int b\n@groovy.transform.Field\ndef c = 2\ndef f(d) {\n  a = 2\n  b = 3\n  c = 4\n  d = 5\n  { -> d = 6 }\n}\nd = 7\na = 8\n"
            ),
            [6, 12]
        );
        // the variables of loops, `try`, `catch`, closures and lambdas
        for src in [
            "for (a in b) {\n  a = 1\n}\n",
            "for (int a, c in b) {\n  a = c = 1\n}\n",
            "for (int a = 0; a < 3; a++) a = 1\n",
            "try (def a = b()) {\n  a = 1\n}\n",
            "try { } catch (A | B a) {\n  a = 1\n}\n",
            "def (a, b) = [1, 2]\na = b = 1\n",
            "f { a, int b = 1 -> a = b = 1 }\n",
            "f { it = 1 }\nf { -> it = 1 }\n",
            "f((a, b) -> a = b)\nf(a -> { a = 1 })\n",
            "def x = \"${a -> a = 1}\"\n",
        ] {
            assert_eq!(at(src), [0; 0], "{src}");
        }
        assert_eq!(at("for (a in b) { }\na = 1\n"), [2]);
        assert_eq!(at("f { a -> it = a }\n"), [1]);
        assert_eq!(
            at(
                "switch (a) {\n  case 1:\n    def b\n    b = 1\n    break\n  default:\n    b = 2\n}\n"
            ),
            [7]
        );
        // not variables, and code of classes
        for src in [
            "a.b = 1\na[1] = 2\nthis.c = 3\n",
            "a += 1\n",
            "(a, b) = [1, 2]\n",
            "class A {\n  int b\n  def f() { b = c = 1 }\n}\nA.f()\n",
            "def a = new A() {\n  def f() { b = 1 }\n}\n",
            "@A(b = 1) def c\n",
        ] {
            assert_eq!(at(src), [0; 0], "{src}");
        }
        let there =
            crate::lint::themes::tests::lines_in("build.gradle", "a = 1\n", "NoScriptBindings");
        assert_eq!(there, [0; 0]);
    }

    #[test]
    fn environment_variables_of_a_pipeline() {
        assert_eq!(
            lines(
                "pipeline {\n  environment { A = 'b' }\n  stages { stage('c') {\n    environment { D = 'e' }\n    steps { script { f = 1 } }\n  } }\n}\nenvironment { g = 1 }\n",
                "NoScriptBindings"
            ),
            [5, 8]
        );
    }

    #[test]
    fn script_variables_are_looked_up_in_linear_time() {
        let scales = |what: &str, make: &dyn Fn(usize) -> String| {
            let run = |n: usize| {
                std::hint::black_box(lines(&make(n), "NoScriptBindings"));
            };
            crate::scaling::assert_scales_up_to(what, run, 125, 2_000, 4, 8);
        };
        scales("names", &|n| {
            (0..n)
                .map(|i| format!("def a{i} = 1\na{i} = 2\nb{i} = 3\n"))
                .collect()
        });
        scales("one name", &|n| {
            "def a = 1\na = 2\nf { a -> a = 3 }\n".repeat(n)
        });
        scales("closures in closures", &|n| {
            let n = n / 4;
            format!("{}b = 1{}\n", "f { a = 1\n".repeat(n), " }".repeat(n))
        });
        scales("one declaration", &|n| {
            let names: Vec<String> = (0..n).map(|i| format!("a{i}")).collect();
            format!("@Field def {}\na1 = 2\n", names.join(", "))
        });
    }

    #[test]
    fn loops_that_only_sleep() {
        let src = "while (a) {\n  sleep(10)\n}\nwhile (a) Thread.sleep 10\nfor (int i = 0; i < 3; i++) {\n  Thread.sleep(10, 5) // why\n}\nfor (x in xs) { sleep(10) }\nwhile (a) { f(); sleep(10) }\nwhile (a) { sleep() }\n";
        assert_eq!(lines(src, "BusyWait"), vec![2, 4, 6]);
    }

    #[test]
    fn double_checked_locking() {
        let f = |field: &str, inner: &str| {
            let src = format!(
                "class A {{\n  {field}\n  def f() {{\n    if (x == null) {{\n      synchronized (this) {{\n        {inner}\n      }}\n    }}\n  }}\n}}\n"
            );
            lines(&src, "DoubleCheckedLocking")
        };
        let inner = "if (null == x) { x = g() }";
        assert_eq!(f("static x", inner), vec![6]);
        assert_eq!(f("static x", "if (!x) x = g()"), vec![6]);
        assert_eq!(f("Map x", inner), vec![6]);
        for (field, inner) in [
            // every thread sees these whole
            ("boolean x", "if (!x) x = g()"),
            ("private String x", inner),
            ("java.lang.Integer x", inner),
            // a field of a parent, or none at all
            ("def y", inner),
            ("static volatile x", inner),
            ("static x", "if (y == null) { x = g() }"),
            ("static x", "if (x == null) { y = g() }"),
            ("static x", "if (x == null) { x = g(); h() }"),
            ("static x", "x = g()"),
        ] {
            assert_eq!(f(field, inner), Vec::<usize>::new(), "{field} {inner}");
        }
    }

    #[test]
    fn double_checked_locking_on_something_else() {
        let found = |src: &str| lines(src, "DoubleCheckedLocking");
        let lock = "if (x == null) { synchronized (l) { if (x == null) { x = g() } } }";
        // a script's field
        assert_eq!(found(&format!("@Field Map x\ndef f() {{ {lock} }}\n")), [2]);
        assert_eq!(
            found(&format!("@Field volatile Map x\ndef f() {{ {lock} }}\n")),
            []
        );
        // variables of a method, a closure and a script
        for src in [
            format!("def x = c[k]\n{lock}\n"),
            format!("class A {{\n  def x\n  def f(x) {{ {lock} }}\n}}\n"),
            format!("class A {{\n  def x\n  def f() {{ def x = c[k]; {lock} }}\n}}\n"),
            format!("class A {{\n  def x\n  def f() {{ c.each {{ x -> {lock} }} }}\n}}\n"),
            format!("class A {{\n  def x\n  def f() {{ for (x in c) {{ {lock} }} }}\n}}\n"),
            format!("class A {{\n  def x\n  def f = {{ x -> {lock} }}\n}}\n"),
            format!("class A {{\n  def x\n  {{ def x = c[k]; {lock} }}\n}}\n"),
            // what a parent has, which hides a field of the class around
            format!("class A {{ volatile x }}\nclass B extends A {{\n  def f() {{ {lock} }}\n}}\n"),
            format!("class A {{\n  def x\n  class B extends C {{ def f() {{ {lock} }} }}\n}}\n"),
            format!("class A {{\n  def x\n  def r = new C() {{ def f() {{ {lock} }} }}\n}}\n"),
            // a script's field isn't a class's
            format!("@Field Map x\nclass A {{ def f() {{ {lock} }} }}\n"),
        ] {
            assert_eq!(found(&src), [], "{src}");
        }
    }

    #[test]
    fn inconsistent_guards() {
        let locking = "InconsistentPropertyLocking";
        let synchronizing = "InconsistentPropertySynchronization";
        let f = |rule: &str, members: &str| lines(&format!("class A {{\n{members}\n}}\n"), rule);
        for (members, at) in [
            (
                "private x\n@WithReadLock def getX() { x }\nvoid setX(a) { x = a }",
                vec![4],
            ),
            (
                "private x\n@WithWriteLock void setX(a) { x = a }\ndef isX() { return this.x }",
                vec![4],
            ),
            (
                "private x\n@WithReadLock def getX() { x }\n@WithWriteLock void setX(a) { x = a }",
                vec![],
            ),
        ] {
            assert_eq!(f(locking, members), at, "{members}");
        }
        for (members, at) in [
            (
                "private x\nsynchronized getX() { x }\nvoid setX(a) { this.x = a }",
                vec![4],
            ),
            (
                "private x\n@groovy.transform.Synchronized void setX(a) { x = a }\ndef getX() { x }",
                vec![4],
            ),
            // the other is Groovy's
            ("int x, y\nsynchronized int getY() { y }", vec![3]),
            ("int x\nsynchronized void setX(int a) { x = a }", vec![3]),
            // both, or none of the two
            (
                "int x\nsynchronized getX() { x }\nsynchronized void setX(int a) { x = a }",
                vec![],
            ),
            ("private x\nsynchronized getX() { x }", vec![]),
            (
                "private x\nsynchronized get() { x }\nvoid set(a) { x = a }",
                vec![],
            ),
            // Groovy makes no setter
            (
                "@PackageScope String x\nsynchronized String getX() { x }",
                vec![],
            ),
            ("final x = []\nsynchronized getX() { x }", vec![]),
            // an overload that calls the one with the lock
            (
                "private x\nsynchronized getX() { x }\nsynchronized void setX(String a) { x = a }\nvoid setX(Integer a) { setX(a.toString()) }",
                vec![],
            ),
            (
                "private x\nsynchronized getX() { x }\nvoid setX(Integer a) { setX(a.toString()) }\nsynchronized void setX(String a) { x = a }",
                vec![],
            ),
            // each thread sees the last value of a volatile field
            (
                "private volatile x\nsynchronized void setX(a) { x = a }\ndef getX() { x }",
                vec![],
            ),
            (
                "volatile int x\nsynchronized void setX(int a) { x = a }",
                vec![],
            ),
            // it takes the lock in another way, or needs none
            (
                "private x\nsynchronized void setX(a) { x = a }\ndef getX() { synchronized (this) { x } }",
                vec![],
            ),
            (
                "private x\nsynchronized void setX(a) { x = a }\ndef getX() { read() }",
                vec![],
            ),
            (
                "private x, y\nsynchronized void setX(a) { x = a }\ndef getX() { y }",
                vec![],
            ),
            (
                "private x\nsynchronized void setX(a) { x = a }\nboolean isX() { true }",
                vec![],
            ),
        ] {
            assert_eq!(f(synchronizing, members), at, "{members}");
        }
        // a class whose properties have no setter
        let src = "@Immutable\nclass A {\n  int x\n  synchronized getX() { x }\n}\n";
        assert_eq!(lines(src, synchronizing), []);
    }

    #[test]
    fn static_fields_threads_share() {
        let src = "import x.Matcher\nclass A {\n  static Calendar a\n  static final b = Calendar.getInstance()\n  Calendar c\n  static java.text.DateFormat d = new SimpleDateFormat('y')\n  static e = DateFormat.getDateInstance(1)\n  private static SimpleDateFormat f\n  static g = new SimpleDateFormat('y')\n  static java.sql.Connection h\n  static java.util.regex.Matcher i\n  static Matcher j\n  static ThreadLocal<DateFormat> k\n  static m() { new SimpleDateFormat('y') }\n}\n";
        for (rule, at) in [
            ("StaticCalendarField", vec![3, 4]),
            ("StaticDateFormatField", vec![6, 7]),
            ("StaticSimpleDateFormatField", vec![8, 9]),
            ("StaticConnection", vec![10]),
            ("StaticMatcherField", vec![11]),
        ] {
            assert_eq!(lines(src, rule), at, "{rule}");
        }
    }

    #[test]
    fn static_formats_that_threads_do_not_share() {
        let rule = "StaticSimpleDateFormatField";
        let f = |rest: &str| {
            format!("class A {{\n  static final F = new SimpleDateFormat('y')\n  {rest}\n}}\n")
        };
        for rest in [
            "def f(d) { F.format(d) }",
            "def f(d) { synchronized (this) { g() }; F.format(d) }",
        ] {
            assert_eq!(lines(&f(rest), rule), [2], "{rest}");
        }
        for rest in [
            "def f(d) { synchronized (F) { F.format(d) } }",
            "synchronized f(d) { F.format(d) }",
            "@Synchronized f(d) { F.format(d) }",
            "@WithWriteLock f(d) { F.format(d) }",
            "def f(d) { l.lock(); try { F.format(d) } finally { l.unlock() } }",
            "def f(d) { F.clone().format(d) }",
            "static main(args) { println F.format(new Date()) }",
        ] {
            assert_eq!(lines(&f(rest), rule), [], "{rest}");
        }
        for field in [
            "DateFormat F = new IsoFormat()",
            "DateFormat F",
            "F = new SimpleDateFormat('y') { synchronized format(d) { super.format(d) } }",
        ] {
            let src = format!("class A {{\n  static {field}\n}}\n");
            assert_eq!(lines(&src, "StaticDateFormatField"), [], "{field}");
            assert_eq!(lines(&src, rule), [], "{field}");
        }
        let src = f("def f(d) { F.format(d) }");
        assert_eq!(lines_in("DateTest.groovy", &src, rule), []);
    }

    #[test]
    fn synchronized_locks() {
        let src = "class A {\n  Integer a; String b = 'b'; ReentrantLock c; Object d\n  synchronized f() {\n    synchronized (a) { }\n    synchronized (b) { }\n    synchronized (c) { }\n    synchronized (d) { }\n    synchronized (getClass()) { }\n    synchronized (this) {\n      synchronized (d) { }\n      g { synchronized (d) { } }\n    }\n    synchronized (A) { }\n    synchronized (d.getClass()) { }\n    c.lock()\n  }\n}\n";
        for (rule, at) in [
            ("SynchronizedMethod", vec![3]),
            ("SynchronizedOnBoxedPrimitive", vec![4]),
            ("SynchronizedOnString", vec![5]),
            ("SynchronizedOnReentrantLock", vec![6]),
            ("SynchronizedOnGetClass", vec![8, 14]),
            ("SynchronizedOnThis", vec![9]),
            ("NestedSynchronization", vec![10]),
        ] {
            assert_eq!(lines(src, rule), at, "{rule}");
        }
    }

    #[test]
    fn locks_without_a_type_and_of_the_class_around() {
        let src = "class A {\n  final a = 'x'\n  static final b = 1\n  final c = new Object()\n  class B {\n    def c\n    def f() {\n      synchronized (a) { }\n      synchronized (b) { }\n      synchronized (c) { }\n    }\n  }\n}\n";
        assert_eq!(lines(src, "SynchronizedOnString"), vec![8]);
        assert_eq!(lines(src, "SynchronizedOnBoxedPrimitive"), vec![9]);
    }

    #[test]
    fn locks_of_another_kind() {
        let f = |field: &str, method: &str| {
            let src = format!("class A {{\n  {field}\n  {method}\n}}\n");
            let v = crate::lint::lint(&src).expect("parses").into_iter();
            v.filter(|v| v.rule.starts_with("SynchronizedOn") && v.rule != "SynchronizedOnThis")
                .count()
        };
        let lock = "def f() { synchronized (x) { } }";
        assert_eq!(f("String x = 'x'", lock), 1);
        assert_eq!(f("Integer x", lock), 1);
        assert_eq!(
            f(
                "ReentrantLock x",
                "def f() { synchronized (x) { x.lock() } }"
            ),
            1
        );
        assert_eq!(
            f(
                "ReentrantLock x",
                "def f() { synchronized (x) { this.x.tryLock() } }"
            ),
            1
        );
        for (field, method) in [
            // another variable of the name
            ("String x = 'x'", "def f(Object x) { synchronized (x) { } }"),
            (
                "Integer x",
                "def f() { def x = new Object(); synchronized (x) { } }",
            ),
            (
                "Integer x",
                "def f() { xs.each { x -> synchronized (x) { } } }",
            ),
            (
                "Integer x",
                "def f() { for (x in xs) { synchronized (x) { } } }",
            ),
            (
                "Integer x",
                "def f() { try { } catch (Exception x) { synchronized (x) { } } }",
            ),
            // an object of its own
            ("final String x = new String('x')", lock),
            ("final Integer x = new Integer(1)", lock),
            // it may be one, or become one
            ("final String x", lock),
            ("def x = 1", lock),
            ("String y = 'y', x", lock),
            // only used as a monitor
            ("ReentrantLock x", lock),
        ] {
            assert_eq!(f(field, method), 0, "{field} {method}");
        }
    }

    #[test]
    fn synchronized_read_object() {
        let src = "class A implements Serializable {\n  private synchronized void readObject(ObjectInputStream s) { }\n}\nclass B implements java.io.Serializable {\n  private void readObject(java.io.ObjectInputStream s) {\n    synchronized (x) { }\n  }\n}\nclass C {\n  private synchronized void readObject(ObjectInputStream s) { }\n}\nclass D implements Serializable {\n  private void readObject(ObjectInputStream s) { synchronized (x) { }; f() }\n  synchronized void readObject(ObjectInputStream s, x) { }\n}\n";
        assert_eq!(lines(src, "SynchronizedReadObjectMethod"), vec![2, 5]);
    }

    #[test]
    fn this_escaping_a_constructor() {
        let src = "class A {\n  A(b) {\n    b.add(this)\n    new B(a: this)\n    b.add(this.x)\n    b.each { it.add this }\n    new Runnable() { void run() { b.add(this) } }\n  }\n  private go() { b.add(this) }\n}\n";
        assert_eq!(lines(src, "ThisReferenceEscapesConstructor"), vec![3, 4, 6]);
    }

    #[test]
    fn thread_calls_and_fields() {
        let src = "import x.ThreadGroup\nclass A {\n  ThreadLocal a\n  static ThreadLocal<String> b\n  static final ThreadLocal<String> c = null\n  volatile int[] d\n  volatile int e\n  int[] f\n}\nThread.yield()\nx.yield()\nx.notify()\nnotify(1)\nx.notifyAll()\nnew ThreadGroup('a')\nnew java.lang.ThreadGroup('a')\nt.getThreadGroup()\n";
        for (rule, at) in [
            ("ThreadLocalNotStaticFinal", vec![3, 4]),
            ("VolatileArrayField", vec![6]),
            ("ThreadYield", vec![10]),
            ("UseOfNotifyMethod", vec![12]),
            ("ThreadGroup", vec![16, 17]),
        ] {
            assert_eq!(lines(src, rule), at, "{rule}");
        }
    }

    #[test]
    fn wait_without_a_loop() {
        let found = |src: &str| lines(src, "WaitOutsideOfWhileLoop").len();
        for src in [
            "synchronized (x) { if (a) { x.wait() } }",
            "synchronized (x) { if (a) wait(); }",
            "class A { synchronized f() { if (a) { b(); wait() } } }",
            "class A { @Synchronized f() { if (a) wait() } }",
            "while (a) { new B() { synchronized f() { if (a) wait() } } }",
        ] {
            assert_eq!(found(src), 1, "{src}");
        }
        for src in [
            "synchronized (x) { while (a) { x.wait() } }",
            "synchronized (x) { while (a) { if (b) x.wait() } }",
            "synchronized (x) { do { if (b) x.wait() } while (a) }",
            "synchronized (x) { while (!done) { x.with { wait() } } }",
            "synchronized (x) { while (!done) { x.with { if (b) wait() } } }",
            // something else checks, or there is nothing to check
            "def w = { synchronized (x) { if (a) x.wait() } }\nwhile (a) w()",
            "class A { synchronized f() { if (a) wait() }\ndef g() { while (a) f() } }",
            "synchronized (x) { x.wait() }",
            "synchronized (x) { if (a) x.wait(10) }",
            // another `wait`
            "if (a) process.wait()",
        ] {
            assert_eq!(found(src), 0, "{src}");
        }
    }
}
