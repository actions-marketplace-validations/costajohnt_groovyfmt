//! Navigation from a use of a Jenkins shared library step to the file that defines it.
//!
//! `vars/deployApp.groovy` defines the step `deployApp`, so a use needs no type inference,
//! only the answer to "is this name the step here, or something else of that name?". Where the
//! file alone can't tell, the answer is no: a missing answer costs a search, a wrong one costs
//! trust. Offsets are bytes of the text; nothing here knows of the Language Server Protocol,
//! nor reads a file (`lint::Projects::step_files` finds them).

use crate::lint::{MAX_DEPTH, ast::annotations};
use crate::{parse, preorder_depth, text};
use std::ops::Range;
use std::path::Path;
use tree_sitter::Node;

/// What a name in a script stands for.
#[derive(Debug, PartialEq, Eq)]
pub struct Target {
    /// The step: `vars/<step>.groovy` defines it.
    pub step: String,
    /// The method named, for `rollback` in `deployApp.rollback()`; `None` for the step itself.
    pub method: Option<String>,
}

/// What the name at the byte offset `at` of `src`, the text of the file at `path`, stands for
/// if it is a use of a step. Whether there is such a step is for the caller to find out.
/// `None` for anything else, and in a file that doesn't parse, where a declaration may hide.
pub fn target(path: &Path, src: &str, at: usize) -> Option<Target> {
    // a build script runs in Gradle, which has no steps
    if path.extension().is_some_and(|e| e == "gradle") {
        return None;
    }
    let tree = parse(src);
    let root = tree.root_node();
    if root.has_error() {
        return None;
    }
    // a cursor right after a name is on it too
    let name = [Some(at), at.checked_sub(1)]
        .into_iter()
        .flatten()
        .filter_map(|i| root.descendant_for_byte_range(i, i + 1))
        .find(|n| n.kind() == "identifier")?;
    let (step, method) = match object(name) {
        Some(o) => (o, Some(text(name, src).to_string())),
        None => (name, None),
    };
    let word = word(step, step.parent(), src);
    uses(root, src, word).contains(&step).then(|| Target {
        step: word.to_string(),
        method,
    })
}

/// Where the top-level methods called `name` of a step's file, whose text is `src`, have their
/// names. None in a file that doesn't parse.
pub fn methods(src: &str, name: &str) -> Vec<Range<usize>> {
    let tree = parse(src);
    let root = tree.root_node();
    if root.has_error() {
        return Vec::new();
    }
    let mut c = root.walk();
    root.named_children(&mut c)
        .filter(|m| m.kind() == "method_declaration")
        .filter_map(|m| m.child_by_field_name("name"))
        .filter(|n| text(*n, src) == name)
        .map(|n| n.byte_range())
        .collect()
}

/// The name `n`, whose parent is `p`, without the `$` that the grammar counts in for `"$name"`.
fn word<'a>(n: Node, p: Option<Node>, src: &'a str) -> &'a str {
    let t = text(n, src);
    match p {
        Some(p) if p.kind() == "gstring_dollar_interpolation" => t.strip_prefix('$').unwrap_or(t),
        _ => t,
    }
}

/// `deployApp` for the `rollback` of `deployApp.rollback`, `?.`, `.&` or `::`.
fn object(member: Node) -> Option<Node> {
    let p = member.parent()?;
    let (object, name) = match p.kind() {
        "field_access" => ("object", "field"),
        "safe_navigation_expression" | "safe_chain_dot_expression" => ("object", "property"),
        "method_pointer_expression" => ("object", "method"),
        "method_reference_expression" => ("target", "name"),
        _ => return None,
    };
    (p.child_by_field_name(name) == Some(member))
        .then(|| p.child_by_field_name(object))
        .flatten()
        .filter(|o| o.kind() == "identifier")
}

/// How a name appears.
enum Role {
    /// It declares something else of that name, which hides the step in this range.
    Declares(Range<usize>),
    /// It is assigned: a variable of the script, unless a local one is in scope.
    Assigned,
    /// Its value is read or it is called: the step, if nothing hides it.
    Read,
    /// It isn't a variable or a call: a member of something, a map key, a label, ...
    Other,
}

/// The whole file.
const EVERYWHERE: Range<usize> = 0..usize::MAX;

/// The uses of the step `name` in the file: every read or call of that name, but none that
/// may be something else.
fn uses<'a>(root: Node<'a>, src: &str, name: &str) -> Vec<Node<'a>> {
    let mut up: Vec<Node> = Vec::new();
    let (mut reads, mut assigned, mut hidden) = (Vec::new(), Vec::new(), Vec::new());
    preorder_depth(root, |n, depth| {
        up.truncate(depth);
        // no real file is; the places of names are looked up through the nodes above them
        if depth > MAX_DEPTH {
            hidden.push(EVERYWHERE);
            return false;
        }
        match n.kind() {
            "import_declaration" => {
                if imports(n, src, name) {
                    hidden.push(EVERYWHERE);
                }
                return false;
            }
            "identifier" if word(n, up.last().copied(), src) == name => match role(n, &up, src) {
                Role::Declares(r) => hidden.push(r),
                Role::Assigned => assigned.push(n),
                Role::Read => reads.push(n),
                Role::Other => {}
            },
            // `deployApp -> ...`, whose parameter has no name node of its own
            "formal_parameter" if n.child_count() == 0 && text(n, src) == name => {
                hidden.push(up.last().map_or(EVERYWHERE, Node::byte_range));
            }
            // `def "deployApp"() { }`
            "quoted_identifier" if text(n, src).trim_matches(['"', '\'']) == name => {
                if let Role::Declares(r) = role(n, &up, src) {
                    hidden.push(r);
                }
            }
            _ => {}
        }
        up.push(n);
        true
    });
    // sorted and without overlaps, so that each lookup is a binary search
    hidden.sort_by_key(|r| r.start);
    hidden.dedup_by(|b, a| {
        let joined = b.start <= a.end;
        if joined {
            a.end = a.end.max(b.end);
        }
        joined
    });
    let visible = |n: &Node| {
        let i = hidden.partition_point(|r| r.start <= n.start_byte());
        i == 0 || hidden[i - 1].end <= n.start_byte()
    };
    // `deployApp = ...` sets a variable every method of the script reads by that name
    if assigned.iter().any(visible) {
        return Vec::new();
    }
    reads.retain(visible);
    reads
}

/// Whether an import may bring in something called `name`.
fn imports(n: Node, src: &str, name: &str) -> bool {
    let t = text(n, src).trim_end_matches([';', ' ', '\t']);
    if t.ends_with('*') {
        // any method for a static one, any class for the others
        return t["import".len()..].trim_start().starts_with("static") || capitalized(name);
    }
    let bound = n.child_by_field_name("alias").or_else(|| {
        let q = n.child_by_field_name("name")?;
        q.named_child(u32::try_from(q.named_child_count()).ok()?.checked_sub(1)?)
    });
    bound.is_some_and(|b| text(b, src) == name)
}

/// The role of the name `n`, whose ancestors are `up`, the nearest last.
fn role(n: Node, up: &[Node], src: &str) -> Role {
    let Some(&p) = up.last() else {
        return Role::Other;
    };
    let above = |kinds: &[&str]| {
        up.iter()
            .rev()
            .find(|a| kinds.contains(&a.kind()))
            .map_or(EVERYWHERE, Node::byte_range)
    };
    // from `start` to the end of the block, for a script's own variable that of the file, though
    // its methods don't see it
    let local = |start: usize| {
        let scope = above(&[
            "block",
            "closure",
            "switch_block",
            "for_statement",
            "class_body",
        ]);
        Role::Declares(start..scope.end)
    };
    let in_class = || {
        up.iter()
            .any(|a| matches!(a.kind(), "class_body" | "enum_body"))
    };
    match (p.kind(), field_of(p, n).unwrap_or("")) {
        ("qualified_name" | "qualified_type", _) => Role::Other,
        (kind @ ("variable_declarator" | "local_variable_declaration"), "name") => {
            let decl = match up {
                [.., d, _] if kind == "variable_declarator" => *d,
                _ => p,
            };
            if annotations(src, decl).contains(&"Field") {
                return Role::Declares(EVERYWHERE);
            }
            // the value is worked out first: `def version = version()` calls the step
            local(if decl.kind() == "multi_assignment_declaration" {
                decl.end_byte()
            } else {
                n.next_sibling()
                    .filter(|e| e.kind() == "=")
                    .and_then(|e| e.next_named_sibling())
                    .unwrap_or(n)
                    .end_byte()
            })
        }
        ("formal_parameter" | "closure_parameter" | "catch_formal_parameter", "name") => {
            Role::Declares(above(&[
                "method_declaration",
                "constructor_declaration",
                "closure",
                "lambda_expression",
                "catch_clause",
            ]))
        }
        ("for_in_statement", "variable" | "index") => Role::Declares(p.byte_range()),
        ("resource", "name") => Role::Declares(above(&["try_statement"])),
        // a class's own members are seen only in the class, where no step is
        ("method_declaration", "name") if in_class() => Role::Other,
        ("method_reference_expression" | "enum_constant" | "record_component", "name") => {
            Role::Other
        }
        // a method of the script, a type, or a pattern's variable
        (_, "name") => Role::Declares(EVERYWHERE),
        ("assignment_expression" | "multi_assignment_expression", "left")
        | ("update_expression" | "unary_update_expression", "operand") => Role::Assigned,
        (_, "field" | "property" | "method" | "key" | "label") => Role::Other,
        _ if n.kind() != "identifier" => Role::Other,
        // the grammar reads `String deployApp` and `String a, deployApp` as calls
        ("command_chain", "argument")
            if p.child_by_field_name("receiver")
                .is_some_and(|r| names_type(r, src)) =>
        {
            local(n.end_byte())
        }
        // and a command of names alone, `a b c d`, as one statement for each
        ("expression_statement", _) => match bare_before(p) {
            Some(first) if names_type(first, src) => local(n.end_byte()),
            // `a(b).c(d)`: a method of the call's result
            Some(first) if first.parent().and_then(bare_before).is_some() => Role::Other,
            _ => read(n, up, src),
        },
        _ => read(n, up, src),
    }
}

/// `Read`, unless the place is one where no step is.
fn read(n: Node, up: &[Node], src: &str) -> Role {
    // a class doesn't see the script's steps
    let in_class = up
        .iter()
        .any(|a| matches!(a.kind(), "class_body" | "enum_body"));
    if in_class || package(n, up, src) || directive(n, up, src) {
        Role::Other
    } else {
        Role::Read
    }
}

/// The name of the field of `p` that its child `n` is in.
fn field_of<'a>(p: Node<'a>, n: Node) -> Option<&'a str> {
    let mut c = p.walk();
    c.goto_first_child_for_byte(n.start_byte())?;
    while c.node() != n {
        if !c.goto_next_sibling() {
            return None;
        }
    }
    c.field_name()
}

/// The name that is all of the statement before `s` on the same line: `a` for the `b` of `a b`.
fn bare_before(s: Node) -> Option<Node> {
    let before = s.prev_sibling()?;
    let name = before.named_child(0)?;
    (before.kind() == "expression_statement"
        && name.kind() == "identifier"
        && before.end_position().row == s.start_position().row)
        .then_some(name)
}

fn capitalized(name: &str) -> bool {
    name.starts_with(char::is_uppercase)
}

/// Whether `n` reads as the name of a type: `String`, `java.util.List` or `int`.
fn names_type(n: Node, src: &str) -> bool {
    let last = n.child_by_field_name("field").unwrap_or(n);
    let t = text(last, src);
    matches!(n.kind(), "identifier" | "field_access")
        && (capitalized(t)
            || matches!(
                t,
                "boolean" | "byte" | "char" | "double" | "float" | "int" | "long" | "short"
            ))
}

/// Whether `n` starts a class's full name, as `jenkins` does in `jenkins.model.Jenkins`.
fn package(n: Node, up: &[Node], src: &str) -> bool {
    let mut inner = n;
    for a in up.iter().rev() {
        if a.kind() != "field_access" || a.child_by_field_name("object") != Some(inner) {
            return false;
        }
        let field = a.child_by_field_name("field").map_or("", |f| text(f, src));
        // not a constant, `deployApp.TIMEOUT`
        if capitalized(field) && field.contains(char::is_lowercase) {
            return true;
        }
        inner = *a;
    }
    false
}

/// The blocks of a declarative pipeline that hold steps or Groovy code.
const STEP_BLOCKS: [&str; 13] = [
    "steps",
    "script",
    "expression",
    "always",
    "changed",
    "fixed",
    "regression",
    "aborted",
    "failure",
    "success",
    "unstable",
    "unsuccessful",
    "cleanup",
];

/// Whether `n` names a declarative pipeline's directive or one of its settings, as `docker`
/// does in `agent { docker { image 'x' } }`: a statement of `pipeline { }` in none of the
/// blocks that hold steps. An argument there is an expression and can call a step.
fn directive(n: Node, up: &[Node], src: &str) -> bool {
    let Some(top) = up.iter().position(|a| a.kind() == "pipeline_statement") else {
        return false;
    };
    let up = &up[top + 1..];
    let mut inner = n;
    let mut head = up.len();
    // up to the block `n` starts a statement of
    while let Some(i) = head.checked_sub(1) {
        let a = up[i];
        let starts = match a.kind() {
            // the grammar reads `label dep('x')` as two statements
            "expression_statement" if bare_before(a).is_some() => return false,
            "expression_statement" => true,
            "command_chain" => a.child_by_field_name("receiver") == Some(inner),
            "method_invocation" => a.child_by_field_name("function") == Some(inner),
            "field_access" => a.child_by_field_name("object") == Some(inner),
            _ => false,
        };
        if !starts {
            break;
        }
        inner = a;
        head = i;
    }
    let blocks = &up[..head];
    blocks.last().is_some_and(|b| b.kind() == "closure")
        && !blocks.windows(2).any(|w| {
            let call = if w[0].kind() == "argument_list" {
                w[0].parent()
            } else {
                Some(w[0])
            };
            w[1].kind() == "closure"
                && call
                    .and_then(|c| {
                        c.child_by_field_name("function")
                            .or_else(|| c.child_by_field_name("receiver"))
                    })
                    .is_some_and(|f| STEP_BLOCKS.contains(&text(f, src)))
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The target at `^` in `src`, as `step` or `step.method`.
    fn at(src: &str) -> Option<String> {
        at_in("Jenkinsfile", src)
    }

    fn at_in(file: &str, src: &str) -> Option<String> {
        let i = src.find('^').expect("a cursor");
        let src = src.replacen('^', "", 1);
        assert!(!parse(&src).root_node().has_error(), "{src}");
        target(Path::new(file), &src, i).map(|t| match t.method {
            Some(m) => format!("{}.{m}", t.step),
            None => t.step,
        })
    }

    #[test]
    fn every_way_to_call_a_step() {
        for src in [
            "^dep()",
            "de^p(1)",
            "dep^(1)",
            "^dep env: 'prod'",
            "^dep 'prod'",
            "^dep x",
            "^dep x, y",
            "^dep { sh 'x' }",
            "^dep('x') { sh 'x' }",
            "^dep('x') { y -> sh y }",
            "^dep [a: 1]",
            "^dep",
            "x = ^dep()",
            "def x = ^dep a: 1",
            "return ^dep('a')",
            "return ^dep('a') + 1",
            "if (^dep()) { }",
            "foo(^dep())",
            "foo ^dep()",
            "echo ^dep",
            "\"${^dep()}\"",
            "\"$^dep\"",
            "foo(a: ^dep())",
            "[(^dep): 1]",
            "list.each { ^dep(it) }",
            "def call(x) { try { ^dep(x) } finally { } }",
            "^dep.rollback()",
            "^dep.TIMEOUT",
            "node { ^dep() }",
        ] {
            assert_eq!(at(src).as_deref(), Some("dep"), "{src}");
        }
        // of a step called `foo`, if there is one, and never the step `dep`
        assert_eq!(at("foo.^dep()").as_deref(), Some("foo.dep"));
        for src in [
            "dep.^rollback()",
            "dep.rollback^()",
            "dep.^rollback 'x'",
            "dep.^rollback x",
            "dep?.^rollback()",
            "dep.&^rollback",
            "dep.^rollback(1).foo()",
            "x = dep.^rollback { }",
        ] {
            assert_eq!(at(src).as_deref(), Some("dep.rollback"), "{src}");
        }
    }

    #[test]
    fn names_that_are_not_steps() {
        for src in [
            "this.x.^dep()",
            "foo*.^dep()",
            "foo().^dep()",
            "foo.bar.^dep()",
            "foo.@^dep",
            "foo(^dep: 1)",
            "foo ^dep: 1",
            "[^dep: 1]",
            "'^dep'",
            "\"^dep\"",
            "// ^dep()",
            "foo(/^dep/)",
            "^dep: while (true) { }",
            "while (true) { break ^dep }",
            "new ^dep()",
            "@^dep def x = 1",
            "import ^dep.Foo",
            // the package of a class
            "^dep.model.Jenkins.instance",
            "^dep.Foo.bar()",
            // `foo(a).dep(x)`
            "foo a ^dep x",
            // a class has no steps
            "class A { def f() { ^dep() } }",
            "class A { def x = ^dep() }",
            "def call() { new Foo() { def f() { ^dep() } } }",
        ] {
            assert_eq!(at(src), None, "{src}");
        }
        assert_eq!(at_in("build.gradle", "^dep()"), None);
        assert_eq!(at_in("a.groovy", "^dep()").as_deref(), Some("dep"));
    }

    #[test]
    fn a_declaration_of_the_same_name_hides_the_step() {
        for src in [
            "def dep = 1\n^dep()",
            "String dep\n^dep()",
            "int dep\n^dep()",
            "int a, dep\n^dep()",
            "java.util.List dep\n^dep()",
            "String dep = ''\n\"$^dep\"",
            "final dep = 1\n^dep()",
            "def a = 1, dep = 2\n^dep()",
            "def (a, dep) = [1, 2]\n^dep()",
            "def (a, dep) = [1, 2]\ndep.^rollback()",
            "def dep = 1\nlist.each { ^dep(it) }",
            "def call(dep) { ^dep() }",
            "def call(Map dep = [:]) { ^dep.x }",
            "list.each { dep -> ^dep() }",
            "list.each { String dep, b -> ^dep() }",
            "def f = (dep) -> ^dep()",
            "def f = dep -> ^dep()",
            "for (dep in x) { ^dep() }",
            "for (def dep : x) { ^dep() }",
            "for (int dep = 0; ^dep < 1; dep++) { }",
            "try { } catch (Exception dep) { ^dep() }",
            "try (def dep = x()) { ^dep() }",
            "switch (x) { case 1: def dep = 2; ^dep() }",
            "if (x instanceof Foo dep) { ^dep() }",
            // anywhere in the script
            "^dep()\ndef dep() { }",
            "^dep()\ndef \"dep\"() { }",
            "^dep()\nprivate static dep(x) { }",
            "def call() { ^dep() }\n@Field def dep = 1",
            "def call() { ^dep() }\n@groovy.transform.Field String dep = 'x'",
            "def call() { ^dep() }\ndep = 1",
            "def f() { dep = 1 }\ndef call() { ^dep() }",
            "def f() { (a, dep) = [1, 2] }\ndef call() { ^dep() }",
            "^dep()\nclass dep { }",
            "import static a.B.dep\n^dep()",
            "import static a.B.*\n^dep()",
            "import static a.B.foo as dep\n^dep()",
            "import a.b.Foo as dep\n^dep()",
        ] {
            assert_eq!(at(src), None, "{src}");
        }
        assert_eq!(at("import a.b.Dep\n^Dep.x()"), None);
        assert_eq!(at("import a.b.*\n^Dep.x()"), None);
    }

    #[test]
    fn a_declaration_elsewhere_does_not_hide_it() {
        for src in [
            // the value is worked out before the variable exists
            "def dep = ^dep()",
            "def dep = ^dep.rollback()",
            "String dep = ^dep(1)",
            "^dep()\ndef dep = 1",
            "def f() { def dep = 1 }\ndef call() { ^dep() }",
            "def f() { def dep; dep = 1 }\ndef call() { ^dep() }",
            "def f(dep) { }\ndef call() { ^dep() }",
            "list.each { dep -> }\n^dep()",
            "for (dep in x) { }\n^dep()",
            "try { } catch (dep) { }\n^dep()",
            "class A { def dep() { }\ndef dep = 1 }\n^dep()",
            "import static a.B.foo\n^dep()",
            "import static a.B.dep as foo\n^dep()",
            "import a.b.*\n^dep()",
            "foo(dep: 1)\nx.dep = 2\n^dep()",
        ] {
            assert!(at(src).is_some_and(|t| t.starts_with("dep")), "{src}");
        }
    }

    #[test]
    fn a_pipelines_directives_are_not_steps() {
        let pipeline = |body: &str| at(&format!("pipeline {{\n{body}\n}}"));
        for body in [
            "^dep { }",
            "agent { ^dep { image 'x' } }",
            "agent { ^dep 'x' }",
            "options { ^dep(1) }",
            "options { ^dep.foo(1) }",
            "stages { stage('x') { ^dep { } } }",
            "stages { stage('x') { when { ^dep 'x' } } }",
        ] {
            assert_eq!(pipeline(body), None, "{body}");
        }
        for body in [
            "stages { stage('x') { steps { ^dep() } } }",
            "stages { stage('x') { steps { ^dep a: 1 } } }",
            "stages { stage('x') { steps { dir('x') { ^dep() } } } }",
            "stages { stage('x') { steps { script { ^dep() } } } }",
            "stages { stage('x') { when { expression { ^dep() } } } }",
            "post { always { ^dep() } }",
            "environment { A = ^dep() }",
            "agent { label ^dep('x') }",
            "options { timeout(time: ^dep(), unit: 'HOURS') }",
        ] {
            assert_eq!(pipeline(body).as_deref(), Some("dep"), "{body}");
        }
    }

    #[test]
    fn nothing_in_a_file_that_does_not_parse_or_is_nested_too_deep() {
        assert_eq!(target(Path::new("a.groovy"), "dep()\nfoo(", 1), None);
        let deep = format!("dep(){}{}", "{->".repeat(6_000), "}".repeat(6_000));
        assert!(!parse(&deep).root_node().has_error());
        assert_eq!(target(Path::new("a.groovy"), &deep, 1), None, "too deep");
        assert_eq!(target(Path::new("a.groovy"), "", 0), None);
        assert_eq!(target(Path::new("a.groovy"), "dep", 99), None);
        assert!(methods("def call() { }\nfoo(", "call").is_empty());
    }

    #[test]
    fn a_steps_methods() {
        let src = "def call() { }\nclass A { def call() { } }\ndef call(String x) { }\n\
                   private static rollback() { }\nvoid other() { def call = 1 }\n";
        let found = |name| {
            let all = methods(src, name);
            assert!(all.iter().all(|r| &src[r.clone()] == name));
            all.iter().map(|r| r.start).collect::<Vec<_>>()
        };
        assert_eq!(found("call"), [4, src.find("call(String").unwrap()]);
        assert_eq!(found("rollback"), [src.find("rollback").unwrap()]);
        assert_eq!(found("A"), []);
    }

    #[test]
    fn many_uses_take_linear_time() {
        let mut src = "def dep = 1\nfoo { dep -> dep() }\n".repeat(20_000);
        src.push_str("dep()\n");
        let t = std::time::Instant::now();
        assert_eq!(target(Path::new("a.groovy"), &src, src.len() - 5), None);
        assert!(t.elapsed().as_secs() < 20, "{:?}", t.elapsed());
    }
}
