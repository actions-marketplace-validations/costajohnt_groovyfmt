use super::*;
use crate::format::{MapColon, Nextflow, Outcome, Style, format};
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

fn formatted(src: &str, style: &Style) -> String {
    let style = style.of(Path::new("main.nf"));
    let once = match format(src, &style) {
        Outcome::Formatted(out) => out,
        Outcome::Unchanged => src.to_string(),
        Outcome::Skipped(why) => panic!("{why}: {src}"),
    };
    assert_eq!(format(&once, &style), Outcome::Unchanged, "{once}");
    once
}

const ALL: Style = Style {
    indent: 4,
    continuation: None,
    indent_after_labels: true,
    use_tabs: false,
    normalize_spacing: true,
    map_entry_colon: MapColon {
        before: false,
        after: true,
    },
    max_line_length: Some(40),
    nextflow: Nextflow::No,
};

/// `script:`, `shell:` and `stub:` keep every byte below their label, and what follows it.
#[test]
fn script_sections_are_kept() {
    let body = "f( 1,2 )  \n\n\n\t  if( a ) {\nb( 'aaaaaaaaaaaaaaaaaaaaaaaa', 'bbbbbbbbbbbbbbbbbbbbb' )\n  }\n   \"\"\"\n  x  \n    ${ c( 1,2 ) }\n   \"\"\"  \n \n  // d  \n";
    for label in ["script", "shell", "stub"] {
        let src = format!(
            "process a {{\n  input:\n  val( b )\n\n\n  {label}:  \n{body}  when:\n  b( 1,2 )\n\n  {label}: g( 1,2 )  \n{body}}}\nh( 1,2 )\n"
        );
        let want = format!(
            "process a {{\n    input:\n    val(b)\n\n    {label}:  \n{body}    when:\n    b(1, 2)\n\n    {label}: g( 1,2 )  \n{body}}}\nh(1, 2)\n"
        );
        assert_eq!(formatted(&src, &ALL), want);
        let crlf = |s: &str| s.replace('\n', "\r\n");
        assert_eq!(formatted(&crlf(&src), &ALL), crlf(&want));
        // elsewhere it is a label as any other
        let Outcome::Formatted(out) = format(&src, &ALL) else {
            panic!("{src}");
        };
        assert!(!out.contains("f( 1"), "{out}");
    }
    // on one line, below another section, and without a block around it
    for (src, rows) in [
        ("process a { script: 'b' }\n", &[(0, 1)][..]),
        ("process a { script: b\nc }\n", &[(0, 1)][..]),
        (
            "process a {\nscript:\nb { stub:\nc\n}\nshell:\nd\n}\n",
            &[(1, 5), (5, 7)],
        ),
        // below a type that would be a ternary with it, an empty section, and another label
        ("process a {\ninput:\nb: C?\nscript:\nd\n}\n", &[(3, 5)]),
        ("process a {\ninput:\nscript:\nd\n}\n", &[(2, 4)]),
        (
            "process a {\nscript:\nd: while (e) { f() }\ng()\nstub:\nh\n}\n",
            &[(1, 4), (4, 6)],
        ),
        ("script:\nb\n", &[]),
    ] {
        let found = sections(&parse_script(src).0, src);
        let found: Vec<_> = found.into_iter().map(|r| (r.start, r.end)).collect();
        assert_eq!(found, rows, "{src}");
    }
}

#[test]
fn code_below_a_label_stays_deeper() {
    for (src, want) in [
        (
            "process a {\n  exec:\n    b()\n      c()\n  // d\n  when:\n  e()\n    f()\n}\n",
            "process a {\n    exec:\n        b()\n        c()\n    // d\n    when:\n    e()\n    f()\n}\n",
        ),
        (
            "x.branch { v ->\n  a: v < 1\n    return 1\n\n  // b\n  b: v\n  return 2\n\n  c: true\n     // d\n     return 3\n}\n",
            "x.branch { v ->\n    a: v < 1\n        return 1\n\n    // b\n    b: v\n    return 2\n\n    c: true\n        // d\n        return 3\n}\n",
        ),
        (
            "workflow {\n    main:\n        a(b,\n            c)\n        d {\n            e()\n        }\n}\n",
            "workflow {\n    main:\n        a(b,\n            c)\n        d {\n            e()\n        }\n}\n",
        ),
        // labels below a label, as inputs with a type are, and an empty section
        (
            "process a {\n  input:\n    // b\n    b: C\n    d: E\n    f\n  // g\n  output:\n  g: H\n  i: J\n  when:\n  exec:\n    k()\n    l()\n}\n",
            "process a {\n    input:\n        // b\n        b: C\n        d: E\n        f\n    // g\n    output:\n    g: H\n    i: J\n    when:\n    exec:\n        k()\n        l()\n}\n",
        ),
        (
            "process a {\n  input:\n    b: C?\n  output:\n    d()\n}\n",
            "process a {\n    input:\n        b: C?\n    output:\n        d()\n}\n",
        ),
        // a label that starts no line decides nothing
        ("a { b: c()\n      d()\n}\n", "a { b: c()\n    d()\n}\n"),
    ] {
        assert_eq!(formatted(src, &Style::default()), want);
        let tabs = Style {
            use_tabs: true,
            ..Style::default()
        };
        assert_eq!(formatted(src, &tabs), want.replace("    ", "\t"));
    }
}

/// With types only the indent changes and what is at the end of a line.
#[test]
fn typed_files_are_only_indented() {
    let src =
        "params {\n  a : Path?  \n\n\n  b:\tList< String > = f( 1,2 )\n\tc: Map<A,B>\t= [d:1]\n}\n";
    let want = "params {\n    a : Path?\n\n    b:\tList< String > = f( 1,2 )\n    c: Map<A,B>\t= [d:1]\n}\n";
    assert_eq!(formatted(src, &ALL), want);
    assert_eq!(formatted(src, &Style::default()), want);
    let off = "a: B?\n// groovyfmt: off\nc( 1 )  \n// groovyfmt: on\nd( 1 )  \n";
    assert_eq!(formatted(off, &ALL), off.replace("d( 1 )  ", "d( 1 )"));
    let style = Style::default().of(Path::new("a.nf"));
    let lines = crate::format::format_lines(src, &style, &[(2, 2)]);
    let want = src.replace("  a : Path?  ", "    a : Path?");
    assert_eq!(lines, Outcome::Formatted(want));
}

/// The last check before a file is written.
#[test]
fn a_changed_section_or_type_is_refused() {
    let same = |a: &str, b: &str, typed| {
        let (x, y) = (parse_script(a).0, parse_script(b).0);
        kept((a, &x), (b, &y), typed)
    };
    let src = "p {\n  script:\n  f(1)\n  }\nx\n";
    assert!(same(src, &src.replace("  script", "script"), false));
    assert!(same(src, &src.replace("x", "\nx "), false));
    assert!(!same(src, &src.replace("  f", " f"), false));
    assert!(!same(src, &src.replace("f(1)", "f(1) "), false));
    assert!(!same(src, &src.replace("script:", "script: "), false));
    let src = "a: B<C>?\n";
    assert!(same(src, "  a: B<C>? \n\n", true));
    assert!(!same(src, "a: B< C>?\n", true));
}

#[test]
fn formats_in_linear_time() {
    let style = Style::default().of(Path::new("a.nf"));
    for (start, unit, end) in [
        ("p {\n", "script:\n f( 1 )\n", "}\n"),
        ("p {\n", "exec:\n f( 1 )\n g()\n", "}\n"),
        ("p {\nexec:\n", " f()\n// a\n", "b\n}\n"),
        ("p { ", "exec: f(); ", "b\n}\n"),
        ("p {\n", "a:\n  b: C\n", "}\n"),
        ("", "p { script: a }\n", ""),
        ("a: B?\n", "p {\nscript:\n a\n}\n", ""),
    ] {
        let run = |n: usize| {
            let src = format!("{start}{}{end}", unit.repeat(n));
            assert!(!matches!(format(&src, &style), Outcome::Skipped(_)));
        };
        crate::scaling::assert_scales_up_to(unit, run, 500, 32_000, 4, 8);
    }
}

/// `b: C?` and a section below it with one expression parse as Groovy, as a ternary.
#[test]
fn a_type_above_a_section_is_no_ternary() {
    let src = "process a {\n  input:\n  b: C?\n  script:\n  d()\n}\n";
    assert!(!crate::parse(src).root_node().has_error());
    assert!(!parse_script(src).1.is_empty());
    for groovy in [
        "def a = b ?\n    script : c\n",
        "a(b: c ?\n    script : d)\n",
        "a: b? c :\nd\n",
    ] {
        assert!(parse_script(groovy).1.is_empty(), "{groovy}");
    }
}
