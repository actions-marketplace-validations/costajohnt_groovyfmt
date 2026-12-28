//! CodeNarc's rules on how declarations are written (types, Javadoc, `return`), on closures
//! as arguments and on the kind and order of imports. A pass of its own, which runs only when
//! one of them is on.

use super::layout::MAX_NESTED;
use super::options::{Opt, Options, Preset, RuleOptions};
use super::{Edit, Rule, Violation, at, import_has, import_name, quoted};
use crate::{kind, text};
use std::collections::HashMap;
use std::ops::Range;
use std::path::Path;
use tree_sitter::Node;

pub(super) const RULES: &[Rule] = &[
    // Conventions (src/lint/conventions.rs)
    Rule {
        name: "ClassJavadoc",
        default: false,
        description: "a class, interface or trait named as its file, without a Javadoc comment",
        why: "For projects whose API documentation is generated. Many classes need none, so the rule is off by default.",
        bad: "// Example.groovy\nclass Example { }",
        good: "// Example.groovy\n/** An amount in a currency. */\nclass Example { }",
        fixable: false,
    },
    Rule {
        name: "ClosureAsLastMethodParameter",
        default: false,
        description: "a call with a closure as its last argument, in the parentheses",
        why: "Groovy lets the closure follow the call, which reads as a block. The call is the same, so the rule is off by default.",
        bad: "xs.inject(0, { a, b -> a + b })",
        good: "xs.inject(0) { a, b -> a + b }",
        fixable: true,
    },
    Rule {
        name: "CompileStatic",
        default: false,
        description: "a class, trait or enum without `@CompileStatic`, `@GrailsCompileStatic` or `@CompileDynamic`; not one in another class",
        why: "For projects that compile everything statically, or say where they don't. Most Groovy code doesn't, so the rule is off by default.",
        bad: "class A { }",
        good: "@CompileStatic\nclass A { }",
        fixable: false,
    },
    Rule {
        name: "FieldTypeRequired",
        default: false,
        description: "a field or property without a type",
        why: "A type tells the reader and the compiler what the field holds. `def` is common Groovy, so the rule is off by default.",
        bad: "class A {\n    def name\n}",
        good: "class A {\n    String name\n}",
        fixable: false,
    },
    Rule {
        name: "ImplicitReturnStatement",
        default: false,
        description: "a method with a return type other than `void` or `def` that ends without `return`; not one that ends in an `if`, a loop, a `switch`, a `try`, a `throw` or a `synchronized` block",
        why: "Groovy returns the value of the last statement, which the reader has to know. That is common Groovy, so the rule is off by default.",
        bad: "String name() {\n    first + last\n}",
        good: "String name() {\n    return first + last\n}",
        fixable: true,
    },
    Rule {
        name: "MethodParameterTypeRequired",
        default: false,
        description: "a parameter of a method or constructor without a type",
        why: "A type tells the reader and the compiler what to pass. Leaving it out is common Groovy, so the rule is off by default.",
        bad: "void add(x) { }",
        good: "void add(int x) { }",
        fixable: false,
    },
    Rule {
        name: "MethodReturnTypeRequired",
        default: false,
        description: "a method without a return type",
        why: "A type tells the reader and the compiler what comes back. `def` is common Groovy, so the rule is off by default.",
        bad: "def size() { 1 }",
        good: "int size() { 1 }",
        fixable: false,
    },
    Rule {
        name: "MisorderedStaticImports",
        default: false,
        description: "a static import after one that isn't static",
        why: "A house style: the order of imports of different kinds means nothing to Groovy, so the rule is off by default.",
        bad: "import a.B\nimport static a.C.d",
        good: "import static a.C.d\nimport a.B",
        fixable: true,
    },
    Rule {
        name: "NoDef",
        default: false,
        description: "a variable, field, method or parameter without a type (`def`, `final x`, `static f()`); not a method whose name has a space in it",
        why: "For projects that give everything a type. `def` is common Groovy, so the rule is off by default.",
        bad: "def x = 1",
        good: "int x = 1",
        fixable: false,
    },
    Rule {
        name: "NoWildcardImports",
        default: false,
        description: "an import of everything in a package or class: `import a.*`, `import static a.B.*`",
        why: "It doesn't say where a name comes from, and a new class in the package can take one over. Many projects allow it, so the rule is off by default.",
        bad: "import java.util.concurrent.*",
        good: "import java.util.concurrent.TimeUnit",
        fixable: false,
    },
    Rule {
        name: "VariableTypeRequired",
        default: false,
        description: "a local variable without a type",
        why: "A type tells the reader and the compiler what it holds. `def` is common Groovy, so the rule is off by default.",
        bad: "def x = 1",
        good: "int x = 1",
        fixable: false,
    },
];

const fn names(name: &'static str, about: &'static str) -> Opt {
    Opt {
        name,
        default: Preset::Names(""),
        about,
    }
}

const fn off(name: &'static str, about: &'static str) -> Opt {
    Opt {
        name,
        default: Preset::Bool(false),
        about,
    }
}

pub(super) const OPTIONS: &[RuleOptions] = &[
    RuleOptions {
        rule: "ClassJavadoc",
        options: &[off(
            "applyToNonMainClasses",
            "look at every class that isn't in another one, not only the one named as its file",
        )],
    },
    RuleOptions {
        rule: "ClosureAsLastMethodParameter",
        options: &[names(
            "ignoreCallsToMethodNames",
            "methods whose calls to leave alone",
        )],
    },
    RuleOptions {
        rule: "FieldTypeRequired",
        options: &[names("ignoreFieldNames", "fields to leave alone")],
    },
    RuleOptions {
        rule: "MethodParameterTypeRequired",
        options: &[names(
            "ignoreMethodParameterNames",
            "parameters to leave alone",
        )],
    },
    RuleOptions {
        rule: "MethodReturnTypeRequired",
        options: &[names("ignoreMethodNames", "methods to leave alone")],
    },
    RuleOptions {
        rule: "MisorderedStaticImports",
        options: &[Opt {
            name: "comesBefore",
            default: Preset::Bool(true),
            about: "`false`: static imports go after the others",
        }],
    },
    RuleOptions {
        rule: "NoDef",
        options: &[Opt {
            name: "excludeRegex",
            default: Preset::Regex(""),
            about: "names to leave alone, when the whole name matches",
        }],
    },
    RuleOptions {
        rule: "NoWildcardImports",
        options: &[
            off("ignoreImports", "leave imports that aren't static alone"),
            off("ignoreStaticImports", "leave static imports alone"),
        ],
    },
    RuleOptions {
        rule: "VariableTypeRequired",
        options: &[names("ignoreVariableNames", "variables to leave alone")],
    },
];

struct Pass<'t, 'o> {
    src: &'t str,
    options: &'o Options,
    v: &'o mut Vec<Violation>,
}

/// `nodes`: all of the file's, in preorder; `kinds`: the name of each one's kind.
pub(super) fn check<'t>(
    path: &Path,
    src: &'t str,
    options: &Options,
    nodes: &[Node<'t>],
    kinds: &[(&'static str, u16)],
    v: &mut Vec<Violation>,
) {
    let main = path.file_stem().and_then(|f| f.to_str()).unwrap_or("");
    let others = options.bool("ClassJavadoc", "applyToNonMainClasses");
    let mut p = Pass { src, options, v };
    // the name and end of each class around the node, a class without a name included
    let mut classes: Vec<(&str, usize)> = Vec::new();
    let mut named = None;
    // where the calls and the statements around the node end that get a fix
    let (mut calls, mut last) = (Vec::new(), Vec::new());
    // where the blocks and closures around the node end, and how many classes are around each
    let mut blocks: Vec<(usize, usize)> = Vec::new();
    // the last statement that is an expression, up to its `;`
    let mut statement = 0..0;
    let mut imports = Vec::new();
    // where the last Javadoc comment ends, if only comments have followed it
    let mut documented = None;
    for (&n, (kind, _)) in nodes.iter().zip(kinds) {
        while classes.pop_if(|(_, end)| *end <= n.start_byte()).is_some() {}
        while blocks.pop_if(|(end, _)| *end <= n.start_byte()).is_some() {}
        if *kind == "groovydoc_comment" {
            documented = Some(n.end_byte());
            continue;
        }
        let javadoc = documented.is_some_and(|end| end <= n.start_byte());
        if javadoc && !kind::is(n, kind::COMMENT) {
            documented = None;
        }
        match *kind {
            "block" | "closure" => blocks.push((n.end_byte(), classes.len())),
            // `try (def a = b)`
            "resource" if (n.child_by_field_name("type")).is_none_or(|t| p.text(t) == "def") => {
                let rule = ("VariableTypeRequired", "ignoreVariableNames");
                p.untyped(n, "variable", rule, true);
            }
            "class_body" | "enum_body" => {
                let name = named.take().filter(|(_, at)| *at == n.start_byte());
                classes.push((name.map_or("", |(name, _)| name), n.end_byte()));
            }
            k if super::themes::is_type(k) => {
                let name = super::themes::name_of(src, n);
                named = n
                    .child_by_field_name("body")
                    .map(|b| (name, b.start_byte()));
                if classes.is_empty() {
                    if k != "interface_declaration" {
                        p.compiled(n, k);
                    }
                    if !javadoc && k != "enum_declaration" && (others || name == main) {
                        p.report(n, "ClassJavadoc", || {
                            format!("`{}` has no Javadoc comment", quoted(name))
                        });
                    }
                }
            }
            "import_declaration" => {
                p.wildcard(n);
                if classes.is_empty() && named.is_none() {
                    imports.push(n);
                }
            }
            "local_variable_declaration" | "multi_assignment_declaration" | "field_declaration" => {
                p.variables(n, kind);
            }
            // the grammar reads `a b(c) { }` in a method as one too, where it is a call
            "method_declaration" | "constructor_declaration"
                if blocks
                    .last()
                    .is_none_or(|(_, around)| *around < classes.len()) =>
            {
                let constructor = *kind == "constructor_declaration"
                    && classes.last().is_some_and(|(class, _)| {
                        !class.is_empty() && *class == super::themes::name_of(src, n)
                    });
                p.method(n, constructor, &mut last);
            }
            "expression_statement" => {
                statement = n.named_child(0).map_or(0..0, |e| e.byte_range());
            }
            "method_invocation" => {
                // the grammar reads `f { }.g()` as another call than Groovy does
                let starts = statement.start == n.start_byte() && statement.end > n.end_byte();
                p.closure_argument(n, starts, &mut calls);
            }
            _ => {}
        }
    }
    p.static_imports(&imports);
}

impl<'t> Pass<'t, '_> {
    fn text(&self, n: Node) -> &'t str {
        text(n, self.src)
    }

    /// On the name of what `n` declares.
    fn report(&mut self, n: Node, rule: &'static str, message: impl FnOnce() -> String) {
        let of = n.child_by_field_name("name").unwrap_or(n);
        self.v.push(at(of, rule, message()));
    }

    fn compiled(&mut self, n: Node, kind: &str) {
        let marked = super::ast::annotations(self.src, n).iter().any(|a| {
            matches!(
                *a,
                "CompileStatic" | "GrailsCompileStatic" | "CompileDynamic"
            )
        });
        if !marked {
            let what = kind.trim_end_matches("_declaration");
            self.report(n, "CompileStatic", || {
                format!("The {what} has none of @CompileStatic, @GrailsCompileStatic and @CompileDynamic")
            });
        }
    }

    fn wildcard(&mut self, n: Node) {
        if self.text(n).trim_end_matches([';', ' ']).ends_with('*') {
            let option = if import_has(n, "static") {
                "ignoreStaticImports"
            } else {
                "ignoreImports"
            };
            if !self.options.bool("NoWildcardImports", option) {
                self.v.push(at(
                    n,
                    "NoWildcardImports",
                    "Import of everything in a package or class".to_string(),
                ));
            }
        }
    }

    /// NoDef, for something without a type.
    fn no_def(&mut self, n: Node, name: &str, what: &str) {
        let excluded = self.options.regex("NoDef", "excludeRegex");
        if !excluded.is_some_and(|r| r.matches(name)) {
            self.report(n, "NoDef", || format!("The {what} has no type"));
        }
    }

    /// The rules on the type of the variables, or fields, that `n` declares.
    fn variables(&mut self, n: Node<'t>, kind: &str) {
        let field = kind == "field_declaration";
        let several = kind == "multi_assignment_declaration";
        let (what, rule, option) = if field {
            ("field", "FieldTypeRequired", "ignoreFieldNames")
        } else {
            ("variable", "VariableTypeRequired", "ignoreVariableNames")
        };
        let mut c = n.walk();
        let (mut typed, mut seen) = (false, false);
        for k in n.children(&mut c) {
            if k.kind() == "variable_declarator" {
                if !typed {
                    // `def (a, b) = c` is one declaration
                    seen |= self.untyped(k, what, (rule, option), !(several && seen));
                }
                // in `(int a, b)` the type is only of `a`
                typed &= !several;
            } else if k.is_named() && n.child_by_field_name("type").is_some() {
                typed |=
                    !matches!(k.kind(), "annotation" | "modifiers") && !kind::is(k, kind::COMMENT);
            }
        }
    }

    /// Reports `n`, which declares a `what` without a type; NoDef does too with `def`, and
    /// then the answer is whether it did.
    fn untyped(
        &mut self,
        n: Node,
        what: &str,
        (rule, option): (&'static str, &'static str),
        def: bool,
    ) -> bool {
        let name = super::themes::name_of(self.src, n);
        if !self.options.names(rule, option, name) {
            self.report(n, rule, || {
                format!("The {what} `{}` has no type", quoted(name))
            });
        }
        let before = self.v.len();
        if def {
            self.no_def(n, name, what);
        }
        self.v.len() > before
    }

    fn method(&mut self, n: Node<'t>, constructor: bool, last: &mut Vec<usize>) {
        let name = super::themes::name_of(self.src, n).trim_matches(['\'', '"']);
        let returns = n.child_by_field_name("return_type");
        if returns.is_none() && !constructor {
            if !self
                .options
                .names("MethodReturnTypeRequired", "ignoreMethodNames", name)
            {
                self.report(n, "MethodReturnTypeRequired", || {
                    format!("The method `{}` has no return type", quoted(name))
                });
            }
            if !name.contains(char::is_whitespace) {
                self.no_def(n, name, "method");
            }
        }
        if let Some(ps) = n.child_by_field_name("parameters") {
            let mut c = ps.walk();
            for k in ps.named_children(&mut c) {
                if k.kind() != "formal_parameter" || k.child_by_field_name("type").is_some() {
                    continue;
                }
                let rule = ("MethodParameterTypeRequired", "ignoreMethodParameterNames");
                self.untyped(k, "parameter", rule, true);
            }
        }
        if let Some(t) = returns
            && self.text(t) != "void"
            && let Some(body) = n.child_by_field_name("body")
        {
            self.implicit_return(n, body, last);
        }
    }

    /// ImplicitReturnStatement. `open`: where the statements around it end that get a fix.
    fn implicit_return(&mut self, method: Node, body: Node, open: &mut Vec<usize>) {
        while open.pop_if(|end| *end <= method.start_byte()).is_some() {}
        let mut c = body.walk();
        let mut statements = body
            .named_children(&mut c)
            .filter(|k| !kind::is(*k, kind::COMMENT));
        let (mut before, mut last) = (None, None);
        for s in &mut statements {
            before = last.replace(s);
        }
        let is_switch = |l: Node| {
            let e = l.named_child(0);
            e.is_some_and(|e| e.kind() == "switch_expression")
        };
        if last.is_some_and(|l| {
            is_switch(l)
                || matches!(
                    l.kind(),
                    "return_statement"
                        | "if_statement"
                        | "for_statement"
                        | "for_in_statement"
                        | "while_statement"
                        | "do_while_statement"
                        | "switch_statement"
                        | "try_statement"
                        | "throw_statement"
                        | "synchronized_statement"
                        | "block"
                )
        }) {
            return;
        }
        // Groovy takes no `return a b`; the grammar reads `a b c d` as four statements
        let own_line = |l: Node| {
            let from = before.map_or(body.start_byte() + 1, |b: Node| b.end_byte());
            before.is_none() || self.src[from - 1..l.start_byte()].contains(['\n', ';'])
        };
        let fix = last
            .filter(|l| l.kind() == "expression_statement" && own_line(*l))
            .filter(|_| open.len() < MAX_NESTED)
            .map(|l| {
                open.push(l.end_byte());
                Edit {
                    range: l.byte_range(),
                    with: format!("{RETURN}{}", self.text(l)),
                }
            });
        let of = method.child_by_field_name("name").unwrap_or(method);
        self.v.push(Violation {
            fix,
            ..at(
                of,
                "ImplicitReturnStatement",
                "The method has a return type and doesn't end with a return".to_string(),
            )
        });
    }

    /// ClosureAsLastMethodParameter. `starts`: a longer statement starts with `n`. `open`: where the calls around it end that get a fix.
    fn closure_argument(&mut self, n: Node<'t>, starts: bool, open: &mut Vec<usize>) {
        while open.pop_if(|end| *end <= n.start_byte()).is_some() {}
        let (Some(function), Some(args)) = (
            n.child_by_field_name("function"),
            n.child_by_field_name("arguments"),
        ) else {
            return;
        };
        // `)`, and the closure before it
        let Some(close) = args.child(args.child_count().saturating_sub(1)) else {
            return;
        };
        let mut c = args.walk();
        let (mut comma, mut last) = (None, None);
        let mut comment = false;
        for k in args.children(&mut c) {
            if kind::is(k, kind::COMMENT) {
                comment = true;
            } else if k.kind() == "," {
                comma = Some(k);
                comment = false;
            } else if k.is_named() {
                last = Some(k);
            }
        }
        let Some(closure) = last.filter(|l| l.kind() == "closure") else {
            return;
        };
        let name = function
            .child_by_field_name("field")
            .or_else(|| function.child_by_field_name("property"))
            .unwrap_or(function);
        let called = self.text(name);
        if n.child_by_field_name("closure").is_some()
            || matches!(called, "this" | "super")
            || (self.options).names(
                "ClosureAsLastMethodParameter",
                "ignoreCallsToMethodNames",
                called.trim_matches(['\'', '"']),
            )
        {
            return;
        }
        // `foo ({ }).bar()` isn't a call of what is before the `(`
        let adjacent = function.end_byte() == args.start_byte();
        let trailing = comma.is_some_and(|c| c.start_byte() > closure.start_byte());
        let alone = comma.is_none() && function.kind() == "identifier";
        let fix =
            (adjacent && !(starts && alone) && !comment && !trailing && open.len() < MAX_NESTED)
                .then(|| {
                    open.push(n.end_byte());
                    // from the comma before the closure to the `)`; without other arguments from
                    // the `(`, or from the name: the grammar reads the statement `f { }` as a command
                    let (from, before) = match comma {
                        Some(comma) => (comma.start_byte(), ")"),
                        None if function.kind() == "identifier" => (n.start_byte(), called),
                        None => (args.start_byte(), ""),
                    };
                    Edit {
                        range: from..close.end_byte(),
                        with: format!("{before} {}", self.text(closure)),
                    }
                });
        self.v.push(Violation {
            fix,
            ..at(
                closure.child(0).unwrap_or(closure),
                "ClosureAsLastMethodParameter",
                "The closure is the last argument, and can follow the parentheses".to_string(),
            )
        });
    }

    fn static_imports(&mut self, imports: &[Node<'t>]) {
        let rule = "MisorderedStaticImports";
        let first = self.options.bool(rule, "comesBefore");
        // whether an import belongs to the group that goes first
        let early: Vec<bool> = imports
            .iter()
            .map(|n| import_has(*n, "static") == first)
            .collect();
        let Some(late) = early.iter().position(|e| !e) else {
            return;
        };
        let bad: Vec<Node> = (late..imports.len())
            .filter(|&i| early[i])
            .map(|i| imports[i])
            .collect();
        if bad.is_empty() {
            return;
        }
        let fix = self.reordered(imports, &early);
        let message = if first {
            "A static import after one that isn't static"
        } else {
            "An import that isn't static after a static one"
        };
        for (i, n) in bad.into_iter().enumerate() {
            self.v.push(Violation {
                // one edit moves them all; the text isn't kept once more for each
                fix: fix.clone().filter(|_| i < MAX_NESTED),
                ..at(n, rule, message.to_string())
            });
        }
    }

    /// The edit that puts the `early` imports before the others, each group in its order. `None`
    /// when there is anything else among them, or one's name also comes from the other group.
    fn reordered(&self, imports: &[Node<'t>], early: &[bool]) -> Option<Edit> {
        let (first, last) = (imports.first()?, imports.last()?);
        let mut brought: HashMap<&str, bool> = HashMap::new();
        let mut c = first.walk();
        // each import with its `;`, and whether a blank line is before it
        let mut lines: Vec<(Range<usize>, bool)> = Vec::new();
        for (i, n) in imports.iter().enumerate() {
            if n.children(&mut c)
                .any(|k| k.kind() == "annotation" || kind::is(k, kind::COMMENT))
            {
                return None;
            }
            let group = brought
                .entry(import_name(*n, self.src).1)
                .or_insert(early[i]);
            if *group != early[i] {
                return None;
            }
            let mut blank = false;
            if let Some((before, _)) = lines.last_mut() {
                let gap = &self.src[before.end..n.start_byte()];
                let rest = gap.trim_start_matches([' ', '\t']);
                if let Some(rest) = rest.strip_prefix(';') {
                    before.end = n.start_byte() - rest.len();
                }
                let gap = &self.src[before.end..n.start_byte()];
                if !gap.trim().is_empty() || !gap.contains('\n') {
                    return None;
                }
                blank = gap.matches('\n').count() > 1;
            }
            lines.push((n.byte_range(), blank));
        }
        // what is on the line of the last import moves with it, or stays
        let rest = &self.src[last.end_byte()..];
        let rest = rest.split('\n').next()?.trim();
        let end = &mut lines.last_mut()?.0;
        match rest {
            "" => {}
            ";" => end.end += self.src[end.end..].find(';')? + 1,
            _ => return None,
        }
        let range = first.start_byte()..end.end;
        let eol = if self.src[range.clone()].contains("\r\n") {
            "\r\n"
        } else {
            "\n"
        };
        let apart = lines.iter().any(|l| l.1);
        let mut with = String::with_capacity(range.len() + 2);
        for group in [true, false] {
            let lines = lines.iter().zip(early).filter(|(_, e)| **e == group);
            for (i, ((line, blank), _)) in lines.enumerate() {
                if !with.is_empty() {
                    with += eol;
                    // the groups are set apart if anything was
                    if if i == 0 { apart } else { *blank } {
                        with += eol;
                    }
                }
                with += &self.src[line.clone()];
            }
        }
        Some(Edit { range, with })
    }
}

const RETURN: &str = "return ";

/// `lint::rewritten` for the rules here.
pub(super) fn rewritten(rule: &str, src: &str, e: &Edit) -> Option<super::Rewritten> {
    let one = |at: usize| at..at + 1;
    match rule {
        "ImplicitReturnStatement" => {
            let added = std::iter::once(0..RETURN.len());
            Some((Vec::new(), added.collect()))
        }
        "ClosureAsLastMethodParameter" => {
            let taken = &src[e.range.clone()];
            let close = one(taken.len() - 1);
            if taken.starts_with(',') {
                return Some((vec![one(0), close], vec![one(0)]));
            }
            Some((vec![one(taken.find('(')?), close], Vec::new()))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::super::layout::tests::{fixed, fixed_with};
    use super::super::themes::tests::{lines, lines_in};
    use crate::scaling::assert_scales_up_to as scales;
    use std::path::Path;

    const LAST: &str = "ClosureAsLastMethodParameter";
    const RETURN: &str = "ImplicitReturnStatement";
    const ORDER: &str = "MisorderedStaticImports";

    /// The lines `rule` reports in `src` when `[lint]` says `rule = to`.
    fn with(to: &str, rule: &str, src: &str) -> Vec<usize> {
        let cfg = crate::config::Config::parse(&format!("[lint]\n{rule} = {{ {to} }}")).unwrap();
        let cx = crate::lint::Context::new(|_| None).with_options(&cfg.options);
        let vs = crate::lint::lint_opt_in(Path::new("A.groovy"), src, None, &cx).unwrap();
        let vs = vs.iter().filter(|v| v.rule == rule);
        vs.map(|v| v.line).collect()
    }

    #[test]
    fn declarations_without_a_type() {
        let src = "\
def a = 1
final b = 2
int c = 3, d
def e, f = 1
def (g, int h, i) = j
for (def k = 0; k < 1; k++) { }
class A {
    def l
    static m = 1
    final String n
    A(o, int p) { }
    def q(r, def s, int t, u = 1) { }
    static v() { }
    void w() { }
    def \"x y\"() { }
    enum B { C; def z }
}
interface D { def aa(int bb) }
xs.each { cc, int dd -> def ee = cc }
for (ff in xs) { }
";
        assert_eq!(
            lines(src, "VariableTypeRequired"),
            [1, 2, 4, 4, 5, 5, 6, 19]
        );
        assert_eq!(lines(src, "FieldTypeRequired"), [8, 9, 16]);
        assert_eq!(lines(src, "MethodReturnTypeRequired"), [12, 13, 15, 18]);
        assert_eq!(lines(src, "MethodParameterTypeRequired"), [11, 12, 12, 12]);
        assert_eq!(
            lines(src, "NoDef"),
            [1, 2, 4, 4, 5, 6, 8, 9, 11, 12, 12, 12, 12, 13, 16, 18, 19]
        );
        for (rule, to, left) in [
            (
                "VariableTypeRequired",
                "ignoreVariableNames = 'a,e*'",
                vec![2, 4, 5, 5, 6],
            ),
            ("FieldTypeRequired", "ignoreFieldNames = 'm'", vec![8, 16]),
            (
                "MethodReturnTypeRequired",
                "ignoreMethodNames = 'x y,q'",
                vec![13, 18],
            ),
            (
                "MethodParameterTypeRequired",
                "ignoreMethodParameterNames = 'r,s,u'",
                vec![11],
            ),
            (
                "NoDef",
                "excludeRegex = '[a-g]|[l-v]'",
                vec![5, 6, 16, 18, 19],
            ),
        ] {
            assert_eq!(with(to, rule, src), left, "{rule}");
        }
    }

    #[test]
    fn resources_and_what_only_looks_like_a_method() {
        let src = "try (def a = b; final c = d; E f = g) { }\n";
        assert_eq!(lines(src, "VariableTypeRequired"), [1, 1]);
        assert_eq!(lines(src, "NoDef"), [1, 1]);
        // calls, for all the grammar says
        let src = "def g(h) {\n  a b(true) { c() }\n  a b(d) { c() }\n}\nf {\n  a b(d) { c() }\n}\nx = { new A() {\n  def i(j) { } } }\n";
        assert_eq!(lines(src, "NoDef"), [1, 1, 9, 9]);
        assert!(lines(src, RETURN).is_empty());
    }

    #[test]
    fn long_names_are_cut_in_messages() {
        let src = format!("def {} = 1\n", "a".repeat(10_000));
        let vs = crate::lint::lint(&src).unwrap();
        assert!(vs.iter().any(|v| v.rule == "VariableTypeRequired"));
        assert!(
            vs.iter()
                .filter(|v| v.rule == "VariableTypeRequired")
                .all(|v| v.message.len() < 200)
        );
    }

    #[test]
    fn compile_static() {
        let rule = "CompileStatic";
        let src = "class A { class B { } }\nenum C { D }\ntrait E { }\ninterface F { class G { } }\n@CompileStatic class H { }\n@groovy.transform.CompileDynamic class I { }\n@GrailsCompileStatic\nabstract class J { }\nnew K() { class L { } }\n@Canonical class M { }\n";
        assert_eq!(lines(src, rule), [1, 2, 3, 10]);
        assert!(lines("def f() { }\n", rule).is_empty());
    }

    #[test]
    fn class_javadoc() {
        let rule = "ClassJavadoc";
        let at = |src: &str| lines_in("x/A.groovy", src, rule);
        assert_eq!(at("class A { }\nclass B { }\n"), [1]);
        assert_eq!(at("/** b */\nimport c.D\n@E\nclass A { }\n"), [4]);
        assert_eq!(at("/* b */\ninterface A { }\n"), [2]);
        for src in [
            "/** b */\nclass A { }\n",
            "/** b */\n\n// c\n/* d */\n@E(f = 1,\n  g = 2)\nfinal class A { }\n",
            "enum A { B }\n",
            "class B { class A { } }\n",
        ] {
            assert!(at(src).is_empty(), "{src:?}");
        }
        assert!(lines("class A { }\n", rule).is_empty(), "no file name");
        let src = "/** a */\nclass A { }\nclass B { class C { } }\n";
        assert_eq!(with("applyToNonMainClasses = true", rule, src), [3]);
    }

    #[test]
    fn a_method_that_ends_without_return() {
        let to = |body: &str| fixed(&format!("String f() {body}\n"), &[RETURN]);
        assert_eq!(to("{ a }").unwrap(), "String f() { return a }\n");
        assert_eq!(
            to("{\n  a()\n  b.c {\n    d\n  } // e\n}").unwrap(),
            "String f() {\n  a()\n  return b.c {\n    d\n  } // e\n}\n"
        );
        assert_eq!(
            to("{ a(); b = 1; }").unwrap(),
            "String f() { a(); return b = 1; }\n"
        );
        // one in the last statement of another
        assert_eq!(
            to("{\n  new A() {\n    int g() { 1 }\n  }\n}").unwrap(),
            "String f() {\n  return new A() {\n    int g() { return 1 }\n  }\n}\n"
        );
        for body in [
            "{ }",
            "{ println 1 }",
            "{ foo bar baz }",
            "{ foo bar }",
            "{ a: b() }",
            "{ def a = 1 }",
            "{ assert a }",
        ] {
            assert_eq!(
                lines(&format!("String f() {body}\n"), RETURN),
                [1],
                "{body}"
            );
            assert_eq!(to(body), None, "{body}");
        }
        for src in [
            "String f() { return a }\n",
            "String f() { if (a) { b } else { c } }\n",
            "String f() { try { a } finally { } }\n",
            "String f() { throw a }\n",
            "String f() { while (a) { } }\n",
            "String f() { switch (a) { } }\n",
            "String f() { synchronized (a) { b } }\n",
            "def f() { a }\n",
            "void f() { a }\n",
            "static f() { a }\n",
            "class A { A() { b } }\n",
            "interface A { String f() }\n",
            "def f = { a }\n",
        ] {
            assert!(lines(src, RETURN).is_empty(), "{src:?}");
        }
    }

    #[test]
    fn a_closure_after_the_parentheses() {
        for (src, to) in [
            ("f(a, { b })\n", "f(a) { b }\n"),
            ("f({ b })\n", "f { b }\n"),
            ("f( a , { b } )\n", "f( a ) { b }\n"),
            ("x = f({ b }).c()\n", "x = f { b }.c()\n"),
            ("f(1, { b }).c()\n", "f(1) { b }.c()\n"),
            ("f(a: 1, { b })\n", "f(a: 1) { b }\n"),
            ("f(*a, { b -> c })\n", "f(*a) { b -> c }\n"),
            ("a.f({ b }).g(1, { c })\n", "a.f { b }.g(1) { c }\n"),
            ("a?.f({ b })\n", "a?.f { b }\n"),
            ("f({ a }, { b })\n", "f({ a }) { b }\n"),
            ("if (f({ b })) { }\n", "if (f { b }) { }\n"),
            // the last statement of a method that has to return something
            ("int f() {\n  a({ b })\n}\n", "int f() {\n  a { b }\n}\n"),
            ("f(1, { g(2, { c }) })\n", "f(1) { g(2) { c } }\n"),
            ("f(a,\n  {\n    b\n  })\n", "f(a) {\n    b\n  }\n"),
        ] {
            assert_eq!(fixed(src, &[LAST]).as_deref(), Some(to), "{src:?}");
            assert_eq!(fixed(to, &[LAST]), None, "{to:?}");
        }
        for src in [
            "f(a, /* c */ { b })\n",
            "f(a, { b } /* c */)\n",
            "f({ b } // c\n)\n",
            "f ({ b })\n",
            "f({ b }).c()\n",
            "f({ b }) == c\n",
        ] {
            assert_eq!(lines(src, LAST), [1], "{src:?}");
            assert_eq!(fixed(src, &[LAST]), None, "{src:?}");
        }
        for src in [
            "f(a) { b }\n",
            "f(a, { b }, c)\n",
            "f { b }\n",
            "f a, { b }\n",
            "new A({ b })\n",
            "f(a, { b } as C)\n",
            "class A extends B { A() { super({ b }) } }\n",
        ] {
            assert!(lines(src, LAST).is_empty(), "{src:?}");
        }
        let to = "ignoreCallsToMethodNames = 'f'";
        assert_eq!(with(to, LAST, "a.f({ b })\ng({ b })\n"), [2]);
    }

    #[test]
    fn wildcard_imports() {
        let rule = "NoWildcardImports";
        let src = "import a.*\nimport static b.C.*\nimport d.E\nimport static f.G.h\n";
        assert_eq!(lines(src, rule), [1, 2]);
        assert_eq!(with("ignoreImports = true", rule, src), [2]);
        assert_eq!(with("ignoreStaticImports = true", rule, src), [1]);
    }

    #[test]
    fn static_imports_go_first() {
        for (src, to) in [
            (
                "import a.B\nimport static c.D.e\nB.f(e)\n",
                "import static c.D.e\nimport a.B\nB.f(e)\n",
            ),
            (
                "package z\n\nimport a.*;\nimport static c.D.e;\nimport b.C\n\nimport static c.D.*\nC.f(e)\n",
                "package z\n\nimport static c.D.e;\n\nimport static c.D.*\n\nimport a.*;\nimport b.C\nC.f(e)\n",
            ),
            (
                "import a.B\r\n\r\nimport static c.D.e\r\nB.f(e)\r\n",
                "import static c.D.e\r\n\r\nimport a.B\r\nB.f(e)\r\n",
            ),
        ] {
            assert_eq!(fixed(src, &[ORDER]).as_deref(), Some(to), "{src:?}");
            assert_eq!(fixed(to, &[ORDER]), None);
        }
        let last = format!("{ORDER} = {{ comesBefore = false }}");
        assert_eq!(
            fixed_with(&last, "import static c.D.e\nimport a.B\nB.f(e)\n", &[ORDER]).as_deref(),
            Some("import a.B\nimport static c.D.e\nB.f(e)\n")
        );
        for src in [
            "import a.B // b\nimport static c.D.e\nB.f(e)\n",
            "import a.B\n// b\nimport static c.D.e\nB.f(e)\n",
            "import a.B\nimport static c.D.e // b\nB.f(e)\n",
            "@Grab('a')\nimport a.B\nimport static c.D.e\nB.f(e)\n",
            "import a.B\ng()\nimport static c.D.e\nB.f(e)\n",
            "import a.B; import static c.D.e\nB.f(e)\n",
            // which `B` it is could change
            "import a.B\nimport static c.D.B\nB.f()\n",
        ] {
            assert_eq!(lines(src, ORDER).len(), 1, "{src:?}");
            assert_eq!(fixed(src, &[ORDER]), None, "{src:?}");
        }
        assert!(lines("import static a.B.c\nimport d.E\n", ORDER).is_empty());
        // more than carry the edit are fixed by it all the same
        let many: String = (0..40)
            .map(|i| format!("import static a.B.c{i}\n"))
            .collect();
        let out = fixed(&format!("import a.B\n{many}"), &[ORDER]).unwrap();
        assert_eq!(out, format!("{many}import a.B\n"));
    }

    #[test]
    fn an_unused_import_goes_though_another_is_no_longer_misplaced() {
        let src = "import a.B\nimport static c.D.e // c\ne()\n";
        assert_eq!(lines(src, ORDER), [2]);
        let on = format!("{ORDER} = true\nUnusedImport = true");
        assert_eq!(
            fixed_with(&on, src, &["UnusedImport"]).as_deref(),
            Some("import static c.D.e // c\ne()\n")
        );
    }

    #[test]
    fn linear_time() {
        let lint = |src: String| {
            crate::lint::lint(&src).expect("parses");
        };
        let calls = |n: usize| lint("f(1, { ".repeat(n) + "a" + &" })".repeat(n) + "\n");
        scales("closures in closures", calls, 50, 800, 4, 8);
        let row = |n: usize| lint("f(1, { a }); ".repeat(n) + "\n");
        scales("calls in a line", row, 250, 16_000, 4, 8);
        let arguments = |n: usize| lint(format!("f({}{{ a }})\n", "1, ".repeat(n)));
        scales("arguments", arguments, 250, 16_000, 4, 8);
        let imports = |n: usize| {
            let line = |i| format!("import a.B{i}\nimport static a.C.d{i}\n");
            lint((0..n).map(line).collect());
        };
        scales("imports", imports, 250, 8_000, 4, 8);
        let nested = |n: usize| lint("String f() { new A() { ".repeat(n) + &"} }".repeat(n));
        scales("methods in methods", nested, 50, 400, 4, 8);
        let variables = |n: usize| lint(format!("def a{}\n", ", a".repeat(n)));
        scales("variables", variables, 250, 16_000, 4, 8);
        let classes = |n: usize| lint("/** a */\nclass A { def a; def f(b) { } }\n".repeat(n));
        scales("classes", classes, 250, 8_000, 4, 8);
    }
}
