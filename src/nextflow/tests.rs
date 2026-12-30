use super::*;
use crate::lint::lint_file;

/// `src` as it is parsed.
fn read(src: &str) -> String {
    Types(types(src)).blanked(src)
}

/// `src` without its types, given in `[[..]]`, and that nothing else is taken for one.
#[track_caller]
fn check(marked: &str) {
    let src = marked.replace("[[", "").replace("]]", "");
    let mut want = String::new();
    for (i, part) in marked.split("[[").enumerate() {
        let (ty, rest) = part.split_once("]]").unwrap_or(("", part));
        assert!(i > 0 || ty.is_empty());
        want.extend(std::iter::repeat_n(' ', ty.len()));
        want.push_str(rest);
    }
    assert_eq!(read(&src), want);
}

/// `check`, and that the file parses without its types and not with them.
#[track_caller]
fn parses(marked: &str) {
    check(marked);
    let src = marked.replace("[[", "").replace("]]", "");
    let (tree, types) = parse(Path::new("main.nf"), &src);
    assert!(!tree.root_node().has_error(), "{src}");
    assert!(!types.is_empty(), "{src}");
    let (tree, types) = parse(Path::new("main.groovy"), &src);
    assert!(tree.root_node().has_error(), "{src}");
    assert!(types.is_empty());
}

#[test]
fn types_after_names() {
    // as declared in `params`, `take:`, `input:`, `output:`, `emit:` and a record
    parses(
        "params {\n    input: Path\n    names[[: List<String>]] = ['a']\n    n[[: Integer]] = 1\n}\n",
    );
    parses("record Vcf {\n    id: String\n    tbi[[: Path?]]\n}\n");
    check("record Plan { title: String; shards[[: List<Shard>]] }\n");
    parses(
        "workflow A {\n    take:\n    a[[: Channel<Tuple<Map, Path?>>]] // b\n    c[[: Bag<?>]]\n\n    main:\n    d = a\n\n    emit:\n    d[[: Channel<Map<String, List<Path>>>]] = d\n}\n",
    );
    parses(
        "process A {\n    input:\n    a: Path\n    b[[: List<Vcf>?]]\n\n    output:\n    c[[: Path]] = file('c')\n\n    script:\n    \"\"\"\n    x: List<A>\n    ${b ? 'c' : d}\n    \"\"\"\n}\n",
    );
    parses(
        "output {\n    bams[[: Channel<Path>]] { path 'bams' }\n    qc[[: Path]] { path 'qc' }\n}\n",
    );
    parses(
        "process A {\n    input:\n    record(id: String, vcfs[[: List<Vcf>]], tbi[[: Path?]])\n    tuple(\n        id: String,\n        a[[: Path?]] // b\n    )\n\n    script:\n    ''\n}\n",
    );
    // declared with `def`
    parses(
        "def f() {\n    def n[[: List<Integer>]] = []\n    def b[[: long]] = 1\n    def c[[ : java.nio.file.Path]]\n    def (d[[: A]], e, f[[: B<C>]]) = g()\n}\n",
    );
    // parameters and what a function returns
    parses("def isEven(n[[: Integer]]) [[-> Boolean]] {\n    n % 2 == 0\n}\n");
    parses("def f(a, b[[: String]] = g(c: 1, D), h[[: Map<K, V>]]\n) [[-> Bag<Path>?]]\n{ }\n");
    parses("x.map { a[[: Path]], b, c[[: Tuple<A, B>]] -> a }\ny.map { a[[: Path]] -> a }\n");
    parses(
        "try { } catch (e[[: IOException | SQLException]]) { }\ntry { } catch (e[[: java.io.IOException]]) { }\n",
    );
    // after a label, a comment, a `;`, and in an interpolation
    parses("workflow {\n    main: a[[: Channel<B>]] = c(); d[[: E?]]; /* f */ g[[: H]] = i\n}\n");
    parses("def s = \"a ${b.map { c[[: Path?]] -> \"${c}: D?\" }}: E? $f\"\n");
    // a line end of Windows, and names beyond ASCII
    parses("params {\r\n    é[[: Größe<Ä>]]\r\n    a[[: Path?]]\r\n}\r\n");
}

#[test]
fn what_only_looks_like_a_type() {
    for src in [
        // map entries, named arguments, labels and ternaries
        "m = [\n    a: B,\n    c: D<E>,\n    f: G\n]",
        "f(a: B, c: D)\ng a: B,\n    c: D",
        "main:\nfoo()\nstage: Foo\nemit: foo",
        "x = a ? b : C\nx = a ?\n    b : C\nx = a\n    ? b\n    : C<D>\nx = a ? b : C { d }",
        "switch (x) { case A: b\n case C: D\n default: E }",
        "for (A a : B) { }\nassert a : B\nx = a ?: B",
        "f(A::b)\nx.each { a: B }\n",
        "a: b = 1\na: b.c { }\n",
        "if (a == b) { c: D }",
        "x: Foo == y",
        // text
        "'''\na: B<C>\n'''\n\"\"\"\na: B<C>\n\"\"\"\n// a: B<C>\n/*\na: B<C>\n*/",
        "x = /\na: B<C>\n/\ny = $/\na: B<C>\n/$\nf /a: B?/\nx =~ /{ a: B -> /",
        "x = 'it\\'s'\nx = '{ a: B ->'\nx = \"\\\"{ a: B -> \\${ a: B -> \"",
        "#!/usr/bin/env nextflow { a: B -> }\n",
        // not an end of a type
        "a: B<C\na: B<c>\na: B<C>>\na: <C>\na: b<C>\na: B.\n",
        "",
    ] {
        check(src);
    }
    // a `/` that divides
    check("x = a / b\nc[[: D?]] /* e */\nx = (a) / 2\nf[[: G?]]\nx = a/b\nh[[: I?]] // j / k");
    // never past the end
    let all = "def f(a: B<C>?) -> D {\n'\\a' \"${b}\\\"\" '''c''' \"\"\"$d ${e}\"\"\" /f\\// $/g/$ // h\n/* i */ j: K? }";
    for (i, _) in all.char_indices() {
        types(&all[..i]);
        types(&all[i..]);
    }
}

/// What parses as Groovy is read as Groovy, in a `.nf` file too.
#[test]
fn groovy_is_left_alone() {
    for src in [
        "stage: Path\nx: Foo = 1\n",
        "a = x ? y : Z\n",
        "f(a: B)\n",
        "x: Path ?\n    stage : Foo\n",
    ] {
        let (tree, types) = parse(Path::new("a.nf"), src);
        assert!(!tree.root_node().has_error(), "{src}");
        assert!(types.is_empty(), "{src}");
    }
    // neither does a type make up for another error
    let (tree, _) = parse(Path::new("a.nf"), "a: B?\nf(\n");
    assert!(tree.root_node().has_error());
}

/// If the text of a string were taken for a type, the file would stay one that doesn't parse.
#[test]
fn a_type_in_a_string_is_refused() {
    let src = "x = 'a: B?'\n";
    let tree = crate::parse(src);
    let types = |start| {
        Types(vec![Type {
            range: start..start + 4,
            name: 0,
        }])
    };
    assert!(!types(6).between_tokens(&tree));
    let tree = crate::parse("x         \n/* a */ y");
    assert!(types(1).between_tokens(&tree));
    assert!(!types(13).between_tokens(&tree));
}

fn found(src: &str) -> Vec<(&'static str, usize, usize)> {
    let vs = lint_file(Path::new("main.nf"), src).unwrap();
    vs.iter().map(|v| (v.rule, v.line, v.col)).collect()
}

/// The rules see a typed name as declared, and its type as a use of an import.
#[test]
fn rules_see_the_types() {
    let on = |src: &str, rule: &str| -> Vec<(usize, usize)> {
        let all = found(src);
        let of = all.iter().filter(|(r, ..)| *r == rule);
        of.map(|(_, line, col)| (*line, *col)).collect()
    };
    let src = "import a.Used
import a.Unused
import a.Part as Other
def f(a: Used, b, c: Bag<Other> = d) -> Boolean {
    def used: List<Integer> = [1]
    def not: List<Integer> = [1]
    def e = { x: Path -> x }
    return used.is(a) && b && c && e
}
def g(h: Used) { h }
";
    assert_eq!(on(src, "UnusedImport"), [(2, 1)]);
    assert_eq!(on(src, "UnusedVariable"), [(6, 9)]);
    assert_eq!(on(src, "VariableTypeRequired"), [(7, 9)]);
    assert_eq!(on(src, "MethodParameterTypeRequired"), [(4, 16)]);
    assert_eq!(on(src, "MethodReturnTypeRequired"), [(10, 5)]);
    let defs = on(src, "NoDef");
    assert_eq!(defs, [(4, 16), (7, 9), (10, 5)]);
    let src = "params { a: Path = b }
workflow {
    c = d()
    emit:
    e: Channel<Path> = c
    f = c
}
";
    assert_eq!(on(src, "NoScriptBindings"), [(3, 5), (6, 5)]);
}

/// A fix never takes a type with it, and one beside it is made.
#[test]
fn fixes_keep_the_types() {
    let cx = crate::lint::Context::new(|_| None);
    let src = "import a.B\ndef f(a: C?) -> D {\n    def x: E<F> = 1;\n    return x;\n}\n";
    let crate::fix::Fix::Fixed(out, _) =
        crate::fix::fix(Path::new("a.nf"), src, None, &cx, |_, _| true)
    else {
        panic!("nothing fixed");
    };
    assert!(
        out.contains("def f(a: C?) -> D {\n    def x: E<F> = 1\n"),
        "{out}"
    );
    assert!(!out.contains("import"), "{out}");
    let vs = lint_file(Path::new("a.nf"), src).unwrap();
    let at = src.find(": E").unwrap()..src.find(" = 1").unwrap();
    for e in vs.iter().filter_map(|v| v.fix.as_ref()) {
        assert!(e.range.end < at.start || e.range.start > at.end, "{e:?}");
    }
}

#[test]
fn takes_linear_time() {
    for (start, unit) in [
        ("", "a: B<C>\n"),
        ("", "a: B<"),
        ("", "a: B."),
        ("", "{ a: B, "),
        ("def f(", "a: B /* c */ "),
        ("", ") -> A"),
        ("", "\"${}"),
        ("", "/*"),
        ("", "x /a "),
        ("", "= / \n"),
        ("", "= $/ \\"),
    ] {
        let run = |n: usize| {
            std::hint::black_box(types(&format!("{start}{}", unit.repeat(n))));
        };
        let what = format!("{start:?} {unit:?}");
        crate::scaling::assert_scales_up_to(&what, run, 2_000, 1_000_000, 4, 8);
    }
    // the whole of it, as `lint_with` does it
    let run = |n: usize| {
        let src = "import a.B\n".repeat(n) + &"def f(a: B<C>) -> D { a }\n".repeat(n);
        let (tree, types) = parse(Path::new("a.nf"), &src);
        assert!(!tree.root_node().has_error());
        let of = crate::lint::lint("import a.B\n").unwrap().remove(0);
        let mut all = vec![of; n];
        for (i, v) in all.iter_mut().enumerate() {
            v.span = i * 11..i * 11 + 10;
        }
        types.correct(&src, &mut all);
        assert!(all.is_empty());
    };
    crate::scaling::assert_scales_up_to("types", run, 500, 16_000, 4, 8);
}
