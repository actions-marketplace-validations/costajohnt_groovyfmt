//! The rules on what a project may not want in its code: printing, `instanceof`, state in a
//! class meant to have none, and tests that test nothing.

use super::ast::{annotations, first_named, has_modifier, params};
use super::options::{Opt, Preset, RuleOptions};
use super::themes::{Cx, arguments, called, members, name_of, named_types, type_name};
use super::{Rule, Violation, at, quoted, spock};
use crate::text;
use std::cell::{LazyCell, OnceCell};
use std::collections::{HashMap, HashSet};
use tree_sitter::Node;

const LAZY: &str = "ClosureInGString";

pub(super) const RULES: &[Rule] = &[
    // Things to avoid (src/lint/avoided.rs)
    Rule {
        name: "CloseWithoutCloseable",
        default: false,
        description: "a `void close()` that isn't private, in a class that extends and implements nothing",
        why: "A class that says it is Closeable works with `withCloseable { }`, try-with-resources and tools that look for resources left open.",
        bad: "class Pool {\n    void close() {\n        clear()\n    }\n}",
        good: "class Pool implements Closeable {\n    void close() {\n        clear()\n    }\n}",
        fixable: false,
    },
    Rule {
        name: LAZY,
        default: false,
        description: "a closure in a string of a Jenkins pipeline, `\"${-> x}\"`",
        why: "Jenkins rewrites the closures of a pipeline so that it can stop and go on. The string calls the closure from code that isn't rewritten, and the build fails there.",
        bad: "def version = '1.0'\necho \"Building ${-> version}\"",
        good: "def version = '1.0'\necho \"Building ${version}\"",
        fixable: false,
    },
    Rule {
        name: "Instanceof",
        default: false,
        description: "`instanceof` with a type not named `...Exception` (option `ignoreTypeNames`); not in test files",
        why: "Asking an object for its type often stands in for a method that each type could have its own version of.",
        bad: "def area(shape) {\n    shape instanceof Circle ? shape.radius * 3 : 0\n}",
        good: "def area(shape) {\n    shape.area()\n}",
        fixable: false,
    },
    Rule {
        name: "JUnitPublicNonTestMethod",
        default: false,
        description: "a public method of a class named `...Test`, `...Tests`, `...TestCase` or `...Spec` that is no test, `setUp()` or `tearDown()`, isn't static, and has none of the annotations in the option `ignoreMethodsWithAnnotations`; not in a Spock spec",
        why: "Nothing outside a test class calls its methods, so a public one is a test that lost its annotation or a helper that could be private.",
        bad: "class CartTest {\n    def fill(cart) {\n        cart.add('a')\n    }\n}",
        good: "class CartTest {\n    private fill(cart) {\n        cart.add('a')\n    }\n}",
        fixable: false,
    },
    Rule {
        name: "JUnitTestMethodWithoutAssert",
        default: false,
        description: "a test (`void test...()`, or `void` and marked `@Test`) of a class named `...Test`, `...Tests`, `...TestCase` or `...Spec` without `assert` or a call named as the option `assertMethodPatterns` says, there or in a method of the file that it calls; not one with `expected` or `timeout` in its `@Test`",
        why: "Such a test only fails when the code throws, whatever the code returns.",
        bad: "class CartTest {\n    void testTotal() {\n        new Cart().total\n    }\n}",
        good: "class CartTest {\n    void testTotal() {\n        assert new Cart().total == 0\n    }\n}",
        fixable: false,
    },
    Rule {
        name: "Println",
        default: false,
        description: "a call of `println`, `print` or `printf`, unless the file has a method or variable of the name",
        why: "What a program prints can't be turned off, filtered or sent elsewhere, as what it logs can.",
        bad: "println 'started'",
        good: "log.info('started')",
        fixable: false,
    },
    Rule {
        name: "StatelessClass",
        default: false,
        description: "a field that isn't `final`, in the classes or files that an `applyTo...` option names; without one the rule does nothing. Not in an `@Immutable` class, nor a field marked `@Inject` or `@Value`",
        why: "One instance of a service answers many callers at a time, and a field that changes mixes them up.",
        bad: "class CartService {\n    def cart\n}",
        good: "class CartService {\n    final repository = new Repository()\n}",
        fixable: false,
    },
    Rule {
        name: "SystemErrPrint",
        default: false,
        description: "a call of `System.err.print`, `println` or `printf`",
        why: "What a program prints can't be turned off, filtered or sent elsewhere, as what it logs can.",
        bad: "System.err.println('no such file')",
        good: "log.error('no such file')",
        fixable: false,
    },
    Rule {
        name: "SystemOutPrint",
        default: false,
        description: "a call of `System.out.print`, `println` or `printf`",
        why: "What a program prints can't be turned off, filtered or sent elsewhere, as what it logs can.",
        bad: "System.out.println('started')",
        good: "log.info('started')",
        fixable: false,
    },
];

pub(super) const OPTIONS: &[RuleOptions] = &[
    RuleOptions {
        rule: "Instanceof",
        options: &[Opt {
            name: "ignoreTypeNames",
            default: Preset::Names("*Exception"),
            about: "types to leave alone",
        }],
    },
    RuleOptions {
        rule: "JUnitPublicNonTestMethod",
        options: &[Opt {
            name: "ignoreMethodsWithAnnotations",
            default: Preset::Names(
                "After,AfterAll,AfterClass,AfterEach,Before,BeforeAll,BeforeClass,BeforeEach,Disabled,Ignore,Override,Test,ParameterizedTest",
            ),
            about: "leave methods with one of these annotations alone",
        }],
    },
    RuleOptions {
        rule: "JUnitTestMethodWithoutAssert",
        options: &[Opt {
            name: "assertMethodPatterns",
            default: Preset::Regexes(ASSERTS),
            about: "regular expressions for the whole names of methods that check something, separated by commas outside of brackets",
        }],
    },
    RuleOptions {
        rule: "StatelessClass",
        options: &[
            Opt {
                name: "ignoreFieldNames",
                default: Preset::Names(""),
                about: "fields to leave alone",
            },
            Opt {
                name: "ignoreFieldTypes",
                default: Preset::Names(""),
                about: "types of fields to leave alone",
            },
        ],
    },
];

const ASSERTS: &str = "assert.*,should.*,fail.*,verify.*,expect.*";

/// What the rules here know about the file.
#[derive(Default)]
pub(super) struct Facts {
    /// Where the assertions, and the calls of methods of the file with one in them, start.
    asserts: OnceCell<Vec<usize>>,
}

/// Every rule here, on one node.
pub(super) fn node<'t>(cx: &Cx<'t, '_>, kind: &str, n: Node<'t>, v: &mut Vec<Violation>) {
    match kind {
        "method_invocation" | "command_chain" => print(cx, n, v),
        "instanceof_expression" => instanceof(cx, n, v),
        "gstring_brace_interpolation" => closure_in_string(cx, n, v),
        k if super::themes::is_type(k) => class(cx, n, v),
        _ => {}
    }
}

fn print(cx: &Cx, n: Node, v: &mut Vec<Violation>) {
    let Some((on, name)) = called(cx.src, n).filter(|(_, name)| name.starts_with("print")) else {
        return;
    };
    let known = matches!(name, "print" | "println" | "printf");
    let of = on.filter(|o| o.byte_range().len() <= 60).map(|o| {
        let t = text(o, cx.src);
        t.split_whitespace().collect::<String>()
    });
    let message = |what: &str| format!("Log this rather than print it with {what}{name}");
    match of.as_deref() {
        Some("System.out") if known => v.push(at(n, "SystemOutPrint", message("System.out."))),
        Some("System.err") if known => v.push(at(n, "SystemErrPrint", message("System.err."))),
        this if on.is_none() || this == Some("this") => {
            let count = arguments(n).len();
            let takes = match name {
                "println" => count <= 1,
                "print" => count == 1,
                "printf" => count > 1,
                _ => false,
            };
            if takes && !own_print(cx) {
                v.push(at(n, "Println", message("")));
            }
        }
        _ => {}
    }
}

/// Whether `print` may be the file's own.
fn own_print(cx: &Cx) -> bool {
    ["println", "print"]
        .iter()
        .any(|m| cx.has_method(m) || cx.sees_declaration(m))
}

/// ClosureInGString, in a pipeline or in the files that the option names.
fn closure_in_string(cx: &Cx, n: Node, v: &mut Vec<Violation>) {
    // `${-> x}` has its parameters here, `${{ x }}` a closure
    let closure =
        first_named(n).is_some_and(|k| matches!(k.kind(), "closure" | "closure_parameters"));
    if closure && (cx.options.is_set(LAZY, "applyToFileNames") || cx.is_pipeline()) {
        v.push(at(
            n,
            LAZY,
            "A closure in a string fails in a Jenkins pipeline; use the value itself".into(),
        ));
    }
}

fn instanceof(cx: &Cx, n: Node, v: &mut Vec<Violation>) {
    let Some(t) = n.child_by_field_name("type") else {
        return;
    };
    // `a !instanceof B`, whose operator is no node to the grammar: it is between the others, which
    // can be comments
    let mut c = n.walk();
    let mut end = n.start_byte();
    let negated = n.named_children(&mut c).any(|k| {
        let before = cx.src[end..k.start_byte()].trim_start();
        end = k.end_byte();
        before.starts_with('!')
    });
    if negated || cx.in_test_file() || t.byte_range().len() > 200 {
        return;
    }
    let name = type_name(cx.src, t);
    if !cx.options.names("Instanceof", "ignoreTypeNames", &name) {
        v.push(at(
            n,
            "Instanceof",
            format!(
                "A method of {} could do this without instanceof",
                quoted(&name)
            ),
        ));
    }
}

fn class(cx: &Cx, n: Node, v: &mut Vec<Violation>) {
    let all = members(n);
    close(cx, n, &all, v);
    stateless(cx, n, &all, v);
    let name = name_of(cx.src, n);
    let is_test = ["Test", "Tests", "TestCase", "Spec"]
        .iter()
        .any(|e| name.ends_with(e));
    let methods = || {
        all.iter()
            .copied()
            .filter(|m| m.kind() == "method_declaration" && is_public(cx, *m))
    };
    let spec = LazyCell::new(|| spock::is_spec(cx.src, n, &all));
    if is_test
        || cx
            .options
            .is_set("JUnitTestMethodWithoutAssert", "applyToClassNames")
    {
        for m in methods().filter(|m| is_test_method(cx, *m)) {
            let Some(body) = m.child_by_field_name("body") else {
                continue;
            };
            if !asserts_in(cx, body)
                && !expects(cx, m)
                && !(*spec && spock::has_condition(cx.src, body))
            {
                v.push(at(
                    m.child_by_field_name("name").unwrap_or(m),
                    "JUnitTestMethodWithoutAssert",
                    format!("The test {} asserts nothing", quoted(name_of(cx.src, m))),
                ));
            }
        }
    }
    if (is_test
        || cx
            .options
            .is_set("JUnitPublicNonTestMethod", "applyToClassNames"))
        && !*spec
    {
        for m in methods().filter(|m| !has_modifier(*m, "static") && !is_test_method(cx, *m)) {
            let name = name_of(cx.src, m);
            let ignored = annotations(cx.src, m).iter().any(|a| {
                cx.options.names(
                    "JUnitPublicNonTestMethod",
                    "ignoreMethodsWithAnnotations",
                    a,
                )
            });
            if ignored || (matches!(name, "setUp" | "tearDown") && params(m).is_empty()) {
                continue;
            }
            v.push(at(
                m.child_by_field_name("name").unwrap_or(m),
                "JUnitPublicNonTestMethod",
                format!("{} is public but no test", quoted(name)),
            ));
        }
    }
}

/// Whether a method is public, as one without a modifier is.
pub(super) fn is_public(cx: &Cx, m: Node) -> bool {
    !has_modifier(m, "private")
        && !has_modifier(m, "protected")
        && !annotations(cx.src, m).contains(&"PackageScope")
}

/// Whether JUnit 3, 4 or 5 runs a public method.
fn is_test_method(cx: &Cx, m: Node) -> bool {
    m.child_by_field_name("return_type")
        .is_some_and(|t| text(t, cx.src) == "void")
        && params(m).is_empty()
        && (name_of(cx.src, m)
            .trim_start_matches(['\'', '"'])
            .starts_with("test")
            || annotations(cx.src, m).contains(&"Test"))
}

/// Whether the `@Test` of a method says what it has to throw, or how long it may take.
fn expects(cx: &Cx, m: Node) -> bool {
    let mut c = m.walk();
    let test = m.children(&mut c).find(|a| {
        a.kind() == "annotation" && name_of(cx.src, *a).rsplit('.').next() == Some("Test")
    });
    test.and_then(|a| a.child_by_field_name("arguments"))
        .is_some_and(|args| {
            let mut c = args.walk();
            args.named_children(&mut c).any(|a| {
                let t = text(a, cx.src);
                t.starts_with("expected") || t.starts_with("timeout")
            })
        })
}

/// Whether there is an assertion in `body`.
fn asserts_in(cx: &Cx, body: Node) -> bool {
    let all = cx.avoided().asserts.get_or_init(|| assertions(cx));
    let next = all.partition_point(|&a| a < body.start_byte());
    all.get(next).is_some_and(|&a| a < body.end_byte())
}

fn assertions(cx: &Cx) -> Vec<usize> {
    // too much work to ask counts as a match: no report then, but for one that says so
    let patterns = cx
        .options
        .regex("JUnitTestMethodWithoutAssert", "assertMethodPatterns");
    let mut asked: HashMap<&str, bool> = HashMap::new();
    let mut found = Vec::new();
    // the calls that may be of a method of the file, and those methods
    let mut calls = Vec::new();
    let mut methods = Vec::new();
    crate::preorder(cx.root(), |n| {
        match n.kind() {
            "assert_statement" => found.push(n.start_byte()),
            "method_declaration" => methods.push((name_of(cx.src, n), n.byte_range())),
            _ => {
                if let Some((on, name)) = called(cx.src, n) {
                    // `a.verify(b)` starts at `a`, which is in the same method
                    let is_assert = *asked
                        .entry(name)
                        .or_insert_with(|| patterns.is_some_and(|p| p.matches(name)));
                    if is_assert {
                        found.push(n.start_byte());
                    } else if on.is_none_or(|o| text(o, cx.src) == "this") {
                        calls.push((name, n.start_byte()));
                    }
                }
            }
        }
        true
    });
    // a helper may call another, though seldom through more than a few
    for _ in 0..4 {
        found.sort_unstable();
        let mut asserting = HashSet::new();
        methods.retain(|(name, range)| {
            let next = found.partition_point(|&a| a < range.start);
            let has = found.get(next).is_some_and(|&a| a < range.end);
            if has {
                asserting.insert(*name);
            }
            !has
        });
        if asserting.is_empty() {
            break;
        }
        calls.retain(|(name, start)| {
            let has = asserting.contains(name);
            if has {
                found.push(*start);
            }
            !has
        });
    }
    found.sort_unstable();
    found
}

fn close(cx: &Cx, n: Node, all: &[Node], v: &mut Vec<Violation>) {
    if ["superclass", "super_interfaces", "extends_interfaces"]
        .iter()
        .any(|c| !named_types(cx.src, n, c).is_empty())
        || n.kind() == "trait_declaration"
    {
        return;
    }
    for m in all {
        if m.kind() == "method_declaration"
            && name_of(cx.src, *m) == "close"
            && m.child_by_field_name("return_type")
                .is_some_and(|t| text(t, cx.src) == "void")
            && params(*m).is_empty()
            && !has_modifier(*m, "private")
        {
            v.push(at(
                m.child_by_field_name("name").unwrap_or(*m),
                "CloseWithoutCloseable",
                "The class has a close() but doesn't implement Closeable or AutoCloseable".into(),
            ));
        }
    }
}

fn stateless(cx: &Cx, n: Node, all: &[Node], v: &mut Vec<Violation>) {
    const RULE: &str = "StatelessClass";
    let chosen = [
        "applyToClassNames",
        "applyToFileNames",
        "applyToFilesMatching",
    ]
    .iter()
    .any(|o| cx.options.is_set(RULE, o));
    if chosen {
        let message = |name: &str| format!("The class is to have no state, and {name} isn't final");
        state(cx, RULE, n, all, |_| false, message, v);
    }
}

/// Reports, as `rule`, the fields among `all`, the members of the class `n`, that can change:
/// not those that `ignored` or the options `ignoreFieldNames` and `ignoreFieldTypes` name.
pub(super) fn state(
    cx: &Cx,
    rule: &'static str,
    n: Node,
    all: &[Node],
    ignored: impl Fn(&str) -> bool,
    message: impl Fn(&str) -> String,
    v: &mut Vec<Violation>,
) {
    if annotations(cx.src, n).contains(&"Immutable") {
        return;
    }
    for f in all.iter().filter(|f| f.kind() == "field_declaration") {
        let marked = annotations(cx.src, *f)
            .iter()
            .any(|a| matches!(*a, "Inject" | "Value"));
        let t = f
            .child_by_field_name("type")
            .filter(|t| t.byte_range().len() <= 200)
            .map_or_else(|| "java.lang.Object".into(), |t| type_name(cx.src, t));
        if marked || has_modifier(*f, "final") || cx.options.names(rule, "ignoreFieldTypes", &t) {
            continue;
        }
        for (name, place) in super::unused::declarators(cx.src, *f) {
            if !ignored(name) && !cx.options.names(rule, "ignoreFieldNames", name) {
                v.push(at(place, rule, message(&quoted(name))));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::LAZY;
    use crate::lint::options::tests::lines as with;
    use crate::lint::themes::tests::{lines, lines_in, walk};
    use crate::lint::unnecessary::tests::{reports_only, silent};

    #[test]
    fn closures_in_strings_of_a_pipeline() {
        let src = "a = \"${-> x} ${x}\"\nb = \"\"\"${{ x }}\n${{ -> x }}\"\"\"\nc = /${w -> w << x}/\nd = \"${x.collect { it }}\"\ne = { -> x }\n";
        for name in ["Jenkinsfile", "Jenkinsfile.release", "vars/build.groovy"] {
            assert_eq!(lines_in(name, src, LAZY), [1, 2, 3, 4], "{name}");
        }
        assert_eq!(lines_in("A.groovy", src, LAZY), [0; 0]);
        assert_eq!(
            lines_in("A.groovy", &format!("node {{\n{src}}}\n"), LAZY),
            [2, 3, 4, 5]
        );
    }

    #[test]
    fn printing() {
        reports_only(
            "Println",
            &[
                "println 'a'\n",
                "println()\n",
                "print(a)\n",
                "this.println(a)\n",
                "printf('%s', a)\n",
                "xs.each { println it }\n",
                "println a\n",
                "if (a) {\n  println a.b()\n}\n",
            ],
        );
        silent(
            "Println",
            &[
                "print()\n",
                "println(a, b)\n",
                "printf('a')\n",
                "out.println(a)\n",
                "def println(x) { }\nprintln a\n",
                "class A { def println = { }\n def f() { println a } }\n",
                "x = println\n",
                "println\na\n",
                "println; a\n",
            ],
        );
        for (rule, stream) in [("SystemOutPrint", "out"), ("SystemErrPrint", "err")] {
            for call in ["print(a)", "println()", "println 'a'", "printf('%s', a)"] {
                reports_only(rule, &[&format!("System.{stream}.{call}\n")]);
            }
            silent(
                rule,
                &[
                    &format!("System.{stream}.flush()\n"),
                    &format!("System.{stream} << a\n"),
                    "System.in.print(a)\n",
                    "a.out.println(b)\n",
                    "println a\n",
                ],
            );
        }
        assert_eq!(lines("System.out.println(a)\n", "SystemErrPrint"), []);
    }

    #[test]
    fn instanceof() {
        let rule = "Instanceof";
        reports_only(
            rule,
            &["x = a instanceof B\n", "x = a.b() instanceof c.D<E>\n"],
        );
        silent(
            rule,
            &[
                "x = a instanceof IOException\n",
                "x = a !instanceof B\n",
                "x = a in B\n",
            ],
        );
        let src = "x = a instanceof B\nx = a instanceof AException\n";
        assert_eq!(
            with("A.groovy", src, rule, "{ ignoreTypeNames = 'B' }"),
            [2]
        );
        assert_eq!(lines_in("ATest.groovy", src, rule), []);
    }

    #[test]
    fn closing() {
        let rule = "CloseWithoutCloseable";
        reports_only(
            rule,
            &[
                "class A { void close() { } }\n",
                "class A { protected void close() { } }\n",
                "interface A { void close() }\n",
            ],
        );
        silent(
            rule,
            &[
                "class A implements Closeable { void close() { } }\n",
                "class A extends B { void close() { } }\n",
                "interface A extends B { void close() }\n",
                "class A { private void close() { } }\n",
                "class A { def close() { } }\n",
                "class A { void close(x) { } }\n",
                "class A { void closeAll() { } }\n",
                "void close() { }\n",
            ],
        );
    }

    #[test]
    fn state() {
        let rule = "StatelessClass";
        let src = "class A {\n  def a\n  private B b = c()\n  static int d\n  final e\n  @Inject F f\n  @Value('g') g\n}\n";
        assert_eq!(lines(src, rule), []);
        let found = |to: &str, src: &str| with("src/A.groovy", src, rule, to);
        assert_eq!(found("{ applyToClassNames = 'A' }", src), [2, 3, 4]);
        assert_eq!(found("{ applyToFileNames = 'A.groovy' }", src), [2, 3, 4]);
        assert_eq!(
            found("{ applyToFilesMatching = '.*/src/.*' }", src),
            [2, 3, 4]
        );
        assert_eq!(found("{ applyToClassNames = 'B' }", src), []);
        assert_eq!(
            found("{ applyToClassNames = 'A', ignoreFieldNames = 'a,x' }", src),
            [3, 4]
        );
        assert_eq!(
            found("{ applyToClassNames = 'A', ignoreFieldTypes = 'B' }", src),
            [2, 4]
        );
        let src = format!("@Immutable {src}");
        assert_eq!(found("{ applyToClassNames = 'A' }", &src), []);
    }

    #[test]
    fn tests_without_assertions() {
        let rule = "JUnitTestMethodWithoutAssert";
        let class = |body: &str| format!("class ATest {{ {body} }}\n");
        for body in [
            "void testA() { a() }",
            "@Test void a() { b() }",
            "@Test(groups = 'a') void a() { b() }",
            "public void testA() { this.b() }\ndef b() { c() }",
        ] {
            reports_only(rule, &[&class(body)]);
        }
        for body in [
            "void testA() { assert a() }",
            "void testA() { xs.each { assert it } }",
            "void testA() { assertEquals(1, a()) }",
            "void testA() { shouldFail(E) { a() } }",
            "void testA() { mock.verify() }",
            "@Test(expected = E) void a() { b() }",
            "@Test(timeout = 5L) void a() { b() }",
            // through a method of the file, and one it calls
            "void testA() { b() }\ndef b() { c() }\ndef c() { assert d }",
            "void testA(x) { }",
            "def testA() { a() }",
            "private void testA() { a() }",
            "void a() { b() }",
        ] {
            silent(rule, &[&class(body)]);
        }
        silent(rule, &["class A { void testA() { b() } }\n"]);
        // the conditions of a Spock feature, whatever its base is called
        let spec = |body: &str| {
            format!("class ATest extends ABase {{\n  void testA() {{\n{body}\n  }}\n}}\n")
        };
        for body in [
            "expect:\na == 1",
            "expect: 'b'\na == 1",
            "when:\na()\nthen:\nthrown(E)",
            "when: a()\nthen: 'b'\nand: 'c'\nd",
        ] {
            silent(rule, &[&spec(body)]);
        }
        for body in [
            "a()",
            "given:\na()\nand:\nb()",
            "when: a()\nthen: 'b'",
            "when: a()\nthen: 'b'\ncleanup:\nc()",
            "b: a()",
        ] {
            assert_eq!(lines(&spec(body), rule), [2], "{body}");
        }
        // labels are comments in a JUnit class
        let junit = "class ATest extends ATestCase {\n  void testA() { expect: a() }\n}\nclass BTest extends B {\n  @Test void a() { then: a() }\n}\nclass CTest {\n  void testA() { expect: a() }\n}\n";
        assert_eq!(lines(junit, rule), [2, 5, 8]);
        let src = "class ATest {\n  void testA() { check() }\n  void testB() { assert a }\n}\n";
        assert_eq!(
            with(
                "A.groovy",
                src,
                rule,
                "{ assertMethodPatterns = 'check.*,b' }"
            ),
            Vec::<usize>::new()
        );
        let src = "class ACheck {\n  void testA() { a() }\n}\n";
        assert_eq!(
            with("A.groovy", src, rule, "{ applyToClassNames = '*Check' }"),
            [2]
        );
    }

    #[test]
    fn names_of_assertions() {
        let rule = "JUnitTestMethodWithoutAssert";
        let test = |call: &str| format!("class ATest {{\n  void testA() {{ {call}() }}\n}}\n");
        let found = |to: &str, call: &str| {
            let to = format!("{{ assertMethodPatterns = {to:?} }}");
            with("A.groovy", &test(call), rule, &to)
        };
        // a comma in brackets is part of a pattern
        let to = r"check[A-Z]{1,2}, is[a,b] ,(?i)has(x|y,z)?,a\,b";
        for call in ["checkAB", "isa", "isb", "HAS", "hasX"] {
            assert!(found(to, call).is_empty(), "{call}");
        }
        for call in ["checkABC", "is", "CHECKA", "a", "b", "xcheckA"] {
            assert_eq!(found(to, call), [2], "{call}");
        }
        // names of any length
        assert!(lines(&test(&format!("verify{}", "A".repeat(5_000))), rule).is_empty());
        assert_eq!(lines(&test(&"a".repeat(5_000)), rule), [2]);
        // no pattern: only `assert` counts
        assert_eq!(found("", "assertA"), [2]);
        // a comment ends with its pattern
        assert_eq!(found("(?x)assertA # b,assertB", "assertB"), []);
        for bad in ["a.*,b(", "a)|(b", "a{2}*", "a(?=b)"] {
            let cfg = format!("[lint]\n{rule} = {{ assertMethodPatterns = {bad:?} }}\n");
            let e = crate::config::Config::parse(&cfg).expect_err(bad);
            assert!(e.contains("assertMethodPatterns"), "{e}");
        }
    }

    #[test]
    fn names_of_assertions_have_a_limit_and_say_so() {
        let rule = "JUnitTestMethodWithoutAssert";
        let slow = format!("(?:x{}){{9}}", "[a-z][^a]".repeat(40));
        let cfg = format!("[lint]\n{rule} = {{ assertMethodPatterns = '{slow},{slow}' }}\n");
        let cfg = crate::config::Config::parse(&cfg).unwrap();
        // a rule without a fix, so fixing asks nothing
        let (_, left_out) = crate::lint::for_fixing(
            &crate::lint::Context::new(|_| None).with_options(&cfg.options),
        );
        assert_eq!(left_out, [rule]);
        let cx = crate::lint::Context::new(|_| None).with_options(&cfg.options);
        let tests: String = (0..20_000)
            .map(|i| format!("void test{i}() {{ call{}{i}() }}\n", "a".repeat(50)))
            .collect();
        let src = format!("class ATest {{\n{tests}}}\n");
        let before = crate::lint::work_done();
        let v =
            crate::lint::lint_opt_in(std::path::Path::new("A.groovy"), &src, None, &cx).unwrap();
        let work = crate::lint::work_done() - before;
        assert!(work <= crate::lint::pattern::MOST_WORK, "{work}");
        let v: Vec<_> = v.iter().filter(|v| v.rule == rule).collect();
        let (cut, found): (Vec<_>, Vec<_>) = v
            .into_iter()
            .partition(|v| v.message.contains("too much work"));
        assert_eq!(cut.len(), 1);
        // those asked about before that, and none after
        assert!((10..19_000).contains(&found.len()), "{}", found.len());
    }

    #[test]
    fn public_methods_of_tests() {
        let rule = "JUnitPublicNonTestMethod";
        let class = |body: &str| format!("class ATest {{ {body} }}\n");
        for body in [
            "def a() { }",
            "public void a(b) { }",
            "void testA(b) { }",
            "void setUp(a) { }",
        ] {
            reports_only(rule, &[&class(body)]);
        }
        for body in [
            "void testA() { }",
            "@Test void a() { }",
            "@Test def a() { }",
            "@Before void a() { }",
            "void setUp() { }",
            "void tearDown() { }",
            "private a() { }",
            "protected void a() { }",
            "@PackageScope void a() { }",
            "static a() { }",
            "ATest() { }",
        ] {
            silent(rule, &[&class(body)]);
        }
        silent(
            rule,
            &[
                "class A { def a() { } }\n",
                "class ASpec extends Specification { def 'a b'() { } }\n",
                "class ASpec extends BaseSpec { def 'a b'() { } }\n",
                "class ATest extends ABase { def 'a b'() { expect: a }\ndef setup() { } }\n",
            ],
        );
        let src = "class ATest extends ABase {\n  def a() { given: b }\n  def c() { d: e }\n}\nclass BTest extends ATestCase {\n  def a() { expect: b }\n}\nclass CTest extends C {\n  def a() { expect: b }\n  @Test void b() { }\n}\n";
        assert_eq!(lines(src, rule), [2, 3, 6, 9]);
        let src = "class ATest {\n  @Fixture def a() { }\n  @Test def b() { }\n}\n";
        assert_eq!(lines(src, rule), [2]);
        assert_eq!(
            with(
                "A.groovy",
                src,
                rule,
                "{ ignoreMethodsWithAnnotations = 'Fixture' }"
            ),
            [3]
        );
    }

    #[test]
    fn these_rules_are_linear() {
        let nested = |n: usize| {
            let open = "class ATest { void close() { }\n void testA() { b() }\n def b() { println a instanceof B }\n";
            std::hint::black_box(walk(&format!("{}{}\n", open.repeat(n), "}".repeat(n))));
        };
        crate::scaling::assert_scales_up_to("classes in classes", nested, 25, 200, 4, 8);
        let methods = |n: usize| {
            let one = "void testA() { b(); println a }\ndef b() { c() }\n";
            std::hint::black_box(walk(&format!("class ATest {{\n{}}}\n", one.repeat(n))));
        };
        crate::scaling::assert_scales_up_to("methods", methods, 100, 3_200, 4, 8);
    }
}
